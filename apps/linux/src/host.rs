use archival_sync_app::{Answer, FileStatus, Host, Key, Save, State};
use archival_sync_badges::Server as Badges;
use async_channel::Sender;
use std::{fs, io::Write, path::PathBuf, sync::Arc};
use tokio::sync::oneshot;

/// What reaches the main loop from the engine's threads and the status icon.
pub enum ToUi {
    State(Box<State>),
    ChooseFolder(oneshot::Sender<Option<PathBuf>>),
    Save(String, oneshot::Sender<Option<PathBuf>>),
    Open(String),
    Show,
    /// Show the history of the file at this path.
    ShowPath(String),
    Settings,
    Quit,
}

pub struct LinuxHost {
    pub ui: Sender<ToUi>,
    pub config: PathBuf,
    pub badges: Arc<Badges>,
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
impl Host for LinuxHost {
    fn render(&self, state: &State) {
        let folders = state.folder.iter().flat_map(|folder| &folder.folders);
        let roots: Vec<PathBuf> = folders.map(|folder| PathBuf::from(&folder.path)).collect();
        self.badges.set_roots(&roots);
        let _ = self.ui.try_send(ToUi::State(Box::new(state.clone())));
    }

    fn statuses_changed(&self, changed: &[(PathBuf, Option<FileStatus>)]) {
        for (path, status) in changed {
            self.badges.changed(path, status.map(FileStatus::as_str));
        }
    }

    fn recall(&self, key: Key) -> Option<String> {
        fs::read_to_string(self.config.join(key.as_str())).ok()
    }

    fn remember(&self, key: Key, value: Option<&str>) {
        let path = self.config.join(key.as_str());
        let _ = match value {
            Some(value) => fs::create_dir_all(&self.config).and_then(|()| fs::write(path, value)),
            None => fs::remove_file(path),
        };
    }

    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>> {
        let (answer, chosen) = oneshot::channel();
        let _ = self.ui.try_send(ToUi::Save(name.to_string(), answer));
        let Ok(Some(path)) = chosen.await else {
            return Ok(None);
        };
        let file = fs::File::create(path).map_err(|e| e.to_string())?;
        Ok(Some(Box::new(File(file))))
    }

    async fn choose_folder(&self) -> Option<String> {
        let (answer, chosen) = oneshot::channel();
        let _ = self.ui.try_send(ToUi::ChooseFolder(answer));
        Some(chosen.await.ok()??.display().to_string())
    }

    fn open_badge_settings(&self) {
        self.open_url(concat!(
            env!("CARGO_PKG_REPOSITORY"),
            "#file-manager-badges"
        ));
    }

    fn open_url(&self, url: &str) {
        let _ = self.ui.try_send(ToUi::Open(url.to_string()));
    }

    #[cfg(feature = "cloud")]
    fn service(&self) -> String {
        std::env::var("ARCHIVAL_SYNC_SERVICE")
            .unwrap_or_else(|_| archival_sync_app::DEFAULT_SERVICE.into())
    }
}
