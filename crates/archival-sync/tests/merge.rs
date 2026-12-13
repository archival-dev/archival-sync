mod common;

use archival_sync::{
    graph::graph,
    merge::{self, MergeOutcome},
    store::get_ref,
    sync::{copy_commit, sync},
    CommitKind, MemStore, RefName, SessionId, Store,
};
use common::{content, main, run, Machine};

fn assert_send<T: Send>(value: T) -> T {
    value
}

#[test]
fn futures_are_send() {
    let (a, b) = (MemStore::new(), MemStore::new());
    drop(assert_send(merge::merge(&a)));
    drop(assert_send(sync(&a, &b)));
}

#[test]
fn edits_reach_main_grouped_by_session() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let r1 = a.edit(&store, 10, "song/mix.wav", b"one", None).await;
        let r2 = a.edit(&store, 20, "song/mix.wav", b"two", Some(r1)).await;
        a.edit(&store, 30, "notes.txt", b"hello", None).await;

        assert!(matches!(
            merge::merge(&store).await.unwrap(),
            MergeOutcome::Merged(_)
        ));
        assert_eq!(merge::merge(&store).await.unwrap(), MergeOutcome::UpToDate);

        let (_, commit, index) = main(&store).await;
        assert_eq!(
            content(&store, commit.tree, "song/mix.wav").await.unwrap(),
            b"two"
        );
        assert_eq!(
            content(&store, commit.tree, "notes.txt").await.unwrap(),
            b"hello"
        );
        assert_eq!(
            index
                .head(&store, "song/mix.wav")
                .await
                .unwrap()
                .unwrap()
                .rev,
            r2
        );

        let sessions = index.sessions(&store).await.unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].0, SessionId(1));
        assert_eq!(sessions[0].1.changes, 3);
        assert_eq!(sessions[0].1.machine, "a");
        let changes = index.session_changes(&store, SessionId(1)).await.unwrap();
        assert_eq!(
            changes.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
            ["song/mix.wav", "song/mix.wav", "notes.txt"]
        );
    });
}

#[test]
fn later_session_wins_and_loser_is_promotable() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let mut b = Machine::new(&store, "b", 2).await;
        let base = a.edit(&store, 10, "f.bin", b"base", None).await;
        merge::merge(&store).await.unwrap();

        let from_a = a.edit(&store, 20, "f.bin", b"from a", Some(base)).await;
        let from_b = b.edit(&store, 30, "f.bin", b"from b", Some(base)).await;
        let main_hash = merge::merge_settled(&store).await.unwrap().unwrap();

        let (_, commit, _) = main(&store).await;
        assert_eq!(
            content(&store, commit.tree, "f.bin").await.unwrap(),
            b"from b"
        );

        let g = graph(&store, main_hash, "f.bin", &Default::default(), false)
            .await
            .unwrap();
        assert_eq!(g.lanes, ["main", "a"]);
        assert_eq!(
            g.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
            [from_b, from_a, base]
        );
        let (node_b, node_a, node_base) = (&g.nodes[0], &g.nodes[1], &g.nodes[2]);
        assert!(node_b.head && node_b.on_main && !node_b.tip && node_b.lane == 0);
        assert!(!node_a.head && !node_a.on_main && node_a.tip && node_a.lane == 1);
        assert!(node_base.on_main && !node_base.tip);
        assert_eq!(node_b.parents, [2]);
        assert_eq!(node_a.parents, [2]);

        let promoted = merge::promote(&store, &a.author(40), "f.bin", from_a)
            .await
            .unwrap();
        let (_, commit, index) = main(&store).await;
        assert_eq!(
            content(&store, commit.tree, "f.bin").await.unwrap(),
            b"from a"
        );
        let head = index.head(&store, "f.bin").await.unwrap().unwrap();
        let g = graph(&store, promoted, "f.bin", &Default::default(), false)
            .await
            .unwrap();
        assert_eq!(g.nodes.len(), 4);
        assert_eq!(g.nodes[0].id, head.rev);
        assert_eq!(g.nodes[0].kind, CommitKind::Promote);
        assert_eq!(g.nodes[0].parents, [1, 2]);
        assert!(g.nodes.iter().all(|n| !n.tip));
    });
}

#[test]
fn merge_is_the_same_on_every_peer_and_in_any_grouping() {
    run(async {
        let origin = MemStore::new();
        let mut a = Machine::new(&origin, "a", 1).await;
        let mut b = Machine::new(&origin, "b", 2).await;
        let r = a.edit(&origin, 10, "x", b"a1", None).await;
        b.edit(&origin, 15, "x", b"b1", None).await;
        a.edit(&origin, 20, "x", b"a2", Some(r)).await;
        b.edit(&origin, 25, "dir/y", b"b2", None).await;

        let (p, q) = (MemStore::new(), MemStore::new());
        for (name, head) in origin.refs().await.unwrap() {
            for peer in [&p, &q] {
                copy_commit(&origin, peer, head).await.unwrap();
                assert!(peer.cas_ref(&name, None, head).await.unwrap());
            }
        }
        let main_p = merge::merge_settled(&p).await.unwrap();
        let main_q = merge::merge_settled(&q).await.unwrap();
        assert!(main_p.is_some());
        assert_eq!(main_p, main_q);

        let stepwise = MemStore::new();
        for name in [RefName::machine("b"), RefName::machine("a")] {
            let head = get_ref(&origin, &name).await.unwrap().unwrap();
            copy_commit(&origin, &stepwise, head).await.unwrap();
            stepwise.cas_ref(&name, None, head).await.unwrap();
            merge::merge(&stepwise).await.unwrap();
        }
        let (_, all_at_once, _) = main(&p).await;
        let (_, one_by_one, _) = main(&stepwise).await;
        assert_eq!(all_at_once.tree, one_by_one.tree);
        assert_eq!(all_at_once.index, one_by_one.index);
        assert_eq!(content(&p, all_at_once.tree, "x").await.unwrap(), b"a2");
    });
}

#[test]
fn reset_adds_a_tip_and_keeps_history() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let r1 = a.edit(&store, 10, "f", b"v1", None).await;
        let r2 = a.edit(&store, 20, "f", b"v2", Some(r1)).await;
        let r3 = a.edit(&store, 30, "f", b"v3", Some(r2)).await;
        merge::merge(&store).await.unwrap();

        let web = Machine::new(&store, "web", 9).await;
        let main_hash = merge::reset(&store, &web.author(5), "f", r1).await.unwrap();

        let (_, commit, index) = main(&store).await;
        assert_eq!(content(&store, commit.tree, "f").await.unwrap(), b"v1");
        let g = graph(&store, main_hash, "f", &Default::default(), false)
            .await
            .unwrap();
        assert_eq!(g.nodes.len(), 4);
        assert_eq!(g.nodes[0].kind, CommitKind::Reset);
        assert!(g.nodes[0].head);
        assert_eq!(g.nodes[1].id, r3);
        assert_eq!(g.nodes[0].parents, [1, 3]);
        assert!(g.nodes.iter().all(|n| n.on_main && !n.tip));

        assert_eq!(index.read(&store, "f", r2, 0..2).await.unwrap(), b"v2");
        assert_eq!(index.read(&store, "f", r3, 1..2).await.unwrap(), b"3");
    });
}

#[test]
fn folder_reset_and_folder_graph() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let one = a.edit(&store, 10, "proj/one", b"1", None).await;
        let two = a.edit(&store, 20, "proj/sub/two", b"2", None).await;
        a.edit(&store, 25, "other", b"o", None).await;
        let snapshot = merge::merge_settled(&store).await.unwrap().unwrap();

        a.edit(&store, 30, "proj/one", b"1 changed", Some(one))
            .await;
        a.delete(&store, 40, "proj/sub/two", Some(two)).await;
        a.edit(&store, 50, "proj/three", b"3", None).await;
        merge::merge(&store).await.unwrap();

        let main_hash = merge::reset_tree(&store, &a.author(60), "proj", snapshot)
            .await
            .unwrap();
        let (_, commit, _) = main(&store).await;
        assert_eq!(
            content(&store, commit.tree, "proj/one").await.unwrap(),
            b"1"
        );
        assert_eq!(
            content(&store, commit.tree, "proj/sub/two").await.unwrap(),
            b"2"
        );
        assert_eq!(content(&store, commit.tree, "proj/three").await, None);
        assert_eq!(content(&store, commit.tree, "other").await.unwrap(), b"o");

        let g = graph(&store, main_hash, "proj", &Default::default(), false)
            .await
            .unwrap();
        assert_eq!(g.nodes.len(), 6);
        assert_eq!(g.nodes[0].kind, CommitKind::Reset);
        assert_eq!(g.nodes[0].paths, 3);
        assert!(g.nodes[0].head);
        let root = graph(&store, main_hash, "", &Default::default(), false)
            .await
            .unwrap();
        assert_eq!(root.nodes.len(), 7);
    });
}

#[test]
fn detached_edits_are_recorded_but_not_merged() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let r1 = a.edit(&store, 10, "f", b"v1", None).await;
        let r2 = a.edit(&store, 20, "f", b"v2", Some(r1)).await;
        let detached = a.edit_detached(&store, 30, "f", b"from v1", Some(r1)).await;
        let main_hash = merge::merge_settled(&store).await.unwrap().unwrap();

        let (_, commit, index) = main(&store).await;
        assert_eq!(content(&store, commit.tree, "f").await.unwrap(), b"v2");
        assert_eq!(index.head(&store, "f").await.unwrap().unwrap().rev, r2);
        let g = graph(&store, main_hash, "f", &Default::default(), false)
            .await
            .unwrap();
        assert_eq!(g.nodes[0].id, detached);
        assert!(g.nodes[0].detached && g.nodes[0].tip && !g.nodes[0].on_main);
    });
}

#[test]
fn rebuilt_index_equals_incremental() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let mut b = Machine::new(&store, "b", 2).await;
        let mut revs = Vec::new();
        for round in 0..6u64 {
            let t = round * 100;
            revs.push(
                a.edit(
                    &store,
                    t + 1,
                    &format!("a/{}", round % 3),
                    &[round as u8],
                    None,
                )
                .await,
            );
            revs.push(
                b.edit(
                    &store,
                    t + 2,
                    &format!("a/{}", round % 2),
                    &[round as u8, 1],
                    None,
                )
                .await,
            );
            b.edit(&store, t + 3, "shared", &[round as u8, 2], None)
                .await;
            if round == 3 {
                a.delete(&store, t + 4, "a/0", None).await;
            }
            merge::merge(&store).await.unwrap();
        }
        merge::reset(&store, &a.author(1000), "a/1", revs[2])
            .await
            .unwrap();

        let (hash, commit, _) = main(&store).await;
        let (tree, index) = merge::rebuild(&store, hash).await.unwrap();
        assert_eq!(tree, commit.tree);
        assert_eq!(Some(index), commit.index);
    });
}

#[test]
fn sync_copies_everything_and_fast_forwards() {
    run(async {
        let (local, remote, other) = (MemStore::new(), MemStore::new(), MemStore::new());
        let mut a = Machine::new(&local, "a", 1).await;
        let big = common::bytes(7, 3_000_000);
        a.edit(&local, 10, "big.bin", &big, None).await;

        let report = sync(&local, &remote).await.unwrap();
        assert_eq!(report.pushed, [RefName::machine("a")]);
        merge::merge(&remote).await.unwrap();

        let report = sync(&other, &remote).await.unwrap();
        assert_eq!(report.pulled, [RefName::machine("a"), RefName::main()]);
        let (_, commit, _) = main(&other).await;
        assert_eq!(content(&other, commit.tree, "big.bin").await.unwrap(), big);

        let mut edited = big.clone();
        edited[1_500_000] ^= 0xff;
        let before = remote.total_bytes();
        a.edit(&local, 20, "big.bin", &edited, None).await;
        let report = sync(&local, &remote).await.unwrap();
        assert_eq!(report.pushed, [RefName::machine("a")]);
        assert_eq!(report.pulled, [RefName::main()]);
        let uploaded = remote.total_bytes() - before;
        assert!(
            uploaded < 600_000,
            "a one-byte edit uploaded {uploaded} bytes"
        );

        assert_eq!(sync(&local, &remote).await.unwrap(), Default::default());
    });
}

#[test]
fn diverged_mains_converge() {
    run(async {
        let (x, y, z) = (MemStore::new(), MemStore::new(), MemStore::new());
        let mut a = Machine::new(&x, "a", 1).await;
        let mut b = Machine::new(&y, "b", 2).await;
        a.edit(&x, 10, "shared", b"from a", None).await;
        a.edit(&x, 11, "only-a", b"a", None).await;
        b.edit(&y, 20, "shared", b"from b", None).await;
        b.edit(&y, 21, "only-b", b"b", None).await;
        merge::merge(&x).await.unwrap();
        merge::merge(&y).await.unwrap();

        for (name, head) in x
            .refs()
            .await
            .unwrap()
            .into_iter()
            .chain(y.refs().await.unwrap())
        {
            if name != RefName::main() {
                let from = if name == RefName::machine("a") {
                    &x
                } else {
                    &y
                };
                copy_commit(from, &z, head).await.unwrap();
                z.cas_ref(&name, None, head).await.unwrap();
            }
        }
        merge::merge(&z).await.unwrap();

        let main_x = get_ref(&x, &RefName::main()).await.unwrap().unwrap();
        let main_y = get_ref(&y, &RefName::main()).await.unwrap().unwrap();
        copy_commit(&x, &z, main_x).await.unwrap();
        copy_commit(&y, &z, main_y).await.unwrap();
        assert_eq!(
            merge::merge_mains(&z, main_x, main_y).await.unwrap(),
            merge::merge_mains(&z, main_y, main_x).await.unwrap()
        );

        sync(&x, &y).await.unwrap();
        let (hash_x, commit_x, _) = main(&x).await;
        let (hash_y, _, _) = main(&y).await;
        let (_, commit_z, _) = main(&z).await;
        assert_eq!(hash_x, hash_y);
        assert_eq!(commit_x.tree, commit_z.tree);
        assert_eq!(commit_x.index, commit_z.index);
        assert_eq!(
            content(&x, commit_x.tree, "shared").await.unwrap(),
            b"from b"
        );
        assert_eq!(content(&y, commit_x.tree, "only-a").await.unwrap(), b"a");
        assert_eq!(merge::merge(&x).await.unwrap(), MergeOutcome::UpToDate);
    });
}
