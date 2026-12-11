mod common;

use archival_sync_app::{App, Event, FileStatus, Route};
use archival_sync_client::{init, set_remote, Client, Credentials, Identity, Options, Remote};
use common::{chosen, eventually, Desk, Kept, Told};
use std::{fs, path::Path};

struct NoCredentials;

impl Credentials for NoCredentials {
    fn s3(&self) -> archival_sync_client::Result<archival_sync_client::S3Access> {
        Err(archival_sync_client::Error::Invalid(
            "no credentials".into(),
        ))
    }
}

fn member(root: &Path, remote: &Path, machine: &str) {
    fs::create_dir_all(root).unwrap();
    let identity = Identity {
        machine: machine.into(),
        user: machine.into(),
    };
    init(root, &identity).unwrap();
    set_remote(root, remote.to_str().unwrap()).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn every_path_in_the_folder_has_a_status_and_the_host_hears_each_change() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (remote, studio, laptop) = (at("remote"), at("studio"), at("laptop"));
    member(&studio, &remote, "studio");
    member(&laptop, &remote, "laptop");
    let told = Told::default();
    let choice = chosen(&studio);
    let app = App::new(Desk {
        folder: choice.clone(),
        downloads: dir.path().to_path_buf(),
        kept: Kept::default(),
        told: told.clone(),
    });
    app.start().await;
    assert_eq!(app.file_status(&studio), None);
    app.send(Event::ChooseFolder).await;
    app.send(Event::OpenFolder).await;
    assert_eq!(app.file_status(&studio), Some(FileStatus::Synced));

    let (takes, file) = (studio.join("takes"), studio.join("takes/mix.bin"));
    let heard = |path: &Path| -> Vec<Option<FileStatus>> {
        let told = told.lock().unwrap();
        let of_path = told.iter().filter(|(changed, _)| changed == path);
        of_path.map(|(_, status)| *status).collect()
    };
    let status = async |path: &Path, wanted: FileStatus| {
        eventually(async || (app.file_status(path) == Some(wanted)).then_some(())).await
    };

    fs::create_dir_all(&takes).unwrap();
    fs::write(&file, vec![7u8; 200_000]).unwrap();
    status(&file, FileStatus::Syncing).await;
    assert_eq!(app.file_status(&takes), Some(FileStatus::Syncing));
    assert_eq!(app.file_status(&studio), Some(FileStatus::Syncing));
    status(&file, FileStatus::Synced).await;
    assert_eq!(app.file_status(&takes), Some(FileStatus::Synced));
    assert_eq!(app.file_status(&studio), Some(FileStatus::Synced));
    assert_eq!(app.file_status(&studio.join("absent.bin")), None);
    assert_eq!(app.file_status(dir.path()), None);
    let both = [Some(FileStatus::Syncing), Some(FileStatus::Synced)];
    assert_eq!(heard(&file), both);
    assert_eq!(heard(&takes), both);

    let other = Client::open(
        &laptop,
        Remote::open(remote.to_str().unwrap(), &NoCredentials).unwrap(),
        Options::default(),
    )
    .unwrap();
    eventually(async || {
        other.sync().await.unwrap();
        fs::read(laptop.join("takes/mix.bin")).ok()
    })
    .await;
    fs::write(laptop.join("takes/mix.bin"), vec![8u8; 200_000]).unwrap();
    eventually(async || {
        other.sync().await.unwrap();
        (app.file_status(&file) == Some(FileStatus::Waiting)).then_some(())
    })
    .await;
    assert_eq!(fs::read(&file).unwrap()[0], 7);
    assert_eq!(app.file_status(&studio), Some(FileStatus::Waiting));

    let path = "takes/mix.bin".to_string();
    app.send(Event::Navigate(Route::Graph {
        path: path.clone(),
        node: None,
    }))
    .await;
    let nodes = app.state().graph.unwrap().nodes;
    let first = nodes.iter().find(|node| node.machine == "studio").unwrap();
    app.send(Event::CheckOut {
        path: path.clone(),
        rev: first.id.clone(),
    })
    .await;
    assert_eq!(app.file_status(&file), Some(FileStatus::CheckedOut));
    assert_eq!(app.file_status(&takes), Some(FileStatus::CheckedOut));
    app.send(Event::ReturnToMain { path }).await;
    assert_eq!(app.file_status(&file), Some(FileStatus::Synced));
    assert_eq!(fs::read(&file).unwrap()[0], 8);

    let (archive, scan) = (at("archive"), at("archive/scan.bin"));
    member(&archive, &at("archive-remote"), "studio");
    *choice.lock().unwrap() = archive.clone();
    app.send(Event::ChooseFolder).await;
    app.send(Event::OpenFolder).await;
    assert_eq!(app.state().folder.unwrap().folders.len(), 2);
    fs::write(&scan, vec![9u8; 200_000]).unwrap();
    status(&scan, FileStatus::Syncing).await;
    assert_eq!(app.file_status(&archive), Some(FileStatus::Syncing));
    assert_eq!(app.file_status(&studio), Some(FileStatus::Synced));
    status(&scan, FileStatus::Synced).await;
    assert_eq!(heard(&scan), both);

    app.send(Event::ShowPath {
        path: file.display().to_string(),
    })
    .await;
    let state = app.state();
    assert_eq!(
        state.route,
        Route::Graph {
            path: "takes/mix.bin".into(),
            node: None
        }
    );
    assert_eq!(
        state.folder.unwrap().path,
        Some(studio.display().to_string())
    );
    assert!(!state.graph.unwrap().nodes.is_empty());

    assert_eq!(app.state().folder.unwrap().badges, None);
    app.send(Event::Badges { on: false }).await;
    assert_eq!(app.state().folder.unwrap().badges, Some(false));

    fs::remove_dir_all(&remote).unwrap();
    fs::write(&remote, b"").unwrap();
    fs::write(studio.join("late.bin"), b"late").unwrap();
    status(&studio.join("late.bin"), FileStatus::Error).await;
    assert_eq!(app.file_status(&studio), Some(FileStatus::Error));
    assert_eq!(app.file_status(&file), Some(FileStatus::Synced));
    let folders = app.state().folder.unwrap().folders;
    let failed = |root: &Path| {
        let folder = folders
            .iter()
            .find(|folder| Path::new(&folder.path) == root);
        folder.unwrap().synced.error.is_some()
    };
    assert!(failed(&studio));
    assert!(!failed(&archive));
    assert_eq!(app.file_status(&archive), Some(FileStatus::Synced));

    fs::remove_file(studio.join("late.bin")).unwrap();
    eventually(async || {
        heard(&studio.join("late.bin"))
            .last()
            .copied()
            .filter(Option::is_none)
    })
    .await;
}
