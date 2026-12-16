//! What the app needs from the platform it runs on.

use crate::state::{FileStatus, State};
use archival_sync::MaybeSend;
use std::path::PathBuf;

pub type Answer<T> = Result<T, String>;

/// What a host keeps between runs for the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Machine,
    /// The synced folders' paths, one to a line. Each edition keeps its own list: both editions
    /// install as the same app, and the bucket edition can't sync a hosted folder.
    Folder,
    /// The list both editions shared before each kept its own, which the bucket edition starts
    /// from.
    SharedFolder,
    /// A device waiting for approval, across the trip to sign in.
    Enrollment,
}

impl Key {
    pub fn as_str(self) -> &'static str {
        match self {
            Key::Machine => "machine",
            Key::Folder if cfg!(feature = "cloud") => "folder",
            Key::Folder => "bucket-folder",
            Key::SharedFolder => "folder",
            Key::Enrollment => "enrollment",
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
pub trait Host: MaybeSend + 'static {
    /// Draws `state` in place of whatever was drawn before.
    fn render(&self, state: &State);

    fn recall(&self, key: Key) -> Option<String>;

    /// Keeps `value` under `key`, or forgets what was there.
    fn remember(&self, key: Key, value: Option<&str>);

    /// Somewhere to put a file called `name`; `None` if the person declines.
    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>>;

    /// Paths in a synced folder whose status is now this; `None` where a path has none any
    /// more. `App::file_status` answers for any path at any time.
    fn statuses_changed(&self, _changed: &[(PathBuf, Option<FileStatus>)]) {}

    fn open_badge_settings(&self) {}

    /// Asks the person for a folder.
    async fn choose_folder(&self) -> Option<String> {
        None
    }

    fn open_url(&self, _url: &str) {}

    /// The hosted service's address.
    #[cfg(feature = "cloud")]
    fn service(&self) -> String {
        archival_sync_hosted::DEFAULT_SERVICE.into()
    }

    /// The signed-in member's token for the hosted service.
    async fn session_token(&self) -> Option<String> {
        None
    }

    fn sign_in(&self) {}

    async fn sign_out(&self) {}
}

/// A file being saved, part by part.
#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
pub trait Save: MaybeSend {
    async fn write(&mut self, part: Vec<u8>) -> Answer<()>;
    async fn finish(self: Box<Self>) -> Answer<()>;
}
