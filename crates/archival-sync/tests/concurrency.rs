mod common;

use archival_sync::{
    merge, sync::copy_commit, tree, Change, CommitKind, Hash, MemStore, RefName, Result, Store,
};
use bytes::Bytes;
use common::*;
use std::{
    future::poll_fn,
    ops::Range,
    sync::atomic::{AtomicUsize, Ordering},
    task::Poll,
};

/// A store whose writes each take a few turns, counting how many are under way at once.
#[derive(Default)]
struct Slow {
    inner: MemStore,
    writing: AtomicUsize,
    most: AtomicUsize,
}

impl Slow {
    async fn write(&self, put: impl std::future::Future<Output = Result<()>>) -> Result<()> {
        let now = self.writing.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        for _ in 0..3 {
            let mut waited = false;
            poll_fn(|cx| {
                if std::mem::replace(&mut waited, true) {
                    Poll::Ready(())
                } else {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            })
            .await;
        }
        let done = put.await;
        self.writing.fetch_sub(1, Ordering::SeqCst);
        done
    }
}

#[async_trait::async_trait]
impl Store for Slow {
    async fn has(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        self.inner.has(hashes).await
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> Result<Bytes> {
        self.inner.get(hash, range).await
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

    async fn delete(&self, hashes: &[Hash]) -> Result<()> {
        self.inner.delete(hashes).await
    }

    async fn put_node(&self, hash: Hash, bytes: Bytes, missing: Vec<(Hash, Bytes)>) -> Result<()> {
        self.write(self.inner.put_node(hash, bytes, missing)).await
    }
}

#[test]
fn files_and_the_parts_of_a_large_one_are_sent_several_at_once() {
    run(async {
        let local = MemStore::new();
        let machine = Machine::new(&local, "studio", 1).await;
        let mut entries = Vec::new();
        let mut changes = Vec::new();
        let mut written = vec![("take.wav".to_string(), bytes(99, 40_000_000))];
        written.extend((0..40).map(|i| (format!("stems/{i}.wav"), bytes(i, 300_000))));
        for (path, content) in &written {
            let entry = Some(file(&local, content).await);
            entries.push((path.clone(), entry.clone()));
            changes.push(Change {
                path: path.clone(),
                base: None,
                source: None,
                entry,
                detached: false,
                new_bytes: content.len() as u64,
            });
        }
        let root = tree::apply(&local, machine.tree, entries).await.unwrap();
        let head = merge::commit(&local, &machine.author(1), CommitKind::Edit, root, changes)
            .await
            .unwrap();

        let remote = Slow::default();
        copy_commit(&local, &remote, head).await.unwrap();

        let most = remote.most.load(Ordering::SeqCst);
        assert!((2..=16).contains(&most), "{most} blob nodes sent at once");
        for (path, sent) in &written {
            assert_eq!(
                content(&remote.inner, root, path).await.as_ref(),
                Some(sent)
            );
        }
    });
}
