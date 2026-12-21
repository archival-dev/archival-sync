//! Laid-out history for one file or folder. Row 0 is the newest node; lane 0 is main.

use crate::{
    commit::{Commit, CommitKind, RevId, SessionId},
    index::{dec, rev_key_path, revisions_in, Index, RevRecord},
    map,
    purge::Purges,
    Entry, Error, Hash, Hlc, MaybeSend, Result, Store,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    iter,
    sync::Mutex,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    /// Nodes are commits rather than revisions of one file.
    pub folder: bool,
    /// Lane 0 is main; the rest are machines.
    pub lanes: Vec<String>,
    /// Ordered by row.
    pub nodes: Vec<GraphNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    /// A revision id in a file graph, a commit hash in a folder graph.
    pub id: Hash,
    pub commit: Hash,
    pub row: u32,
    pub lane: u32,
    /// Rows of parent nodes.
    pub parents: Vec<u32>,
    pub machine: String,
    pub user: String,
    pub session: SessionId,
    pub hlc: Hlc,
    pub kind: CommitKind,
    /// Number of files this node changed.
    pub paths: u32,
    /// The content at this revision, in file graphs.
    pub entry: Option<Entry>,
    /// Current main content.
    pub head: bool,
    /// On the line of revisions leading to head.
    pub on_main: bool,
    /// A revision nothing builds on and main does not hold: promotable.
    pub tip: bool,
    pub detached: bool,
    /// Its content was purged; in a folder graph, the content of every file it changed.
    pub deleted: bool,
}

struct Flags {
    head: HashSet<RevId>,
    on_main: HashSet<RevId>,
    has_child: HashSet<RevId>,
}

fn flags(records: &[&RevRecord]) -> Flags {
    let by_rev: HashMap<RevId, &RevRecord> = records.iter().map(|r| (r.rev, *r)).collect();
    let mut latest: HashMap<&str, &RevRecord> = HashMap::new();
    let mut has_child = HashSet::new();
    for &record in records {
        has_child.extend(record.base);
        has_child.extend(record.source);
        if record.detached {
            continue;
        }
        let current = latest.entry(record.path.as_str()).or_insert(record);
        if (record.hlc, record.commit) > (current.hlc, current.commit) {
            *current = record;
        }
    }
    let head: HashSet<RevId> = latest.values().map(|r| r.rev).collect();
    let mut on_main = HashSet::new();
    for record in latest.values() {
        let mut next = Some(*record);
        while let Some(record) = next {
            if !on_main.insert(record.rev) {
                break;
            }
            next = record.base.and_then(|base| by_rev.get(&base).copied());
        }
    }
    Flags {
        head,
        on_main,
        has_child,
    }
}

/// Graph of a file's revisions, or of the commits touching anything under a folder. With `hide`,
/// revisions whose content `purges` deleted are left out.
///
/// A folder's graph is drawn from every revision under it; [`History::graph`] draws the same
/// graph from counts kept as main moves.
pub async fn graph<S: Store>(
    store: &S,
    main: Hash,
    path: &str,
    purges: &Purges,
    hide: bool,
) -> Result<Graph> {
    let index = Index::of_commit(store, &Commit::load(store, main).await?).await?;
    let path = path.trim_matches('/');
    if let Some(graph) = file_graph(store, &index, path, purges, hide).await? {
        return Ok(graph);
    }
    let records = index.revisions_under(store, path).await?;
    let (shown, hidden) = shown(store, &index, records, purges, hide).await?;
    Ok(layout(shown, true, &hidden))
}

/// The graph of the file at `path`, or `None` if no revisions of it are recorded.
async fn file_graph<S: Store>(
    store: &S,
    index: &Index,
    path: &str,
    purges: &Purges,
    hide: bool,
) -> Result<Option<Graph>> {
    if path.is_empty() {
        return Ok(None);
    }
    let records = index.revisions(store, path).await?;
    if records.is_empty() {
        return Ok(None);
    }
    let (shown, hidden) = shown(store, index, records, purges, hide).await?;
    let by_commit = shown.is_empty();
    Ok(Some(layout(shown, by_commit, &hidden)))
}

/// The records to draw, and which of all of them purges hid.
async fn shown<S: Store>(
    store: &S,
    index: &Index,
    records: Vec<RevRecord>,
    purges: &Purges,
    hide: bool,
) -> Result<(Vec<RevRecord>, HashSet<RevId>)> {
    let mut hidden = HashSet::new();
    let mut shown = Vec::new();
    for record in records {
        if purges.hides_record(store, index, &record).await? {
            hidden.insert(record.rev);
        }
        shown.push(record);
    }
    if hide {
        shown.retain(|r| !hidden.contains(&r.rev));
    }
    Ok((shown, hidden))
}

fn layout(records: Vec<RevRecord>, by_commit: bool, hidden: &HashSet<RevId>) -> Graph {
    let flags = flags(&records.iter().collect::<Vec<_>>());
    let node_id = |r: &RevRecord| if by_commit { r.commit } else { r.rev };

    let mut order: Vec<&RevRecord> = records.iter().collect();
    order.sort_by_key(|r| std::cmp::Reverse((r.hlc, r.commit, r.rev)));

    let mut rows: HashMap<Hash, u32> = HashMap::new();
    let mut nodes: Vec<GraphNode> = Vec::new();
    for record in &order {
        let id = node_id(record);
        let head = flags.head.contains(&record.rev);
        let on_main = flags.on_main.contains(&record.rev);
        let tip = !head && !flags.has_child.contains(&record.rev);
        let deleted = hidden.contains(&record.rev);
        match rows.get(&id) {
            Some(row) => {
                let node = &mut nodes[*row as usize];
                node.paths += 1;
                node.head |= head;
                node.on_main &= on_main;
                node.tip |= tip;
                node.detached &= record.detached;
                node.deleted &= deleted;
            }
            None => {
                let row = nodes.len() as u32;
                rows.insert(id, row);
                nodes.push(GraphNode {
                    id,
                    commit: record.commit,
                    row,
                    lane: 0,
                    parents: Vec::new(),
                    machine: record.machine.clone(),
                    user: record.user.clone(),
                    session: record.session,
                    hlc: record.hlc,
                    kind: record.kind,
                    paths: 1,
                    entry: if by_commit {
                        None
                    } else {
                        record.entry.clone()
                    },
                    head,
                    on_main,
                    tip,
                    detached: record.detached,
                    deleted,
                });
            }
        }
    }

    let rev_node: HashMap<RevId, Hash> = records.iter().map(|r| (r.rev, node_id(r))).collect();
    for record in &order {
        let row = rows[&node_id(record)];
        for parent in record.base.into_iter().chain(record.source) {
            let Some(parent_row) = rev_node.get(&parent).map(|id| rows[id]) else {
                continue;
            };
            let parents = &mut nodes[row as usize].parents;
            if parent_row != row && !parents.contains(&parent_row) {
                parents.push(parent_row);
            }
        }
    }
    for node in &mut nodes {
        node.parents.sort_unstable();
    }

    Graph {
        folder: by_commit,
        lanes: lanes(&mut nodes),
        nodes,
    }
}

/// Puts each node off main in its machine's lane, and names the lanes.
fn lanes(nodes: &mut [GraphNode]) -> Vec<String> {
    let machines: BTreeSet<&str> = nodes
        .iter()
        .filter(|n| !n.on_main)
        .map(|n| n.machine.as_str())
        .collect();
    let lane_of: HashMap<String, u32> = machines
        .iter()
        .enumerate()
        .map(|(i, m)| (m.to_string(), i as u32 + 1))
        .collect();
    let mut lanes = vec!["main".to_string()];
    lanes.extend(machines.iter().map(|m| m.to_string()));
    for node in nodes {
        if !node.on_main {
            node.lane = lane_of[&node.machine];
        }
    }
    lanes
}

/// Where [`History`] keeps its counts: an ordered map of bytes.
pub trait Nodes: MaybeSend {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>>;
    /// Entries whose keys start with `prefix`, in key order.
    fn prefix(&self, prefix: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>>;
    /// Makes every edit, or none; with `clear`, every entry is removed first.
    fn write(&self, clear: bool, edits: Vec<(Vec<u8>, Option<Vec<u8>>)>) -> Result<()>;
}

/// [`Nodes`] kept in memory.
#[derive(Default)]
pub struct MemNodes(Mutex<BTreeMap<Vec<u8>, Vec<u8>>>);

impl Nodes for MemNodes {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        Ok(self.0.lock().expect("nodes lock").get(key).cloned())
    }

    fn prefix(&self, prefix: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let nodes = self.0.lock().expect("nodes lock");
        let under = nodes.range(prefix.to_vec()..);
        let under = under.take_while(|(key, _)| key.starts_with(prefix));
        Ok(under.map(|(k, v)| (k.clone(), v.clone())).collect())
    }

    fn write(&self, clear: bool, edits: Vec<(Vec<u8>, Option<Vec<u8>>)>) -> Result<()> {
        let mut nodes = self.0.lock().expect("nodes lock");
        if clear {
            nodes.clear();
        }
        for (key, value) in edits {
            match value {
                Some(value) => nodes.insert(key, value),
                None => nodes.remove(&key),
            };
        }
        Ok(())
    }
}

/// Folder graphs drawn from counts kept for each folder and each commit that changed something
/// in it, so drawing one reads the folder's commits rather than every revision under it. The
/// counts follow main: each time it moves, only the paths whose revisions changed are counted
/// again.
pub struct History<N> {
    nodes: N,
    folding: async_lock::Mutex<()>,
}

/// What the kept counts were worked out from.
#[derive(Serialize, Deserialize, PartialEq)]
struct Basis {
    revs: Hash,
    purges: Vec<Hash>,
}

/// The key [`Basis`] is kept under; no folder's keys start with 0xff, which UTF-8 never holds.
const BASIS: &[u8] = &[0xff];

/// Past this many changed paths, the counts are worked out again from every revision, which reads
/// fewer chunks than looking each path up.
const RECOUNT_AFTER: usize = 512;

/// The revisions one commit made under one folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    commit: Hash,
    machine: String,
    user: String,
    session: SessionId,
    hlc: Hlc,
    kind: CommitKind,
    all: Counts,
    /// Of the revisions purges did not hide.
    spared: Counts,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Counts {
    paths: u32,
    head: u32,
    on_main: u32,
    tip: u32,
    detached: u32,
    hidden: u32,
    /// The commits of the revisions these were made from, each with how many point to it.
    parents: BTreeMap<Hash, u32>,
}

impl Counts {
    fn count(
        &mut self,
        record: &RevRecord,
        flags: &Flags,
        hidden: bool,
        commits: &HashMap<RevId, Hash>,
    ) {
        let head = flags.head.contains(&record.rev);
        self.paths += 1;
        self.head += u32::from(head);
        self.on_main += u32::from(flags.on_main.contains(&record.rev));
        self.tip += u32::from(!head && !flags.has_child.contains(&record.rev));
        self.detached += u32::from(record.detached);
        self.hidden += u32::from(hidden);
        for parent in record.base.into_iter().chain(record.source) {
            match commits.get(&parent) {
                Some(commit) if *commit != record.commit => {
                    *self.parents.entry(*commit).or_default() += 1;
                }
                _ => {}
            }
        }
    }

    fn add(&mut self, other: &Counts) {
        self.paths += other.paths;
        self.head += other.head;
        self.on_main += other.on_main;
        self.tip += other.tip;
        self.detached += other.detached;
        self.hidden += other.hidden;
        for (commit, n) in &other.parents {
            *self.parents.entry(*commit).or_default() += n;
        }
    }

    fn remove(&mut self, other: &Counts) {
        self.paths -= other.paths;
        self.head -= other.head;
        self.on_main -= other.on_main;
        self.tip -= other.tip;
        self.detached -= other.detached;
        self.hidden -= other.hidden;
        for (commit, n) in &other.parents {
            if let Some(have) = self.parents.get_mut(commit) {
                *have -= n;
                if *have == 0 {
                    self.parents.remove(commit);
                }
            }
        }
    }
}

impl Kept {
    fn none(like: &Kept) -> Kept {
        Kept {
            all: Counts::default(),
            spared: Counts::default(),
            ..like.clone()
        }
    }

    fn add(&mut self, other: &Kept) {
        self.all.add(&other.all);
        self.spared.add(&other.spared);
    }

    fn remove(&mut self, other: &Kept) {
        self.all.remove(&other.all);
        self.spared.remove(&other.spared);
    }
}

/// What the revisions of one path add to the nodes of every folder it lies in, one per commit.
/// Everything a revision is drawn with depends only on the revisions of its own path.
fn counted(revisions: &[RevRecord], purges: &Purges) -> Vec<Kept> {
    let hidden: HashSet<RevId> = (revisions.iter())
        .filter(|r| purges.hides_among(r, revisions))
        .map(|r| r.rev)
        .collect();
    let mut by_commit: BTreeMap<Hash, Kept> = BTreeMap::new();
    for spared in [false, true] {
        let set: Vec<&RevRecord> = (revisions.iter())
            .filter(|r| !(spared && hidden.contains(&r.rev)))
            .collect();
        let flags = flags(&set);
        let commits: HashMap<RevId, Hash> = set.iter().map(|r| (r.rev, r.commit)).collect();
        for record in set {
            let kept = by_commit.entry(record.commit).or_insert_with(|| Kept {
                commit: record.commit,
                machine: record.machine.clone(),
                user: record.user.clone(),
                session: record.session,
                hlc: record.hlc,
                kind: record.kind,
                all: Counts::default(),
                spared: Counts::default(),
            });
            let counts = if spared {
                &mut kept.spared
            } else {
                &mut kept.all
            };
            counts.count(record, &flags, hidden.contains(&record.rev), &commits);
        }
    }
    by_commit.into_values().collect()
}

/// The folders `path` lies in, the root first.
fn folders_of(path: &str) -> impl Iterator<Item = &str> {
    iter::once("").chain(path.match_indices('/').map(|(at, _)| &path[..at]))
}

fn folder_key(folder: &str) -> Vec<u8> {
    let mut key = folder.as_bytes().to_vec();
    key.push(0);
    key
}

fn node_key(folder: &str, kept: &Kept) -> Vec<u8> {
    let mut key = folder_key(folder);
    key.extend_from_slice(&kept.hlc.to_bytes());
    key.extend_from_slice(kept.commit.as_bytes());
    key
}

fn enc<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("kept counts serialize")
}

impl<N: Nodes> History<N> {
    pub fn new(nodes: N) -> Self {
        History {
            nodes,
            folding: async_lock::Mutex::new(()),
        }
    }

    /// [`graph`], with a folder's graph drawn from the counts kept for it.
    pub async fn graph<S: Store>(
        &self,
        store: &S,
        main: Hash,
        path: &str,
        purges: &Purges,
        hide: bool,
    ) -> Result<Graph> {
        let index = Index::of_commit(store, &Commit::load(store, main).await?).await?;
        let path = path.trim_matches('/');
        if let Some(graph) = file_graph(store, &index, path, purges, hide).await? {
            return Ok(graph);
        }
        let _folding = self.folding.lock().await;
        self.follow(store, &index, purges).await?;
        let mut kept = Vec::new();
        for (_, value) in self.nodes.prefix(&folder_key(path))?.iter().rev() {
            kept.push(dec::<Kept>(value)?);
        }
        Ok(folder_layout(kept, hide))
    }

    /// Brings the counts up to date with `index` and `purges`.
    async fn follow<S: Store>(&self, store: &S, index: &Index, purges: &Purges) -> Result<()> {
        let basis = Basis {
            revs: index.revs,
            purges: purges.ids(),
        };
        let kept = (self.nodes.get(BASIS)?).and_then(|bytes| dec::<Basis>(&bytes).ok());
        let changed = match &kept {
            Some(kept) if *kept == basis => return Ok(()),
            Some(kept) if kept.purges == basis.purges => {
                self.changed(store, kept.revs, index.revs, purges).await?
            }
            _ => None,
        };
        let (clear, mut edits) = match changed {
            Some(edits) => (false, edits),
            None => (true, self.counted_from_scratch(store, index, purges).await?),
        };
        edits.push((BASIS.to_vec(), Some(enc(&basis))));
        self.nodes.write(clear, edits)
    }

    /// The edits that bring counts kept for the revisions in `from` to those in `to`, or `None`
    /// if so many paths changed that counting them all again reads less.
    async fn changed<S: Store>(
        &self,
        store: &S,
        from: Hash,
        to: Hash,
        purges: &Purges,
    ) -> Result<Option<Vec<(Vec<u8>, Option<Vec<u8>>)>>> {
        let mut paths = BTreeSet::new();
        for (key, _, _) in map::diff(store, from, to).await? {
            let path = rev_key_path(&key).ok_or_else(|| Error::Invalid("revision key".into()))?;
            paths.insert(path.to_string());
            if paths.len() > RECOUNT_AFTER {
                return Ok(None);
            }
        }
        let mut edited: BTreeMap<Vec<u8>, Option<Kept>> = BTreeMap::new();
        for path in &paths {
            let before = counted(&revisions_in(store, from, path).await?, purges);
            let after = counted(&revisions_in(store, to, path).await?, purges);
            let changes = (before.iter().map(|kept| (kept, false)))
                .chain(after.iter().map(|kept| (kept, true)));
            for (kept, added) in changes {
                for folder in folders_of(path) {
                    let key = node_key(folder, kept);
                    if !edited.contains_key(&key) {
                        let current = self.nodes.get(&key)?;
                        edited.insert(key.clone(), current.map(|v| dec(&v)).transpose()?);
                    }
                    let node =
                        (edited.entry(key).or_default()).get_or_insert_with(|| Kept::none(kept));
                    if added {
                        node.add(kept);
                    } else {
                        node.remove(kept);
                    }
                }
            }
        }
        let edits = edited.into_iter().map(|(key, node)| {
            let node = node.filter(|node| node.all.paths > 0);
            (key, node.as_ref().map(enc))
        });
        Ok(Some(edits.collect()))
    }

    async fn counted_from_scratch<S: Store>(
        &self,
        store: &S,
        index: &Index,
        purges: &Purges,
    ) -> Result<Vec<(Vec<u8>, Option<Vec<u8>>)>> {
        let revisions = index.revisions_under(store, "").await?;
        let mut nodes: BTreeMap<Vec<u8>, Kept> = BTreeMap::new();
        for revisions in revisions.chunk_by(|a, b| a.path == b.path) {
            for kept in counted(revisions, purges) {
                for folder in folders_of(&revisions[0].path) {
                    (nodes.entry(node_key(folder, &kept)))
                        .or_insert_with(|| Kept::none(&kept))
                        .add(&kept);
                }
            }
        }
        Ok(nodes.into_iter().map(|(k, v)| (k, Some(enc(&v)))).collect())
    }
}

/// A folder's graph from the counts kept for its commits, newest first.
fn folder_layout(kept: Vec<Kept>, hide: bool) -> Graph {
    let kept: Vec<(Kept, Counts)> = (kept.into_iter())
        .map(|mut kept| {
            let counts = std::mem::take(if hide {
                &mut kept.spared
            } else {
                &mut kept.all
            });
            (kept, counts)
        })
        .filter(|(_, counts)| counts.paths > 0)
        .collect();
    let rows: HashMap<Hash, u32> = (kept.iter().enumerate())
        .map(|(row, (kept, _))| (kept.commit, row as u32))
        .collect();
    let mut nodes: Vec<GraphNode> = (kept.into_iter().enumerate())
        .map(|(row, (kept, counts))| {
            let mut parents: Vec<u32> = (counts.parents.keys())
                .filter_map(|commit| rows.get(commit).copied())
                .collect();
            parents.sort_unstable();
            GraphNode {
                id: kept.commit,
                commit: kept.commit,
                row: row as u32,
                lane: 0,
                parents,
                machine: kept.machine,
                user: kept.user,
                session: kept.session,
                hlc: kept.hlc,
                kind: kept.kind,
                paths: counts.paths,
                entry: None,
                head: counts.head > 0,
                on_main: counts.on_main == counts.paths,
                tip: counts.tip > 0,
                detached: counts.detached == counts.paths,
                deleted: counts.hidden == counts.paths,
            }
        })
        .collect();
    Graph {
        folder: true,
        lanes: lanes(&mut nodes),
        nodes,
    }
}
