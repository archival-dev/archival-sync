use crate::{Hash, RefName, Result, Store};
use bytes::Bytes;
use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::Mutex,
};

/// A store that keeps recently read chunks in memory, up to `capacity` bytes.
pub struct Cached<S> {
    inner: S,
    capacity: u64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    chunks: HashMap<Hash, Bytes>,
    order: VecDeque<Hash>,
    bytes: u64,
}

impl<S> Cached<S> {
    pub fn new(inner: S, capacity: u64) -> Self {
        Cached {
            inner,
            capacity,
            state: Mutex::new(State::default()),
        }
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    fn cached(&self, hash: &Hash) -> Option<Bytes> {
        self.state.lock().unwrap().chunks.get(hash).cloned()
    }

    fn remember(&self, hash: Hash, bytes: &Bytes) {
        let len = bytes.len() as u64;
        if len > self.capacity {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if state.chunks.insert(hash, bytes.clone()).is_some() {
            return;
        }
        state.order.push_back(hash);
        state.bytes += len;
        while state.bytes > self.capacity {
            let Some(oldest) = state.order.pop_front() else {
                break;
            };
            if let Some(evicted) = state.chunks.remove(&oldest) {
                state.bytes -= evicted.len() as u64;
            }
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl<S: Store> Store for Cached<S> {
    async fn has(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        if hashes.iter().all(|h| self.cached(h).is_some()) {
            return Ok(vec![true; hashes.len()]);
        }
        self.inner.has(hashes).await
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> Result<Bytes> {
        if let Some(bytes) = self.cached(&hash) {
            return Ok(match range {
                Some(r) => bytes.slice(r.start as usize..(r.end as usize).min(bytes.len())),
                None => bytes,
            });
        }
        let bytes = self.inner.get(hash, range.clone()).await?;
        if range.is_none() {
            self.remember(hash, &bytes);
        }
        Ok(bytes)
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> Result<()> {
        self.inner.put(hash, bytes).await
    }

    async fn refs(&self) -> Result<Vec<(RefName, Hash)>> {
        self.inner.refs().await
    }

    async fn cas_ref(&self, name: &RefName, old: Option<Hash>, new: Hash) -> Result<bool> {
        self.inner.cas_ref(name, old, new).await
    }

    async fn version(&self) -> Result<Option<String>> {
        self.inner.version().await
    }

    async fn delete(&self, hashes: &[Hash]) -> Result<()> {
        {
            let mut state = self.state.lock().unwrap();
            for hash in hashes {
                if let Some(bytes) = state.chunks.remove(hash) {
                    state.bytes -= bytes.len() as u64;
                    state.order.retain(|h| h != hash);
                }
            }
        }
        self.inner.delete(hashes).await
    }

    async fn has_children(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        self.inner.has_children(hashes).await
    }

    async fn put_node(&self, hash: Hash, bytes: Bytes, missing: Vec<(Hash, Bytes)>) -> Result<()> {
        self.inner.put_node(hash, bytes, missing).await
    }

    async fn get_child(
        &self,
        parent: Hash,
        hash: Hash,
        range: Option<Range<u64>>,
    ) -> Result<Bytes> {
        if let Some(bytes) = self.cached(&hash) {
            return Ok(match range {
                Some(r) => bytes.slice(r.start as usize..(r.end as usize).min(bytes.len())),
                None => bytes,
            });
        }
        let bytes = self.inner.get_child(parent, hash, range.clone()).await?;
        if range.is_none() {
            self.remember(hash, &bytes);
        }
        Ok(bytes)
    }

    async fn get_children(&self, parent: Hash, hashes: &[Hash]) -> Result<Vec<Bytes>> {
        self.inner.get_children(parent, hashes).await
    }
}
