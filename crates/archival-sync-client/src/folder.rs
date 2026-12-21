//! A synced folder as an app uses it: one sync or change at a time, a watch loop, and its views
//! read from the local store.

use crate::{
    kept::KeptNodes, locations::StoredLocations, remote, scan, Client, Credentials, Options,
    Remote, Result, Summary, STATE_DIR,
};
use archival_sync::{graph::History, store::get_ref, ui, Hash, RefName, RevId, Store};
use notify::{RecursiveMode, Watcher};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, Mutex, Notify};

const REMOTE_POLL: Duration = Duration::from_secs(5);
/// How often the remote is checked once nothing has changed here or there for [`IDLE_AFTER`].
const IDLE_POLL: Duration = Duration::from_secs(30);
const IDLE_AFTER: Duration = Duration::from_secs(15 * 60);
/// How often the folder syncs even though the remote's version has not changed.
const FULL_SYNC: Duration = Duration::from_secs(5 * 60);

/// What a watched folder reports as it happens.
pub enum Watched<'a> {
    /// Something in the folder changed; a sync follows once it settles.
    Changed,
    /// A sync has started; `Synced` follows when it ends.
    Syncing,
    Synced(&'a Result<Summary>),
    /// The remote was checked and has not changed since the last sync.
    Checked,
}

pub struct Folder {
    client: Client<Remote>,
    /// Held by whatever is syncing or changing the folder.
    turn: Mutex<()>,
    nudged: Notify,
    history: History<KeptNodes>,
}

impl Folder {
    pub fn open(root: &Path, credentials: &impl Credentials) -> Result<Self> {
        let location =
            remote(root)?.ok_or_else(|| crate::Error::Invalid("no remote configured".into()))?;
        let client = Client::open(
            root,
            Remote::open(&location, credentials)?.with_locations(Arc::new(StoredLocations::open(
                &root.join(STATE_DIR).join("locations.db"),
            )?)),
            Options::default(),
        )?;
        let history = History::new(KeptNodes::open(&root.join(STATE_DIR).join("history.db"))?);
        Ok(Self {
            client,
            turn: Mutex::new(()),
            nudged: Notify::new(),
            history,
        })
    }

    pub fn client(&self) -> &Client<Remote> {
        &self.client
    }

    pub async fn sync(&self) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        if get_ref(self.client.local(), &RefName::main())
            .await?
            .is_none()
        {
            self.client.remote().pack_if_new().await?;
        }
        self.client.sync().await
    }

    /// Has [`Folder::watch`] sync now rather than at its next check.
    pub fn nudge(&self) {
        self.nudged.notify_one();
    }

    /// Syncs whenever the folder or the remote changes, or when nudged, reporting each change,
    /// sync and check to `on`.
    pub async fn watch(&self, mut on: impl FnMut(Watched)) -> Result<()> {
        let (events, mut changed) = mpsc::unbounded_channel();
        // `notify` reports paths under the path watched, which on Windows lacks the `\\?\` prefix
        // `canonicalize` adds, so the state directory is matched both ways.
        let root = self.client.root();
        let state_dirs = [root.join(STATE_DIR), root.canonicalize()?.join(STATE_DIR)];
        let outside = move |path: &Path| !state_dirs.iter().any(|dir| path.starts_with(dir));
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.is_ok_and(|e| e.paths.iter().any(|p| outside(p))) {
                    let _ = events.send(());
                }
            })
            .map_err(watch_failed)?;
        watcher
            .watch(self.client.root(), RecursiveMode::Recursive)
            .map_err(watch_failed)?;
        let remote = self.client.remote();
        let (mut active, mut main) = (Instant::now(), None);
        loop {
            on(Watched::Syncing);
            let version = remote.version().await.ok().flatten();
            let synced = self.sync().await;
            let synced_at = version.filter(|_| synced.is_ok());
            if let Ok(summary) = &synced {
                if summary.main != main {
                    (active, main) = (Instant::now(), summary.main);
                }
            }
            on(Watched::Synced(&synced));
            let full_at = Instant::now() + FULL_SYNC;
            loop {
                let poll = if active.elapsed() < IDLE_AFTER {
                    REMOTE_POLL
                } else {
                    IDLE_POLL
                };
                tokio::select! {
                    _ = changed.recv() => {
                        on(Watched::Changed);
                        tokio::time::sleep(Options::default().settle).await;
                        while changed.try_recv().is_ok() {}
                        active = Instant::now();
                        break;
                    }
                    _ = self.nudged.notified() => {
                        active = Instant::now();
                        break;
                    }
                    _ = tokio::time::sleep(poll) => {}
                }
                if synced_at.is_none() || Instant::now() >= full_at {
                    break;
                }
                match remote.version().await {
                    Ok(version) if version == synced_at => on(Watched::Checked),
                    _ => {
                        active = Instant::now();
                        break;
                    }
                }
            }
        }
    }

    async fn main(&self) -> Result<Option<Hash>> {
        let refs = self.client.local().refs().await?;
        Ok(refs
            .into_iter()
            .find(|(name, _)| *name == RefName::main())
            .map(|(_, hash)| hash))
    }

    pub async fn heads(&self) -> Result<ui::Heads> {
        Ok(ui::heads(self.client.local()).await?)
    }

    pub async fn activity(&self, limit: usize, deleted: ui::Deleted) -> Result<Vec<ui::Session>> {
        match self.main().await? {
            Some(main) => Ok(ui::activity(self.client.local(), main, limit, deleted).await?),
            None => Ok(Vec::new()),
        }
    }

    /// The folder at `commit`, or at main along with what is in the folder on disk but not on
    /// main yet.
    pub async fn list(
        &self,
        commit: Option<Hash>,
        path: &str,
        deleted: ui::Deleted,
    ) -> Result<ui::Listing> {
        let mut listing = match commit.or(self.main().await?) {
            Some(commit) => ui::list(self.client.local(), commit, path, deleted).await?,
            None => ui::Listing {
                commit: String::new(),
                path: path.trim_matches('/').to_string(),
                entries: Vec::new(),
            },
        };
        if commit.is_none() {
            for mut entry in self.disk_entries(&listing.path)? {
                if listing
                    .entries
                    .iter()
                    .any(|listed| listed.name == entry.name)
                {
                    continue;
                }
                entry.syncing = true;
                listing.entries.push(entry);
            }
            sort(&mut listing.entries);
        }
        Ok(listing)
    }

    /// What is in the folder on disk at `path`, listed as of main without reading main's tree.
    pub async fn on_disk(&self, path: &str) -> Result<ui::Listing> {
        let path = path.trim_matches('/');
        let mut entries = self.disk_entries(path)?;
        sort(&mut entries);
        Ok(ui::Listing {
            commit: self
                .main()
                .await?
                .map(|main| main.to_hex())
                .unwrap_or_default(),
            path: path.to_string(),
            entries,
        })
    }

    fn disk_entries(&self, path: &str) -> Result<Vec<ui::ListingEntry>> {
        let dir = (path.split('/').filter(|name| !name.is_empty()))
            .fold(self.client.root().to_path_buf(), |dir, name| dir.join(name));
        let entries = scan::children(&dir)?
            .into_iter()
            .map(|(name, size)| ui::ListingEntry {
                path: match path {
                    "" => name.clone(),
                    folder => format!("{folder}/{name}"),
                },
                name,
                size,
                deleted: false,
                syncing: false,
            });
        Ok(entries.collect())
    }

    /// How far the running sync has got.
    pub fn progress(&self) -> Option<crate::Progress> {
        self.client.progress()
    }

    pub async fn graph(&self, path: &str, deleted: ui::Deleted) -> Result<ui::Graph> {
        match self.main().await? {
            Some(main) => {
                let local = self.client.local();
                Ok(ui::kept_graph(local, &self.history, main, path, deleted).await?)
            }
            None => Ok(ui::Graph {
                path: path.to_string(),
                folder: true,
                lanes: Vec::new(),
                nodes: Vec::new(),
            }),
        }
    }

    pub async fn read(&self, path: &str, rev: Hash, range: Range<u64>) -> Result<Vec<u8>> {
        let main = self
            .main()
            .await?
            .ok_or_else(|| crate::Error::Invalid("the folder has no main yet".into()))?;
        Ok(ui::read(self.client.local(), main, path, rev, range).await?)
    }

    pub async fn read_at(&self, commit: Hash, path: &str, range: Range<u64>) -> Result<Vec<u8>> {
        Ok(ui::read_at(self.client.local(), commit, path, range).await?)
    }

    /// Paths checked out on this machine and the revision each is held at.
    pub fn pins(&self) -> Result<BTreeMap<String, RevId>> {
        self.client.pins()
    }

    pub async fn reset(&self, path: &str, rev: RevId) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.reset(path, rev).await
    }

    pub async fn reset_folder(&self, folder: &str, commit: Hash) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.reset_folder(folder, commit).await
    }

    pub async fn promote(&self, path: &str, rev: RevId) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.promote(path, rev).await
    }

    pub async fn purge(&self, path: &str) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.purge(path).await
    }

    /// Whether this machine's member may delete files with their history: the owner of a hosted
    /// folder, or anyone holding a bucket's key.
    pub async fn owner(&self) -> Result<bool> {
        self.client.remote().owner().await
    }

    pub async fn check_out(&self, path: &str, rev: RevId) -> Result<()> {
        let _turn = self.turn.lock().await;
        self.client.checkout(path, rev).await
    }

    pub async fn return_to_main(&self, path: &str) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.return_to_main(path).await
    }
}

/// Folders first, then files, each by name.
fn sort(entries: &mut [ui::ListingEntry]) {
    entries.sort_by(|a, b| (a.size.is_some(), &a.name).cmp(&(b.size.is_some(), &b.name)));
}

fn watch_failed(error: notify::Error) -> crate::Error {
    crate::Error::Invalid(format!("watching the folder: {error}"))
}
