//! History as plain values for the UIs: hashes and session ids as hex, times in milliseconds.

use crate::{
    blob,
    commit::{Commit, CommitKind, SessionId},
    graph::{self, History, Nodes},
    index::{Index, RevRecord},
    purge::Purges,
    store::get_ref,
    tree, Entry, Error, Hash, RefName, Result, Store,
};
use serde::Serialize;
use std::ops::Range;

/// What becomes of revisions whose content was deleted with the file's history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deleted {
    #[default]
    Hide,
    Show,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Heads {
    pub main: Option<String>,
    pub machines: Vec<Machine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub id: String,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub machine: String,
    pub user: String,
    pub first_ms: u64,
    pub last_ms: u64,
    pub new_bytes: u64,
    /// How many changes the session made.
    pub change_count: u32,
    /// The newest [`SESSION_CHANGES`] of them, oldest first.
    pub changes: Vec<Change>,
    /// How many of its changes are older than those in `changes`.
    pub earlier: u32,
}

/// How many of a session's changes [`activity`] reads.
pub const SESSION_CHANGES: usize = 25;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub path: String,
    pub rev: String,
    pub commit: String,
    pub time_ms: u64,
    pub kind: Kind,
    /// `None` when the change deleted the file.
    pub size: Option<u64>,
    pub new_bytes: u64,
    pub detached: bool,
    /// Its content was deleted with the file's history.
    pub deleted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Edit,
    Merge,
    Reset,
    Promote,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub commit: String,
    pub path: String,
    pub entries: Vec<ListingEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct ListingEntry {
    pub name: String,
    pub path: String,
    /// `None` for a folder.
    pub size: Option<u64>,
    /// Its content was deleted with the file's history.
    pub deleted: bool,
    /// What is on this machine here has not all reached main yet, where a synced folder says so.
    pub syncing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub path: String,
    /// Nodes are commits in a folder's graph and revisions in a file's.
    pub folder: bool,
    /// Lane 0 is main; the rest are machines.
    pub lanes: Vec<String>,
    /// Newest first.
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub commit: String,
    pub row: u32,
    pub lane: u32,
    /// Rows of the nodes this one was made from.
    pub parents: Vec<u32>,
    pub machine: String,
    pub user: String,
    pub session: String,
    pub time_ms: u64,
    pub kind: Kind,
    /// Files the node changed.
    pub paths: u32,
    /// Size of the file at this revision; `None` in a folder's graph or when deleted.
    pub size: Option<u64>,
    pub head: bool,
    pub on_main: bool,
    /// Not on main and nothing was made from it.
    pub tip: bool,
    pub detached: bool,
    /// Its content was deleted with the file's history; in a folder's graph, every file it changed.
    pub deleted: bool,
}

fn session_id(id: SessionId) -> String {
    format!("{:032x}", id.0)
}

fn kind(kind: CommitKind) -> Kind {
    match kind {
        CommitKind::Edit => Kind::Edit,
        CommitKind::Merge => Kind::Merge,
        CommitKind::Reset => Kind::Reset,
        CommitKind::Promote => Kind::Promote,
    }
}

fn size(entry: &Option<Entry>) -> Option<u64> {
    match entry {
        Some(Entry::File { blob, .. }) => Some(blob.size),
        _ => None,
    }
}

fn change(record: RevRecord, deleted: bool) -> Change {
    Change {
        deleted,
        size: size(&record.entry),
        path: record.path,
        rev: record.rev.to_hex(),
        commit: record.commit.to_hex(),
        time_ms: record.hlc.ms,
        kind: kind(record.kind),
        new_bytes: record.new_bytes,
        detached: record.detached,
    }
}

async fn index_at<S: Store>(store: &S, main: Hash) -> Result<Index> {
    Index::of_commit(store, &Commit::load(store, main).await?).await
}

pub async fn heads<S: Store>(store: &S) -> Result<Heads> {
    let mut heads = Heads {
        main: None,
        machines: Vec::new(),
    };
    for (name, hash) in store.refs().await? {
        if name == RefName::main() {
            heads.main = Some(hash.to_hex());
        } else if let Some(id) = name.machine_id() {
            heads.machines.push(Machine {
                id: id.to_string(),
                head: hash.to_hex(),
            });
        }
    }
    Ok(heads)
}

/// The `limit` most recently active sessions on main, newest first.
pub async fn activity<S: Store>(
    store: &S,
    main: Hash,
    limit: usize,
    deleted: Deleted,
) -> Result<Vec<Session>> {
    let purges = Purges::load(store).await?;
    let index = index_at(store, main).await?;
    let mut sessions = index.sessions(store).await?;
    sessions.sort_by_key(|(id, record)| std::cmp::Reverse((record.last, *id)));
    sessions.truncate(limit);
    let mut out = Vec::with_capacity(sessions.len());
    for (id, record) in sessions {
        let mut changes: Vec<Change> = Vec::new();
        let latest = index
            .latest_session_changes(store, id, SESSION_CHANGES)
            .await?;
        let earlier = record.changes.saturating_sub(latest.len() as u32);
        for record in latest {
            let hidden = purges.hides_record(store, &index, &record).await?;
            if !(hidden && deleted == Deleted::Hide) {
                changes.push(change(record, hidden));
            }
        }
        if changes.is_empty() {
            continue;
        }
        out.push(Session {
            id: session_id(id),
            machine: record.machine,
            user: record.user,
            first_ms: record.first.ms,
            last_ms: record.last.ms,
            new_bytes: record.new_bytes,
            change_count: record.changes,
            changes,
            earlier,
        });
    }
    Ok(out)
}

/// A folder as of `commit`: folders first, then files, each by name. A folder not there is empty.
pub async fn list<S: Store>(
    store: &S,
    commit: Hash,
    path: &str,
    deleted: Deleted,
) -> Result<Listing> {
    let path = path.trim_matches('/');
    let purges = Purges::load(store).await?;
    let Commit {
        tree: root, hlc, ..
    } = Commit::load(store, commit).await?;
    let dir = if path.is_empty() {
        Some(root)
    } else {
        match tree::get(store, root, path).await? {
            Some(Entry::Dir { root }) => Some(root),
            Some(Entry::File { .. }) => {
                return Err(Error::Invalid(format!("{path} is not a folder")))
            }
            None => None,
        }
    };
    let index = match get_ref(store, &RefName::main()).await? {
        Some(main) if !purges.is_empty() => Some(index_at(store, main).await?),
        _ => None,
    };
    let mut entries = Vec::new();
    let listed = match dir {
        Some(dir) => tree::list(store, dir).await?,
        None => Vec::new(),
    };
    for (name, entry) in listed {
        let path = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}/{name}")
        };
        let gone = match (&entry, &index) {
            (Entry::Dir { .. }, _) => purges.hides_folder(&path, hlc),
            (Entry::File { blob, .. }, Some(index)) => {
                purges.hides(&path, hlc) || purges.lost(store, index, &path, &blob.hash).await?
            }
            (Entry::File { .. }, None) => purges.hides(&path, hlc),
        };
        if !(gone && deleted == Deleted::Hide) {
            entries.push(ListingEntry {
                path,
                name,
                size: size(&Some(entry)),
                deleted: gone,
                syncing: false,
            });
        }
    }
    entries.sort_by(|a, b| (a.size.is_some(), &a.name).cmp(&(b.size.is_some(), &b.name)));
    Ok(Listing {
        commit: commit.to_hex(),
        path: path.to_string(),
        entries,
    })
}

pub async fn graph<S: Store>(store: &S, main: Hash, path: &str, deleted: Deleted) -> Result<Graph> {
    let purges = Purges::load(store).await?;
    let laid_out = graph::graph(store, main, path, &purges, deleted == Deleted::Hide).await?;
    Ok(graph_shown(path, laid_out))
}

/// [`graph`], with a folder's graph drawn from the counts `history` keeps.
pub async fn kept_graph<S: Store, N: Nodes>(
    store: &S,
    history: &History<N>,
    main: Hash,
    path: &str,
    deleted: Deleted,
) -> Result<Graph> {
    let purges = Purges::load(store).await?;
    let hide = deleted == Deleted::Hide;
    let laid_out = history.graph(store, main, path, &purges, hide).await?;
    Ok(graph_shown(path, laid_out))
}

fn graph_shown(path: &str, laid_out: graph::Graph) -> Graph {
    Graph {
        path: path.trim_matches('/').to_string(),
        folder: laid_out.folder,
        lanes: laid_out.lanes,
        nodes: laid_out
            .nodes
            .into_iter()
            .map(|node| Node {
                id: node.id.to_hex(),
                commit: node.commit.to_hex(),
                row: node.row,
                lane: node.lane,
                parents: node.parents,
                machine: node.machine,
                user: node.user,
                session: session_id(node.session),
                time_ms: node.hlc.ms,
                kind: kind(node.kind),
                paths: node.paths,
                size: size(&node.entry),
                head: node.head,
                on_main: node.on_main,
                tip: node.tip,
                detached: node.detached,
                deleted: node.deleted,
            })
            .collect(),
    }
}

/// Bytes `range` of a file revision.
pub async fn read<S: Store>(
    store: &S,
    main: Hash,
    path: &str,
    rev: Hash,
    range: Range<u64>,
) -> Result<Vec<u8>> {
    index_at(store, main)
        .await?
        .read(store, path.trim_matches('/'), rev, range)
        .await
}

/// Bytes `range` of a file as of `commit`.
pub async fn read_at<S: Store>(
    store: &S,
    commit: Hash,
    path: &str,
    range: Range<u64>,
) -> Result<Vec<u8>> {
    let root = Commit::load(store, commit).await?.tree;
    match tree::get(store, root, path.trim_matches('/')).await? {
        Some(Entry::File { blob, .. }) => blob::read(store, &blob, range).await,
        _ => Err(Error::Invalid(format!("{path} is not a file"))),
    }
}
