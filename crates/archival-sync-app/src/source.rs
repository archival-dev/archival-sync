//! Where a folder is read from: its copy synced on this machine, or the hosted service.

#[cfg(all(feature = "cloud", not(feature = "folder")))]
use crate::remote::Remote;
#[cfg(feature = "folder")]
use crate::text;
use crate::{event::At, host::Answer};
use archival_sync::ui;
#[cfg(feature = "folder")]
use archival_sync::Hash;
#[cfg(feature = "folder")]
use archival_sync_client::folder::Folder;
#[cfg(feature = "folder")]
use std::sync::Arc;
use std::{collections::BTreeMap, ops::Range};

pub(crate) enum Source {
    #[cfg(feature = "folder")]
    Folder(Arc<Folder>),
    #[cfg(all(feature = "cloud", not(feature = "folder")))]
    Remote(Box<Remote>),
}

#[cfg(feature = "folder")]
fn hash(hex: &str) -> Answer<Hash> {
    Hash::from_hex(hex).ok_or_else(|| "malformed hash".to_string())
}

impl Source {
    pub(crate) async fn heads(&self) -> Answer<ui::Heads> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder.heads().await.map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.heads().await,
        }
    }

    pub(crate) async fn owner(&self) -> Answer<bool> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder.owner().await.map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.owner().await,
        }
    }

    pub(crate) async fn activity(
        &self,
        limit: usize,
        deleted: ui::Deleted,
    ) -> Answer<Vec<ui::Session>> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder.activity(limit, deleted).await.map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.activity(limit, deleted).await,
        }
    }

    /// A folder as of `commit`, or as of main.
    pub(crate) async fn list(
        &self,
        commit: Option<&str>,
        path: &str,
        deleted: ui::Deleted,
    ) -> Answer<ui::Listing> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder
                .list(commit.map(hash).transpose()?, path, deleted)
                .await
                .map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.list(commit, path, deleted).await,
        }
    }

    /// What is in a synced folder on disk, before main is read.
    #[cfg(feature = "folder")]
    pub(crate) async fn on_disk(&self, path: &str) -> Answer<ui::Listing> {
        let Source::Folder(folder) = self;
        folder.on_disk(path).await.map_err(text)
    }

    pub(crate) async fn graph(&self, path: &str, deleted: ui::Deleted) -> Answer<ui::Graph> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder.graph(path, deleted).await.map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.graph(path, deleted).await,
        }
    }

    pub(crate) async fn read(&self, path: &str, at: &At, range: Range<u64>) -> Answer<Vec<u8>> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => match at {
                At::Rev(rev) => folder.read(path, hash(rev)?, range).await.map_err(text),
                At::Commit(commit) => folder
                    .read_at(hash(commit)?, path, range)
                    .await
                    .map_err(text),
            },
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.read(path, at, range).await,
        }
    }

    pub(crate) async fn reset(&self, path: &str, rev: &str) -> Answer<()> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder.reset(path, hash(rev)?).await.map(drop).map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.reset(path, rev).await,
        }
    }

    pub(crate) async fn promote(&self, path: &str, rev: &str) -> Answer<()> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder
                .promote(path, hash(rev)?)
                .await
                .map(drop)
                .map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.promote(path, rev).await,
        }
    }

    pub(crate) async fn reset_folder(&self, path: &str, commit: &str) -> Answer<()> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder
                .reset_folder(path, hash(commit)?)
                .await
                .map(drop)
                .map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.reset_folder(path, commit).await,
        }
    }

    pub(crate) async fn purge(&self, path: &str) -> Answer<()> {
        if !self.owner().await? {
            return Err("only the folder's owner can delete a file with its history".into());
        }
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => folder.purge(path).await.map(drop).map_err(text),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(remote) => remote.purge(path).await,
        }
    }

    /// Paths checked out here and the revision each is held at; `None` without a folder.
    pub(crate) fn pins(&self) -> Answer<Option<BTreeMap<String, String>>> {
        match self {
            #[cfg(feature = "folder")]
            Source::Folder(folder) => Ok(Some(
                folder
                    .pins()
                    .map_err(text)?
                    .into_iter()
                    .map(|(path, rev)| (path, rev.to_hex()))
                    .collect(),
            )),
            #[cfg(all(feature = "cloud", not(feature = "folder")))]
            Source::Remote(_) => Ok(None),
        }
    }

    #[cfg(feature = "folder")]
    pub(crate) async fn check_out(&self, path: &str, rev: &str) -> Answer<()> {
        let Source::Folder(folder) = self;
        folder.check_out(path, hash(rev)?).await.map_err(text)
    }

    #[cfg(feature = "folder")]
    pub(crate) async fn return_to_main(&self, path: &str) -> Answer<()> {
        let Source::Folder(folder) = self;
        folder.return_to_main(path).await.map(drop).map_err(text)
    }
}
