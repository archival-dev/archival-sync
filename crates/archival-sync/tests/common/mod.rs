#![allow(dead_code)]

use archival_sync::{
    blob,
    commit::rev_id,
    index::Index,
    merge::{self, Author},
    store::get_ref,
    tree, Change, Commit, CommitKind, Entry, Hash, Hlc, MemStore, RefName, RevId, SessionId,
};
use std::future::Future;

pub fn run<F: Future>(future: F) -> F::Output {
    futures::executor::block_on(future)
}

pub fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(len);
    out
}

pub async fn file(store: &MemStore, content: &[u8]) -> Entry {
    let (blob, _) = blob::write(store, content).await.unwrap();
    Entry::File { blob, mode: 0o644 }
}

pub struct Machine {
    pub id: String,
    pub session: SessionId,
    pub tree: Hash,
}

impl Machine {
    pub async fn new(store: &MemStore, id: &str, session: u128) -> Machine {
        Machine {
            id: id.into(),
            session: SessionId(session),
            tree: tree::empty(store).await.unwrap(),
        }
    }

    pub fn author(&self, ms: u64) -> Author {
        Author {
            machine: self.id.clone(),
            user: format!("user-{}", self.id),
            session: self.session,
            hlc: Hlc::new(ms),
        }
    }

    async fn change(
        &mut self,
        store: &MemStore,
        ms: u64,
        path: &str,
        content: Option<&[u8]>,
        base: Option<RevId>,
        detached: bool,
    ) -> RevId {
        let entry = match content {
            Some(content) => Some(file(store, content).await),
            None => None,
        };
        self.tree = tree::apply(store, self.tree, vec![(path.to_string(), entry.clone())])
            .await
            .unwrap();
        let change = Change {
            path: path.into(),
            base,
            source: None,
            entry,
            detached,
            new_bytes: content.map_or(0, |c| c.len() as u64),
        };
        let commit = merge::commit(
            store,
            &self.author(ms),
            CommitKind::Edit,
            self.tree,
            vec![change],
        )
        .await
        .unwrap();
        rev_id(commit, path)
    }

    pub async fn edit(
        &mut self,
        store: &MemStore,
        ms: u64,
        path: &str,
        content: &[u8],
        base: Option<RevId>,
    ) -> RevId {
        self.change(store, ms, path, Some(content), base, false)
            .await
    }

    pub async fn delete(
        &mut self,
        store: &MemStore,
        ms: u64,
        path: &str,
        base: Option<RevId>,
    ) -> RevId {
        self.change(store, ms, path, None, base, false).await
    }

    pub async fn edit_detached(
        &mut self,
        store: &MemStore,
        ms: u64,
        path: &str,
        content: &[u8],
        base: Option<RevId>,
    ) -> RevId {
        self.change(store, ms, path, Some(content), base, true)
            .await
    }
}

pub async fn main(store: &MemStore) -> (Hash, Commit, Index) {
    let hash = get_ref(store, &RefName::main())
        .await
        .unwrap()
        .expect("main exists");
    let commit = Commit::load(store, hash).await.unwrap();
    let index = Index::of_commit(store, &commit).await.unwrap();
    (hash, commit, index)
}

pub async fn content(store: &MemStore, tree_root: Hash, path: &str) -> Option<Vec<u8>> {
    match tree::get(store, tree_root, path).await.unwrap() {
        Some(Entry::File { blob, .. }) => {
            Some(blob::read(store, &blob, 0..blob.size).await.unwrap())
        }
        _ => None,
    }
}
