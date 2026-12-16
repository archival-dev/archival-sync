use archival_sync::{Hash, RefName, Store};
use archival_sync_client::{
    folder::{Folder, Watched},
    init, set_remote, set_s3_access, Client, Credentials, Error, Identity, LocalCredentials,
    Options, Remote, Result, S3Access,
};
use std::{
    env, fs,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

struct NoCredentials;

impl Credentials for NoCredentials {
    fn s3(&self) -> Result<S3Access> {
        Err(Error::Invalid("no credentials".into()))
    }
}

fn member(root: &Path, remote: &Path, machine: &str) {
    init(
        root,
        &Identity {
            machine: machine.into(),
            user: machine.into(),
        },
    )
    .unwrap();
    set_remote(root, remote.to_str().unwrap()).unwrap();
}

async fn eventually<T>(mut check: impl AsyncFnMut() -> Option<T>) -> T {
    for _ in 0..100 {
        if let Some(found) = check().await {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("did not happen in time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watched_folder_syncs_edits_and_shows_them() {
    let dir = tempfile::tempdir().unwrap();
    let (remote, studio, laptop) = (
        dir.path().join("remote"),
        dir.path().join("studio"),
        dir.path().join("laptop"),
    );
    for root in [&studio, &laptop] {
        fs::create_dir_all(root).unwrap();
    }
    member(&studio, &remote, "studio");
    member(&laptop, &remote, "laptop");

    let folder = Arc::new(Folder::open(&studio, &NoCredentials).unwrap());
    let watching = folder.clone();
    let checked = Arc::new(AtomicBool::new(false));
    let checks = checked.clone();
    let watch = tokio::spawn(async move {
        watching
            .watch(|watched| match watched {
                Watched::Synced(synced) => assert!(synced.is_ok()),
                Watched::Checked => checks.store(true, Ordering::Relaxed),
                Watched::Changed | Watched::Syncing => {}
            })
            .await
    });

    fs::write(studio.join("mix.bin"), vec![7u8; 200_000]).unwrap();
    let other = Client::open(
        &laptop,
        Remote::open(remote.to_str().unwrap(), &NoCredentials).unwrap(),
        Options::default(),
    )
    .unwrap();
    eventually(async || {
        other.sync().await.unwrap();
        fs::read(laptop.join("mix.bin"))
            .ok()
            .filter(|bytes| bytes.len() == 200_000)
    })
    .await;

    fs::write(laptop.join("mix.bin"), vec![8u8; 200_000]).unwrap();
    let graph = eventually(async || {
        other.sync().await.unwrap();
        Some(folder.graph("mix.bin", Default::default()).await.unwrap())
            .filter(|graph| graph.nodes.len() == 2)
    })
    .await;

    assert_eq!(
        folder.activity(10, Default::default()).await.unwrap().len(),
        2
    );
    assert_eq!(
        folder
            .list(None, "", Default::default())
            .await
            .unwrap()
            .entries[0]
            .name,
        "mix.bin"
    );
    let first = graph
        .nodes
        .iter()
        .find(|node| node.machine == "studio")
        .unwrap();
    let rev = archival_sync::Hash::from_hex(&first.id).unwrap();
    assert_eq!(folder.read("mix.bin", rev, 0..4).await.unwrap(), [7u8; 4]);

    folder.check_out("mix.bin", rev).await.unwrap();
    assert_eq!(fs::read(studio.join("mix.bin")).unwrap()[0], 7);
    assert_eq!(folder.pins().unwrap().get("mix.bin"), Some(&rev));
    folder.return_to_main("mix.bin").await.unwrap();
    assert_eq!(fs::read(studio.join("mix.bin")).unwrap()[0], 8);
    assert!(folder.pins().unwrap().is_empty());

    eventually(async || checked.load(Ordering::Relaxed).then_some(())).await;
    watch.abort();
}

/// A test bucket's access and a fresh location in it, from `ARCHIVAL_SYNC_S3_ENDPOINT`,
/// `ARCHIVAL_SYNC_S3_ACCESS_KEY` and `ARCHIVAL_SYNC_S3_SECRET_KEY`. Tests that need one pass
/// without running when they are not set.
fn test_bucket() -> Option<(S3Access, String)> {
    let (Ok(endpoint), Ok(access_key_id), Ok(secret_access_key)) = (
        env::var("ARCHIVAL_SYNC_S3_ENDPOINT"),
        env::var("ARCHIVAL_SYNC_S3_ACCESS_KEY"),
        env::var("ARCHIVAL_SYNC_S3_SECRET_KEY"),
    ) else {
        return None;
    };
    let access = S3Access {
        endpoint: Some(endpoint),
        region: env::var("ARCHIVAL_SYNC_S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
        access_key_id,
        secret_access_key,
        session_token: None,
    };
    let bucket =
        env::var("ARCHIVAL_SYNC_S3_BUCKET").unwrap_or_else(|_| "archival-sync-test".into());
    Some((
        access,
        format!("s3://{bucket}/test-{}", ulid::Ulid::generate()),
    ))
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_sync_through_a_bucket_with_the_credentials_stored_in_them() {
    let Some((access, location)) = test_bucket() else {
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let (studio, laptop) = (dir.path().join("studio"), dir.path().join("laptop"));
    for (root, machine) in [(&studio, "studio"), (&laptop, "laptop")] {
        fs::create_dir_all(root).unwrap();
        member(root, Path::new(&location), machine);
        set_s3_access(root, &access).unwrap();
    }
    let open = |root: &Path| Folder::open(root, &LocalCredentials(root)).unwrap();
    let (studio_folder, laptop_folder) = (open(&studio), open(&laptop));

    fs::write(studio.join("mix.bin"), vec![7u8; 200_000]).unwrap();
    eventually(async || {
        studio_folder.sync().await.unwrap();
        laptop_folder.sync().await.unwrap();
        fs::read(laptop.join("mix.bin"))
            .ok()
            .filter(|bytes| bytes.len() == 200_000)
    })
    .await;

    let credentials = LocalCredentials(&studio);
    let Remote::S3(new) = Remote::open(&location, &credentials).unwrap() else {
        panic!()
    };
    assert!(
        new.packs().await.unwrap(),
        "a folder first synced by this build"
    );

    let (_, location) = test_bucket().expect("checked above");
    let Remote::S3(old) = Remote::open(&location, &credentials).unwrap() else {
        panic!()
    };
    let hash = Hash::of(b"commit");
    old.cas_ref(&RefName::machine("elsewhere"), None, hash)
        .await
        .unwrap();
    Remote::open(&location, &credentials)
        .unwrap()
        .pack_if_new()
        .await
        .unwrap();
    assert!(!old.packs().await.unwrap(), "a folder machines already use");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_upload_cut_short_keeps_its_data_in_packs_when_it_resumes() {
    let Some((access, location)) = test_bucket() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let studio = dir.path().join("studio");
    fs::create_dir_all(&studio).unwrap();
    member(&studio, Path::new(&location), "studio");
    set_s3_access(&studio, &access).unwrap();
    fs::write(studio.join("mix.bin"), vec![7u8; 200_000]).unwrap();
    let folder = Folder::open(&studio, &LocalCredentials(&studio)).unwrap();
    eventually(async || folder.client().capture().await.unwrap()).await;

    folder.sync().await.unwrap();

    let Remote::S3(remote) = Remote::open(&location, &LocalCredentials(&studio)).unwrap() else {
        panic!()
    };
    assert!(remote.packs().await.unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_not_synced_yet_are_listed_as_syncing() {
    let dir = tempfile::tempdir().unwrap();
    let (remote, studio) = (dir.path().join("remote"), dir.path().join("studio"));
    fs::create_dir_all(studio.join("stems")).unwrap();
    member(&studio, &remote, "studio");
    fs::write(studio.join("stems/kick.wav"), b"kick").unwrap();
    fs::write(studio.join("mix.wav"), b"mixdown").unwrap();
    let folder = Folder::open(&studio, &NoCredentials).unwrap();

    let listed = |path: &'static str| {
        let folder = &folder;
        async move {
            let listing = folder
                .list(None, path, archival_sync::ui::Deleted::Hide)
                .await;
            let entries = listing.unwrap().entries.into_iter();
            entries
                .map(|e| (e.path, e.size, e.syncing))
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        listed("").await,
        [
            ("stems".into(), None, true),
            ("mix.wav".into(), Some(7), true)
        ]
    );
    assert_eq!(
        listed("stems").await,
        [("stems/kick.wav".into(), Some(4), true)]
    );
}

#[cfg(not(feature = "cloud"))]
#[test]
fn the_bucket_edition_says_a_hosted_folder_needs_the_hosted_edition() {
    let Err(Error::Invalid(said)) = Remote::open("hosted+https://sync.example/f1", &NoCredentials)
    else {
        panic!("a hosted folder opened without the cloud feature");
    };
    assert!(said.contains("hosted service"), "{said}");
}
