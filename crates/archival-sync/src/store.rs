use crate::{Error, Hash, MaybeSend, Result};
use bytes::Bytes;
use futures::{stream, StreamExt, TryStreamExt};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::Mutex,
};

const CONCURRENT_CHUNKS: usize = 8;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub struct RefName(pub String);

impl RefName {
    pub fn main() -> Self {
        RefName("main".into())
    }

    pub fn machine(id: &str) -> Self {
        RefName(format!("machines/{id}"))
    }

    pub fn machine_id(&self) -> Option<&str> {
        self.0.strip_prefix("machines/")
    }

    /// The name's `/`-separated parts, each of `[A-Za-z0-9._-]` and none of them `.` or `..`.
    pub fn parts(&self) -> Result<impl Iterator<Item = &str>> {
        let plain = |part: &str| {
            !matches!(part, "" | "." | "..")
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        };
        if self.0.split('/').all(plain) {
            Ok(self.0.split('/'))
        } else {
            Err(Error::Invalid(format!("ref name {:?}", self.0)))
        }
    }
}

/// A content-addressed chunk store with compare-and-set refs.
///
/// Writers put a chunk only after every chunk it references, so the presence of a chunk implies
/// the presence of everything reachable from it.
#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
pub trait Store: MaybeSend {
    async fn has(&self, hashes: &[Hash]) -> Result<Vec<bool>>;
    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> Result<Bytes>;
    async fn put(&self, hash: Hash, bytes: Bytes) -> Result<()>;
    async fn refs(&self) -> Result<Vec<(RefName, Hash)>>;
    async fn cas_ref(&self, name: &RefName, old: Option<Hash>, new: Hash) -> Result<bool>;

    /// A token that changes whenever a ref does and costs less to read than the refs, or `None`
    /// if the store keeps none. A writer that does not keep it can move a ref without changing it.
    async fn version(&self) -> Result<Option<String>> {
        Ok(None)
    }

    /// Remove chunks; a hash the store lacks is skipped.
    async fn delete(&self, hashes: &[Hash]) -> Result<()>;

    /// Which of the data chunks a blob node lists the store holds. A store that keeps data chunks
    /// together may answer `false` for one it holds but cannot place.
    async fn has_children(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        self.has(hashes).await
    }

    /// Put a blob node whose children are data chunks, after `missing`: the children
    /// `has_children` answered `false` for.
    async fn put_node(&self, hash: Hash, bytes: Bytes, missing: Vec<(Hash, Bytes)>) -> Result<()> {
        for (child, chunk) in missing {
            self.put(child, chunk).await?;
        }
        self.put(hash, bytes).await
    }

    /// A data chunk listed by the blob node `parent`.
    async fn get_child(
        &self,
        parent: Hash,
        hash: Hash,
        range: Option<Range<u64>>,
    ) -> Result<Bytes> {
        let _ = parent;
        self.get(hash, range).await
    }

    /// Data chunks listed by the blob node `parent`, in the order of `hashes`.
    async fn get_children(&self, parent: Hash, hashes: &[Hash]) -> Result<Vec<Bytes>> {
        stream::iter(hashes.iter().copied())
            .map(|hash| self.get_child(parent, hash, None))
            .buffered(CONCURRENT_CHUNKS)
            .try_collect()
            .await
    }
}

pub async fn get_ref<S: Store>(store: &S, name: &RefName) -> Result<Option<Hash>> {
    Ok(store
        .refs()
        .await?
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, h)| h))
}

pub async fn has_one<S: Store>(store: &S, hash: Hash) -> Result<bool> {
    Ok(store.has(&[hash]).await?[0])
}

pub async fn get_verified<S: Store>(store: &S, hash: Hash) -> Result<Bytes> {
    let bytes = store.get(hash, None).await?;
    if Hash::of(&bytes) != hash {
        return Err(Error::Corrupt(hash));
    }
    Ok(bytes)
}

pub async fn put_obj<S: Store, T: Serialize>(store: &S, value: &T) -> Result<Hash> {
    let bytes = postcard::to_allocvec(value)?;
    let hash = Hash::of(&bytes);
    store.put(hash, bytes.into()).await?;
    Ok(hash)
}

pub async fn get_obj<S: Store, T: DeserializeOwned>(store: &S, hash: Hash) -> Result<T> {
    Ok(postcard::from_bytes(&get_verified(store, hash).await?)?)
}

#[derive(Default)]
pub struct MemStore {
    chunks: Mutex<HashMap<Hash, Bytes>>,
    refs: Mutex<BTreeMap<RefName, Hash>>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.lock().unwrap().len()
    }

    pub fn total_bytes(&self) -> u64 {
        self.chunks
            .lock()
            .unwrap()
            .values()
            .map(|b| b.len() as u64)
            .sum()
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl Store for MemStore {
    async fn has(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        let chunks = self.chunks.lock().unwrap();
        Ok(hashes.iter().map(|h| chunks.contains_key(h)).collect())
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> Result<Bytes> {
        let chunks = self.chunks.lock().unwrap();
        let bytes = chunks.get(&hash).ok_or(Error::NotFound(hash))?;
        Ok(match range {
            Some(r) => bytes.slice(r.start as usize..(r.end as usize).min(bytes.len())),
            None => bytes.clone(),
        })
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> Result<()> {
        self.chunks.lock().unwrap().entry(hash).or_insert(bytes);
        Ok(())
    }

    async fn refs(&self) -> Result<Vec<(RefName, Hash)>> {
        Ok(self
            .refs
            .lock()
            .unwrap()
            .iter()
            .map(|(n, h)| (n.clone(), *h))
            .collect())
    }

    async fn cas_ref(&self, name: &RefName, old: Option<Hash>, new: Hash) -> Result<bool> {
        let mut refs = self.refs.lock().unwrap();
        if refs.get(name).copied() != old {
            return Ok(false);
        }
        refs.insert(name.clone(), new);
        Ok(true)
    }

    async fn delete(&self, hashes: &[Hash]) -> Result<()> {
        let mut chunks = self.chunks.lock().unwrap();
        for hash in hashes {
            chunks.remove(hash);
        }
        Ok(())
    }
}
