//! The file managers' badges: the app's end of the socket the extension in `extensions/` asks.

use crate::{
    app::ID,
    host::{LinuxHost, ToUi},
};
use archival_sync_app::{App, FileStatus};
use archival_sync_badges::Server;
use async_channel::Sender;
use gtk::glib;
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, OnceLock, Weak},
};

pub type Engine = Arc<OnceLock<Weak<App<LinuxHost>>>>;

const MANAGERS: [&str; 3] = ["nautilus", "nemo", "caja"];

/// In the one part of the runtime directory a Flatpak shares with programs outside its sandbox.
fn socket() -> PathBuf {
    let shared = glib::user_runtime_dir().join("app").join(ID);
    shared.join("badges.sock")
}

pub fn server(engine: Engine, ui: Sender<ToUi>) -> Arc<Server> {
    Server::new(
        move |path| {
            let app = engine.get()?.upgrade()?;
            app.file_status(path).map(FileStatus::as_str)
        },
        move |path| {
            let _ = ui.try_send(ToUi::ShowPath(path.display().to_string()));
        },
    )
}

pub async fn serve(server: Arc<Server>) {
    let socket = socket();
    let made = socket.parent().map_or(Ok(()), fs::create_dir_all);
    let served = match made {
        Ok(()) => server.serve(socket).await,
        Err(error) => Err(error),
    };
    if let Err(error) = served {
        eprintln!("archival-sync: file manager badges are off: {error}");
    }
}

/// Whether a file manager's extension folder holds the extension.
pub fn extension_installed() -> bool {
    let mut data = glib::system_data_dirs();
    data.push(glib::user_data_dir());
    // In a Flatpak the user data directory is the sandbox's, not the one file managers read.
    data.push(glib::home_dir().join(".local/share"));
    data.iter().any(|data| {
        MANAGERS.iter().any(|manager| {
            let extensions = data.join(format!("{manager}-python/extensions"));
            extensions.join("archival-sync.py").exists()
        })
    })
}
