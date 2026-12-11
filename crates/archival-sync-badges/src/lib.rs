//! How a file manager's badge extension asks the running app for the status of paths.
//!
//! Each message is a line of tab-separated fields. An extension sends `status\t<path>` and is
//! answered `status\t<status>\t<path>`, where the status is [`NONE`] for a path that has none.
//! It sends `roots` and is answered `roots` and a field for each synced folder's path. After it
//! sends `watch` it is sent the roots now and whenever they change, and a status line for every
//! path whose status changes. It sends `show\t<path>` to have the app show itself to the person,
//! who asked about that path; nothing answers it.
//!
//! The app listens on a Unix socket the host chooses, or on Windows on the pipe [`pipe`] names.

#[cfg(feature = "server")]
mod server;

#[cfg(feature = "server")]
pub use server::Server;

/// Every status a path can be sent with, besides [`NONE`].
pub const STATUSES: [&str; 5] = ["synced", "syncing", "waiting", "checked-out", "error"];

pub const NONE: &str = "none";

/// The pipe the app of the person signed in to this session listens on.
#[cfg(windows)]
pub fn pipe() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    format!(r"\\.\pipe\archival-sync-badges-{user}")
}
