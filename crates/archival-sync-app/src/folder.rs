//! The folders this machine keeps synced: setting one up, syncing each from then on, and
//! removing one.

use crate::{
    host::Answer, platform, source::Source, text, App, Bucket, Confirmation, Connection, Event,
    FileStatus, Folder, FolderSummary, Host, Key, NoticeKind, Replaced, Route, SyncPhase,
    SyncProgress, Synced,
};
use archival_sync::{ui, Store};
#[cfg(feature = "cloud")]
use archival_sync_client::set_device_token;
use archival_sync_client::{
    folder::{Folder as SyncedFolder, Watched},
    init, set_remote, set_s3_access, Credentials, Identity, LocalCredentials, Phase, Progress,
    Remote, S3Access, Status,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
};

/// How often a running sync's progress is shown.
const PROGRESS_TICK: std::time::Duration = std::time::Duration::from_millis(500);

/// A task that stops when this is dropped.
struct Ticker(tokio::task::JoinHandle<()>);

impl Drop for Ticker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(feature = "cloud")]
const ENROLLMENT_POLL: std::time::Duration = std::time::Duration::from_secs(2);
/// How long listening waits to try again, at first and at most.
#[cfg(feature = "cloud")]
const LISTEN_RETRY: (std::time::Duration, std::time::Duration) = (
    std::time::Duration::from_secs(1),
    std::time::Duration::from_secs(120),
);

struct Given(S3Access);

impl Credentials for Given {
    fn s3(&self) -> archival_sync_client::Result<S3Access> {
        Ok(self.0.clone())
    }
}

/// A folder this machine keeps synced.
pub(crate) struct Kept {
    root: PathBuf,
    /// `root` with its symlinks resolved.
    real_root: PathBuf,
    folder: Arc<SyncedFolder>,
    identity: Identity,
    watching: tokio::task::JoinHandle<()>,
    /// Hearing from the hosted service, for a folder synced with it.
    #[cfg(feature = "cloud")]
    listening: Option<tokio::task::JoinHandle<()>>,
    /// The status of everything in the folder, keyed by `/`-separated path under `root`, with
    /// the folder itself at the empty path.
    statuses: BTreeMap<String, FileStatus>,
}

impl Kept {
    fn stop(&self) {
        self.watching.abort();
        #[cfg(feature = "cloud")]
        if let Some(listening) = &self.listening {
            listening.abort();
        }
    }

    fn key(&self, path: &Path) -> Option<String> {
        let under = [&self.root, &self.real_root]
            .into_iter()
            .find_map(|root| strip_root(path, root))?;
        let names: Option<Vec<&str>> = under.iter().map(|name| name.to_str()).collect();
        Some(names?.join("/"))
    }
}

/// `path` under `root`. Windows names are matched without regard to case, as its file system
/// does, so a path Explorer spells differently still finds its folder.
fn strip_root<'a>(path: &'a Path, root: &Path) -> Option<&'a Path> {
    if cfg!(windows) {
        let mut names = path.components();
        for want in root.components() {
            let have = names.next()?;
            let same = have.as_os_str().to_string_lossy().to_lowercase()
                == want.as_os_str().to_string_lossy().to_lowercase();
            if !same {
                return None;
            }
        }
        Some(names.as_path())
    } else {
        path.strip_prefix(root).ok()
    }
}

/// The path of `key`, a `/`-separated path under `root`, with the platform's separators.
fn under(root: &Path, key: &str) -> PathBuf {
    key.split('/')
        .filter(|name| !name.is_empty())
        .fold(root.to_path_buf(), |path, name| path.join(name))
}

fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// Every file's status, and every folder's from what it holds, given whether the last sync
/// failed.
fn roll_up(files: BTreeMap<String, Status>, failed: bool) -> BTreeMap<String, FileStatus> {
    let root = if failed {
        FileStatus::Error
    } else {
        FileStatus::Synced
    };
    let mut paths = BTreeMap::from([(String::new(), root)]);
    for (path, status) in files {
        let status = match status {
            Status::Synced => FileStatus::Synced,
            Status::CheckedOut => FileStatus::CheckedOut,
            Status::Waiting => FileStatus::Waiting,
            Status::Syncing if failed => FileStatus::Error,
            Status::Syncing => FileStatus::Syncing,
        };
        let folders = path.match_indices('/').map(|(end, _)| &path[..end]);
        for folder in folders.chain([""]) {
            let held = paths.entry(folder.to_string()).or_insert(status);
            *held = status.max(*held);
        }
        paths.insert(path, status);
    }
    paths
}

fn progress_shown(progress: Progress) -> SyncProgress {
    SyncProgress {
        phase: match progress.phase {
            Phase::Reading => SyncPhase::Reading,
            Phase::Uploading => SyncPhase::Uploading,
            Phase::Downloading => SyncPhase::Downloading,
            Phase::Writing => SyncPhase::Writing,
        },
        bytes: progress.bytes,
        total_bytes: progress.total_bytes,
        files: progress.files,
        total_files: progress.total_files,
        path: progress.path,
    }
}

fn replaced_shown(replaced: archival_sync_client::Replaced) -> Replaced {
    use archival_sync::{ui::Kind, CommitKind};
    Replaced {
        path: replaced.path,
        rev: replaced.rev.to_hex(),
        user: replaced.user,
        machine: replaced.machine,
        kind: match replaced.kind {
            CommitKind::Edit => Kind::Edit,
            CommitKind::Merge => Kind::Merge,
            CommitKind::Reset => Kind::Reset,
            CommitKind::Promote => Kind::Promote,
        },
        time_ms: replaced.at_ms,
    }
}

/// How the chosen folder starts syncing.
enum Join {
    /// It already is one.
    Already,
    Bucket {
        machine: String,
        user: String,
        bucket: Box<Bucket>,
    },
    #[cfg(feature = "cloud")]
    Hosted { machine: String },
}

impl<H: Host> App<H> {
    pub(crate) async fn start_folder(&self) {
        self.update(|state| {
            state.folder = Some(Folder {
                cloud: cfg!(feature = "cloud"),
                ..Folder::default()
            })
        });
        let shared = || (!cfg!(feature = "cloud")).then(|| self.host.recall(Key::SharedFolder));
        let remembered = (self.host.recall(Key::Folder))
            .or_else(|| shared().flatten())
            .unwrap_or_default();
        for path in remembered.lines().filter(|line| !line.trim().is_empty()) {
            if let Err(error) = self.keep(Path::new(path.trim())) {
                self.fail(NoticeKind::ConnectFailed, &error);
                let failed = FolderSummary {
                    path: path.trim().to_string(),
                    synced: Synced {
                        error: Some(error),
                        ..Synced::default()
                    },
                    replaced: 0,
                };
                self.folder(|folder| folder.folders.push(failed));
            }
        }
        self.remember_folders();
        let first = self
            .folders
            .lock()
            .unwrap()
            .first()
            .map(|kept| kept.root.clone());
        if let Some(first) = first {
            if let Err(error) = self.show_folder(&first).await {
                self.folder(|folder| folder.synced.error = Some(error));
            }
        }
    }

    pub(crate) async fn folder_event(&self, event: Event) {
        match event {
            Event::ChooseFolder => {
                if let Some(chosen) = self.host.choose_folder().await {
                    self.folder(|folder| folder.chosen = Some(chosen));
                }
            }
            Event::OpenFolder => self.set_up(Join::Already).await,
            Event::ConnectBucket {
                machine,
                user,
                bucket,
            } => {
                self.set_up(Join::Bucket {
                    machine,
                    user,
                    bucket: Box::new(bucket),
                })
                .await
            }
            #[cfg(feature = "cloud")]
            Event::ConnectHosted { machine } => self.set_up(Join::Hosted { machine }).await,
            Event::CancelSetup => {
                self.setup.fetch_add(1, Ordering::SeqCst);
                self.folder(|folder| folder.setting_up = false);
            }
            Event::DismissReplaced { path } => {
                let shown = self.state().folder.and_then(|folder| folder.path);
                let Some(shown) = shown else {
                    return;
                };
                let root = Path::new(&shown);
                let dismissed = match self.kept(root) {
                    Some(folder) => folder.client().dismiss_replaced(&path).map_err(text),
                    None => Ok(()),
                };
                if let Err(error) = dismissed {
                    self.fail(NoticeKind::ActionFailed, error);
                }
                self.restatus_folder(root);
            }
            Event::ShowFolder { path } => {
                self.update(|state| state.route = Route::Activity);
                if let Err(error) = self.show_folder(Path::new(&path)).await {
                    self.fail(NoticeKind::LoadFailed, error);
                }
            }
            Event::ShowPath { path } => {
                let found = {
                    let folders = self.folders.lock().unwrap();
                    let path = Path::new(&path);
                    let within = |kept: &Kept| Some((kept.root.clone(), kept.key(path)?));
                    folders.iter().find_map(within)
                };
                if let Some((root, path)) = found {
                    self.update(|state| state.route = Route::Graph { path, node: None });
                    if let Err(error) = self.show_folder(&root).await {
                        self.fail(NoticeKind::LoadFailed, error);
                    }
                }
            }
            Event::RemoveFolder { path } => self.confirm(Confirmation::RemoveFolder { path }),
            // Each folder's watcher runs the sync, so its status shows it running and how it went.
            Event::SyncNow => {
                for kept in self.folders.lock().unwrap().iter() {
                    kept.folder.nudge();
                }
            }
            #[cfg(feature = "cloud")]
            Event::Subscribe => self.open_billing("subscribe"),
            #[cfg(feature = "cloud")]
            Event::ManageBilling => self.open_billing("manage"),
            Event::Badges { on } => self.folder(|folder| folder.badges = Some(on)),
            Event::OpenBadgeSettings => self.host.open_badge_settings(),
            _ => {}
        }
    }

    /// The status of a file or folder at an absolute path; `None` for a path that is not in a
    /// synced folder or is not synced.
    pub fn file_status(&self, path: &Path) -> Option<FileStatus> {
        let folders = self.folders.lock().unwrap();
        folders
            .iter()
            .find_map(|kept| kept.statuses.get(&kept.key(path)?).copied())
    }

    /// Works out every status in the folder shown again and tells the host which changed.
    pub(crate) fn restatus(&self) {
        let path = self.state().folder.and_then(|folder| folder.path);
        if let Some(path) = path {
            self.restatus_folder(Path::new(&path));
        }
    }

    fn kept(&self, root: &Path) -> Option<Arc<SyncedFolder>> {
        let folders = self.folders.lock().unwrap();
        let kept = folders.iter().find(|kept| kept.root == root);
        kept.map(|kept| kept.folder.clone())
    }

    /// Works out every status in the folder at `root` and what in it is replaced, and tells the
    /// host which statuses changed.
    fn restatus_folder(&self, root: &Path) {
        let Some(folder) = self.kept(root) else {
            return;
        };
        if let Ok(replaced) = folder.client().replaced() {
            let replaced: Vec<Replaced> = replaced.into_iter().map(replaced_shown).collect();
            let path = shown(root);
            self.folder(|folder| {
                if let Some(summary) = folder.folders.iter_mut().find(|f| f.path == path) {
                    summary.replaced = replaced.len() as u32;
                }
                if folder.path.as_deref() == Some(&path) {
                    folder.replaced = replaced;
                }
            });
        }
        let Ok(files) = folder.client().statuses() else {
            return;
        };
        let summaries = self
            .state()
            .folder
            .map(|folder| folder.folders)
            .unwrap_or_default();
        let failed = summaries
            .iter()
            .any(|summary| Path::new(&summary.path) == root && summary.synced.error.is_some());
        let now = if failed && folder.client().remote().offline() {
            BTreeMap::new()
        } else {
            roll_up(files, failed)
        };
        let mut changed = Vec::new();
        {
            let mut folders = self.folders.lock().unwrap();
            let Some(kept) = folders.iter_mut().find(|kept| kept.root == root) else {
                return;
            };
            for (path, status) in &now {
                if kept.statuses.get(path) != Some(status) {
                    changed.push((under(root, path), Some(*status)));
                }
            }
            let gone = kept.statuses.keys().filter(|path| !now.contains_key(*path));
            changed.extend(gone.map(|path| (under(root, path), None)));
            kept.statuses = now;
        }
        if !changed.is_empty() {
            self.host.statuses_changed(&changed);
        }
    }

    fn folder(&self, change: impl FnOnce(&mut Folder)) {
        self.update(|state| {
            if let Some(folder) = &mut state.folder {
                change(folder);
            }
        });
    }

    fn remember_folders(&self) {
        let folders = self
            .state()
            .folder
            .map(|folder| folder.folders)
            .unwrap_or_default();
        let paths: Vec<String> = folders.into_iter().map(|folder| folder.path).collect();
        let kept = (!paths.is_empty()).then(|| paths.join("\n"));
        self.host.remember(Key::Folder, kept.as_deref());
    }

    /// A synced folder that `path` is, is inside, or holds.
    fn overlapping(&self, path: &Path) -> Option<PathBuf> {
        let path = resolved(path);
        let folders = self.folders.lock().unwrap();
        let overlaps =
            |kept: &&Kept| path.starts_with(&kept.real_root) || kept.real_root.starts_with(&path);
        folders.iter().find(overlaps).map(|kept| kept.root.clone())
    }

    /// What a watched folder reports: a change in it, or how a sync of it went.
    fn watched(&self, root: &Path, synced: Option<Option<String>>) {
        if let Some(error) = synced {
            let folder = self.kept(root);
            let removed = error.is_some() && folder.is_some_and(|f| f.client().remote().removed());
            if removed {
                let folders = self.folders.lock().unwrap();
                if let Some(kept) = folders.iter().find(|kept| kept.root == root) {
                    kept.stop();
                }
            }
            let synced = Synced {
                syncing: false,
                at_ms: Some(platform::now_ms()),
                error,
                removed,
                progress: None,
            };
            let path = shown(root);
            let mut is_shown = false;
            self.folder(|folder| {
                if let Some(summary) = folder.folders.iter_mut().find(|f| f.path == path) {
                    summary.synced = synced.clone();
                }
                is_shown = folder.path.as_deref() == Some(&path);
                if is_shown {
                    folder.synced = synced;
                }
            });
            if is_shown {
                if let Some(app) = self.this.upgrade() {
                    tokio::spawn(async move { app.refresh().await });
                }
            }
        }
        self.restatus_folder(root);
    }

    /// How far the folder at `root`'s running sync has got.
    fn progressed(&self, root: &Path, progress: Option<SyncProgress>) {
        let path = shown(root);
        self.folder(|folder| {
            if let Some(summary) = folder.folders.iter_mut().find(|f| f.path == path) {
                if summary.synced.syncing {
                    summary.synced.progress = progress.clone();
                }
            }
            if folder.path.as_deref() == Some(&path) && folder.synced.syncing {
                folder.synced.progress = progress;
            }
        });
    }

    /// Marks what in `listing`, of the folder shown as of main, has not all reached main yet.
    pub(crate) fn mark_syncing(&self, listing: &mut ui::Listing) {
        let Some(shown) = self.state().folder.and_then(|folder| folder.path) else {
            return;
        };
        let folders = self.folders.lock().unwrap();
        let Some(kept) = folders.iter().find(|kept| self::shown(&kept.root) == shown) else {
            return;
        };
        for entry in &mut listing.entries {
            let status = kept.statuses.get(&entry.path);
            entry.syncing |= status.is_some_and(|s| *s >= FileStatus::Syncing);
        }
    }

    fn syncing(&self, root: &Path) {
        let path = shown(root);
        self.folder(|folder| {
            if let Some(summary) = folder.folders.iter_mut().find(|f| f.path == path) {
                summary.synced.syncing = true;
            }
            if folder.path.as_deref() == Some(&path) {
                folder.synced.syncing = true;
            }
        });
    }

    /// Opens the synced folder at `path` and keeps it syncing until it is removed.
    fn keep(&self, path: &Path) -> Answer<()> {
        let opened = Arc::new(SyncedFolder::open(path, &LocalCredentials(path)).map_err(text)?);
        let identity = opened.client().identity().map_err(text)?;
        let root = opened.client().root().to_path_buf();
        let summary = FolderSummary {
            path: shown(&root),
            ..FolderSummary::default()
        };
        self.folder(|folder| folder.folders.push(summary));
        let (app, watching, watched) = (self.this.clone(), opened.clone(), root.clone());
        let watching = tokio::spawn(async move {
            let report = |synced: Option<Option<String>>| {
                if let Some(app) = app.upgrade() {
                    app.watched(&watched, synced);
                }
            };
            let tick = || {
                let (app, folder, root) = (app.clone(), watching.clone(), watched.clone());
                Ticker(tokio::spawn(async move {
                    loop {
                        tokio::time::sleep(PROGRESS_TICK).await;
                        let Some(app) = app.upgrade() else {
                            return;
                        };
                        app.progressed(&root, folder.progress().map(progress_shown));
                    }
                }))
            };
            let mut ticking = None;
            let stopped = watching
                .watch(|event| match event {
                    Watched::Syncing => {
                        if let Some(app) = app.upgrade() {
                            app.syncing(&watched);
                        }
                        ticking = Some(tick());
                    }
                    Watched::Changed => report(None),
                    Watched::Synced(synced) => {
                        ticking = None;
                        report(Some(synced.as_ref().err().map(text)))
                    }
                    Watched::Checked => report(Some(None)),
                })
                .await;
            if let Err(error) = stopped {
                report(Some(Some(text(error))));
            }
        });
        #[cfg(feature = "cloud")]
        let listening = self.listen(&root);
        self.folders.lock().unwrap().push(Kept {
            real_root: resolved(&root),
            root: root.clone(),
            folder: opened,
            identity,
            watching,
            #[cfg(feature = "cloud")]
            listening,
            statuses: BTreeMap::new(),
        });
        self.remember_folders();
        self.restatus_folder(&root);
        Ok(())
    }

    /// Shows the synced folder at `path`.
    async fn show_folder(&self, path: &Path) -> Answer<()> {
        let (source, identity) = {
            let folders = self.folders.lock().unwrap();
            let kept = folders.iter().find(|kept| kept.root == path);
            let kept = kept.ok_or("not a synced folder")?;
            (Source::Folder(kept.folder.clone()), kept.identity.clone())
        };
        let source = Arc::new(source);
        *self.source.lock().unwrap() = Some(source.clone());
        let path = shown(path);
        self.update(|state| {
            state.heads = None;
            state.sessions = None;
            state.listing = None;
            state.graph = None;
            state.pins = None;
            state.name = Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            if let Some(folder) = &mut state.folder {
                let summary = folder.folders.iter().find(|summary| summary.path == path);
                folder.synced = summary
                    .map(|summary| summary.synced.clone())
                    .unwrap_or_default();
                folder.path = Some(path);
                folder.machine = Some(identity.machine);
                folder.user = Some(identity.user);
                folder.replaced = Vec::new();
            }
        });
        self.restatus();
        let heads = source.heads().await?;
        self.update(|state| {
            state.connection = Connection::Connected;
            state.heads = Some(heads);
            state.show_deleted = false;
        });
        self.load().await;
        Ok(())
    }

    /// Stops syncing the folder at `path` and forgets it; what is in it stays.
    pub(crate) async fn remove_folder(&self, path: &str) {
        let removed = {
            let mut folders = self.folders.lock().unwrap();
            let found = folders.iter().position(|kept| kept.root == Path::new(path));
            found.map(|at| folders.remove(at))
        };
        if let Some(removed) = removed {
            removed.stop();
            let cleared: Vec<_> = removed
                .statuses
                .keys()
                .map(|key| (under(&removed.root, key), None))
                .collect();
            if !cleared.is_empty() {
                self.host.statuses_changed(&cleared);
            }
        }
        let mut was_shown = false;
        self.folder(|folder| {
            folder.folders.retain(|summary| summary.path != path);
            was_shown = folder.path.as_deref() == Some(path);
        });
        self.remember_folders();
        if !was_shown {
            return;
        }
        let next = self
            .folders
            .lock()
            .unwrap()
            .first()
            .map(|kept| kept.root.clone());
        if let Some(next) = next {
            if let Err(error) = self.show_folder(&next).await {
                self.fail(NoticeKind::LoadFailed, error);
            }
            return;
        }
        *self.source.lock().unwrap() = None;
        self.update(|state| {
            state.connection = Connection::None;
            state.name = None;
            state.heads = None;
            state.sessions = None;
            state.listing = None;
            state.graph = None;
            state.pins = None;
            if let Some(folder) = &mut state.folder {
                folder.path = None;
                folder.machine = None;
                folder.user = None;
                folder.synced = Synced::default();
                folder.replaced = Vec::new();
            }
        });
    }

    /// Connects the chosen folder, then shows it.
    async fn set_up(&self, join: Join) {
        let Some(chosen) = self.state().folder.and_then(|folder| folder.chosen) else {
            return;
        };
        if let Some(other) = self.overlapping(Path::new(&chosen)) {
            self.fail(NoticeKind::FolderOverlaps, other.display());
            return;
        }
        let setup = self.setup.fetch_add(1, Ordering::SeqCst) + 1;
        self.folder(|folder| folder.setting_up = true);
        let root = Path::new(&chosen);
        let joined: Answer<()> = async {
            match join {
                Join::Already => {}
                Join::Bucket {
                    machine,
                    user,
                    bucket,
                } => connect_bucket(root, machine, user, *bucket).await?,
                #[cfg(feature = "cloud")]
                Join::Hosted { machine } => {
                    if !self.enroll(root, &machine, setup).await? {
                        return Ok(());
                    }
                }
            }
            self.keep(root)?;
            self.update(|state| {
                state.route = Route::Activity;
                if let Some(folder) = &mut state.folder {
                    folder.chosen = None;
                }
            });
            self.show_folder(root).await
        }
        .await;
        if self.setup.load(Ordering::SeqCst) != setup {
            return;
        }
        if let Err(error) = joined {
            self.fail(NoticeKind::SetupFailed, error);
        }
        self.folder(|folder| folder.setting_up = false);
    }

    /// Sends the member to the web app to change their plan, which a machine may not do itself.
    #[cfg(feature = "cloud")]
    fn open_billing(&self, action: &str) {
        let service = self.host.service();
        let url = format!("{}/app/?billing={action}", service.trim_end_matches('/'));
        self.host.open_url(&url);
    }

    /// Hears from the hosted service when a plan the folder at `root` syncs under changes, where it
    /// syncs with the service.
    #[cfg(feature = "cloud")]
    fn listen(&self, root: &Path) -> Option<tokio::task::JoinHandle<()>> {
        use archival_sync_hosted::{Heard, Service, Stopped};
        let token = archival_sync_client::device_token(root).ok().flatten()?;
        let service = Service::new(&self.host.service());
        let (app, root) = (self.this.clone(), root.to_path_buf());
        Some(tokio::spawn(async move {
            let (mut wait, mut opened_before) = (LISTEN_RETRY.0, false);
            loop {
                let started = std::time::Instant::now();
                let stopped = service
                    .listen(&token, |heard| {
                        let missed = matches!(heard, Heard::Opened) && opened_before;
                        opened_before = true;
                        if missed || matches!(heard, Heard::PlanChanged) {
                            if let Some(app) = app.upgrade() {
                                app.plan_changed(&root);
                            }
                        }
                    })
                    .await;
                if let Stopped::Refused = stopped {
                    return;
                }
                if started.elapsed() > LISTEN_RETRY.1 {
                    wait = LISTEN_RETRY.0;
                }
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(LISTEN_RETRY.1);
            }
        }))
    }

    /// Syncs the folder at `root` now that a plan it syncs under changed, and reads the plan again
    /// if the folder is shown.
    #[cfg(feature = "cloud")]
    fn plan_changed(&self, root: &Path) {
        if let Some(folder) = self.kept(root) {
            folder.nudge();
        }
        let is_shown = self.state().folder.and_then(|folder| folder.path) == Some(shown(root));
        if let (true, Some(app)) = (is_shown, self.this.upgrade()) {
            tokio::spawn(async move {
                let _ = app.load_folder_billing().await;
            });
        }
    }

    /// Reads the plan of the member the folder shown syncs as, where it syncs with the hosted
    /// service.
    #[cfg(feature = "cloud")]
    pub(crate) async fn load_folder_billing(&self) -> Answer<()> {
        use archival_sync_hosted::{Method, Service};
        let shown = self.state().folder.and_then(|folder| folder.path);
        let token = match shown {
            Some(path) => archival_sync_client::device_token(Path::new(&path)).map_err(text)?,
            None => None,
        };
        let billing = match token {
            Some(token) => {
                let service = Service::new(&self.host.service());
                let account = service
                    .call(Method::GET, "/account", Some(&token), None)
                    .await;
                Some(account.map_err(text)?)
            }
            None => None,
        };
        self.folder(|folder| folder.billing = billing);
        Ok(())
    }

    /// Opens the browser for a member to approve this machine as `name`, then syncs `root` with the
    /// folder they approve it into. `false` where the setup was cancelled first.
    #[cfg(feature = "cloud")]
    async fn enroll(&self, root: &Path, name: &str, setup: u64) -> Answer<bool> {
        use archival_sync_hosted::{Enrollment, Kind};
        let folder = root.file_name().and_then(|name| name.to_str());
        let enrollment = Enrollment::begin(&self.host.service(), Kind::Machine, name, folder);
        self.host.open_url(&enrollment.url);
        let enrolled = loop {
            let polled = enrollment.poll().await;
            if self.setup.load(Ordering::SeqCst) != setup {
                return Ok(false);
            }
            match polled.map_err(text)? {
                Some(enrolled) => break enrolled,
                None => tokio::time::sleep(ENROLLMENT_POLL).await,
            }
        };
        let identity = Identity {
            machine: enrolled.device.clone(),
            user: enrolled.user.clone(),
        };
        init(root, &identity).map_err(text)?;
        set_remote(root, &enrollment.location(&enrolled)).map_err(text)?;
        set_device_token(root, &enrolled.token).map_err(text)?;
        Ok(true)
    }
}

/// Syncs `root` with a bucket, once the bucket answers with these credentials.
async fn connect_bucket(root: &Path, machine: String, user: String, bucket: Bucket) -> Answer<()> {
    let location = format!("s3://{}/{}", bucket.bucket, bucket.prefix.trim_matches('/'));
    let given = Given(S3Access {
        endpoint: Some(bucket.endpoint),
        region: bucket.region,
        access_key_id: bucket.access_key_id,
        secret_access_key: bucket.secret_access_key,
        session_token: bucket.session_token,
    });
    let remote = Remote::open(&location, &given).map_err(text)?;
    remote.refs().await.map_err(text)?;
    init(root, &Identity { machine, user }).map_err(text)?;
    set_remote(root, &location).map_err(text)?;
    set_s3_access(root, &given.0).map_err(text)
}

impl<H: Host> Drop for App<H> {
    fn drop(&mut self) {
        for kept in self.folders.lock().unwrap().iter() {
            kept.stop();
        }
    }
}
