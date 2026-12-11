//! A network the hosted service holds, read and changed with no folder on this machine.

use crate::{event::At, host::Answer, platform, text};
use archival_sync::{
    cache::Cached,
    merge::{self, Author},
    ui, Hash, Hlc, SessionId,
};
use archival_sync_hosted::{Bearer, HostedStore};
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};

const CACHE_BYTES: u64 = 64 << 20;

/// Reads answer as of the last call to `network`.
pub(crate) struct Remote {
    store: Cached<HostedStore<Arc<dyn Bearer>>>,
    main: Mutex<Option<Hash>>,
    machine: String,
    user: String,
    session: SessionId,
}

fn random() -> u128 {
    let mut bytes = [0; 16];
    getrandom::getrandom(&mut bytes).expect("the platform has a source of randomness");
    u128::from_le_bytes(bytes)
}

/// A ULID: 48 bits of time, then 80 random bits.
fn session_id() -> SessionId {
    SessionId(((platform::now_ms() as u128) << 80) | (random() >> 48))
}

/// An id for this browser, which changes made here are authored under.
pub(crate) fn machine_id() -> String {
    format!("web-{:08x}", random() as u32)
}

fn hash(hex: &str) -> Answer<Hash> {
    Hash::from_hex(hex).ok_or_else(|| "malformed hash".to_string())
}

impl Remote {
    /// Changes made through it are authored by `user` on `machine`.
    pub(crate) fn new(store: HostedStore<Arc<dyn Bearer>>, machine: String, user: String) -> Self {
        Remote {
            store: Cached::new(store, CACHE_BYTES),
            main: Mutex::new(None),
            machine,
            user,
            session: session_id(),
        }
    }

    fn author(&self) -> Author {
        Author {
            machine: self.machine.clone(),
            user: self.user.clone(),
            session: self.session,
            hlc: Hlc::new(platform::now_ms()),
        }
    }

    fn main(&self) -> Option<Hash> {
        *self.main.lock().unwrap()
    }

    pub(crate) async fn network(&self) -> Answer<ui::Network> {
        let network = ui::network(&self.store).await.map_err(text)?;
        *self.main.lock().unwrap() = network.main.as_deref().and_then(Hash::from_hex);
        Ok(network)
    }

    pub(crate) async fn activity(&self, limit: usize) -> Answer<Vec<ui::Session>> {
        match self.main() {
            Some(main) => ui::activity(&self.store, main, limit).await.map_err(text),
            None => Ok(Vec::new()),
        }
    }

    pub(crate) async fn list(&self, commit: Option<&str>, path: &str) -> Answer<ui::Listing> {
        match commit.map(hash).transpose()?.or(self.main()) {
            Some(commit) => ui::list(&self.store, commit, path).await.map_err(text),
            None => Ok(ui::Listing {
                commit: String::new(),
                path: path.to_string(),
                entries: Vec::new(),
            }),
        }
    }

    pub(crate) async fn graph(&self, path: &str) -> Answer<ui::Graph> {
        match self.main() {
            Some(main) => ui::graph(&self.store, main, path).await.map_err(text),
            None => Ok(ui::Graph {
                path: path.to_string(),
                folder: true,
                lanes: Vec::new(),
                nodes: Vec::new(),
            }),
        }
    }

    pub(crate) async fn read(&self, path: &str, at: &At, range: Range<u64>) -> Answer<Vec<u8>> {
        match at {
            At::Rev(rev) => {
                let main = self.main().ok_or("the network has no main yet")?;
                ui::read(&self.store, main, path, hash(rev)?, range)
                    .await
                    .map_err(text)
            }
            At::Commit(commit) => ui::read_at(&self.store, hash(commit)?, path, range)
                .await
                .map_err(text),
        }
    }

    pub(crate) async fn reset(&self, path: &str, rev: &str) -> Answer<()> {
        merge::reset(&self.store, &self.author(), path, hash(rev)?)
            .await
            .map(drop)
            .map_err(text)
    }

    pub(crate) async fn promote(&self, path: &str, rev: &str) -> Answer<()> {
        merge::promote(&self.store, &self.author(), path, hash(rev)?)
            .await
            .map(drop)
            .map_err(text)
    }

    pub(crate) async fn reset_folder(&self, path: &str, commit: &str) -> Answer<()> {
        merge::reset_tree(&self.store, &self.author(), path, hash(commit)?)
            .await
            .map(drop)
            .map_err(text)
    }
}
