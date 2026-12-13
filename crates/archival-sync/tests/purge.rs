mod common;

use archival_sync::{
    blob, merge, purge,
    sync::sync,
    tree,
    ui::{self, Deleted},
    BlobRef, Entry, Hash, MemStore, Store,
};
use common::{bytes, content, main, run, Machine};

async fn blob_at(store: &MemStore, root: Hash, path: &str) -> BlobRef {
    match tree::get(store, root, path).await.unwrap() {
        Some(Entry::File { blob, .. }) => blob,
        other => panic!("{path} is {other:?}"),
    }
}

async fn readable(store: &MemStore, blob: &BlobRef) -> bool {
    blob::read(store, blob, 0..blob.size).await.is_ok()
}

async fn data_chunks(store: &MemStore, blob: &BlobRef) -> Vec<Hash> {
    blob::spans(store, blob, 0..blob.size)
        .await
        .unwrap()
        .into_iter()
        .map(|span| span.hash)
        .collect()
}

fn paths(sessions: Vec<ui::Session>) -> Vec<String> {
    sessions
        .into_iter()
        .flat_map(|s| s.changes)
        .map(|c| c.path)
        .collect()
}

#[test]
fn purging_deletes_only_content_nothing_else_uses() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let first = bytes(1, 400_000);
        let mut other = first[..200_000].to_vec();
        other.extend(bytes(2, 200_000));
        let r1 = a.edit(&store, 10, "secret.bin", &first, None).await;
        a.edit(&store, 20, "secret.bin", &bytes(3, 300_000), Some(r1))
            .await;
        a.edit(&store, 30, "other.bin", &other, None).await;
        merge::merge_settled(&store).await.unwrap();
        let (before_hash, before, _) = main(&store).await;
        let latest = blob_at(&store, before.tree, "secret.bin").await;
        let stored = store.total_bytes();

        purge::start(&store, &a.author(40), "secret.bin")
            .await
            .unwrap();

        let (main_hash, after, _) = main(&store).await;
        assert_eq!(content(&store, after.tree, "secret.bin").await, None);
        assert_eq!(
            content(&store, after.tree, "other.bin").await.unwrap(),
            other
        );
        assert!(!readable(&store, &latest).await);
        assert!(store.total_bytes() < stored - 300_000);
        let refs = store.refs().await.unwrap();
        assert!(refs.iter().any(|(n, _)| n.0.starts_with("purges/")));
        assert!(refs.iter().any(|(n, _)| n.0.starts_with("purged/")));

        let hidden = ui::graph(&store, main_hash, "secret.bin", Deleted::Hide)
            .await
            .unwrap();
        assert!(hidden.nodes.is_empty());
        let shown = ui::graph(&store, main_hash, "secret.bin", Deleted::Show)
            .await
            .unwrap();
        assert_eq!(shown.nodes.len(), 3);
        assert!(shown.nodes.iter().all(|n| n.deleted));

        let activity = ui::activity(&store, main_hash, 10, Deleted::Hide)
            .await
            .unwrap();
        assert_eq!(paths(activity), ["other.bin"]);
        let activity = ui::activity(&store, main_hash, 10, Deleted::Show)
            .await
            .unwrap();
        assert_eq!(paths(activity).len(), 4);

        let listing = ui::list(&store, before_hash, "", Deleted::Hide)
            .await
            .unwrap();
        assert_eq!(
            listing.entries.iter().map(|e| &e.name).collect::<Vec<_>>(),
            ["other.bin"]
        );
        let listing = ui::list(&store, before_hash, "", Deleted::Show)
            .await
            .unwrap();
        assert!(listing
            .entries
            .iter()
            .any(|e| e.name == "secret.bin" && e.deleted));
    });
}

#[test]
fn a_purge_spreads_through_sync_and_its_content_is_not_copied_back() {
    run(async {
        let remote = MemStore::new();
        let (one, two) = (MemStore::new(), MemStore::new());
        let mut a = Machine::new(&one, "a", 1).await;
        let secret = bytes(1, 400_000);
        a.edit(&one, 10, "secret.bin", &secret, None).await;
        a.edit(&one, 20, "notes.txt", b"hello", None).await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        sync(&two, &remote).await.unwrap();
        let (_, before, _) = main(&two).await;
        let gone = blob_at(&two, before.tree, "secret.bin").await;

        let b = Machine::new(&two, "b", 2).await;
        purge::start(&two, &b.author(30), "secret.bin")
            .await
            .unwrap();
        sync(&two, &remote).await.unwrap();
        purge::settle(&two, &remote).await.unwrap();
        assert!(!readable(&remote, &gone).await);

        // Machine a has not heard of the purge: its tree still holds the file.
        a.edit(&one, 40, "notes.txt", b"more", None).await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        assert!(!readable(&remote, &gone).await);
        assert!(readable(&one, &gone).await);

        purge::settle(&one, &remote).await.unwrap();
        assert!(!readable(&one, &gone).await);
        let (_, merged, _) = main(&one).await;
        assert_eq!(content(&one, merged.tree, "secret.bin").await, None);
        assert_eq!(
            content(&one, merged.tree, "notes.txt").await.unwrap(),
            b"more"
        );
        sync(&one, &remote).await.unwrap();
        assert!(!readable(&remote, &gone).await);
    });
}

#[test]
fn an_edit_recorded_before_the_purge_is_purged_with_it() {
    run(async {
        let remote = MemStore::new();
        let (one, two) = (MemStore::new(), MemStore::new());
        let mut a = Machine::new(&one, "a", 1).await;
        let base = a
            .edit(&one, 10, "secret.bin", &bytes(1, 300_000), None)
            .await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        sync(&two, &remote).await.unwrap();

        a.edit(&one, 25, "secret.bin", &bytes(2, 300_000), Some(base))
            .await;
        merge::merge_settled(&one).await.unwrap();
        let (_, edited, _) = main(&one).await;
        let edit = blob_at(&one, edited.tree, "secret.bin").await;

        let b = Machine::new(&two, "b", 2).await;
        purge::start(&two, &b.author(30), "secret.bin")
            .await
            .unwrap();
        sync(&two, &remote).await.unwrap();
        purge::settle(&two, &remote).await.unwrap();

        sync(&one, &remote).await.unwrap();
        assert!(!readable(&remote, &edit).await);
        purge::settle(&one, &remote).await.unwrap();
        assert!(!readable(&one, &edit).await);
        let (_, merged, _) = main(&one).await;
        assert_eq!(content(&one, merged.tree, "secret.bin").await, None);
    });
}

#[test]
fn content_shared_with_a_file_added_during_the_purge_is_put_back() {
    run(async {
        let remote = MemStore::new();
        let (one, two) = (MemStore::new(), MemStore::new());
        let mut a = Machine::new(&one, "a", 1).await;
        let secret = bytes(1, 400_000);
        a.edit(&one, 10, "secret.bin", &secret, None).await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        sync(&two, &remote).await.unwrap();
        let (_, before, _) = main(&one).await;
        let gone = blob_at(&one, before.tree, "secret.bin").await;

        let b = Machine::new(&two, "b", 2).await;
        let id = purge::start(&two, &b.author(30), "secret.bin")
            .await
            .unwrap();
        sync(&two, &remote).await.unwrap();

        // Machine a adds a file sharing the content while the remote drops it, unaware of it.
        let mut copy = secret[..300_000].to_vec();
        copy.extend(bytes(2, 100_000));
        a.edit(&one, 40, "copy.bin", &copy, None).await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        remote
            .delete(&data_chunks(&one, &gone).await)
            .await
            .unwrap();
        remote.cas_ref(&purge::applied(id), None, id).await.unwrap();

        purge::settle(&one, &remote).await.unwrap();
        let (_, merged, _) = main(&remote).await;
        assert_eq!(
            content(&remote, merged.tree, "copy.bin").await.unwrap(),
            copy
        );
        assert_eq!(content(&one, merged.tree, "copy.bin").await.unwrap(), copy);
        assert!(!readable(&one, &gone).await);
    });
}

#[test]
fn the_same_content_at_another_path_still_syncs() {
    run(async {
        let remote = MemStore::new();
        let one = MemStore::new();
        let mut a = Machine::new(&one, "a", 1).await;
        let secret = bytes(1, 300_000);
        a.edit(&one, 10, "secret.bin", &secret, None).await;
        merge::merge_settled(&one).await.unwrap();
        purge::start(&one, &a.author(20), "secret.bin")
            .await
            .unwrap();
        a.edit(&one, 30, "public.bin", &secret, None).await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        purge::settle(&one, &remote).await.unwrap();

        let (_, merged, _) = main(&remote).await;
        assert_eq!(
            content(&remote, merged.tree, "public.bin").await.unwrap(),
            secret
        );
    });
}

#[test]
fn purged_revisions_cannot_be_restored() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let r1 = a
            .edit(&store, 10, "dir/secret.bin", &bytes(1, 100_000), None)
            .await;
        a.edit(&store, 20, "dir/notes.txt", b"hello", None).await;
        merge::merge_settled(&store).await.unwrap();
        let (before, _, _) = main(&store).await;

        purge::start(&store, &a.author(30), "dir/secret.bin")
            .await
            .unwrap();
        assert!(merge::reset(&store, &a.author(40), "dir/secret.bin", r1)
            .await
            .is_err());

        a.edit(&store, 50, "dir/notes.txt", b"changed", None).await;
        merge::merge_settled(&store).await.unwrap();
        merge::reset_tree(&store, &a.author(60), "dir", before)
            .await
            .unwrap();
        let (_, after, _) = main(&store).await;
        assert_eq!(content(&store, after.tree, "dir/secret.bin").await, None);
        assert_eq!(
            content(&store, after.tree, "dir/notes.txt").await.unwrap(),
            b"hello"
        );
    });
}

#[test]
fn purging_a_folder_deletes_everything_under_it_and_nothing_beside_it() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        let first = bytes(1, 300_000);
        let mut shared = first[..150_000].to_vec();
        shared.extend(bytes(4, 150_000));
        a.edit(&store, 10, "a/x.bin", &first, None).await;
        a.edit(&store, 20, "a/sub/y.bin", &bytes(2, 300_000), None)
            .await;
        a.edit(&store, 30, "ab/w.bin", &bytes(3, 300_000), None)
            .await;
        a.edit(&store, 40, "b.bin", &shared, None).await;
        merge::merge_settled(&store).await.unwrap();
        let (before_hash, before, _) = main(&store).await;
        let x = blob_at(&store, before.tree, "a/x.bin").await;
        let y = blob_at(&store, before.tree, "a/sub/y.bin").await;

        assert!(purge::start(&store, &a.author(45), "").await.is_err());
        purge::start(&store, &a.author(50), "a/").await.unwrap();

        let (main_hash, after, _) = main(&store).await;
        assert_eq!(tree::get(&store, after.tree, "a").await.unwrap(), None);
        assert!(!readable(&store, &x).await && !readable(&store, &y).await);
        assert_eq!(content(&store, after.tree, "b.bin").await.unwrap(), shared);
        assert!(content(&store, after.tree, "ab/w.bin").await.is_some());

        let hidden = ui::graph(&store, main_hash, "a", Deleted::Hide)
            .await
            .unwrap();
        assert!(hidden.nodes.is_empty());
        let shown = ui::graph(&store, main_hash, "a", Deleted::Show)
            .await
            .unwrap();
        assert!(!shown.nodes.is_empty() && shown.nodes.iter().all(|n| n.deleted));

        let activity = ui::activity(&store, main_hash, 10, Deleted::Hide)
            .await
            .unwrap();
        assert!(paths(activity).iter().all(|p| !p.starts_with("a/")));

        let names = |listing: ui::Listing| -> Vec<(String, bool)> {
            listing
                .entries
                .into_iter()
                .map(|e| (e.name, e.deleted))
                .collect()
        };
        let listed = ui::list(&store, before_hash, "", Deleted::Hide)
            .await
            .unwrap();
        assert_eq!(
            names(listed),
            [("ab".to_string(), false), ("b.bin".to_string(), false)]
        );
        let listed = ui::list(&store, before_hash, "", Deleted::Show)
            .await
            .unwrap();
        assert!(names(listed).contains(&("a".to_string(), true)));
        let listed = ui::list(&store, before_hash, "a", Deleted::Show)
            .await
            .unwrap();
        assert!(names(listed).iter().all(|(_, deleted)| *deleted));
    });
}

#[test]
fn a_file_added_to_a_folder_before_its_purge_is_purged_and_taken_off_main() {
    run(async {
        let remote = MemStore::new();
        let (one, two) = (MemStore::new(), MemStore::new());
        let mut a = Machine::new(&one, "a", 1).await;
        a.edit(&one, 10, "a/x.bin", &bytes(1, 300_000), None).await;
        merge::merge_settled(&one).await.unwrap();
        sync(&one, &remote).await.unwrap();
        sync(&two, &remote).await.unwrap();

        a.edit(&one, 25, "a/new.bin", &bytes(2, 300_000), None)
            .await;
        merge::merge_settled(&one).await.unwrap();
        let (_, added, _) = main(&one).await;
        let new = blob_at(&one, added.tree, "a/new.bin").await;

        let b = Machine::new(&two, "b", 2).await;
        purge::start(&two, &b.author(30), "a").await.unwrap();
        sync(&two, &remote).await.unwrap();
        purge::settle(&two, &remote).await.unwrap();

        sync(&one, &remote).await.unwrap();
        assert!(!readable(&remote, &new).await);
        purge::settle(&one, &remote).await.unwrap();
        assert!(!readable(&one, &new).await);

        merge::merge_settled(&one).await.unwrap();
        assert!(purge::tidy(&one, &a.author(40)).await.unwrap());
        assert!(!purge::tidy(&one, &a.author(41)).await.unwrap());
        let (main_hash, tidied, _) = main(&one).await;
        assert_eq!(tree::get(&one, tidied.tree, "a").await.unwrap(), None);
        let activity = ui::activity(&one, main_hash, 10, Deleted::Hide)
            .await
            .unwrap();
        assert!(paths(activity).iter().all(|p| !p.starts_with("a/")));

        sync(&one, &remote).await.unwrap();
        sync(&two, &remote).await.unwrap();
        merge::merge_settled(&two).await.unwrap();
        let (_, two_main, _) = main(&two).await;
        assert_eq!(tree::get(&two, two_main.tree, "a").await.unwrap(), None);
    });
}

#[test]
fn a_folder_purge_leaves_a_folder_made_after_it_alone() {
    run(async {
        let store = MemStore::new();
        let mut a = Machine::new(&store, "a", 1).await;
        a.edit(&store, 10, "a/x.bin", &bytes(1, 100_000), None)
            .await;
        merge::merge_settled(&store).await.unwrap();
        purge::start(&store, &a.author(20), "a").await.unwrap();

        let again = bytes(1, 100_000);
        a.edit(&store, 30, "a/x.bin", &again, None).await;
        merge::merge_settled(&store).await.unwrap();
        assert!(!purge::tidy(&store, &a.author(40)).await.unwrap());
        let (main_hash, after, _) = main(&store).await;
        assert_eq!(content(&store, after.tree, "a/x.bin").await.unwrap(), again);
        let graph = ui::graph(&store, main_hash, "a/x.bin", Deleted::Hide)
            .await
            .unwrap();
        assert_eq!(graph.nodes.len(), 1);
    });
}

#[test]
fn the_same_content_added_again_after_a_purge_syncs() {
    run(async {
        let remote = MemStore::new();
        let (one, two) = (MemStore::new(), MemStore::new());
        let mut a = Machine::new(&one, "a", 1).await;
        let secret = bytes(1, 200_000);
        a.edit(&one, 10, "a/x.bin", &secret, None).await;
        merge::merge_settled(&one).await.unwrap();
        purge::start(&one, &a.author(20), "a").await.unwrap();
        a.edit(&one, 30, "a/x.bin", &secret, None).await;
        merge::merge_settled(&one).await.unwrap();

        sync(&one, &remote).await.unwrap();
        purge::settle(&one, &remote).await.unwrap();
        sync(&two, &remote).await.unwrap();
        purge::settle(&two, &remote).await.unwrap();
        let (main_hash, two_main, _) = main(&two).await;
        assert_eq!(
            content(&two, two_main.tree, "a/x.bin").await.unwrap(),
            secret
        );
        let listing = ui::list(&two, main_hash, "a", Deleted::Hide).await.unwrap();
        assert_eq!(listing.entries.len(), 1);
    });
}
