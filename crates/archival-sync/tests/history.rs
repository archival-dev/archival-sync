mod common;

use archival_sync::{
    graph::{graph, History, MemNodes},
    merge, purge,
    purge::Purges,
    Hash, MemStore, RevId,
};
use common::{main, run, Machine};
use std::collections::BTreeSet;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const PATHS: [&str; 9] = [
    "a.txt",
    "song/mix.wav",
    "song/stems/drums.wav",
    "song/stems/bass.wav",
    "song/notes.txt",
    "art/cover.png",
    "art/old/cover.png",
    "art/old/back.png",
    "readme",
];

/// Every folder and file the graphs are drawn for.
fn graphed(paths: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::from([String::new(), "nowhere".to_string()]);
    for path in paths {
        out.insert(path.clone());
        for (at, _) in path.match_indices('/') {
            out.insert(path[..at].to_string());
        }
    }
    out
}

async fn same_graphs(
    store: &MemStore,
    main_hash: Hash,
    paths: &BTreeSet<String>,
    kept: &History<MemNodes>,
) {
    let purges = Purges::load(store).await.unwrap();
    let fresh = History::new(MemNodes::default());
    for path in graphed(paths) {
        for hide in [true, false] {
            let scanned = graph(store, main_hash, &path, &purges, hide).await.unwrap();
            let followed = (kept.graph(store, main_hash, &path, &purges, hide))
                .await
                .unwrap();
            assert_eq!(followed, scanned, "kept graph of {path:?}, hide {hide}");
            let counted = (fresh.graph(store, main_hash, &path, &purges, hide))
                .await
                .unwrap();
            assert_eq!(counted, scanned, "fresh graph of {path:?}, hide {hide}");
        }
    }
}

#[test]
fn kept_graphs_match_graphs_drawn_from_every_revision() {
    run(async {
        for seed in 1..=6u64 {
            follow_one_history(seed).await;
        }
    });
}

async fn follow_one_history(seed: u64) {
    let store = MemStore::new();
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut machines = [
        Machine::new(&store, "a", 1).await,
        Machine::new(&store, "b", 2).await,
        Machine::new(&store, "c", 3).await,
    ];
    let kept = History::new(MemNodes::default());
    let mut paths = BTreeSet::new();
    let mut seen: Vec<(String, RevId)> = Vec::new();
    let mut mains: Vec<Hash> = Vec::new();
    let mut purged = false;
    let mut ms = 10;
    for step in 0..40 {
        ms += 10;
        let machine = random.below(machines.len());
        let path = PATHS[random.below(PATHS.len())];
        let main_now = mains.last().copied();
        let head = match main_now {
            Some(_) => {
                let (_, _, index) = main(&store).await;
                index.head(&store, path).await.unwrap().map(|h| h.rev)
            }
            None => None,
        };
        let stale = (seen.iter().filter(|(p, _)| p == path))
            .nth(random.below(3))
            .map(|(_, rev)| *rev);
        let content = format!("{seed}-{step}");
        let rev = match random.below(10) {
            0 if head.is_some() => machines[machine].delete(&store, ms, path, head).await,
            1 => {
                (machines[machine])
                    .edit_detached(&store, ms, path, content.as_bytes(), stale.or(head))
                    .await
            }
            2 | 3 => {
                (machines[machine])
                    .edit(&store, ms, path, content.as_bytes(), stale.or(head))
                    .await
            }
            _ => {
                (machines[machine])
                    .edit(&store, ms, path, content.as_bytes(), head)
                    .await
            }
        };
        seen.push((path.to_string(), rev));
        paths.insert(path.to_string());
        if random.below(3) > 0 {
            continue;
        }

        let Some(mut main_hash) = merge::merge_settled(&store).await.unwrap() else {
            continue;
        };
        let author = machines[machine].author(ms + 5);
        match random.below(8) {
            0 => {
                let (file, rev) = seen[random.below(seen.len())].clone();
                if let Ok(reset) = merge::reset(&store, &author, &file, rev).await {
                    main_hash = reset;
                }
            }
            1 => {
                let (file, rev) = seen[random.below(seen.len())].clone();
                if let Ok(promoted) = merge::promote(&store, &author, &file, rev).await {
                    main_hash = promoted;
                }
            }
            2 if !mains.is_empty() => {
                let source = mains[random.below(mains.len())];
                let folder = ["song", "art", "art/old"][random.below(3)];
                if let Ok(reset) = merge::reset_tree(&store, &author, folder, source).await {
                    main_hash = reset;
                }
            }
            3 if !purged && step > 20 => {
                purged = true;
                purge::start(&store, &author, "song/stems/drums.wav")
                    .await
                    .unwrap();
                main_hash = main(&store).await.0;
            }
            _ => {}
        }
        mains.push(main_hash);
        same_graphs(&store, main_hash, &paths, &kept).await;
    }

    let mut many = Machine::new(&store, "d", 4).await;
    for i in 0..600 {
        let path = format!("bulk/{}/take-{i:03}.wav", i % 7);
        many.edit(&store, ms + 1 + i, &path, b"take", None).await;
        paths.insert(path);
    }
    let main_hash = merge::merge_settled(&store).await.unwrap().unwrap();
    same_graphs(&store, main_hash, &paths, &kept).await;
}
