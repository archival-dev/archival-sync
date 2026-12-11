#![allow(dead_code)]

use archival_sync_app::{Answer, FileStatus, Host, Key, Save, State};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

pub type Kept = Arc<Mutex<HashMap<&'static str, String>>>;
pub type Chosen = Arc<Mutex<PathBuf>>;
pub type Told = Arc<Mutex<Vec<(PathBuf, Option<FileStatus>)>>>;

pub fn chosen(folder: &std::path::Path) -> Chosen {
    Arc::new(Mutex::new(folder.to_path_buf()))
}

/// A host with no screen: it answers a folder choice with `folder`, saves into `downloads`, keeps
/// what it is told to remember in `kept`, and lists every status change it is told of in `told`.
pub struct Desk {
    pub folder: Chosen,
    pub downloads: PathBuf,
    pub kept: Kept,
    pub told: Told,
}

struct File(fs::File);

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
impl Host for Desk {
    fn render(&self, _: &State) {}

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
        let file = fs::File::create(self.downloads.join(name)).map_err(|e| e.to_string())?;
        Ok(Some(Box::new(File(file))))
    }

    fn statuses_changed(&self, changed: &[(PathBuf, Option<FileStatus>)]) {
        self.told.lock().unwrap().extend_from_slice(changed);
    }

    async fn choose_folder(&self) -> Option<String> {
        Some(self.folder.lock().unwrap().display().to_string())
    }
}

pub async fn eventually<T>(mut check: impl AsyncFnMut() -> Option<T>) -> T {
    for _ in 0..100 {
        if let Some(found) = check().await {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("did not happen in time");
}
