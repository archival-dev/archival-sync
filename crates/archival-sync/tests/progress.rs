mod common;

use archival_sync::{
    store::get_ref,
    sync::{copy_commit, sync_reporting, Direction, Progress},
    MemStore, RefName,
};
use common::*;
use std::sync::Mutex;

#[derive(Default)]
struct Heard {
    present: Mutex<Vec<String>>,
    copied: Mutex<u64>,
}

impl Progress for Heard {
    fn present(&self, direction: Direction, path: &str) {
        if direction == Direction::Out {
            self.present.lock().unwrap().push(path.into());
        }
    }

    fn copied(&self, direction: Direction, _path: &str, bytes: u64) {
        if direction == Direction::Out {
            *self.copied.lock().unwrap() += bytes;
        }
    }

    fn wants_present(&self, direction: Direction) -> bool {
        direction == Direction::Out
    }
}

#[test]
fn a_sync_reports_what_the_remote_already_had_and_what_it_sent() {
    run(async {
        let (local, remote) = (MemStore::new(), MemStore::new());
        let mut studio = Machine::new(&local, "studio", 1).await;
        studio
            .edit(&local, 1, "art/kick.wav", &bytes(1, 5000), None)
            .await;
        let first = get_ref(&local, &RefName::machine("studio"))
            .await
            .unwrap()
            .unwrap();
        copy_commit(&local, &remote, first).await.unwrap();
        studio
            .edit(&local, 2, "notes.txt", &bytes(2, 300), None)
            .await;

        let heard = Heard::default();
        sync_reporting(&local, &remote, &heard).await.unwrap();
        let present = heard.present.into_inner().unwrap();
        for path in ["art", "notes.txt", ""] {
            assert!(present.iter().any(|p| p == path), "{path} in {present:?}");
        }
        assert_eq!(heard.copied.into_inner().unwrap(), 300);
    });
}
