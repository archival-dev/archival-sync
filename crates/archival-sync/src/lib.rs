pub mod blob;
pub mod cache;
pub mod commit;
mod error;
pub mod graph;
mod hash;
mod hlc;
pub mod index;
pub mod map;
pub mod merge;
pub mod purge;
pub mod store;
pub mod sync;
pub mod tree;
pub mod ui;

pub use blob::BlobRef;
pub use commit::{Change, Commit, CommitKind, RevId, SessionId};
pub use error::{Error, Result};
pub use hash::Hash;
pub use hlc::Hlc;
pub use store::{MemStore, RefName, Store};
pub use tree::Entry;

use std::{future::Future, pin::Pin};

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
#[cfg(target_arch = "wasm32")]
pub(crate) type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// `Send + Sync` on native targets, nothing on wasm, where stores wrap `!Send` JS handles.
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSend: Send + Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + Sync> MaybeSend for T {}
#[cfg(target_arch = "wasm32")]
pub trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSend for T {}
