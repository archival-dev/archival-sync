//! History index stored beside the data: sessions, per-path revisions and heads. It is a pure
//! function of the set of authored commits, so it can be rebuilt and compared by hash.

use crate::{
    blob,
    commit::{rev_id, Change, Commit, CommitKind, RevId, SessionId},
    map,
    store::{get_obj, put_obj},
    tree, Entry, Hash, Hlc, Result, Store,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Index {
    /// path -> `Head`
    pub heads: Hash,
    /// path, 0x00, hlc, rev -> `RevRecord`
    pub revs: Hash,
    /// session -> `SessionRecord`
    pub sessions: Hash,
    /// session, hlc, rev -> key into `revs`
    pub session_revs: Hash,
    /// machine -> `Merged`
    pub merged: Hash,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Head {
    pub rev: RevId,
    pub hlc: Hlc,
    pub commit: Hash,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RevRecord {
    pub rev: RevId,
    pub path: String,
    pub base: Option<RevId>,
    pub source: Option<RevId>,
    pub commit: Hash,
    pub entry: Option<Entry>,
    pub machine: String,
    pub user: String,
    pub session: SessionId,
    pub hlc: Hlc,
    pub kind: CommitKind,
    pub detached: bool,
    pub new_bytes: u64,
}

impl RevRecord {
    pub fn new(commit_hash: Hash, commit: &Commit, change: &Change) -> Self {
        RevRecord {
            rev: rev_id(commit_hash, &change.path),
            path: change.path.clone(),
            base: change.base,
            source: change.source,
            commit: commit_hash,
            entry: change.entry.clone(),
            machine: commit.machine.clone(),
            user: commit.user.clone(),
            session: commit.session,
            hlc: commit.hlc,
            kind: commit.kind,
            detached: change.detached,
            new_bytes: change.new_bytes,
        }
    }

    fn order(&self) -> (Hlc, Hash) {
        (self.hlc, self.commit)
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub machine: String,
    pub user: String,
    pub first: Hlc,
    pub last: Hlc,
    pub changes: u32,
    pub new_bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Merged {
    pub commit: Hash,
    pub hlc: Hlc,
}

fn enc<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("index records serialize")
}

pub(crate) fn dec<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    Ok(postcard::from_bytes(bytes)?)
}

fn rev_key(path: &str, hlc: Hlc, rev: RevId) -> Vec<u8> {
    let mut key = path.as_bytes().to_vec();
    key.push(0);
    key.extend_from_slice(&hlc.to_bytes());
    key.extend_from_slice(rev.as_bytes());
    key
}

/// Revisions of one file in the `revs` map at `revs`, oldest first.
pub(crate) async fn revisions_in<S: Store>(
    store: &S,
    revs: Hash,
    path: &str,
) -> Result<Vec<RevRecord>> {
    let mut prefix = path.as_bytes().to_vec();
    prefix.push(0);
    scan(store, revs, &prefix).await
}

/// The path a key into `revs` is for.
pub(crate) fn rev_key_path(key: &[u8]) -> Option<&str> {
    let end = key.iter().position(|b| *b == 0)?;
    std::str::from_utf8(&key[..end]).ok()
}

async fn scan<S: Store>(store: &S, revs: Hash, prefix: &[u8]) -> Result<Vec<RevRecord>> {
    map::prefix(store, revs, prefix)
        .await?
        .iter()
        .map(|(_, v)| dec(v))
        .collect()
}

fn session_key(session: SessionId) -> Vec<u8> {
    session.0.to_be_bytes().to_vec()
}

impl Index {
    pub async fn empty<S: Store>(store: &S) -> Result<Index> {
        let empty = map::empty(store).await?;
        Ok(Index {
            heads: empty,
            revs: empty,
            sessions: empty,
            session_revs: empty,
            merged: empty,
        })
    }

    pub async fn of_commit<S: Store>(store: &S, commit: &Commit) -> Result<Index> {
        match commit.index {
            Some(hash) => get_obj(store, hash).await,
            None => Index::empty(store).await,
        }
    }

    pub async fn head<S: Store>(&self, store: &S, path: &str) -> Result<Option<Head>> {
        map::get(store, self.heads, path.as_bytes())
            .await?
            .map(|b| dec(&b))
            .transpose()
    }

    /// Revisions of one file, oldest first.
    pub async fn revisions<S: Store>(&self, store: &S, path: &str) -> Result<Vec<RevRecord>> {
        revisions_in(store, self.revs, path).await
    }

    /// Revisions of every file under a folder (`""` for the root), ordered by path then time.
    pub async fn revisions_under<S: Store>(
        &self,
        store: &S,
        folder: &str,
    ) -> Result<Vec<RevRecord>> {
        let folder = folder.trim_matches('/');
        let prefix = if folder.is_empty() {
            Vec::new()
        } else {
            format!("{folder}/").into_bytes()
        };
        self.scan(store, &prefix).await
    }

    async fn scan<S: Store>(&self, store: &S, prefix: &[u8]) -> Result<Vec<RevRecord>> {
        scan(store, self.revs, prefix).await
    }

    pub async fn revision<S: Store>(
        &self,
        store: &S,
        path: &str,
        rev: RevId,
    ) -> Result<Option<RevRecord>> {
        Ok(self
            .revisions(store, path)
            .await?
            .into_iter()
            .find(|r| r.rev == rev))
    }

    /// Sessions, oldest first.
    pub async fn sessions<S: Store>(&self, store: &S) -> Result<Vec<(SessionId, SessionRecord)>> {
        map::entries(store, self.sessions)
            .await?
            .iter()
            .map(|(k, v)| {
                let id = u128::from_be_bytes(
                    k.as_slice()
                        .try_into()
                        .map_err(|_| crate::Error::Invalid("session key".into()))?,
                );
                Ok((SessionId(id), dec(v)?))
            })
            .collect()
    }

    /// Revisions authored in one session, oldest first.
    pub async fn session_changes<S: Store>(
        &self,
        store: &S,
        session: SessionId,
    ) -> Result<Vec<RevRecord>> {
        let keys = map::prefix(store, self.session_revs, &session_key(session)).await?;
        self.records(store, keys).await
    }

    /// The `n` newest revisions authored in one session, oldest first.
    pub async fn latest_session_changes<S: Store>(
        &self,
        store: &S,
        session: SessionId,
        n: usize,
    ) -> Result<Vec<RevRecord>> {
        let keys = map::last(store, self.session_revs, &session_key(session), n).await?;
        self.records(store, keys).await
    }

    async fn records<S: Store>(
        &self,
        store: &S,
        keys: Vec<(map::Key, map::Value)>,
    ) -> Result<Vec<RevRecord>> {
        let mut out = Vec::with_capacity(keys.len());
        for (_, rev_key) in keys {
            if let Some(bytes) = map::get(store, self.revs, &rev_key).await? {
                out.push(dec(&bytes)?);
            }
        }
        Ok(out)
    }

    pub async fn merged<S: Store>(&self, store: &S, machine: &str) -> Result<Option<Merged>> {
        map::get(store, self.merged, machine.as_bytes())
            .await?
            .map(|b| dec(&b))
            .transpose()
    }

    /// Bytes `range` of a file revision.
    pub async fn read<S: Store>(
        &self,
        store: &S,
        path: &str,
        rev: RevId,
        range: Range<u64>,
    ) -> Result<Vec<u8>> {
        match self.revision(store, path, rev).await?.and_then(|r| r.entry) {
            Some(Entry::File { blob, .. }) => blob::read(store, &blob, range).await,
            _ => Err(crate::Error::Invalid(format!(
                "revision {rev} of {path} has no content"
            ))),
        }
    }
}

/// Buffered edits to an index and the main tree it describes.
pub(crate) struct IndexState<'s, S> {
    store: &'s S,
    base: Index,
    tree: Hash,
    heads: map::Edits,
    revs: map::Edits,
    sessions: map::Edits,
    session_revs: map::Edits,
    merged: map::Edits,
    tree_changes: BTreeMap<String, Option<Entry>>,
}

impl<'s, S: Store> IndexState<'s, S> {
    pub async fn open(store: &'s S, main: Option<&Commit>) -> Result<Self> {
        let (base, tree) = match main {
            Some(commit) => (Index::of_commit(store, commit).await?, commit.tree),
            None => (Index::empty(store).await?, tree::empty(store).await?),
        };
        Ok(IndexState {
            store,
            base,
            tree,
            heads: map::Edits::new(),
            revs: map::Edits::new(),
            sessions: map::Edits::new(),
            session_revs: map::Edits::new(),
            merged: map::Edits::new(),
            tree_changes: BTreeMap::new(),
        })
    }

    async fn lookup<T: DeserializeOwned>(
        &self,
        edits: &map::Edits,
        root: Hash,
        key: &[u8],
    ) -> Result<Option<T>> {
        let bytes = match edits.get(key) {
            Some(buffered) => buffered.clone(),
            None => map::get(self.store, root, key).await?,
        };
        bytes.map(|b| dec(&b)).transpose()
    }

    pub async fn head(&self, path: &str) -> Result<Option<Head>> {
        self.lookup(&self.heads, self.base.heads, path.as_bytes())
            .await
    }

    /// Record a revision. The head of its path becomes the latest non-detached revision.
    pub async fn apply_rev(&mut self, rec: RevRecord) -> Result<()> {
        let key = rev_key(&rec.path, rec.hlc, rec.rev);
        if self
            .lookup::<RevRecord>(&self.revs, self.base.revs, &key)
            .await?
            .is_some()
        {
            return Ok(());
        }

        let session_key = session_key(rec.session);
        let session = match self
            .lookup::<SessionRecord>(&self.sessions, self.base.sessions, &session_key)
            .await?
        {
            Some(mut s) => {
                s.first = s.first.min(rec.hlc);
                s.last = s.last.max(rec.hlc);
                s.changes += 1;
                s.new_bytes += rec.new_bytes;
                s
            }
            None => SessionRecord {
                machine: rec.machine.clone(),
                user: rec.user.clone(),
                first: rec.hlc,
                last: rec.hlc,
                changes: 1,
                new_bytes: rec.new_bytes,
            },
        };
        self.sessions
            .insert(session_key.clone(), Some(enc(&session)));

        let mut session_rev_key = session_key;
        session_rev_key.extend_from_slice(&rec.hlc.to_bytes());
        session_rev_key.extend_from_slice(rec.rev.as_bytes());
        self.session_revs.insert(session_rev_key, Some(key.clone()));

        if !rec.detached {
            let wins = match self.head(&rec.path).await? {
                Some(head) => rec.order() > (head.hlc, head.commit),
                None => true,
            };
            if wins {
                let head = Head {
                    rev: rec.rev,
                    hlc: rec.hlc,
                    commit: rec.commit,
                };
                self.heads
                    .insert(rec.path.as_bytes().to_vec(), Some(enc(&head)));
                self.tree_changes
                    .insert(rec.path.clone(), rec.entry.clone());
            }
        }
        self.revs.insert(key, Some(enc(&rec)));
        Ok(())
    }

    pub async fn merged(&self, machine: &str) -> Result<Option<Merged>> {
        self.lookup(&self.merged, self.base.merged, machine.as_bytes())
            .await
    }

    pub async fn set_merged(&mut self, machine: &str, merged: Merged) -> Result<()> {
        if self
            .merged(machine)
            .await?
            .is_none_or(|c| merged.hlc > c.hlc)
        {
            self.merged
                .insert(machine.as_bytes().to_vec(), Some(enc(&merged)));
        }
        Ok(())
    }

    /// Write the tree and index, returning `(tree, index)`.
    pub async fn finish(self) -> Result<(Hash, Hash)> {
        let store = self.store;
        let tree = tree::apply(store, self.tree, self.tree_changes.into_iter().collect()).await?;
        let index = Index {
            heads: map::update(store, self.base.heads, self.heads).await?,
            revs: map::update(store, self.base.revs, self.revs).await?,
            sessions: map::update(store, self.base.sessions, self.sessions).await?,
            session_revs: map::update(store, self.base.session_revs, self.session_revs).await?,
            merged: map::update(store, self.base.merged, self.merged).await?,
        };
        Ok((tree, put_obj(store, &index).await?))
    }
}
