//! The app: what it shows ([`State`]) and what a person can do in it ([`Event`]), for every host.
//!
//! A host constructs an [`App`] over its [`Host`] implementation, calls [`App::start`], sends each
//! event as it happens, and draws every state it is given.

#![cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]

#[cfg(not(any(feature = "folder", feature = "cloud")))]
compile_error!("enable `folder`, `cloud`, or both");

#[cfg(all(feature = "cloud", not(feature = "folder")))]
mod account;
mod event;
#[cfg(feature = "folder")]
mod folder;
mod host;
mod platform;
#[cfg(all(feature = "cloud", not(feature = "folder")))]
mod remote;
mod screens;
mod source;
mod state;
#[cfg(all(feature = "wasm", target_arch = "wasm32"))]
mod wasm;

#[cfg(feature = "cloud")]
pub use archival_sync_hosted::DEFAULT_SERVICE;
pub use event::{At, Bucket, Event};
pub use host::{Answer, Host, Key, Save};
pub use state::*;

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

use archival_sync::ui;
use screens::{Read, Screen, Screens};
use source::Source;
use std::{
    fmt::Display,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
        Arc, Mutex, Weak,
    },
};

const SESSIONS_SHOWN: usize = 100;
const DOWNLOAD_PART: u64 = 4 << 20;

fn text(error: impl Display) -> String {
    error.to_string()
}

/// A change to main or to the synced folder.
enum Action {
    Reset {
        path: String,
        rev: String,
    },
    Promote {
        path: String,
        rev: String,
    },
    ResetFolder {
        path: String,
        commit: String,
    },
    Purge {
        path: String,
    },
    #[cfg(feature = "folder")]
    CheckOut {
        path: String,
        rev: String,
    },
    #[cfg(feature = "folder")]
    ReturnToMain {
        path: String,
    },
}

pub struct App<H: Host> {
    host: Arc<H>,
    state: Mutex<State>,
    source: Mutex<Option<Arc<Source>>>,
    /// What the source's screens last read.
    screens: Mutex<Screens>,
    /// Numbers each load, so a slower load cannot replace what a later one read.
    loads: AtomicU64,
    /// Loads still reading their screen.
    reading: AtomicUsize,
    #[cfg_attr(not(feature = "folder"), allow(dead_code))]
    this: Weak<Self>,
    #[cfg(feature = "folder")]
    folders: Mutex<Vec<folder::Kept>>,
    /// Counts setups begun and cancelled; a setup stops once this no longer holds its number.
    #[cfg(feature = "folder")]
    setup: std::sync::atomic::AtomicU64,
}

impl<H: Host> App<H> {
    pub fn new(host: H) -> Arc<Self> {
        Arc::new_cyclic(|this| App {
            host: Arc::new(host),
            state: Mutex::default(),
            source: Mutex::default(),
            screens: Mutex::default(),
            loads: AtomicU64::default(),
            reading: AtomicUsize::default(),
            this: this.clone(),
            #[cfg(feature = "folder")]
            folders: Mutex::default(),
            #[cfg(feature = "folder")]
            setup: Default::default(),
        })
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    /// Picks up where the last run left off, and draws the first state.
    pub async fn start(&self) {
        #[cfg(feature = "folder")]
        self.start_folder().await;
        #[cfg(all(feature = "cloud", not(feature = "folder")))]
        self.start_account();
        self.host.render(&self.state.lock().unwrap());
    }

    pub async fn send(&self, event: Event) {
        match event {
            Event::Navigate(route) => {
                self.update(|state| {
                    state.route = route;
                    self.show_kept(state);
                    state.loading |= self.source().is_some();
                });
                #[cfg(all(feature = "cloud", not(feature = "folder")))]
                self.load_billing().await;
                self.load().await;
            }
            Event::Disconnect => self.disconnect().await,
            Event::Refresh => self.refresh().await,
            Event::DismissNotice => self.update(|state| state.notice = None),
            Event::Download { path, size, at } => self.download(&path, size, at).await,
            Event::Reset { path, rev } => self.confirm(Confirmation::Reset { path, rev }),
            Event::Promote { path, rev } => self.confirm(Confirmation::Promote { path, rev }),
            Event::ResetFolder { path, commit } => {
                self.confirm(Confirmation::ResetFolder { path, commit })
            }
            Event::DeleteWithHistory { path } => {
                let path = path.trim_matches('/').to_string();
                let (owner, folder) = {
                    let state = self.state.lock().unwrap();
                    let graphed = (state.graph.as_ref())
                        .filter(|graph| graph.path == path)
                        .map(|graph| graph.folder);
                    let listed = (state.listing.as_ref())
                        .and_then(|listing| listing.entries.iter().find(|e| e.path == path))
                        .map(|entry| entry.size.is_none());
                    (state.owner, graphed.or(listed).unwrap_or(true))
                };
                if owner && !path.is_empty() {
                    self.confirm(Confirmation::DeleteWithHistory { path, folder });
                }
            }
            Event::ShowDeleted { on } => {
                let mut changed = false;
                self.update(|state| {
                    let on = on && state.owner;
                    changed = state.show_deleted != on;
                    state.show_deleted = on;
                    self.show_kept(state);
                    state.loading |= changed && self.source().is_some();
                });
                if changed {
                    self.load().await;
                }
            }
            Event::Confirm => self.confirmed().await,
            Event::Cancel => self.update(|state| state.confirming = None),
            #[cfg(feature = "folder")]
            Event::CheckOut { path, rev } => self.act(Action::CheckOut { path, rev }).await,
            #[cfg(feature = "folder")]
            Event::ReturnToMain { path } => self.act(Action::ReturnToMain { path }).await,
            #[cfg(feature = "folder")]
            event @ (Event::ChooseFolder
            | Event::OpenFolder
            | Event::ConnectBucket { .. }
            | Event::ConnectHosted { .. }
            | Event::CancelSetup
            | Event::ShowFolder { .. }
            | Event::ShowPath { .. }
            | Event::RemoveFolder { .. }
            | Event::SyncNow
            | Event::DismissReplaced { .. }
            | Event::Badges { .. }
            | Event::OpenBadgeSettings
            | Event::Subscribe
            | Event::ManageBilling) => self.folder_event(event).await,
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            event => self.account_event(event).await,
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap();
        let before = state.clone();
        change(&mut state);
        if *state != before {
            self.host.render(&state);
        }
    }

    fn source(&self) -> Option<Arc<Source>> {
        self.source.lock().unwrap().clone()
    }

    fn set_source(&self, source: Option<Arc<Source>>) {
        *self.source.lock().unwrap() = source;
        self.screens.lock().unwrap().clear();
    }

    fn is_source(&self, source: &Arc<Source>) -> bool {
        self.source()
            .is_some_and(|current| Arc::ptr_eq(&current, source))
    }

    /// Shows what the screen in `state` last read, if it has been read.
    fn show_kept(&self, state: &mut State) {
        let Some(screen) = Screen::of(&state.route) else {
            return;
        };
        let kept = self
            .screens
            .lock()
            .unwrap()
            .get(&screen, state.show_deleted);
        if let Some(read) = kept {
            read.show(state);
        }
    }

    /// Keeps what a load read, and shows it if its screen is still the one shown.
    fn show_read(
        &self,
        source: &Arc<Source>,
        screen: Screen,
        show_deleted: bool,
        load: u64,
        read: Read,
    ) {
        if !self.is_source(source) {
            return;
        }
        let kept =
            (self.screens.lock().unwrap()).keep(screen.clone(), show_deleted, load, read.clone());
        if !kept {
            return;
        }
        self.update(|state| {
            let shown = Screen::of(&state.route).as_ref() == Some(&screen);
            if shown && state.show_deleted == show_deleted && self.is_source(source) {
                read.show(state);
            }
        });
    }

    fn read_started(&self, started: bool) {
        self.update(|state| {
            let before = if started {
                self.reading.fetch_add(1, SeqCst)
            } else {
                self.reading.fetch_sub(1, SeqCst)
            };
            state.loading = if started { true } else { before > 1 };
        });
    }

    fn fail(&self, kind: NoticeKind, error: impl Display) {
        let detail = text(error);
        self.update(|state| state.notice = Some(Notice { kind, detail }));
    }

    fn confirm(&self, confirmation: Confirmation) {
        self.update(|state| state.confirming = Some(confirmation));
    }

    async fn confirmed(&self) {
        let mut confirmed = None;
        self.update(|state| confirmed = state.confirming.take());
        match confirmed {
            Some(Confirmation::Reset { path, rev }) => self.act(Action::Reset { path, rev }).await,
            Some(Confirmation::Promote { path, rev }) => {
                self.act(Action::Promote { path, rev }).await
            }
            Some(Confirmation::ResetFolder { path, commit }) => {
                self.act(Action::ResetFolder { path, commit }).await
            }
            Some(Confirmation::DeleteWithHistory { path, .. }) => {
                self.act(Action::Purge { path }).await
            }
            #[cfg(feature = "folder")]
            Some(Confirmation::RemoveFolder { path }) => self.remove_folder(&path).await,
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Some(confirmed) => self.account_confirmed(confirmed).await,
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    /// Reads what the current screen shows, which shows what it last read meanwhile.
    async fn load(&self) {
        while self.read_screen().await {}
    }

    /// Reads the current screen, then whether this person owns the folder; `true` where it must be
    /// read again because they do not, and it showed deleted files.
    async fn read_screen(&self) -> bool {
        let Some(source) = self.source() else {
            return false;
        };
        let (route, show_deleted) = {
            let state = self.state.lock().unwrap();
            (state.route.clone(), state.show_deleted)
        };
        let deleted = if show_deleted {
            ui::Deleted::Show
        } else {
            ui::Deleted::Hide
        };
        let load = self.loads.fetch_add(1, SeqCst);
        self.read_started(true);
        let read: Answer<Option<Read>> = async {
            let pins = source.pins()?;
            self.update(|state| state.pins = pins);
            Ok(match &route {
                Route::Activity => Some(Read::Sessions(
                    source.activity(SESSIONS_SHOWN, deleted).await?,
                )),
                Route::Browser { commit, path } => {
                    #[cfg(feature = "folder")]
                    if commit.is_none() {
                        self.show_on_disk(&source, &route, show_deleted, load, path)
                            .await;
                    }
                    #[allow(unused_mut)]
                    let mut listing = source.list(commit.as_deref(), path, deleted).await?;
                    #[cfg(feature = "folder")]
                    if commit.is_none() {
                        self.mark_syncing(&mut listing);
                    }
                    Some(Read::Listing(listing))
                }
                Route::Graph { path, .. } => Some(Read::Graph(source.graph(path, deleted).await?)),
                Route::Members => {
                    #[cfg(all(feature = "cloud", not(feature = "folder")))]
                    self.load_members().await?;
                    None
                }
                Route::Settings => {
                    #[cfg(all(feature = "cloud", feature = "folder"))]
                    self.load_folder_billing().await?;
                    None
                }
                Route::Usage | Route::Invoices | Route::Setup => None,
            })
        }
        .await;
        match read {
            Ok(Some(read)) => {
                if let Some(screen) = Screen::of(&route) {
                    self.show_read(&source, screen, show_deleted, load, read);
                }
            }
            Ok(None) => {}
            Err(error) => self.fail(NoticeKind::LoadFailed, error),
        }
        self.read_started(false);
        let Ok(owner) = source.owner().await else {
            return false;
        };
        if !self.is_source(&source) {
            return false;
        }
        let mut lost = false;
        self.update(|state| {
            lost = state.show_deleted && !owner;
            state.owner = owner;
            state.show_deleted &= owner;
        });
        lost
    }

    /// Shows a synced folder's files on disk while main is read, if nothing was read there yet.
    #[cfg(feature = "folder")]
    async fn show_on_disk(
        &self,
        source: &Arc<Source>,
        route: &Route,
        show_deleted: bool,
        load: u64,
        path: &str,
    ) {
        let Some(screen) = Screen::of(route) else {
            return;
        };
        if self.screens.lock().unwrap().has(&screen, show_deleted) {
            return;
        }
        if let Ok(mut listing) = source.on_disk(path).await {
            self.mark_syncing(&mut listing);
            self.show_read(source, screen, show_deleted, load, Read::Listing(listing));
        }
    }

    /// Closes the folder opened from the hosted service; a synced folder stays connected.
    async fn disconnect(&self) {
        if cfg!(feature = "folder") {
            return;
        }
        self.set_source(None);
        self.update(|state| {
            state.connection = Connection::None;
            state.name = None;
            state.read_only = false;
            state.owner = false;
            state.show_deleted = false;
            state.heads = None;
            state.sessions = None;
            state.listing = None;
            state.graph = None;
            state.pins = None;
        });
        #[cfg(all(feature = "cloud", not(feature = "folder")))]
        self.left().await;
    }

    async fn refresh(&self) {
        let Some(source) = self.source() else {
            return;
        };
        if self.state.lock().unwrap().working.is_some() {
            return;
        }
        match source.heads().await {
            Ok(heads) => {
                let mut moved = false;
                self.update(|state| {
                    moved = state.heads.as_ref().map(|h| &h.main) != Some(&heads.main);
                    state.heads = Some(heads);
                });
                if moved {
                    self.load().await;
                }
            }
            Err(error) => self.fail(NoticeKind::LoadFailed, error),
        }
    }

    async fn download(&self, path: &str, size: u64, at: At) {
        let Some(source) = self.source() else {
            return;
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let saved: Answer<()> = async {
            let Some(mut save) = self.host.save(name).await? else {
                return Ok(());
            };
            let progress = |done: u64| Working {
                progress: Some(if size == 0 {
                    1.0
                } else {
                    done as f64 / size as f64
                }),
            };
            self.update(|state| state.working = Some(progress(0)));
            let mut start = 0;
            while start < size {
                let end = (start + DOWNLOAD_PART).min(size);
                save.write(source.read(path, &at, start..end).await?)
                    .await?;
                start = end;
                self.update(|state| state.working = Some(progress(end)));
            }
            save.finish().await
        }
        .await;
        if let Err(error) = saved {
            self.fail(NoticeKind::DownloadFailed, error);
        }
        self.update(|state| state.working = None);
    }

    /// Makes a change, then shows the folder as it left it.
    async fn act(&self, action: Action) {
        let Some(source) = self.source() else {
            return;
        };
        self.update(|state| state.working = Some(Working { progress: None }));
        let acted: Answer<()> = async {
            match &action {
                Action::Reset { path, rev } => source.reset(path, rev).await?,
                Action::Promote { path, rev } => source.promote(path, rev).await?,
                Action::ResetFolder { path, commit } => source.reset_folder(path, commit).await?,
                Action::Purge { path } => source.purge(path).await?,
                #[cfg(feature = "folder")]
                Action::CheckOut { path, rev } => source.check_out(path, rev).await?,
                #[cfg(feature = "folder")]
                Action::ReturnToMain { path } => source.return_to_main(path).await?,
            }
            let heads = source.heads().await?;
            self.update(|state| state.heads = Some(heads));
            Ok(())
        }
        .await;
        #[cfg(feature = "folder")]
        self.restatus();
        match acted {
            Ok(()) => self.load().await,
            Err(error) => self.fail(NoticeKind::ActionFailed, error),
        }
        self.update(|state| state.working = None);
    }
}

#[cfg(test)]
#[cfg(feature = "typescript")]
mod export_types {
    use super::*;
    use typescript_type_def::{write_definition_file, DefinitionFileOptions};

    #[test]
    fn run() {
        let mut definitions = Vec::new();
        let options = DefinitionFileOptions {
            header: Some(
                "// Generated from crates/archival-sync-app by its `typescript` feature.\n",
            ),
            root_namespace: None,
        };
        write_definition_file::<_, (State, Event)>(&mut definitions, options).unwrap();
        let path = std::env::var("ARCHIVAL_SYNC_TYPES")
            .expect("ARCHIVAL_SYNC_TYPES names the file to write");
        if !std::fs::read(&path).is_ok_and(|existing| existing == definitions) {
            std::fs::write(&path, definitions).unwrap();
        }
    }
}
