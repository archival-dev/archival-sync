//! The app for a native UI: a [`Engine`] the UI sends events to, over a [`Shell`] the UI implements
//! to draw each state and answer for its platform.

pub use archival_sync_app::{Event, State};

use archival_sync_app::{Answer, App, FileStatus, Host, Key, Save};
use archival_sync_badges::Server as Badges;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, Weak,
    },
};
use tokio::runtime::Runtime;

uniffi::setup_scaffolding!();

/// The UI. `render` is called on the engine's threads while it holds its state, so an
/// implementation hands the state to its UI thread and does not call the [`Engine`] from inside it.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait Shell: Send + Sync {
    fn render(&self, state: State);
    async fn choose_folder(&self) -> Option<String>;
    /// Where to save a file called `name`; `None` if the person declines.
    async fn choose_save_path(&self, name: String) -> Option<String>;
    fn open_url(&self, url: String);
    fn open_badge_settings(&self);
    /// Brings the app's window forward.
    fn show(&self);
}

struct Native {
    shell: Arc<dyn Shell>,
    config: PathBuf,
    badges: Arc<Badges>,
}

struct File(fs::File);

#[async_trait::async_trait]
impl Save for File {
    async fn write(&mut self, part: Vec<u8>) -> Answer<()> {
        self.0.write_all(&part).map_err(|e| e.to_string())
    }

    async fn finish(self: Box<Self>) -> Answer<()> {
        self.0.sync_all().map_err(|e| e.to_string())
    }
}

#[async_trait::async_trait]
impl Host for Native {
    fn render(&self, state: &State) {
        let folders = state.folder.iter().flat_map(|folder| &folder.folders);
        let roots: Vec<PathBuf> = folders.map(|folder| PathBuf::from(&folder.path)).collect();
        self.badges.set_roots(&roots);
        self.shell.render(state.clone());
    }

    fn statuses_changed(&self, changed: &[(PathBuf, Option<FileStatus>)]) {
        for (path, status) in changed {
            self.badges.changed(path, status.map(FileStatus::as_str));
        }
    }

    fn recall(&self, key: Key) -> Option<String> {
        fs::read_to_string(self.config.join(key.as_str())).ok()
    }

    fn remember(&self, key: Key, value: Option<&str>) {
        let path = self.config.join(key.as_str());
        let _ = match value {
            Some(value) => fs::create_dir_all(&self.config).and_then(|()| fs::write(path, value)),
            None => fs::remove_file(path),
        };
    }

    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>> {
        let Some(path) = self.shell.choose_save_path(name.to_string()).await else {
            return Ok(None);
        };
        let file = fs::File::create(path).map_err(|e| e.to_string())?;
        Ok(Some(Box::new(File(file))))
    }

    async fn choose_folder(&self) -> Option<String> {
        self.shell.choose_folder().await
    }

    fn open_badge_settings(&self) {
        self.shell.open_badge_settings();
    }

    fn open_url(&self, url: &str) {
        self.shell.open_url(url.to_string());
    }

    #[cfg(feature = "cloud")]
    fn service(&self) -> String {
        std::env::var("ARCHIVAL_SYNC_SERVICE")
            .unwrap_or_else(|_| archival_sync_app::DEFAULT_SERVICE.into())
    }
}

#[derive(uniffi::Object)]
pub struct Engine {
    runtime: Option<Runtime>,
    app: Arc<App<Native>>,
    badges: Arc<Badges>,
    #[cfg_attr(windows, allow(dead_code))]
    badge_socket: Option<PathBuf>,
    started: AtomicBool,
}

#[uniffi::export]
impl Engine {
    /// The app over the folders remembered in `config_dir`. Nothing runs until [`Engine::start`].
    /// File manager extensions are answered on `badge_socket` where the platform uses a socket.
    #[uniffi::constructor]
    pub fn new(
        shell: Arc<dyn Shell>,
        config_dir: String,
        badge_socket: Option<String>,
    ) -> Arc<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("archival-sync")
            .build()
            .expect("a tokio runtime");
        let asked: Arc<OnceLock<Weak<App<Native>>>> = Arc::default();
        let answering = asked.clone();
        let showing = asked.clone();
        let shown = shell.clone();
        let handle = runtime.handle().clone();
        let badges = Badges::new(
            move |path| {
                let app = answering.get()?.upgrade()?;
                app.file_status(path).map(FileStatus::as_str)
            },
            move |path| {
                shown.show();
                let Some(app) = showing.get().and_then(Weak::upgrade) else {
                    return;
                };
                let path = path.display().to_string();
                handle.spawn(async move { app.send(Event::ShowPath { path }).await });
            },
        );
        let app = App::new(Native {
            shell,
            config: config_dir.into(),
            badges: badges.clone(),
        });
        let _ = asked.set(Arc::downgrade(&app));
        Arc::new(Engine {
            runtime: Some(runtime),
            app,
            badges,
            badge_socket: badge_socket.map(PathBuf::from),
            started: AtomicBool::new(false),
        })
    }

    /// Opens the remembered folders and draws the first state before it finishes, then answers
    /// file manager extensions. Only the first call does anything.
    pub async fn start(&self) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.app.clone();
        let started = self.runtime().spawn(async move { app.start().await });
        started.await.expect("the app starts");
        #[cfg(unix)]
        let serving = self
            .badge_socket
            .clone()
            .map(|socket| self.badges.clone().serve(socket));
        #[cfg(windows)]
        let serving = Some(self.badges.clone().serve());
        if let Some(serving) = serving {
            self.runtime().spawn(async move {
                if let Err(error) = serving.await {
                    eprintln!("archival-sync: file manager badges are off: {error}");
                }
            });
        }
    }

    pub fn send(&self, event: Event) {
        let app = self.app.clone();
        self.runtime().spawn(async move { app.send(event).await });
    }

    /// The state last drawn. Not to be called from inside [`Shell::render`].
    pub fn state(&self) -> State {
        self.app.state()
    }
}

impl Engine {
    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("a runtime until dropped")
    }
}

impl Drop for Engine {
    // A foreign runtime may release the last reference on a thread that must not block.
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}
