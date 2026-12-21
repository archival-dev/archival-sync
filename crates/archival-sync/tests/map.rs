mod common;

use archival_sync::{map, MemStore};
use common::run;
use proptest::prelude::*;
use std::collections::BTreeMap;

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

fn apply(model: &Model, edits: &map::Edits) -> Model {
    let mut out = model.clone();
    for (key, value) in edits {
        match value {
            Some(value) => out.insert(key.clone(), value.clone()),
            None => out.remove(key),
        };
    }
    out
}

fn key(i: u32) -> Vec<u8> {
    format!("key-{i:08}").into_bytes()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn update_matches_build(
        initial in prop::collection::btree_map(0u32..3000, any::<u16>(), 0..600),
        edits in prop::collection::btree_map(0u32..3000, prop::option::of(any::<u16>()), 1..200),
    ) {
        run(async {
            let store = MemStore::new();
            let model: Model = initial.iter().map(|(k, v)| (key(*k), v.to_le_bytes().to_vec())).collect();
            let edits: map::Edits = edits.iter().map(|(k, v)| (key(*k), v.map(|v| v.to_le_bytes().to_vec()))).collect();
            let expected = apply(&model, &edits);

            let root = map::build(&store, model.into_iter().collect()).await.unwrap();
            let updated = map::update(&store, root, edits).await.unwrap();
            let rebuilt = map::build(&store, expected.clone().into_iter().collect()).await.unwrap();

            prop_assert_eq!(updated, rebuilt);
            let entries: Model = map::entries(&store, updated).await.unwrap().into_iter().collect();
            prop_assert_eq!(entries, expected);
            Ok(())
        })?;
    }
}

#[test]
fn large_map_edits_are_local_and_canonical() {
    run(async {
        let store = MemStore::new();
        let mut model: Model = (0..40_000u32)
            .map(|i| (key(i * 3), i.to_le_bytes().to_vec()))
            .collect();
        let mut root = map::build(&store, model.clone().into_iter().collect())
            .await
            .unwrap();

        let before = store.chunk_count();
        let single: map::Edits = [(key(60_001), Some(b"new".to_vec()))].into();
        model = apply(&model, &single);
        root = map::update(&store, root, single).await.unwrap();
        assert!(
            store.chunk_count() - before <= 6,
            "one insert wrote {} chunks",
            store.chunk_count() - before
        );

        for round in 0..20u32 {
            let mut edits = map::Edits::new();
            for j in 0..50u32 {
                let k = (round * 7919 + j * 104_729) % 130_000;
                let value = if (round + j) % 3 == 0 {
                    None
                } else {
                    Some(vec![round as u8, j as u8])
                };
                edits.insert(key(k), value);
            }
            model = apply(&model, &edits);
            root = map::update(&store, root, edits).await.unwrap();
        }
        let fresh = MemStore::new();
        let rebuilt = map::build(&fresh, model.clone().into_iter().collect())
            .await
            .unwrap();
        assert_eq!(root, rebuilt);

        for probe in [key(0), key(60_001), key(119_997), key(5)] {
            assert_eq!(
                map::get(&store, root, &probe).await.unwrap(),
                model.get(&probe).cloned()
            );
        }
    });
}

#[test]
fn emptying_a_map_gives_the_empty_root() {
    run(async {
        let store = MemStore::new();
        let root = map::build(&store, (0..500u32).map(|i| (key(i), vec![1])).collect())
            .await
            .unwrap();
        let deletes: map::Edits = (0..500u32).map(|i| (key(i), None)).collect();
        assert_eq!(
            map::update(&store, root, deletes).await.unwrap(),
            map::empty_root()
        );
    });
}

#[test]
fn range_prefix_and_diff() {
    run(async {
        let store = MemStore::new();
        let mut model = Model::new();
        for dir in ["a", "ab", "b"] {
            for i in 0..700u32 {
                model.insert(format!("{dir}/{i:04}").into_bytes(), vec![0]);
            }
        }
        let root = map::build(&store, model.clone().into_iter().collect())
            .await
            .unwrap();

        let under_a = map::prefix(&store, root, b"a/").await.unwrap();
        assert_eq!(under_a.len(), 700);
        assert!(under_a.iter().all(|(k, _)| k.starts_with(b"a/")));

        for (dir, n) in [("a/", 5), ("ab/", 700), ("ab/", 900), ("b/", 1), ("c/", 3)] {
            let last = map::last(&store, root, dir.as_bytes(), n).await.unwrap();
            let under: Vec<_> = (model.iter())
                .filter(|(k, _)| k.starts_with(dir.as_bytes()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            assert_eq!(last, under[under.len().saturating_sub(n)..], "{dir} {n}");
        }

        let ranged = map::range(&store, root, b"ab/0100", Some(b"ab/0200"))
            .await
            .unwrap();
        let expected: Vec<_> = model
            .range(b"ab/0100".to_vec()..b"ab/0200".to_vec())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(ranged, expected);

        let edits: map::Edits = [
            (b"a/0003".to_vec(), None),
            (b"ab/0500".to_vec(), Some(vec![9])),
            (b"zz".to_vec(), Some(vec![1])),
        ]
        .into();
        let changed = map::update(&store, root, edits).await.unwrap();
        let diff = map::diff(&store, root, changed).await.unwrap();
        assert_eq!(
            diff,
            vec![
                (b"a/0003".to_vec(), Some(vec![0]), None),
                (b"ab/0500".to_vec(), Some(vec![0]), Some(vec![9])),
                (b"zz".to_vec(), None, Some(vec![1])),
            ]
        );
    });
}
