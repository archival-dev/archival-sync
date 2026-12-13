//! The app for a native UI: an [`Engine`] the UI sends events to, over a [`Shell`] the UI implements
//! to draw each state and answer for its platform.
//!
//! With `folder` it is the desktop app, which keeps folders synced. With `cloud` alone it is the
//! hosted service's account app for a phone, which signs in and reads the account's folders.

#[cfg(not(any(feature = "folder", feature = "cloud")))]
compile_error!("enable `folder`, `cloud`, or both");

pub use archival_sync_app::{Event, State};

// Included at the crate root, not as modules: UniFFI's checksums cover the module path.
#[cfg(feature = "folder")]
include!("desktop.rs");
#[cfg(all(feature = "cloud", not(feature = "folder")))]
include!("mobile.rs");

#[cfg(target_os = "android")]
mod android;

uniffi::setup_scaffolding!();
