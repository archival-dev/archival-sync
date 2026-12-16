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
use source::Source;
use std::{
    fmt::Display,
    sync::{Arc, Mutex, Weak},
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
                self.update(|state| state.route = route);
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

    /// Reads what the current screen shows.
    async fn load(&self) {
        let Some(source) = self.source() else {
            return;
        };
        let route = self.state.lock().unwrap().route.clone();
        self.update(|state| state.loading = true);
        let loaded: Answer<()> = async {
            let pins = source.pins()?;
            let known = self.state.lock().unwrap().owner;
            let owner = source.owner().await.unwrap_or(known);
            let mut deleted = ui::Deleted::Hide;
            self.update(|state| {
                state.owner = owner;
                state.show_deleted &= owner;
                if state.show_deleted {
                    deleted = ui::Deleted::Show;
                }
            });
            match &route {
                Route::Activity => {
                    let sessions = source.activity(SESSIONS_SHOWN, deleted).await?;
                    self.update(|state| state.sessions = Some(sessions));
                }
                Route::Browser { commit, path } => {
                    #[allow(unused_mut)]
                    let mut listing = source.list(commit.as_deref(), path, deleted).await?;
                    #[cfg(feature = "folder")]
                    if commit.is_none() {
                        self.mark_syncing(&mut listing);
                    }
                    self.update(|state| state.listing = Some(listing));
                }
                Route::Graph { path, .. } => {
                    let graph = source.graph(path, deleted).await?;
                    self.update(|state| state.graph = Some(graph));
                }
                Route::Members => {
                    #[cfg(all(feature = "cloud", not(feature = "folder")))]
                    self.load_members().await?;
                }
                Route::Settings => {
                    #[cfg(all(feature = "cloud", feature = "folder"))]
                    self.load_folder_billing().await?;
                }
                Route::Usage | Route::Invoices | Route::Setup => {}
            }
            self.update(|state| state.pins = pins);
            Ok(())
        }
        .await;
        if let Err(error) = loaded {
            self.fail(NoticeKind::LoadFailed, error);
        }
        self.update(|state| state.loading = false);
    }

    /// Closes the folder opened from the hosted service; a synced folder stays connected.
    async fn disconnect(&self) {
        if cfg!(feature = "folder") {
            return;
        }
        *self.source.lock().unwrap() = None;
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
