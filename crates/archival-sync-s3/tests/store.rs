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
