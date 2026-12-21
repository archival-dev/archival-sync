//! A machine syncing a folder: watches its root, records its edits on its own branch, syncs with
//! a remote store, merges, and applies main back to the folder.

pub mod busy;
pub mod folder;
mod kept;
mod locations;
mod progress;
#[cfg(feature = "cloud")]
pub use archival_sync_hosted as hosted;
mod remotes;
mod scan;
mod state;

pub use progress::{Phase, Progress};
pub use remotes::{Credentials, LocalCredentials, Remote, S3Access};
pub use state::FileRow;

use archival_sync::{
    blob,
    commit::rev_id,
    graph::{graph, Graph},
    index::{Index, RevRecord},
    merge::{self, Author},
    purge::{self, Purges},
    store::get_ref,
    sync::{sync_reporting, SyncReport},
    tree, BlobRef, Change, Commit, CommitKind, Entry, Hash, Hlc, RefName, RevId, SessionId, Store,
};
use archival_sync_fs::FsStore;
use scan::{Stat, STATE_DIR, TMP_PREFIX};
use serde::{Deserialize, Serialize};
use state::State;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ulid::Ulid;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sync(#[from] archival_sync::Error),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("decode: {0}")]
    Decode(#[from] postcard::Error),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub machine: String,
    pub user: String,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// A file is captured once it has gone this long without being modified.
    pub settle: Duration,
    /// A session closes after this long without a local edit.
    pub session_idle: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            settle: Duration::from_secs(2),
            session_idle: Duration::from_secs(15 * 60),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deferred {
    /// Checked out at an older revision.
    Pinned,
    /// Another process has the file open.
    Open,
    /// The folder holds edits that main does not have yet.
    LocalChanges,
    /// Edited here in the session that is still open.
    ActiveSession,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Applied,
    Deferred(Deferred),
}

/// Where a file in the folder stands against the remote, least settled last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// The content on disk is recorded, pushed, and main's.
    Synced,
    /// Held at an older revision.
    CheckedOut,
    /// Main has other content, held back while the file is open or in this machine's open
    /// session.
    Waiting,
    /// The content on disk is not recorded or not pushed yet.
    Syncing,
}

/// A revision this machine authored that main put other content in place of, other than by an
/// edit made from it: a later edit made beside it, a reset, or a promotion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replaced {
    pub path: String,
    /// This machine's revision.
    pub rev: RevId,
    /// Who put the other content there, and how.
    pub machine: String,
    pub user: String,
    pub kind: CommitKind,
    pub at_ms: u64,
}

#[derive(Debug, Default)]
pub struct Summary {
    /// The commit recording local edits found by this sync.
    pub captured: Option<Hash>,
    pub main: Option<Hash>,
    pub applied: Vec<(String, Outcome)>,
    pub conflicts: Vec<RefName>,
    /// What this sync found replaced. [`Client::replaced`] keeps these until dismissed.
    pub replaced: Vec<Replaced>,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct SessionState {
    id: u128,
    last_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Make `root` a synced folder owned by `identity`.
pub fn init(root: &Path, identity: &Identity) -> Result<()> {
    let dir = root.join(STATE_DIR);
    if dir.join("state.db").exists() {
        return Err(Error::Invalid(format!(
            "{} is already initialized",
            root.display()
        )));
    }
    fs::create_dir_all(&dir)?;
    FsStore::open(dir.join("store"))?;
    State::open(&dir.join("state.db"))?.set("identity", identity)
}

fn initialized(root: &Path) -> Result<State> {
    let db = root.join(STATE_DIR).join("state.db");
    if !db.exists() {
        return Err(Error::Invalid(format!(
            "{} is not initialized",
            root.display()
        )));
    }
    State::open(&db)
}

/// Remember where this folder syncs to.
pub fn set_remote(root: &Path, remote: &str) -> Result<()> {
    initialized(root)?.set("remote", &remote.to_string())
}

pub fn remote(root: &Path) -> Result<Option<String>> {
    initialized(root)?.get("remote")
}

/// Remember the credentials for this folder's `s3://` remote.
pub fn set_s3_access(root: &Path, access: &S3Access) -> Result<()> {
    initialized(root)?.set("s3-access", access)
}

pub fn s3_access(root: &Path) -> Result<Option<S3Access>> {
    initialized(root)?.get("s3-access")
}

/// Remember the token this folder's machine was enrolled with on the hosted service.
#[cfg(feature = "cloud")]
pub fn set_device_token(root: &Path, token: &str) -> Result<()> {
    initialized(root)?.set("device-token", &token.to_string())
}

#[cfg(feature = "cloud")]
pub fn device_token(root: &Path) -> Result<Option<String>> {
    initialized(root)?.get("device-token")
}

pub struct Client<R> {
    root: PathBuf,
    local: FsStore,
    remote: R,
    state: Mutex<State>,
    options: Options,
    /// Paths the last `apply_main` held back for `Deferred::Open` or `Deferred::ActiveSession`.
    held: Mutex<BTreeSet<String>>,
    progress: progress::Tracker,
}

impl<R: Store> Client<R> {
    pub fn open(root: impl Into<PathBuf>, remote: R, options: Options) -> Result<Self> {
        let root = root.into();
        let state = initialized(&root)?;
        let local = FsStore::open(root.join(STATE_DIR).join("store"))?;
        Ok(Client {
            root,
            local,
            remote,
            state: Mutex::new(state),
            options,
            held: Mutex::default(),
            progress: progress::Tracker::default(),
        })
    }

    /// How far the running sync has got; `None` between syncs and while it has nothing to show.
    pub fn progress(&self) -> Option<Progress> {
        self.progress.get()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn local(&self) -> &FsStore {
        &self.local
    }

    pub fn remote(&self) -> &R {
        &self.remote
    }

    fn state<T>(&self, read: impl FnOnce(&State) -> Result<T>) -> Result<T> {
        read(&self.state.lock().expect("state lock"))
    }

    pub fn identity(&self) -> Result<Identity> {
        self.state(|s| s.get("identity"))?
            .ok_or_else(|| Error::Invalid("no identity".into()))
    }

    pub fn pins(&self) -> Result<BTreeMap<String, RevId>> {
        self.state(|s| s.pins())
    }

    pub fn files(&self) -> Result<BTreeMap<String, FileRow>> {
        self.state(|s| s.files())
    }

    /// The status of every file in the folder.
    pub fn statuses(&self) -> Result<BTreeMap<String, Status>> {
        let rows = self.files()?;
        let pins = self.pins()?;
        let unpushed = self.unpushed()?;
        let held = self.held.lock().expect("held lock");
        let statuses = scan::walk(&self.root)?.into_iter().map(|(path, stat)| {
            let recorded = rows
                .get(&path)
                .is_some_and(|r| r.size == stat.size && r.mtime_ns == stat.mtime_ns);
            let status = if pins.contains_key(&path) {
                Status::CheckedOut
            } else if !recorded || unpushed.contains(&path) {
                Status::Syncing
            } else if held.contains(&path) {
                Status::Waiting
            } else {
                Status::Synced
            };
            (path, status)
        });
        Ok(statuses.collect())
    }

    /// Paths captured since the last sync that pushed this machine's branch.
    fn unpushed(&self) -> Result<BTreeSet<String>> {
        Ok(self.state(|s| s.get("unpushed"))?.unwrap_or_default())
    }

    async fn tree(&self) -> Result<Hash> {
        match self.state(|s| s.get("tree"))? {
            Some(tree) => Ok(tree),
            None => Ok(tree::empty(&self.local).await?),
        }
    }

    fn session_open(&self, now: u64) -> Result<bool> {
        let session: Option<SessionState> = self.state(|s| s.get("session"))?;
        Ok(session.is_some_and(|s| {
            now.saturating_sub(s.last_ms) < self.options.session_idle.as_millis() as u64
        }))
    }

    /// The author of an edit made now. Continues the open session or starts one.
    fn author(&self, now: u64) -> Result<Author> {
        let identity = self.identity()?;
        let idle = self.options.session_idle.as_millis() as u64;
        self.state(|s| {
            let hlc = s.get::<Hlc>("hlc")?.unwrap_or_default().tick(now);
            s.set("hlc", &hlc)?;
            let id = match s.get::<SessionState>("session")? {
                Some(session) if now.saturating_sub(session.last_ms) < idle => session.id,
                _ => Ulid::generate().0,
            };
            s.set("session", &SessionState { id, last_ms: now })?;
            Ok(Author {
                machine: identity.machine,
                user: identity.user,
                session: SessionId(id),
                hlc,
            })
        })
    }

    fn observe(&self, hlc: Hlc) -> Result<()> {
        self.state(|s| {
            let current = s.get::<Hlc>("hlc")?.unwrap_or_default();
            s.set("hlc", &current.max(hlc))
        })
    }

    /// Record edits made in the folder as a commit on this machine's branch.
    pub async fn capture(&self) -> Result<Option<Hash>> {
        let now = now_ms();
        let settle_ns = self.options.settle.as_nanos() as i64;
        let now_ns = now as i64 * 1_000_000;
        let on_disk = scan::walk(&self.root)?;
        let rows = self.files()?;
        let pins = self.pins()?;

        let unrecorded: Vec<(&String, &Stat)> = (on_disk.iter())
            .filter(|(path, stat)| {
                let recorded = (rows.get(*path))
                    .is_some_and(|r| r.size == stat.size && r.mtime_ns == stat.mtime_ns);
                !recorded && now_ns - stat.mtime_ns >= settle_ns
            })
            .collect();
        let total = unrecorded.iter().map(|(_, stat)| stat.size).sum();
        self.progress
            .start(Phase::Reading, unrecorded.len() as u64, total);

        let mut changes = Vec::new();
        let mut written: Vec<(String, Stat, Entry)> = Vec::new();
        let mut touched = Vec::new();
        for (path, stat) in unrecorded {
            let row = rows.get(path);
            let absolute = self.root.join(path);
            self.progress.at(path);
            let read = match fs::File::open(&absolute) {
                Ok(file) => Some(blob::write(&self.local, file).await?),
                Err(_) => None,
            };
            self.progress.file(stat.size);
            let Some((blob, stats)) = read else {
                continue;
            };
            if scan::stat(&absolute)? != Some(*stat) {
                continue;
            }
            let entry = Entry::File {
                blob,
                mode: stat.mode,
            };
            if let Some(row) = row.filter(|r| r.entry == entry) {
                touched.push(FileRow {
                    size: stat.size,
                    mtime_ns: stat.mtime_ns,
                    ..row.clone()
                });
                continue;
            }
            changes.push(Change {
                path: path.clone(),
                base: row.and_then(|r| r.rev),
                source: None,
                entry: Some(entry.clone()),
                detached: pins.contains_key(path),
                new_bytes: stats.new_bytes,
            });
            written.push((path.clone(), *stat, entry));
        }
        let removed: Vec<&FileRow> = rows
            .values()
            .filter(|r| !on_disk.contains_key(&r.path))
            .collect();
        for row in &removed {
            changes.push(Change {
                path: row.path.clone(),
                base: row.rev,
                source: None,
                entry: None,
                detached: pins.contains_key(&row.path),
                new_bytes: 0,
            });
        }

        self.state(|s| touched.iter().try_for_each(|row| s.put_file(row)))?;
        if changes.is_empty() {
            return Ok(None);
        }

        let author = self.author(now)?;
        let entries = changes
            .iter()
            .map(|c| (c.path.clone(), c.entry.clone()))
            .collect();
        let tree = tree::apply(&self.local, self.tree().await?, entries).await?;
        let commit = merge::commit(&self.local, &author, CommitKind::Edit, tree, changes).await?;
        self.observe(Commit::load(&self.local, commit).await?.hlc)?;

        let mut unpushed = self.unpushed()?;
        unpushed.extend(written.iter().map(|(path, ..)| path.clone()));
        self.state(|s| {
            s.set("unpushed", &unpushed)?;
            for (path, stat, entry) in written {
                let rev = Some(rev_id(commit, &path));
                s.put_file(&FileRow {
                    path,
                    size: stat.size,
                    mtime_ns: stat.mtime_ns,
                    entry,
                    rev,
                    edited_ms: now,
                })?;
            }
            for row in removed {
                s.remove_file(&row.path)?;
            }
            s.set("tree", &tree)
        })?;
        Ok(Some(commit))
    }

    /// Capture local edits, exchange commits with the remote, merge, and apply main to the folder.
    pub async fn sync(&self) -> Result<Summary> {
        let synced = self.sync_reporting().await;
        self.progress.finish();
        synced
    }

    async fn sync_reporting(&self) -> Result<Summary> {
        let captured = self.capture().await?;
        let rows = self.files()?;
        let unsent = (self.unpushed()?.into_iter())
            .map(|path| {
                let size = rows.get(&path).map_or(0, |row| row.size);
                (path, size)
            })
            .collect();
        self.progress.start_sync(unsent);
        let sync = || sync_reporting(&self.local, &self.remote, &self.progress);
        let mut conflicts = sync().await?.conflicts;
        merge::merge_settled(&self.local).await?;
        let SyncReport {
            conflicts: more, ..
        } = sync().await?;
        conflicts.extend(more);
        purge::settle(&self.local, &self.remote).await?;
        if purge::tidy(&self.local, &self.author(now_ms())?).await? {
            conflicts.extend(sync().await?.conflicts);
        }
        if !conflicts.contains(&RefName::machine(&self.identity()?.machine)) {
            self.state(|s| s.set("unpushed", &BTreeSet::<String>::new()))?;
        }

        let main = get_ref(&self.local, &RefName::main()).await?;
        if let Some(main) = main {
            self.observe(Commit::load(&self.local, main).await?.hlc)?;
        }
        let (applied, replaced) = self.apply().await?;
        Ok(Summary {
            captured,
            main,
            applied,
            conflicts,
            replaced,
        })
    }

    /// Revisions this machine authored that main replaced, until each is dismissed.
    pub fn replaced(&self) -> Result<Vec<Replaced>> {
        Ok(self.state(|s| s.get("replaced"))?.unwrap_or_default())
    }

    pub fn dismiss_replaced(&self, path: &str) -> Result<()> {
        let mut replaced = self.replaced()?;
        replaced.retain(|r| r.path != path);
        self.state(|s| s.set("replaced", &replaced))
    }

    /// The revision that took `mine` off main, unless main's head was edited from `mine` or this
    /// machine put it there.
    async fn replacer(&self, index: &Index, path: &str, mine: RevId) -> Result<Option<RevRecord>> {
        let revisions = index.revisions(&self.local, path).await?;
        let find = |rev: RevId| revisions.iter().find(|r| r.rev == rev);
        let head = index.head(&self.local, path).await?;
        let Some(head) = head.and_then(|head| find(head.rev)) else {
            return Ok(None);
        };
        let mut by = head;
        let mut at = Some(head);
        while let Some(record) = at {
            if record.rev == mine {
                return Ok(None);
            }
            if matches!(record.kind, CommitKind::Reset | CommitKind::Promote) {
                by = record;
                break;
            }
            at = record.base.and_then(find);
        }
        Ok(Some(by.clone()).filter(|by| self.identity().is_ok_and(|me| me.machine != by.machine)))
    }

    /// Bring the folder to main's content, file by file, wherever that is safe right now.
    pub async fn apply_main(&self) -> Result<Vec<(String, Outcome)>> {
        Ok(self.apply().await?.0)
    }

    async fn apply(&self) -> Result<(Vec<(String, Outcome)>, Vec<Replaced>)> {
        let Some(main_hash) = get_ref(&self.local, &RefName::main()).await? else {
            return Ok(Default::default());
        };
        let main = Commit::load(&self.local, main_hash).await?;
        let index = Index::of_commit(&self.local, &main).await?;
        let mine = self.tree().await?;
        let rows = self.files()?;
        let pins = self.pins()?;
        let now = now_ms();
        let session_open = self.session_open(now)?;
        let idle = self.options.session_idle.as_millis() as u64;

        let mut outcomes = Vec::new();
        let mut applied = Vec::new();
        let mut replaced = Vec::new();
        let mut held = BTreeSet::new();
        let diff = tree::diff(&self.local, Some(mine), Some(main.tree), "").await?;
        let size = |entry: &Option<Entry>| match entry {
            Some(Entry::File { blob, .. }) => blob.size,
            _ => 0,
        };
        let total = diff.iter().map(|(_, _, theirs)| size(theirs)).sum();
        if !diff.is_empty() {
            self.progress
                .start(Phase::Writing, diff.len() as u64, total);
        }
        for (path, _, theirs) in diff {
            self.progress.file(size(&theirs));
            let absolute = self.root.join(&path);
            let row = rows.get(&path);
            let on_disk = scan::stat(&absolute)?;
            let deferred = if pins.contains_key(&path) {
                Some(Deferred::Pinned)
            } else if let Some(row) = row {
                let merged = match row.rev {
                    Some(rev) => index.revision(&self.local, &path, rev).await?.is_some(),
                    None => false,
                };
                let unchanged =
                    on_disk.is_some_and(|s| s.size == row.size && s.mtime_ns == row.mtime_ns);
                if !merged || !unchanged {
                    Some(Deferred::LocalChanges)
                } else if session_open
                    && row.edited_ms > 0
                    && now.saturating_sub(row.edited_ms) < idle
                {
                    Some(Deferred::ActiveSession)
                } else {
                    None
                }
            } else if on_disk.is_some() {
                Some(Deferred::LocalChanges)
            } else {
                None
            };
            let deferred = match deferred {
                None if on_disk.is_some() && busy::is_open(&absolute) => Some(Deferred::Open),
                other => other,
            };
            if let Some(reason) = deferred {
                if matches!(reason, Deferred::Open | Deferred::ActiveSession) {
                    held.insert(path.clone());
                }
                outcomes.push((path, Outcome::Deferred(reason)));
                continue;
            }

            if let Some(mine) = row.filter(|row| row.edited_ms > 0).and_then(|row| row.rev) {
                if let Some(by) = self.replacer(&index, &path, mine).await? {
                    replaced.push(Replaced {
                        path: path.clone(),
                        rev: mine,
                        machine: by.machine,
                        user: by.user,
                        kind: by.kind,
                        at_ms: now,
                    });
                }
            }
            let rev = index.head(&self.local, &path).await?.map(|h| h.rev);
            match &theirs {
                Some(Entry::File { blob, mode }) => {
                    self.progress.at(&path);
                    let stat = self.write_file(&path, blob, *mode).await?;
                    let entry = Entry::File {
                        blob: *blob,
                        mode: *mode,
                    };
                    let row = FileRow {
                        path: path.clone(),
                        size: stat.size,
                        mtime_ns: stat.mtime_ns,
                        entry,
                        rev,
                        edited_ms: 0,
                    };
                    self.state(|s| s.put_file(&row))?;
                }
                _ => {
                    self.remove_file(&path)?;
                    self.state(|s| s.remove_file(&path))?;
                }
            }
            applied.push((path.clone(), theirs));
            outcomes.push((path, Outcome::Applied));
        }

        *self.held.lock().expect("held lock") = held;
        if !applied.is_empty() {
            let tree = tree::apply(&self.local, mine, applied).await?;
            self.state(|s| s.set("tree", &tree))?;
        }
        if !replaced.is_empty() {
            let mut kept = self.replaced()?;
            kept.retain(|old| replaced.iter().all(|new| new.path != old.path));
            kept.extend(replaced.iter().cloned());
            self.state(|s| s.set("replaced", &kept))?;
        }
        Ok((outcomes, replaced))
    }

    async fn write_file(&self, path: &str, blob: &BlobRef, mode: u32) -> Result<Stat> {
        let dest = self.root.join(path);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = dest.with_file_name(format!("{TMP_PREFIX}{}", Ulid::generate()));
        let result = self
            .fill(&tmp, blob, mode)
            .await
            .and_then(|()| Ok(fs::rename(&tmp, &dest)?));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        scan::stat(&dest)?.ok_or_else(|| Error::Invalid(format!("{path} vanished after writing")))
    }

    async fn fill(&self, tmp: &Path, blob: &BlobRef, mode: u32) -> Result<()> {
        let mut file = fs::File::create(tmp)?;
        for span in blob::spans(&self.local, blob, 0..blob.size).await? {
            file.write_all(&blob::read_span(&self.local, &span).await?)?;
        }
        file.sync_all()?;
        #[cfg(unix)]
        fs::set_permissions(tmp, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
        #[cfg(not(unix))]
        let _ = mode;
        Ok(())
    }

    fn remove_file(&self, path: &str) -> Result<()> {
        let absolute = self.root.join(path);
        match fs::remove_file(&absolute) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let mut dir = absolute.parent();
        while let Some(parent) = dir.filter(|d| *d != self.root) {
            if fs::remove_dir(parent).is_err() {
                break;
            }
            dir = parent.parent();
        }
        Ok(())
    }

    async fn main_index(&self) -> Result<(Hash, Index)> {
        let main = get_ref(&self.local, &RefName::main())
            .await?
            .ok_or_else(|| Error::Invalid("the folder has no main yet".into()))?;
        let index = Index::of_commit(&self.local, &Commit::load(&self.local, main).await?).await?;
        Ok((main, index))
    }

    /// Put an earlier revision of a file on disk and stop syncing that file until
    /// `return_to_main`.
    pub async fn checkout(&self, path: &str, rev: RevId) -> Result<()> {
        self.capture().await?;
        let (_, index) = self.main_index().await?;
        let record = index
            .revision(&self.local, path, rev)
            .await?
            .ok_or_else(|| Error::Invalid(format!("no revision {rev} of {path}")))?;
        match &record.entry {
            Some(Entry::File { blob, mode }) => {
                let stat = self.write_file(path, blob, *mode).await?;
                let entry = Entry::File {
                    blob: *blob,
                    mode: *mode,
                };
                let row = FileRow {
                    path: path.into(),
                    size: stat.size,
                    mtime_ns: stat.mtime_ns,
                    entry,
                    rev: Some(rev),
                    edited_ms: 0,
                };
                self.state(|s| s.put_file(&row))?;
            }
            _ => {
                self.remove_file(path)?;
                self.state(|s| s.remove_file(path))?;
            }
        }
        let tree = tree::apply(
            &self.local,
            self.tree().await?,
            vec![(path.to_string(), record.entry)],
        )
        .await?;
        self.state(|s| {
            s.set("tree", &tree)?;
            s.set_pin(path, rev)
        })
    }

    /// Unpin a file and resume syncing it.
    pub async fn return_to_main(&self, path: &str) -> Result<Summary> {
        self.capture().await?;
        self.state(|s| s.clear_pin(path))?;
        self.settle_paths(path)?;
        self.sync().await
    }

    /// Let main overwrite files under `path` even though this session edited them.
    fn settle_paths(&self, path: &str) -> Result<()> {
        let folder = format!("{}/", path.trim_matches('/'));
        let mut replaced = self.replaced()?;
        replaced.retain(|r| !(r.path == path || r.path.starts_with(&folder) || path.is_empty()));
        self.state(|s| {
            s.set("replaced", &replaced)?;
            for mut row in s.files()?.into_values() {
                if row.edited_ms > 0
                    && (row.path == path || row.path.starts_with(&folder) || path.is_empty())
                {
                    row.edited_ms = 0;
                    s.put_file(&row)?;
                }
            }
            Ok(())
        })
    }

    /// Make an earlier revision of a file main's content.
    pub async fn reset(&self, path: &str, rev: RevId) -> Result<Summary> {
        self.sync().await?;
        merge::reset(&self.local, &self.author(now_ms())?, path, rev).await?;
        self.settle_paths(path)?;
        self.sync().await
    }

    /// Make a folder on main match its state in `commit`.
    pub async fn reset_folder(&self, folder: &str, commit: Hash) -> Result<Summary> {
        self.sync().await?;
        merge::reset_tree(&self.local, &self.author(now_ms())?, folder, commit).await?;
        self.settle_paths(folder)?;
        self.sync().await
    }

    /// Delete a file or folder and the content of every revision of it, here and in the remote.
    pub async fn purge(&self, path: &str) -> Result<Summary> {
        self.sync().await?;
        let folder = format!("{}/", path.trim_matches('/'));
        self.state(|s| {
            for pinned in s.pins()?.into_keys() {
                if pinned == path || pinned.starts_with(&folder) {
                    s.clear_pin(&pinned)?;
                }
            }
            Ok(())
        })?;
        purge::start(&self.local, &self.author(now_ms())?, path).await?;
        self.settle_paths(path)?;
        self.sync().await
    }

    /// Put an unmerged revision of a file on main.
    pub async fn promote(&self, path: &str, rev: RevId) -> Result<Summary> {
        self.sync().await?;
        merge::promote(&self.local, &self.author(now_ms())?, path, rev).await?;
        self.settle_paths(path)?;
        self.sync().await
    }

    /// History of a file or folder as last synced.
    pub async fn graph(&self, path: &str) -> Result<Graph> {
        let (main, _) = self.main_index().await?;
        let purges = Purges::load(&self.local).await?;
        Ok(graph(&self.local, main, path, &purges, false).await?)
    }
}
