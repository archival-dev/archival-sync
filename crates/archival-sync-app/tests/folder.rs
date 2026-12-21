mod common;

use archival_sync::ui::Kind;
use archival_sync_app::{
    Answer, App, At, Confirmation, Connection, Event, FileStatus, Host, Key, NoticeKind, Route,
    Save, State,
};
use archival_sync_client::{init, set_remote, Client, Credentials, Identity, Options, Remote};
use common::{chosen, eventually, Desk, Kept, Told};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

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
async fn a_folder_is_set_up_synced_and_changed_through_events() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (remote, studio, laptop, downloads) =
        (at("remote"), at("studio"), at("laptop"), at("downloads"));
    fs::create_dir_all(&downloads).unwrap();
    member(&studio, &remote, "studio");
    member(&laptop, &remote, "laptop");
    let kept = Kept::default();
    let desk = || Desk {
        folder: chosen(&studio),
        downloads: downloads.clone(),
        kept: kept.clone(),
        told: Told::default(),
    };

    let app = App::new(desk());
    app.start().await;
    assert_eq!(app.state().connection, Connection::None);
    assert_eq!(app.state().folder.unwrap().path, None);

    app.send(Event::OpenFolder).await;
    assert_eq!(app.state().connection, Connection::None);
    app.send(Event::ChooseFolder).await;
    app.send(Event::OpenFolder).await;
    let state = app.state();
    assert_eq!(state.notice, None);
    assert_eq!(state.connection, Connection::Connected);
    let folder = state.folder.unwrap();
    assert_eq!(folder.path, Some(studio.display().to_string()));
    assert_eq!(folder.machine.as_deref(), Some("studio"));
    assert!(!folder.setting_up);

    let file = "mix.bin".to_string();
    let graph = Route::Graph {
        path: file.clone(),
        node: None,
    };
    fs::write(studio.join(&file), vec![7u8; 200_000]).unwrap();
    let other = Client::open(
        &laptop,
        Remote::open(remote.to_str().unwrap(), &NoCredentials).unwrap(),
        Options::default(),
    )
    .unwrap();
    eventually(async || {
        other.sync().await.unwrap();
        fs::read(laptop.join(&file))
            .ok()
            .filter(|b| b.len() == 200_000)
    })
    .await;
    fs::write(laptop.join(&file), vec![8u8; 200_000]).unwrap();
    app.send(Event::Navigate(graph.clone())).await;
    let nodes = eventually(async || {
        other.sync().await.unwrap();
        let nodes = app.state().graph?.nodes;
        (nodes.len() == 2).then_some(nodes)
    })
    .await;
    let synced = eventually(async || Some(app.state().folder?.synced).filter(|s| !s.syncing)).await;
    assert!(synced.at_ms.is_some());
    let first = nodes.iter().find(|node| node.machine == "studio").unwrap();

    app.send(Event::Navigate(Route::Activity)).await;
    assert_eq!(app.state().sessions.unwrap().len(), 2);

    app.send(Event::Download {
        path: file.clone(),
        size: 200_000,
        at: At::Rev(first.id.clone()),
    })
    .await;
    assert_eq!(fs::read(downloads.join(&file)).unwrap(), vec![7u8; 200_000]);
    assert_eq!(app.state().working, None);

    app.send(Event::CheckOut {
        path: file.clone(),
        rev: first.id.clone(),
    })
    .await;
    assert_eq!(app.state().pins.unwrap().get(&file), Some(&first.id));
    assert_eq!(fs::read(studio.join(&file)).unwrap()[0], 7);
    app.send(Event::ReturnToMain { path: file.clone() }).await;
    assert!(app.state().pins.unwrap().is_empty());
    assert_eq!(fs::read(studio.join(&file)).unwrap()[0], 8);

    let reset = Event::Reset {
        path: file.clone(),
        rev: first.id.clone(),
    };
    app.send(Event::Navigate(graph)).await;
    app.send(reset.clone()).await;
    assert!(app.state().confirming.is_some());
    app.send(Event::Cancel).await;
    assert_eq!(app.state().confirming, None);
    assert_eq!(app.state().graph.unwrap().nodes.len(), 2);
    app.send(reset).await;
    app.send(Event::Confirm).await;
    let state = app.state();
    assert_eq!(state.notice, None);
    assert_eq!(state.confirming, None);
    let nodes = state.graph.unwrap().nodes;
    assert_eq!(nodes.len(), 3);
    assert_eq!(nodes[0].kind, Kind::Reset);

    drop(app);
    let again = App::new(desk());
    again.start().await;
    let state = again.state();
    assert_eq!(state.connection, Connection::Connected);
    assert_eq!(
        state.sessions.map(|sessions| sessions.is_empty()),
        Some(false)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_on_several_remotes_are_added_shown_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (studio, sketches, laptop) = (at("studio"), at("sketches"), at("laptop"));
    let inner = studio.join("inner");
    member(&studio, &at("remote-a"), "studio");
    member(&laptop, &at("remote-a"), "laptop");
    member(&sketches, &at("remote-b"), "sketches");
    member(&inner, &at("remote-b"), "inner");
    let (kept, told, choice) = (Kept::default(), Told::default(), chosen(&studio));
    let desk = || Desk {
        folder: choice.clone(),
        downloads: dir.path().to_path_buf(),
        kept: kept.clone(),
        told: told.clone(),
    };
    let app = App::new(desk());
    app.start().await;
    let add = async |folder: &Path| {
        *choice.lock().unwrap() = folder.to_path_buf();
        app.send(Event::Navigate(Route::Setup)).await;
        app.send(Event::ChooseFolder).await;
        app.send(Event::OpenFolder).await;
    };
    let paths = || -> Vec<String> {
        let folders = app.state().folder.unwrap().folders;
        folders.into_iter().map(|folder| folder.path).collect()
    };
    let shown = |folder: &Path| folder.display().to_string();

    add(&studio).await;
    add(&sketches).await;
    let state = app.state();
    assert_eq!(state.notice, None);
    assert_eq!(state.route, Route::Activity);
    assert_eq!(state.name.as_deref(), Some("sketches"));
    let folder = state.folder.unwrap();
    assert_eq!(folder.path, Some(shown(&sketches)));
    assert_eq!(folder.machine.as_deref(), Some("sketches"));
    assert_eq!(folder.chosen, None);
    assert_eq!(paths(), [shown(&studio), shown(&sketches)]);
    assert_eq!(app.file_status(&studio), Some(FileStatus::Synced));
    assert_eq!(app.file_status(&sketches), Some(FileStatus::Synced));

    for overlapping in [inner.as_path(), dir.path(), studio.as_path()] {
        add(overlapping).await;
        let notice = app.state().notice.unwrap();
        assert_eq!(notice.kind, NoticeKind::FolderOverlaps);
        assert_eq!(notice.detail, shown(&studio));
        app.send(Event::DismissNotice).await;
    }
    assert_eq!(paths().len(), 2);

    let mix = studio.join("mix.bin");
    fs::write(&mix, vec![7u8; 200_000]).unwrap();
    let other = Client::open(
        &laptop,
        Remote::open(at("remote-a").to_str().unwrap(), &NoCredentials).unwrap(),
        Options::default(),
    )
    .unwrap();
    eventually(async || {
        other.sync().await.unwrap();
        fs::read(laptop.join("mix.bin")).ok()
    })
    .await;
    assert_eq!(app.state().sessions.unwrap().len(), 0);
    app.send(Event::ShowFolder {
        path: shown(&studio),
    })
    .await;
    let state = app.state();
    assert_eq!(state.folder.unwrap().path, Some(shown(&studio)));
    assert_eq!(state.sessions.unwrap().len(), 1);

    app.send(Event::RemoveFolder {
        path: shown(&studio),
    })
    .await;
    assert_eq!(paths().len(), 2);
    app.send(Event::Confirm).await;
    assert_eq!(paths(), [shown(&sketches)]);
    let state = app.state();
    assert_eq!(state.connection, Connection::Connected);
    assert_eq!(state.folder.unwrap().path, Some(shown(&sketches)));
    assert_eq!(state.sessions.unwrap().len(), 0);
    assert_eq!(app.file_status(&mix), None);
    assert_eq!(app.file_status(&studio), None);
    assert!(told.lock().unwrap().contains(&(mix.clone(), None)));
    assert!(mix.exists());

    drop(app);
    let again = App::new(desk());
    again.start().await;
    let folder = again.state().folder.unwrap();
    assert_eq!(folder.path, Some(shown(&sketches)));
    assert_eq!(folder.folders.len(), 1);

    again
        .send(Event::RemoveFolder {
            path: shown(&sketches),
        })
        .await;
    again.send(Event::Confirm).await;
    let state = again.state();
    assert_eq!(state.connection, Connection::None);
    assert_eq!(state.folder.unwrap().path, None);
    assert_eq!(again.file_status(&sketches), None);
    assert!(kept.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn machines_fill_a_remote_that_was_emptied() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (remote, studio, laptop, phone) = (at("remote"), at("studio"), at("laptop"), at("phone"));
    let open = |root: &Path, machine: &str| {
        member(root, &remote, machine);
        let options = Options {
            settle: Duration::ZERO,
            session_idle: Duration::ZERO,
        };
        let remote = Remote::open(remote.to_str().unwrap(), &NoCredentials).unwrap();
        Client::open(root, remote, options).unwrap()
    };
    let (mine, theirs) = (open(&studio, "studio"), open(&laptop, "laptop"));
    for content in ["first", "second"] {
        fs::write(studio.join("mix.txt"), content).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        mine.sync().await.unwrap();
    }
    theirs.sync().await.unwrap();
    let revisions = mine.graph("mix.txt").await.unwrap().nodes.len();

    fs::remove_dir_all(&remote).unwrap();
    Remote::open(remote.to_str().unwrap(), &NoCredentials).unwrap();
    theirs.sync().await.unwrap();
    assert_eq!(mine.sync().await.unwrap().conflicts, []);
    assert_eq!(
        fs::read_to_string(studio.join("mix.txt")).unwrap(),
        "second"
    );
    assert_eq!(
        fs::read_to_string(laptop.join("mix.txt")).unwrap(),
        "second"
    );

    let late = open(&phone, "phone");
    late.sync().await.unwrap();
    assert_eq!(fs::read_to_string(phone.join("mix.txt")).unwrap(), "second");
    assert_eq!(late.graph("mix.txt").await.unwrap().nodes.len(), revisions);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revision_someone_else_replaced_is_shown_until_dismissed() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (remote, studio, laptop) = (at("remote"), at("studio"), at("laptop"));
    member(&studio, &remote, "studio");
    member(&laptop, &remote, "laptop");
    {
        let open = |root: &Path| {
            let options = Options {
                settle: Duration::ZERO,
                session_idle: Duration::ZERO,
            };
            let remote = Remote::open(remote.to_str().unwrap(), &NoCredentials).unwrap();
            Client::open(root, remote, options).unwrap()
        };
        let (mine, theirs) = (open(&studio), open(&laptop));
        let write = |root: &Path, content: &str| {
            fs::write(root.join("mix.txt"), content).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        };
        write(&studio, "base");
        mine.sync().await.unwrap();
        theirs.sync().await.unwrap();
        write(&studio, "mine");
        write(&laptop, "theirs");
        mine.sync().await.unwrap();
        theirs.sync().await.unwrap();
        assert_eq!(mine.sync().await.unwrap().replaced.len(), 1);
    }

    let app = App::new(Desk {
        folder: chosen(&studio),
        downloads: dir.path().to_path_buf(),
        kept: Kept::default(),
        told: Told::default(),
    });
    app.start().await;
    app.send(Event::ChooseFolder).await;
    app.send(Event::OpenFolder).await;
    let folder = app.state().folder.unwrap();
    assert_eq!(folder.folders[0].replaced, 1);
    let [replaced] = &folder.replaced[..] else {
        panic!("{:?}", folder.replaced);
    };
    assert_eq!(replaced.path, "mix.txt");
    assert_eq!(
        (replaced.user.as_str(), replaced.kind),
        ("laptop", Kind::Edit)
    );

    app.send(Event::Navigate(Route::Graph {
        path: "mix.txt".into(),
        node: Some(replaced.rev.clone()),
    }))
    .await;
    let graph = app.state().graph.unwrap();
    let mine = graph.nodes.iter().find(|node| node.id == replaced.rev);
    assert!(mine.is_some_and(|node| node.tip && node.machine == "studio"));

    app.send(Event::DismissReplaced {
        path: "mix.txt".into(),
    })
    .await;
    let folder = app.state().folder.unwrap();
    assert_eq!(folder.replaced, []);
    assert_eq!(folder.folders[0].replaced, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_or_folder_is_deleted_with_its_history_from_the_browser() {
    let dir = tempfile::tempdir().unwrap();
    let (remote, studio) = (dir.path().join("remote"), dir.path().join("studio"));
    member(&studio, &remote, "studio");
    fs::create_dir_all(studio.join("song")).unwrap();
    fs::write(studio.join("song/mix.bin"), vec![7u8; 200_000]).unwrap();
    let app = App::new(Desk {
        folder: chosen(&studio),
        downloads: dir.path().join("downloads"),
        kept: Kept::default(),
        told: Told::default(),
    });
    app.start().await;
    app.send(Event::ChooseFolder).await;
    app.send(Event::OpenFolder).await;
    assert!(app.state().owner);

    let browse = |path: &str| {
        Event::Navigate(Route::Browser {
            commit: None,
            path: path.into(),
        })
    };
    let asked = async |path: &str| {
        app.send(Event::DeleteWithHistory { path: path.into() })
            .await;
        app.state().confirming
    };
    app.send(browse("")).await;
    eventually(async || {
        app.send(Event::Refresh).await;
        app.state().listing.filter(|l| !l.commit.is_empty())
    })
    .await;
    assert_eq!(
        asked("song").await,
        Some(Confirmation::DeleteWithHistory {
            path: "song".into(),
            folder: true,
        })
    );
    app.send(Event::Cancel).await;

    app.send(browse("song")).await;
    assert_eq!(
        asked("song/mix.bin").await,
        Some(Confirmation::DeleteWithHistory {
            path: "song/mix.bin".into(),
            folder: false,
        })
    );
    app.send(Event::Confirm).await;
    assert_eq!(app.state().notice, None);
    assert!(!studio.join("song/mix.bin").exists());
}

/// Records every state drawn.
struct Drawing {
    desk: Desk,
    drawn: Arc<Mutex<Vec<State>>>,
}

#[async_trait::async_trait]
impl Host for Drawing {
    fn render(&self, state: &State) {
        self.drawn.lock().unwrap().push(state.clone());
    }

    fn recall(&self, key: Key) -> Option<String> {
        self.desk.recall(key)
    }

    fn remember(&self, key: Key, value: Option<&str>) {
        self.desk.remember(key, value)
    }

    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>> {
        self.desk.save(name).await
    }

    async fn choose_folder(&self) -> Option<String> {
        self.desk.choose_folder().await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_shown_again_draws_what_it_last_listed_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (remote, studio) = (dir.path().join("remote"), dir.path().join("studio"));
    member(&studio, &remote, "studio");
    fs::create_dir_all(studio.join("song")).unwrap();
    fs::write(studio.join("song/mix.bin"), vec![7u8; 1000]).unwrap();
    fs::write(studio.join("notes.txt"), b"notes").unwrap();
    let drawn = Arc::new(Mutex::new(Vec::new()));
    let app = App::new(Drawing {
        desk: Desk {
            folder: chosen(&studio),
            downloads: dir.path().to_path_buf(),
            kept: Kept::default(),
            told: Told::default(),
        },
        drawn: drawn.clone(),
    });
    app.start().await;
    app.send(Event::ChooseFolder).await;
    app.send(Event::OpenFolder).await;
    let browse = |path: &str| {
        Event::Navigate(Route::Browser {
            commit: None,
            path: path.into(),
        })
    };
    app.send(browse("")).await;
    app.send(browse("song")).await;
    assert_eq!(app.state().listing.map(|l| l.path).as_deref(), Some("song"));

    drawn.lock().unwrap().clear();
    app.send(browse("")).await;
    let drawn = drawn.lock().unwrap();
    let first = drawn
        .iter()
        .find(|state| matches!(&state.route, Route::Browser { path, .. } if path.is_empty()))
        .unwrap();
    let listed = first.listing.as_ref().unwrap();
    assert_eq!(listed.path, "");
    assert!(listed.entries.iter().any(|entry| entry.name == "notes.txt"));
    assert!(first.loading);
    assert!(!app.state().loading);
}
