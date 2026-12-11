mod common;

use archival_sync::{blob, MemStore};
use common::{bytes, run};
use proptest::prelude::*;

#[test]
fn roundtrip_sizes() {
    run(async {
        let store = MemStore::new();
        for (seed, len) in [
            (1, 0usize),
            (2, 1),
            (3, 1000),
            (4, 100_000),
            (5, 5_000_000),
            (6, 40_000_000),
        ] {
            let data = bytes(seed, len);
            let (blob, stats) = blob::write(&store, data.as_slice()).await.unwrap();
            assert_eq!(blob.size, len as u64);
            assert_eq!(
                blob::read(&store, &blob, 0..blob.size).await.unwrap(),
                data,
                "len {len}"
            );
            let (again, restats) = blob::write(&store, data.as_slice()).await.unwrap();
            assert_eq!(again, blob);
            assert_eq!(restats.new_bytes, 0);
            assert_eq!(stats.new_bytes, len as u64);
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn range_reads(len in 0usize..3_000_000, a in 0u64..3_100_000, b in 0u64..3_100_000) {
        run(async {
            let store = MemStore::new();
            let data = bytes(len as u64, len);
            let (blob, _) = blob::write(&store, data.as_slice()).await.unwrap();
            let (start, end) = (a.min(b), a.max(b));
            let expected = &data[(start as usize).min(len)..(end as usize).min(len)];
            prop_assert_eq!(blob::read(&store, &blob, start..end).await.unwrap(), expected);
            Ok(())
        })?;
    }
}

async fn insert_one_byte(len: usize) {
    let store = MemStore::new();
    let mut data = bytes(42, len);
    let (original, _) = blob::write(&store, data.as_slice()).await.unwrap();
    let chunks_before = store.chunk_count();

    data.insert(len / 2, 0x5a);
    let (edited, stats) = blob::write(&store, data.as_slice()).await.unwrap();

    assert_ne!(original.hash, edited.hash);
    assert!(
        stats.new_chunks <= 3,
        "{} new data chunks",
        stats.new_chunks
    );
    assert!(
        stats.new_bytes <= 3 * blob::MAX_CHUNK as u64,
        "{} new bytes",
        stats.new_bytes
    );
    let new_chunks = store.chunk_count() - chunks_before;
    assert!(
        new_chunks <= 8,
        "{new_chunks} new chunks including index nodes"
    );
    assert_eq!(
        blob::read(&store, &edited, 0..edited.size).await.unwrap(),
        data
    );
}

#[test]
fn one_byte_insert_uploads_a_handful_of_chunks() {
    run(insert_one_byte(64 * 1024 * 1024));
}

#[test]
#[ignore = "1 GB; run with --release -- --ignored"]
fn one_byte_insert_in_1gb() {
    run(insert_one_byte(1024 * 1024 * 1024));
}
