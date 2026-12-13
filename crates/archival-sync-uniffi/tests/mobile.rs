#![cfg(not(feature = "folder"))]

use archival_sync_app::{At, Connection, Event, Membership, Route};
use archival_sync_uniffi::{Engine, Shell, State};
use std::{
    env, fs,
    future::Future,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::PathBuf,
    pin::pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::Duration,
};

#[derive(Default)]
struct Phone {
    drawn: Mutex<Option<State>>,
    token: Mutex<Option<String>>,
    asked_to_sign_in: AtomicBool,
    /// Where downloads go; without one the person declines them.
    downloads: Option<PathBuf>,
    saved: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Shell for Phone {
    fn render(&self, state: State) {
        *self.drawn.lock().unwrap() = Some(state);
    }

    async fn session_token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }

    fn sign_in(&self) {
        self.asked_to_sign_in.store(true, Ordering::SeqCst);
    }

    async fn sign_out(&self) {
        *self.token.lock().unwrap() = None;
    }

    async fn save_path(&self, name: String) -> Option<String> {
        let path = self.downloads.as_ref()?.join(name);
        Some(path.display().to_string())
    }

    fn saved(&self, path: String) {
        self.saved.lock().unwrap().push(path);
    }

    fn open_url(&self, _: String) {}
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

fn eventually<T>(phone: &Phone, check: impl Fn(&State) -> Option<T>) -> T {
    for _ in 0..100 {
        if let Some(found) = phone.drawn.lock().unwrap().as_ref().and_then(&check) {
            return found;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("did not happen in time");
}

const BILLING: &str = r#"{"plan":"free","standing":"ok","bytes":0,"freeBytes":5,"includedBytes":100,"blockBytes":10,"extraBlocks":0}"#;
const FOLDERS: &str = r#"[{"id":"f1","name":"studio","status":"owner","bytes":12}]"#;

/// A stand-in for the hosted service's account endpoints, at the address it answers with. It
/// refuses any bearer but `session`.
fn service(session: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            let headers: Vec<String> = lines
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            let authorized = headers
                .iter()
                .any(|line| line.to_lowercase() == format!("authorization: bearer {session}"));
            let path = request.split(' ').nth(1).unwrap();
            let (status, body) = match path.split('?').next().unwrap() {
                _ if !authorized => ("401 Unauthorized", r#"{"error":"not signed in"}"#),
                "/api/account" => ("200 OK", BILLING),
                "/api/folders" => ("200 OK", FOLDERS),
                "/api/invitations" => ("200 OK", "[]"),
                _ => ("404 Not Found", r#"{"error":"not found"}"#),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

#[test]
fn a_shell_signs_in_lists_the_accounts_folders_and_signs_out() {
    let config = tempfile::tempdir().unwrap();
    let phone = Arc::new(Phone::default());
    let engine = Engine::new(
        phone.clone(),
        config.path().display().to_string(),
        service("session-1"),
    );
    assert!(phone.drawn.lock().unwrap().is_none());
    wait(engine.start());
    let first = phone.drawn.lock().unwrap().clone().unwrap();
    assert_eq!(first.account.as_ref().unwrap().signed_in, None);
    assert_eq!(first.folder, None);
    assert_eq!(engine.state(), first);

    engine.send(Event::Session { user: None });
    eventually(&phone, |state| {
        (state.account.as_ref()?.signed_in == Some(false)).then_some(())
    });
    engine.send(Event::SignIn);
    for _ in 0..100 {
        if phone.asked_to_sign_in.load(Ordering::SeqCst) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(phone.asked_to_sign_in.load(Ordering::SeqCst));

    *phone.token.lock().unwrap() = Some("session-1".into());
    engine.send(Event::Session {
        user: Some("Ada".into()),
    });
    let folders = eventually(&phone, |state| state.account.as_ref()?.folders.clone());
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].name, "studio");
    assert_eq!(folders[0].status, Membership::Owner);
    let account = engine.state().account.unwrap();
    assert_eq!(account.user.as_deref(), Some("Ada"));
    assert_eq!(engine.state().notice, None);

    engine.send(Event::SignOut);
    eventually(&phone, |state| {
        let account = state.account.as_ref()?;
        (account.signed_in == Some(false) && account.folders.is_none()).then_some(())
    });
    assert_eq!(*phone.token.lock().unwrap(), None);
}

/// Run by archival-sync-cloud's `tests/api.mjs` against the control plane, with a member's session
/// and a folder of theirs that holds `mix.bin`.
#[test]
#[ignore = "needs a running control plane"]
fn a_signed_in_shell_opens_a_folder_and_downloads_from_it() {
    let var = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let (service, session, folder) = (
        var("ARCHIVAL_SYNC_TEST_SERVICE"),
        var("ARCHIVAL_SYNC_TEST_SESSION"),
        var("ARCHIVAL_SYNC_TEST_FOLDER"),
    );
    let dir = tempfile::tempdir().unwrap();
    let (config, downloads) = (dir.path().join("config"), dir.path().join("downloads"));
    fs::create_dir_all(&downloads).unwrap();
    let phone = Arc::new(Phone {
        token: Mutex::new(Some(session)),
        downloads: Some(downloads.clone()),
        ..Phone::default()
    });
    let engine = Engine::new(phone.clone(), config.display().to_string(), service);
    wait(engine.start());

    engine.send(Event::Session {
        user: Some("Ada".into()),
    });
    let folders = eventually(&phone, |state| state.account.as_ref()?.folders.clone());
    assert!(folders.iter().any(|listed| listed.id == folder));

    engine.send(Event::OpenHosted {
        folder: folder.clone(),
    });
    eventually(&phone, |state| {
        assert_eq!(state.notice, None);
        let shown = state.account.as_ref()?.current.as_ref()?;
        (state.connection == Connection::Connected && shown.id == folder).then_some(())
    });
    let sessions = eventually(&phone, |state| state.sessions.clone());
    assert!(sessions.iter().any(|session| session
        .changes
        .iter()
        .any(|change| change.path == "mix.bin")));

    engine.send(Event::Navigate(Route::Browser {
        commit: None,
        path: String::new(),
    }));
    let listing = eventually(&phone, |state| state.listing.clone());
    let listed = listing.entries.iter().find(|entry| entry.name == "mix.bin");
    let size = listed.unwrap().size.unwrap();

    engine.send(Event::Navigate(Route::Graph {
        path: "mix.bin".into(),
        node: None,
    }));
    let rev = eventually(&phone, |state| {
        let graph = state.graph.as_ref()?;
        (graph.path == "mix.bin").then(|| graph.nodes.first().map(|node| node.id.clone()))?
    });

    for at in [At::Rev(rev), At::Commit(listing.commit)] {
        phone.saved.lock().unwrap().clear();
        engine.send(Event::Download {
            path: "mix.bin".into(),
            size,
            at,
        });
        let saved = eventually(&phone, |state| {
            assert_eq!(state.notice, None);
            phone.saved.lock().unwrap().first().cloned()
        });
        assert_eq!(saved, downloads.join("mix.bin").display().to_string());
        assert_eq!(fs::metadata(saved).unwrap().len(), size);
        eventually(&phone, |state| state.working.is_none().then_some(()));
    }

    engine.send(Event::Disconnect);
    eventually(&phone, |state| {
        let closed = state.account.as_ref()?.current.is_none();
        (state.connection == Connection::None && closed).then_some(())
    });
}
