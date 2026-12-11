//! A synced folder as an app uses it: one sync or change at a time, a watch loop, and the
//! network's views read from the local store.

use crate::{remote, Client, Credentials, Options, Remote, Result, Summary, STATE_DIR};
use archival_sync::{ui, Hash, RefName, RevId, Store};
use notify::{RecursiveMode, Watcher};
use std::{collections::BTreeMap, ops::Range, path::Path, time::Duration};
use tokio::sync::{mpsc, Mutex};

const REMOTE_POLL: Duration = Duration::from_secs(5);

/// What a watched folder reports as it happens.
pub enum Watched<'a> {
    /// Something in the folder changed; a sync follows once it settles.
    Changed,
    Synced(&'a Result<Summary>),
}

pub struct Folder {
    client: Client<Remote>,
    /// Held by whatever is syncing or changing the folder.
    turn: Mutex<()>,
}

impl Folder {
    pub fn open(root: &Path, credentials: &impl Credentials) -> Result<Self> {
        let location =
            remote(root)?.ok_or_else(|| crate::Error::Invalid("no remote configured".into()))?;
        let client = Client::open(
            root,
            Remote::open(&location, credentials)?,
            Options::default(),
        )?;
        Ok(Self {
            client,
            turn: Mutex::new(()),
        })
    }

    pub fn client(&self) -> &Client<Remote> {
        &self.client
    }

    pub async fn sync(&self) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.sync().await
    }

    /// Syncs whenever the folder changes and every few seconds, reporting each change and sync to
    /// `on`.
    pub async fn watch(&self, mut on: impl FnMut(Watched)) -> Result<()> {
        let (events, mut changed) = mpsc::unbounded_channel();
        // `notify` reports paths under the path watched, which on Windows lacks the `\\?\` prefix
        // `canonicalize` adds, so the state directory is matched both ways.
        let root = self.client.root();
        let state_dirs = [root.join(STATE_DIR), root.canonicalize()?.join(STATE_DIR)];
        let outside = move |path: &Path| !state_dirs.iter().any(|dir| path.starts_with(dir));
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.is_ok_and(|e| e.paths.iter().any(|p| outside(p))) {
                    let _ = events.send(());
                }
            })
            .map_err(watch_failed)?;
        watcher
            .watch(self.client.root(), RecursiveMode::Recursive)
            .map_err(watch_failed)?;
        loop {
            on(Watched::Synced(&self.sync().await));
            tokio::select! {
                _ = changed.recv() => {
                    on(Watched::Changed);
                    tokio::time::sleep(Options::default().settle).await;
                    while changed.try_recv().is_ok() {}
                }
                _ = tokio::time::sleep(REMOTE_POLL) => {}
            }
        }
    }

    async fn main(&self) -> Result<Option<Hash>> {
        let refs = self.client.local().refs().await?;
        Ok(refs
            .into_iter()
            .find(|(name, _)| *name == RefName::main())
            .map(|(_, hash)| hash))
    }

    pub async fn network(&self) -> Result<ui::Network> {
        Ok(ui::network(self.client.local()).await?)
    }

    pub async fn activity(&self, limit: usize) -> Result<Vec<ui::Session>> {
        match self.main().await? {
            Some(main) => Ok(ui::activity(self.client.local(), main, limit).await?),
            None => Ok(Vec::new()),
        }
    }

    /// The folder at `commit`, or at main.
    pub async fn list(&self, commit: Option<Hash>, path: &str) -> Result<ui::Listing> {
        match commit.or(self.main().await?) {
            Some(commit) => Ok(ui::list(self.client.local(), commit, path).await?),
            None => Ok(ui::Listing {
                commit: String::new(),
                path: path.to_string(),
                entries: Vec::new(),
            }),
        }
    }

    pub async fn graph(&self, path: &str) -> Result<ui::Graph> {
        match self.main().await? {
            Some(main) => Ok(ui::graph(self.client.local(), main, path).await?),
            None => Ok(ui::Graph {
                path: path.to_string(),
                folder: true,
                lanes: Vec::new(),
                nodes: Vec::new(),
            }),
        }
    }

    pub async fn read(&self, path: &str, rev: Hash, range: Range<u64>) -> Result<Vec<u8>> {
        let main = self
            .main()
            .await?
            .ok_or_else(|| crate::Error::Invalid("network has no main yet".into()))?;
        Ok(ui::read(self.client.local(), main, path, rev, range).await?)
    }

    pub async fn read_at(&self, commit: Hash, path: &str, range: Range<u64>) -> Result<Vec<u8>> {
        Ok(ui::read_at(self.client.local(), commit, path, range).await?)
    }

    /// Paths checked out on this machine and the revision each is held at.
    pub fn pins(&self) -> Result<BTreeMap<String, RevId>> {
        self.client.pins()
    }

    pub async fn reset(&self, path: &str, rev: RevId) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.reset(path, rev).await
    }

    pub async fn reset_folder(&self, folder: &str, commit: Hash) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.reset_folder(folder, commit).await
    }

    pub async fn promote(&self, path: &str, rev: RevId) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.promote(path, rev).await
    }

    pub async fn check_out(&self, path: &str, rev: RevId) -> Result<()> {
        let _turn = self.turn.lock().await;
        self.client.checkout(path, rev).await
    }

    pub async fn return_to_main(&self, path: &str) -> Result<Summary> {
        let _turn = self.turn.lock().await;
        self.client.return_to_main(path).await
    }
}

fn watch_failed(error: notify::Error) -> crate::Error {
    crate::Error::Invalid(format!("watching the folder: {error}"))
}
