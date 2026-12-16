use archival_sync_app::{At, Connection, Event, Route};
use archival_sync_client::{init, set_remote, Identity};
use archival_sync_uniffi::{Engine, Shell, State};
use std::{
    fs,
    future::Future,
    path::PathBuf,
    pin::pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::Duration,
};

struct Desk {
    folder: PathBuf,
    downloads: PathBuf,
    drawn: Mutex<Option<State>>,
}

#[async_trait::async_trait]
impl Shell for Desk {
    fn render(&self, state: State) {
        *self.drawn.lock().unwrap() = Some(state);
    }

    async fn choose_folder(&self) -> Option<String> {
        Some(self.folder.display().to_string())
    }

    async fn choose_save_path(&self, name: String) -> Option<String> {
        Some(self.downloads.join(name).display().to_string())
    }

    fn open_url(&self, _: String) {}

    fn open_badge_settings(&self) {}

    fn show(&self) {}
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    loop {
        match future.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(output) => return output,
            Poll::Pending => thread::park(),
        }
    }
}

fn eventually<T>(desk: &Desk, check: impl Fn(&State) -> Option<T>) -> T {
    for _ in 0..100 {
        if let Some(found) = desk.drawn.lock().unwrap().as_ref().and_then(&check) {
            return found;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("did not happen in time");
}

#[test]
fn a_shell_sets_up_a_folder_syncs_it_and_downloads_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let (remote, studio, downloads, config) =
        (at("remote"), at("studio"), at("downloads"), at("config"));
    fs::create_dir_all(&studio).unwrap();
    fs::create_dir_all(&downloads).unwrap();
    let identity = Identity {
        machine: "studio".into(),
        user: "studio".into(),
    };
    init(&studio, &identity).unwrap();
    set_remote(&studio, remote.to_str().unwrap()).unwrap();

    let desk = Arc::new(Desk {
        folder: studio.clone(),
        downloads: downloads.clone(),
        drawn: Mutex::default(),
    });
    let engine = Engine::new(desk.clone(), config.display().to_string(), None);
    assert!(desk.drawn.lock().unwrap().is_none());
    wait(engine.start());
    let first = desk.drawn.lock().unwrap().clone().unwrap();
    assert_eq!(first.connection, Connection::None);
    assert_eq!(engine.state(), first);

    engine.send(Event::ChooseFolder);
    eventually(&desk, |state| state.folder.as_ref()?.chosen.clone());
    engine.send(Event::OpenFolder);
    eventually(&desk, |state| {
        (state.connection == Connection::Connected).then_some(())
    });
    let remembered = if cfg!(feature = "cloud") {
        "folder"
    } else {
        "bucket-folder"
    };
    assert_eq!(
        fs::read_to_string(config.join(remembered)).unwrap().trim(),
        studio.display().to_string()
    );

    fs::write(studio.join("mix.bin"), vec![7u8; 200_000]).unwrap();
    engine.send(Event::SyncNow);
    eventually(&desk, |state| {
        let synced = &state.folder.as_ref()?.synced;
        assert_eq!(synced.error, None);
        synced.at_ms
    });
    assert!(remote.read_dir().unwrap().next().is_some());
    engine.send(Event::Navigate(Route::Graph {
        path: "mix.bin".into(),
        node: None,
    }));
    let rev = eventually(&desk, |state| {
        let graph = state.graph.as_ref()?;
        (graph.path == "mix.bin").then(|| graph.nodes.first().map(|node| node.id.clone()))?
    });
    engine.send(Event::Download {
        path: "mix.bin".into(),
        size: 200_000,
        at: At::Rev(rev),
    });
    eventually(&desk, |_| {
        fs::read(downloads.join("mix.bin"))
            .ok()
            .filter(|bytes| bytes.len() == 200_000)
    });
}
