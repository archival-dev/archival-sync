//! The app without a window, for tests. Events arrive as JSON lines on stdin; each state leaves as
//! `{"state": …}` on stdout, and each address the app would open as `{"open": …}`.
//!
//! `headless <folder> [<downloads>]`: choosing a folder answers `<folder>`, and downloads are
//! written into `<downloads>`.

use archival_sync_app::{Answer, App, Event, Host, Key, Save, State};
use std::{collections::HashMap, env, io::Write, path::PathBuf, sync::Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};

struct Headless {
    folder: String,
    downloads: Option<PathBuf>,
    kept: Mutex<HashMap<&'static str, String>>,
}

fn line(value: serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
}

struct File(std::fs::File);

#[async_trait::async_trait]
impl Save for File {
    async fn write(&mut self, part: Vec<u8>) -> Answer<()> {
        self.0.write_all(&part).map_err(|e| e.to_string())
    }

    async fn finish(self: Box<Self>) -> Answer<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl Host for Headless {
    fn render(&self, state: &State) {
        line(serde_json::json!({ "state": state }));
    }

    fn recall(&self, key: Key) -> Option<String> {
        self.kept.lock().unwrap().get(key.as_str()).cloned()
    }

    fn remember(&self, key: Key, value: Option<&str>) {
        let mut kept = self.kept.lock().unwrap();
        match value {
            Some(value) => kept.insert(key.as_str(), value.to_string()),
            None => kept.remove(key.as_str()),
        };
    }

    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>> {
        let Some(downloads) = &self.downloads else {
            return Ok(None);
        };
        let file = std::fs::File::create(downloads.join(name)).map_err(|e| e.to_string())?;
        Ok(Some(Box::new(File(file))))
    }

    async fn choose_folder(&self) -> Option<String> {
        Some(self.folder.clone())
    }

    fn open_url(&self, url: &str) {
        line(serde_json::json!({ "open": url }));
    }

    #[cfg(feature = "cloud")]
    fn service(&self) -> String {
        env::var("ARCHIVAL_SYNC_SERVICE").expect("ARCHIVAL_SYNC_SERVICE names the service")
    }
}

#[tokio::main]
async fn main() {
    let mut args = env::args().skip(1);
    let app = App::new(Headless {
        folder: args.next().expect("usage: headless <folder> [<downloads>]"),
        downloads: args.next().map(PathBuf::from),
        kept: Mutex::default(),
    });
    app.start().await;
    let mut events = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(event)) = events.next_line().await {
        let event: Event = serde_json::from_str(&event).expect("an event as JSON");
        let app = app.clone();
        tokio::spawn(async move { app.send(event).await });
    }
}
