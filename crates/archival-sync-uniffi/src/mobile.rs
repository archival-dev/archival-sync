use archival_sync_app::{Answer, App, Host, Key, Save};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::runtime::Runtime;

/// The UI. `render` is called on the engine's threads while it holds its state, so an
/// implementation hands the state to its UI thread and does not call the [`Engine`] from inside it.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait Shell: Send + Sync {
    fn render(&self, state: State);
    /// The signed-in member's token for the hosted service; `None` while nobody is signed in.
    async fn session_token(&self) -> Option<String>;
    /// Shows the person where to sign in. The UI sends [`Event::Session`] once it knows who did.
    fn sign_in(&self);
    async fn sign_out(&self);
    /// Where to write a file called `name` that the person asked for; `None` if they decline.
    async fn save_path(&self, name: String) -> Option<String>;
    /// The file at a path `save_path` answered with is written in full.
    fn saved(&self, path: String);
    fn open_url(&self, url: String);
}

struct Native {
    shell: Arc<dyn Shell>,
    config: PathBuf,
    service: String,
}

/// Removes what it wrote unless it finishes.
struct Download {
    shell: Arc<dyn Shell>,
    path: String,
    file: fs::File,
    finished: bool,
}

#[async_trait::async_trait]
impl Save for Download {
    async fn write(&mut self, part: Vec<u8>) -> Answer<()> {
        self.file.write_all(&part).map_err(|e| e.to_string())
    }

    async fn finish(mut self: Box<Self>) -> Answer<()> {
        self.file.sync_all().map_err(|e| e.to_string())?;
        self.finished = true;
        self.shell.saved(self.path.clone());
        Ok(())
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[async_trait::async_trait]
impl Host for Native {
    fn render(&self, state: &State) {
        self.shell.render(state.clone());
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
        let Some(path) = self.shell.save_path(name.to_string()).await else {
            return Ok(None);
        };
        let file = fs::File::create(&path).map_err(|e| e.to_string())?;
        Ok(Some(Box::new(Download {
            shell: self.shell.clone(),
            path,
            file,
            finished: false,
        })))
    }

    fn open_url(&self, url: &str) {
        self.shell.open_url(url.to_string());
    }

    fn service(&self) -> String {
        self.service.clone()
    }

    async fn session_token(&self) -> Option<String> {
        self.shell.session_token().await
    }

    fn sign_in(&self) {
        self.shell.sign_in();
    }

    async fn sign_out(&self) {
        self.shell.sign_out().await;
    }
}

#[derive(uniffi::Object)]
pub struct Engine {
    runtime: Option<Runtime>,
    app: Arc<App<Native>>,
    started: AtomicBool,
}

#[uniffi::export]
impl Engine {
    /// The account app for the hosted service at `service`, an address like
    /// `https://sync.archival.dev`. It keeps what it remembers between runs in `config_dir`.
    /// Nothing runs until [`Engine::start`].
    #[uniffi::constructor]
    pub fn new(shell: Arc<dyn Shell>, config_dir: String, service: String) -> Arc<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("archival-sync")
            .build()
            .expect("a tokio runtime");
        let app = App::new(Native {
            shell,
            config: config_dir.into(),
            service,
        });
        Arc::new(Engine {
            runtime: Some(runtime),
            app,
            started: AtomicBool::new(false),
        })
    }

    /// Draws the first state before it finishes. The UI then sends [`Event::Session`] with who is
    /// signed in, and again whenever that changes. Only the first call does anything.
    pub async fn start(&self) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.app.clone();
        let started = self.runtime().spawn(async move { app.start().await });
        started.await.expect("the app starts");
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
