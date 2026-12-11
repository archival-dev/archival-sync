//! Fixed inputs must hash to the same values on every platform and in every release: these
//! hashes are the storage format.

mod common;

use archival_sync::{blob, map, merge, MemStore};
use common::{bytes, run, Machine};

#[test]
fn format_is_stable() {
    run(async {
        let store = MemStore::new();

        let entries = (0..5000u32)
            .map(|i| (format!("k{i:05}").into_bytes(), i.to_be_bytes().to_vec()))
            .collect();
        let map_root = map::build(&store, entries).await.unwrap();

        let (blob, _) = blob::write(&store, bytes(1, 20_000_000).as_slice())
            .await
            .unwrap();

        let mut a = Machine::new(&store, "a", 1).await;
        let mut b = Machine::new(&store, "b", 2).await;
        let r = a.edit(&store, 10, "dir/file", b"one", None).await;
        b.edit(&store, 20, "dir/file", b"two", Some(r)).await;
        a.edit(&store, 30, "other", &bytes(2, 300_000), None).await;
        let main = merge::merge_settled(&store).await.unwrap().unwrap();

        let actual = [
            map_root.to_hex(),
            format!("{}:{}", blob.hash, blob.height),
            main.to_hex(),
        ];
        assert_eq!(actual, EXPECTED);
    });
}

const EXPECTED: [&str; 3] = [
    "3e23fdf5767d59315e9323c4a602bfd8329ccb029c82c4e2fae89cadf3dfdd61",
    "a699a3bb292492546cf77d14613e561cdeed0a3674aca1fa0dab9e7489bf1c21:2",
    "15ce2a590e178dac0ab6b696709f4808cb5ed194d9d86fa6875ba251c6148e43",
];
