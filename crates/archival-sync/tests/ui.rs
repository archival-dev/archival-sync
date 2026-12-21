mod common;

use archival_sync::{merge, ui, Hash, MemStore};
use common::{main, run, Machine};

#[test]
fn activity_listing_graph_and_reads() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let mut b = Machine::new(&store, "b", 2).await;
        let first = a.edit(&store, 10, "song/mix.wav", b"one", None).await;
        a.edit(&store, 20, "notes.txt", b"hello", None).await;
        merge::merge(&store).await.unwrap();
        let (old_main, _, _) = main(&store).await;
        let second = b
            .edit(&store, 30, "song/mix.wav", b"three", Some(first))
            .await;
        merge::merge(&store).await.unwrap();
        let (main, _, _) = main(&store).await;

        let heads = ui::heads(&store).await.unwrap();
        assert_eq!(heads.main, Some(main.to_hex()));
        assert_eq!(
            heads
                .machines
                .iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );

        let sessions = ui::activity(&store, main, 10, ui::Deleted::Hide)
            .await
            .unwrap();
        assert_eq!(
            sessions
                .iter()
                .map(|s| s.machine.as_str())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert_eq!((sessions[1].first_ms, sessions[1].last_ms), (10, 20));
        assert_eq!(
            sessions[1]
                .changes
                .iter()
                .map(|c| c.path.as_str())
                .collect::<Vec<_>>(),
            ["song/mix.wav", "notes.txt"]
        );
        assert_eq!(sessions[0].changes[0].rev, second.to_hex());
        assert_eq!(sessions[0].changes[0].size, Some(5));
        assert_eq!(
            ui::activity(&store, main, 1, ui::Deleted::Hide)
                .await
                .unwrap()
                .len(),
            1
        );

        let root = ui::list(&store, main, "", ui::Deleted::Hide).await.unwrap();
        assert_eq!(
            root.entries
                .iter()
                .map(|e| (e.name.as_str(), e.size))
                .collect::<Vec<_>>(),
            [("song", None), ("notes.txt", Some(5))]
        );
        let song = ui::list(&store, main, "/song/", ui::Deleted::Hide)
            .await
            .unwrap();
        assert_eq!(
            song.entries
                .iter()
                .map(|e| (e.path.as_str(), e.size))
                .collect::<Vec<_>>(),
            [("song/mix.wav", Some(5))]
        );
        assert!(ui::list(&store, main, "notes.txt", ui::Deleted::Hide)
            .await
            .is_err());

        let file = ui::graph(&store, main, "song/mix.wav", ui::Deleted::Hide)
            .await
            .unwrap();
        assert!(!file.folder);
        assert_eq!(
            file.nodes
                .iter()
                .map(|n| (n.id.clone(), n.head, n.size))
                .collect::<Vec<_>>(),
            [
                (second.to_hex(), true, Some(5)),
                (first.to_hex(), false, Some(3)),
            ]
        );
        let folder = ui::graph(&store, main, "", ui::Deleted::Hide)
            .await
            .unwrap();
        assert!(folder.folder);
        assert_eq!(folder.nodes.len(), 3);

        assert_eq!(
            ui::read(&store, main, "song/mix.wav", first, 0..3)
                .await
                .unwrap(),
            b"one"
        );
        assert_eq!(
            ui::read(&store, main, "song/mix.wav", second, 1..4)
                .await
                .unwrap(),
            b"hre"
        );
        assert_eq!(
            ui::read_at(&store, old_main, "song/mix.wav", 0..3)
                .await
                .unwrap(),
            b"one"
        );
        assert_eq!(
            ui::read_at(&store, main, "song/mix.wav", 0..5)
                .await
                .unwrap(),
            b"three"
        );
        assert!(ui::read(&store, main, "song/mix.wav", Hash::of(b"x"), 0..1)
            .await
            .is_err());

        let json = serde_json::to_value(&file.nodes[0]).unwrap();
        assert_eq!(json["timeMs"], 30);
        assert_eq!(json["kind"], "edit");
        assert_eq!(json["onMain"], true);
    });
}

#[test]
fn activity_reads_only_a_sessions_newest_changes() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let total = ui::SESSION_CHANGES as u64 + 7;
        for i in 0..total {
            a.edit(&store, 10 + i, &format!("take-{i:03}.wav"), b"x", None)
                .await;
        }
        merge::merge(&store).await.unwrap();
        let (main, _, _) = main(&store).await;

        let sessions = ui::activity(&store, main, 10, ui::Deleted::Hide)
            .await
            .unwrap();
        let session = &sessions[0];
        assert_eq!(session.change_count, total as u32);
        assert_eq!(session.earlier, 7);
        let paths: Vec<_> = session.changes.iter().map(|c| c.path.as_str()).collect();
        let newest: Vec<_> = (7..total).map(|i| format!("take-{i:03}.wav")).collect();
        assert_eq!(paths, newest);
    });
}
