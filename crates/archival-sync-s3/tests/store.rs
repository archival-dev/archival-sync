//! Runs against the bucket named by `ARCHIVAL_SYNC_S3_ENDPOINT`, `ARCHIVAL_SYNC_S3_ACCESS_KEY` and
//! `ARCHIVAL_SYNC_S3_SECRET_KEY`; without them the tests pass without running.

use archival_sync::{Error, Hash, RefName, Store};
use archival_sync_s3::{S3Config, S3Store};
use bytes::Bytes;
use std::env;

async fn store() -> Option<S3Store> {
    let config = S3Config {
        endpoint: env::var("ARCHIVAL_SYNC_S3_ENDPOINT").ok()?,
        region: env::var("ARCHIVAL_SYNC_S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
        bucket: env::var("ARCHIVAL_SYNC_S3_BUCKET").unwrap_or_else(|_| "archival-sync-test".into()),
        prefix: format!("test-{}/", ulid::Ulid::generate()),
        access_key_id: env::var("ARCHIVAL_SYNC_S3_ACCESS_KEY").ok()?,
        secret_access_key: env::var("ARCHIVAL_SYNC_S3_SECRET_KEY").ok()?,
        session_token: env::var("ARCHIVAL_SYNC_S3_SESSION_TOKEN").ok(),
    };
    let store = S3Store::new(config).unwrap();
    if env::var("ARCHIVAL_SYNC_S3_CREATE_BUCKET").map_or(true, |v| v != "0") {
        store.create_bucket().await.unwrap();
    }
    Some(store)
}

fn chunk(seed: u8, len: usize) -> (Hash, Bytes) {
    let bytes: Bytes = (0..len)
        .map(|i| seed.wrapping_add((i % 251) as u8))
        .collect();
    (Hash::of(&bytes), bytes)
}

#[tokio::test]
async fn chunks_roundtrip_whole_and_by_range() {
    let Some(store) = store().await else { return };
    let (hash, bytes) = chunk(1, 100_000);
    let (missing, _) = chunk(2, 10);

    assert_eq!(store.has(&[hash, missing]).await.unwrap(), [false, false]);
    store.put(hash, bytes.clone()).await.unwrap();
    store.put(hash, bytes.clone()).await.unwrap();
    assert_eq!(store.has(&[hash, missing]).await.unwrap(), [true, false]);

    assert_eq!(store.get(hash, None).await.unwrap(), bytes);
    assert_eq!(store.get(hash, Some(10..20)).await.unwrap(), bytes[10..20]);
    assert_eq!(
        store.get(hash, Some(99_990..100_000)).await.unwrap(),
        bytes[99_990..]
    );
    assert_eq!(
        store.get(hash, Some(99_990..200_000)).await.unwrap(),
        bytes[99_990..]
    );
    assert!(store.get(hash, Some(5..5)).await.unwrap().is_empty());
    assert!(store
        .get(hash, Some(100_000..100_010))
        .await
        .unwrap()
        .is_empty());
    assert!(matches!(store.get(missing, None).await, Err(Error::NotFound(h)) if h == missing));
}

#[tokio::test]
async fn refs_change_only_from_the_expected_value() {
    let Some(store) = store().await else { return };
    let (a, _) = chunk(1, 1);
    let (b, _) = chunk(2, 1);
    let (c, _) = chunk(3, 1);
    let main = RefName("main".into());
    let machine = RefName("machines/laptop".into());

    assert!(store.refs().await.unwrap().is_empty());
    assert_eq!(store.version().await.unwrap(), None);
    assert!(!store.cas_ref(&main, Some(a), b).await.unwrap());
    assert_eq!(store.version().await.unwrap(), None);
    assert!(store.cas_ref(&main, None, a).await.unwrap());
    let first = store.version().await.unwrap();
    assert!(first.is_some());
    assert!(!store.cas_ref(&main, None, b).await.unwrap());
    assert!(!store.cas_ref(&main, Some(b), c).await.unwrap());
    assert_eq!(store.version().await.unwrap(), first);
    assert!(store.cas_ref(&main, Some(a), b).await.unwrap());
    let second = store.version().await.unwrap();
    assert_ne!(second, first);
    assert!(store.cas_ref(&machine, None, c).await.unwrap());
    assert_ne!(store.version().await.unwrap(), second);
    assert_eq!(store.refs().await.unwrap(), [(machine, c), (main, b)]);
    assert!(store
        .cas_ref(&RefName("../main".into()), None, a)
        .await
        .is_err());
}

#[tokio::test]
async fn one_of_many_racing_writers_wins_each_round() {
    let Some(store) = store().await else { return };
    let name = RefName("main".into());
    let mut current = None;
    for round in 0..5u8 {
        let candidates: Vec<Hash> = (0..8u8).map(|i| chunk(round * 8 + i, 3).0).collect();
        let results = futures::future::join_all(
            candidates
                .iter()
                .map(|new| store.cas_ref(&name, current, *new)),
        )
        .await;
        let winners: Vec<Hash> = candidates
            .iter()
            .zip(results)
            .filter(|(_, won)| *won.as_ref().unwrap())
            .map(|(hash, _)| *hash)
            .collect();
        assert_eq!(winners.len(), 1, "round {round}");
        assert_eq!(store.refs().await.unwrap(), [(name.clone(), winners[0])]);
        current = Some(winners[0]);
    }
}

#[tokio::test]
async fn a_store_that_cannot_be_reached_says_it_is_offline() {
    let store = S3Store::new(S3Config {
        endpoint: "http://127.0.0.1:1".into(),
        region: "us-east-1".into(),
        bucket: "none".into(),
        prefix: String::new(),
        access_key_id: "none".into(),
        secret_access_key: "none".into(),
        session_token: None,
    })
    .unwrap();
    assert!(!store.offline());
    assert!(store.refs().await.is_err());
    assert!(store.offline());
}

mod packs {
    use super::store;
    use archival_sync::{
        blob,
        merge::{self, Author},
        store::get_ref,
        sync::sync,
        tree, BlobRef, Change, Commit, CommitKind, Entry, Hash, Hlc, MemStore, RefName, SessionId,
        Store,
    };
    use archival_sync_s3::{S3Config, S3Store};
    use std::env;

    fn bytes(seed: u64, len: usize) -> Vec<u8> {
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

    async fn edit(local: &MemStore, root: &mut Hash, ms: u64, content: &[u8]) -> BlobRef {
        let (blob, _) = blob::write(local, content).await.unwrap();
        let entry = Some(Entry::File { blob, mode: 0o644 });
        *root = tree::apply(local, *root, vec![("big.bin".into(), entry.clone())])
            .await
            .unwrap();
        let author = Author {
            machine: "a".into(),
            user: "u".into(),
            session: SessionId(1),
            hlc: Hlc::new(ms),
        };
        let change = Change {
            path: "big.bin".into(),
            base: None,
            source: None,
            entry,
            detached: false,
            new_bytes: content.len() as u64,
        };
        merge::commit(local, &author, CommitKind::Edit, *root, vec![change])
            .await
            .unwrap();
        blob
    }

    /// A second machine's view of the same prefix, knowing nothing of where chunks are.
    fn again(prefix: &str) -> S3Store {
        S3Store::new(S3Config {
            endpoint: env::var("ARCHIVAL_SYNC_S3_ENDPOINT").unwrap(),
            region: env::var("ARCHIVAL_SYNC_S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
            bucket: env::var("ARCHIVAL_SYNC_S3_BUCKET")
                .unwrap_or_else(|_| "archival-sync-test".into()),
            prefix: prefix.into(),
            access_key_id: env::var("ARCHIVAL_SYNC_S3_ACCESS_KEY").unwrap(),
            secret_access_key: env::var("ARCHIVAL_SYNC_S3_SECRET_KEY").unwrap(),
            session_token: env::var("ARCHIVAL_SYNC_S3_SESSION_TOKEN").ok(),
        })
        .unwrap()
    }

    async fn file<S: Store>(store: &S) -> BlobRef {
        let head = get_ref(store, &RefName::machine("a"))
            .await
            .unwrap()
            .unwrap();
        let root = Commit::load(store, head).await.unwrap().tree;
        match tree::get(store, root, "big.bin").await.unwrap() {
            Some(Entry::File { blob, .. }) => blob,
            other => panic!("{other:?}"),
        }
    }

    /// Every index node and data chunk of `blob`.
    async fn nodes(store: &MemStore, blob: &BlobRef) -> Vec<Hash> {
        let mut out = vec![blob.hash];
        let mut level = vec![blob.hash];
        for _ in 0..blob.height {
            let mut next = Vec::new();
            for node in level {
                let bytes = store.get(node, None).await.unwrap();
                next.extend(blob::children(&bytes).unwrap().into_iter().map(|(h, _)| h));
            }
            out.extend(&next);
            level = next;
        }
        out
    }

    #[tokio::test]
    async fn deleting_a_file_keeps_the_chunks_another_shares() {
        let Some(remote) = store().await else { return };
        let prefix = remote.prefix().to_string();
        remote.enable_packs().await.unwrap();
        let local = MemStore::new();
        let mut tree = tree::empty(&local).await.unwrap();

        let first = bytes(5, 6_000_000);
        let gone = edit(&local, &mut tree, 10, &first).await;
        sync(&local, &remote).await.unwrap();
        let stale = again(&prefix);
        assert_eq!(
            blob::read(&stale, &gone, 0..gone.size).await.unwrap(),
            first
        );

        let mut second = first.clone();
        let mut at = 0;
        for pair in blob::spans(&local, &gone, 0..gone.size)
            .await
            .unwrap()
            .chunks(2)
        {
            second[(at + pair[0].chunk_len / 2) as usize] ^= 0xff;
            at += pair.iter().map(|s| s.chunk_len).sum::<u64>();
        }
        let kept = edit(&local, &mut tree, 20, &second).await;
        sync(&local, &remote).await.unwrap();

        let keep: std::collections::HashSet<Hash> =
            nodes(&local, &kept).await.into_iter().collect();
        let all = nodes(&local, &gone).await;
        let doomed: Vec<Hash> = all.iter().copied().filter(|h| !keep.contains(h)).collect();
        assert!(doomed.len() > 10 && doomed.len() + 10 < all.len());
        remote.delete(&doomed).await.unwrap();
        remote.delete(&doomed).await.unwrap();

        let reader = again(&prefix);
        assert_eq!(
            blob::read(&reader, &kept, 0..kept.size).await.unwrap(),
            second
        );
        assert_eq!(
            blob::read(&stale, &kept, 0..kept.size).await.unwrap(),
            second
        );
        assert!(blob::read(&reader, &gone, 0..gone.size).await.is_err());

        edit(&local, &mut tree, 30, &first).await;
        assert!(sync(&local, &stale).await.is_err(), "its pack was deleted");
        sync(&local, &stale).await.unwrap();
        let reader = again(&prefix);
        assert_eq!(
            blob::read(&reader, &file(&reader).await, 0..gone.size)
                .await
                .unwrap(),
            first
        );
    }

    #[tokio::test]
    async fn an_upload_begun_without_packs_finishes_in_packs_and_reads_back() {
        let Some(remote) = store().await else { return };
        let prefix = remote.prefix().to_string();
        let local = MemStore::new();
        let mut root = tree::empty(&local).await.unwrap();
        let content = bytes(4, 30_000_000);
        let blob = edit(&local, &mut root, 10, &content).await;
        assert_eq!(blob.height, 2);

        let top = local.get(blob.hash, None).await.unwrap();
        let leaves = blob::children(&top).unwrap();
        let ((sent, _), (half, _)) = (leaves[0], leaves[1]);
        for (node, share) in [(sent, usize::MAX), (half, 2)] {
            let bytes = local.get(node, None).await.unwrap();
            let children = blob::children(&bytes).unwrap();
            let mut chunks = Vec::new();
            for (chunk, _) in children.iter().take(children.len().min(share)) {
                chunks.push((*chunk, local.get(*chunk, None).await.unwrap()));
            }
            if share == usize::MAX {
                remote.put_node(node, bytes, chunks).await.unwrap();
            } else {
                for (chunk, bytes) in chunks {
                    remote.put(chunk, bytes).await.unwrap();
                }
            }
        }

        remote.enable_packs().await.unwrap();
        sync(&local, &again(&prefix)).await.unwrap();

        let unsent = local.get(leaves[2].0, None).await.unwrap();
        let unsent: Vec<Hash> = blob::children(&unsent)
            .unwrap()
            .into_iter()
            .map(|(h, _)| h)
            .collect();
        assert!(
            remote.has(&unsent).await.unwrap().iter().all(|held| !held),
            "what was left to send went into packs"
        );
        let reader = again(&prefix);
        let found = file(&reader).await;
        assert_eq!(
            blob::read(&reader, &found, 0..found.size).await.unwrap(),
            content
        );
    }

    #[tokio::test]
    async fn a_file_is_packed_and_read_back() {
        let Some(remote) = store().await else { return };
        let prefix = remote.prefix().to_string();
        remote.enable_packs().await.unwrap();
        let local = MemStore::new();
        let mut root = tree::empty(&local).await.unwrap();

        let content = bytes(3, 6_000_000);
        let blob = edit(&local, &mut root, 10, &content).await;
        assert!(blob.height >= 1);
        sync(&local, &remote).await.unwrap();
        let chunks = blob::spans(&local, &blob, 0..blob.size).await.unwrap();
        let loose = remote
            .has(&chunks.iter().map(|s| s.hash).collect::<Vec<_>>())
            .await
            .unwrap();
        assert!(loose.iter().all(|held| !held), "data chunks are in packs");

        let reader = again(&prefix);
        let found = file(&reader).await;
        assert_eq!(found, blob);
        assert_eq!(
            blob::read(&reader, &found, 0..found.size).await.unwrap(),
            content
        );
        let reader = again(&prefix);
        assert_eq!(
            blob::read(&reader, &found, 1_234_567..1_300_000)
                .await
                .unwrap(),
            content[1_234_567..1_300_000]
        );

        let other = MemStore::new();
        sync(&other, &again(&prefix)).await.unwrap();
        assert_eq!(
            blob::read(&other, &file(&other).await, 0..blob.size)
                .await
                .unwrap(),
            content
        );

        let mut edited = content.clone();
        for span in chunks.iter().step_by(2) {
            let start: u64 = chunks
                .iter()
                .take_while(|s| s.hash != span.hash)
                .map(|s| s.chunk_len)
                .sum();
            edited[(start + span.chunk_len / 2) as usize] ^= 0xff;
        }
        let blob = edit(&local, &mut root, 20, &edited).await;
        sync(&local, &remote).await.unwrap();
        let reader = again(&prefix);
        assert_eq!(
            blob::read(&reader, &file(&reader).await, 0..blob.size)
                .await
                .unwrap(),
            edited
        );
        sync(&other, &again(&prefix)).await.unwrap();
        assert_eq!(
            blob::read(&other, &file(&other).await, 0..blob.size)
                .await
                .unwrap(),
            edited
        );
    }
}
