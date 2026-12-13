//! Laid-out history for one file or folder. Row 0 is the newest node; lane 0 is main.

use crate::{
    commit::{Commit, CommitKind, RevId, SessionId},
    index::{Index, RevRecord},
    purge::Purges,
    Entry, Hash, Hlc, Result, Store,
};
use std::collections::{BTreeSet, HashMap, HashSet};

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

fn flags(records: &[RevRecord]) -> Flags {
    let by_rev: HashMap<RevId, &RevRecord> = records.iter().map(|r| (r.rev, r)).collect();
    let mut latest: HashMap<&str, &RevRecord> = HashMap::new();
    let mut has_child = HashSet::new();
    for record in records {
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
pub async fn graph<S: Store>(
    store: &S,
    main: Hash,
    path: &str,
    purges: &Purges,
    hide: bool,
) -> Result<Graph> {
    let index = Index::of_commit(store, &Commit::load(store, main).await?).await?;
    let path = path.trim_matches('/');
    let mut hidden = HashSet::new();
    let mut shown = Vec::new();
    let mut records = if path.is_empty() {
        Vec::new()
    } else {
        index.revisions(store, path).await?
    };
    let file = !records.is_empty();
    if !file {
        records = index.revisions_under(store, path).await?;
    }
    for record in records {
        if purges.hides_record(store, &index, &record).await? {
            hidden.insert(record.rev);
        }
        shown.push(record);
    }
    if hide {
        shown.retain(|r| !hidden.contains(&r.rev));
    }
    let file = file && !shown.is_empty();
    Ok(layout(shown, !file, &hidden))
}

fn layout(records: Vec<RevRecord>, by_commit: bool, hidden: &HashSet<RevId>) -> Graph {
    let flags = flags(&records);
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
    for node in &mut nodes {
        if !node.on_main {
            node.lane = lane_of[&node.machine];
        }
    }
    Graph {
        folder: by_commit,
        lanes,
        nodes,
    }
}
