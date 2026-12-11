use archival_sync_app::{Answer, App, Event, Host, Key, Save, State};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

/// A host whose hosted service is at `service` and whose folder choice is `folder`.
struct Desk {
    folder: PathBuf,
    service: String,
}

#[async_trait::async_trait]
impl Host for Desk {
    fn render(&self, _: &State) {}

    fn recall(&self, _: Key) -> Option<String> {
        None
    }

    fn remember(&self, _: Key, _: Option<&str>) {}

    async fn save(&self, _: &str) -> Answer<Option<Box<dyn Save>>> {
        Ok(None)
    }

    async fn choose_folder(&self) -> Option<String> {
        Some(self.folder.display().to_string())
    }

    fn service(&self) -> String {
        self.service.clone()
    }
}

/// A service where no enrollment is ever approved, and how many times it was asked.
fn unapproving() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 4096]);
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
        }
    });
    (service, asked)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_enrollment_is_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let (service, asked) = unapproving();
    let app = App::new(Desk {
        folder: dir.path().to_path_buf(),
        service,
    });
    app.start().await;
    app.send(Event::ChooseFolder).await;

    let joining = tokio::spawn({
        let app = app.clone();
        async move {
            app.send(Event::JoinNetwork {
                machine: "studio".into(),
            })
            .await
        }
    });
    while asked.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(app.state().folder.unwrap().setting_up);

    app.send(Event::CancelSetup).await;
    let folder = app.state().folder.unwrap();
    assert!(!folder.setting_up);
    assert_eq!(folder.chosen, Some(dir.path().display().to_string()));

    tokio::time::timeout(Duration::from_secs(10), joining)
        .await
        .unwrap()
        .unwrap();
    let state = app.state();
    assert_eq!(state.notice, None);
    assert!(!state.folder.unwrap().setting_up);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
