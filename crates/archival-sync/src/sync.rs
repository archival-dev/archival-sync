//! Replication between any two stores.

use crate::{
    blob::BlobNode,
    commit::Commit,
    index::Index,
    map::Node,
    merge::merge_mains,
    purge::{self, Purges, Skip},
    store::{get_verified, has_one},
    tree, BoxFut, Entry, Error, Hash, MaybeSend, RefName, Result, Store,
};
use async_lock::Semaphore;
use bytes::Bytes;
use futures::{stream, StreamExt, TryStreamExt};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Requests asking a store which of a batch of hashes it has.
const CHECKS_AT_ONCE: usize = 4;
/// Blob nodes and loose chunks whose content is in memory on its way between the stores, each
/// up to a few tens of megabytes.
const TRANSFERS_AT_ONCE: usize = if cfg!(any(target_os = "ios", target_os = "android")) {
    4
} else {
    16
};
/// Entries of one folder listing copied at once.
const ENTRIES_AT_ONCE: usize = 16;
/// Children of one map or blob node copied at once.
const BRANCHES_AT_ONCE: usize = 4;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct SyncReport {
    /// Refs updated in `a`.
    pub pulled: Vec<RefName>,
    /// Refs updated in `b`.
    pub pushed: Vec<RefName>,
    /// Refs left as they were: a diverged machine ref, or a ref that moved during the sync.
    pub conflicts: Vec<RefName>,
}

/// Which way a sync copies content: `Out` from `a` to `b`, `In` from `b` to `a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

/// Hears how far a sync's copying has got.
pub trait Progress: MaybeSend {
    /// Everything at `path`, a file or a folder (`""` for the whole tree), is in the store it is
    /// copied to, whether this sync copied it or it was there already. A path may be reported
    /// more than once.
    fn present(&self, _direction: Direction, _path: &str) {}
    /// `bytes` of the content of the file at `path` reached the store it is copied to.
    fn copied(&self, _direction: Direction, _path: &str, _bytes: u64) {}
    /// Whether to hear of each path found present in a folder this sync copies, which costs
    /// reading the folder's listing from the store copied from.
    fn wants_present(&self, _direction: Direction) -> bool {
        false
    }
}

impl Progress for () {}

struct Limits {
    checks: Semaphore,
    transfers: Semaphore,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            checks: Semaphore::new(CHECKS_AT_ONCE),
            transfers: Semaphore::new(TRANSFERS_AT_ONCE),
        }
    }
}

#[derive(Clone, Copy)]
struct Report<'a> {
    progress: &'a dyn Progress,
    direction: Direction,
    limits: &'a Limits,
}

impl Report<'_> {
    fn present(self, path: &str) {
        self.progress.present(self.direction, path);
    }

    fn copied(self, path: &str, bytes: u64) {
        self.progress.copied(self.direction, path, bytes);
    }

    async fn has<S: Store>(self, store: &S, hashes: &[Hash]) -> Result<Vec<bool>> {
        let _check = self.limits.checks.acquire().await;
        store.has(hashes).await
    }
}

/// Bring both stores' refs to the same commits, copying whatever chunks each side lacks except
/// content either side's purges deleted. Purges are copied but not applied; see `purge::settle`.
pub async fn sync<A: Store, B: Store>(a: &A, b: &B) -> Result<SyncReport> {
    sync_reporting(a, b, &()).await
}

/// [`sync`], telling `progress` how its copying goes.
pub async fn sync_reporting<A: Store, B: Store>(
    a: &A,
    b: &B,
    progress: &dyn Progress,
) -> Result<SyncReport> {
    let limits = Limits::default();
    let out = Report {
        progress,
        direction: Direction::Out,
        limits: &limits,
    };
    let into = Report {
        progress,
        direction: Direction::In,
        limits: &limits,
    };
    let (listed_a, listed_b) = (a.refs().await?, b.refs().await?);
    let mut purges = Purges::default();
    purges.add(a, &listed_a).await?;
    purges.add(b, &listed_b).await?;
    let (skip_a, skip_b) = (purges.skip(a).await?, purges.skip(b).await?);
    let refs_a: BTreeMap<RefName, Hash> = listed_a.into_iter().collect();
    let refs_b: BTreeMap<RefName, Hash> = listed_b.into_iter().collect();
    let names: BTreeSet<&RefName> = refs_a
        .keys()
        .chain(refs_b.keys())
        .filter(|name| !purge::is_applied(name))
        .collect();
    let mut report = SyncReport::default();

    for name in names {
        let (x, y) = (refs_a.get(name).copied(), refs_b.get(name).copied());
        if purge::is_published(name) {
            match (x, y) {
                (Some(x), None) => {
                    b.put(x, get_verified(a, x).await?).await?;
                    let swapped = b.cas_ref(name, None, x).await?;
                    record(&mut report.pushed, &mut report.conflicts, name, swapped);
                }
                (None, Some(y)) => {
                    a.put(y, get_verified(b, y).await?).await?;
                    let swapped = a.cas_ref(name, None, y).await?;
                    record(&mut report.pulled, &mut report.conflicts, name, swapped);
                }
                _ => {}
            }
            continue;
        }
        match (x, y) {
            (x, y) if x == y => {}
            (Some(x), None) => {
                copy(a, b, x, &purges, &skip_a, out).await?;
                record(
                    &mut report.pushed,
                    &mut report.conflicts,
                    name,
                    b.cas_ref(name, None, x).await?,
                );
            }
            (None, Some(y)) => {
                copy(b, a, y, &purges, &skip_b, into).await?;
                record(
                    &mut report.pulled,
                    &mut report.conflicts,
                    name,
                    a.cas_ref(name, None, y).await?,
                );
            }
            (Some(x), Some(y)) => {
                if has_one(b, x).await? && is_ancestor(b, x, y).await? {
                    copy(b, a, y, &purges, &skip_b, into).await?;
                    record(
                        &mut report.pulled,
                        &mut report.conflicts,
                        name,
                        a.cas_ref(name, Some(x), y).await?,
                    );
                } else if has_one(a, y).await? && is_ancestor(a, y, x).await? {
                    copy(a, b, x, &purges, &skip_a, out).await?;
                    record(
                        &mut report.pushed,
                        &mut report.conflicts,
                        name,
                        b.cas_ref(name, Some(y), x).await?,
                    );
                } else if *name == RefName::main() {
                    copy(b, a, y, &purges, &skip_b, into).await?;
                    let merged = merge_mains(a, x, y).await?;
                    copy(a, b, merged, &purges, &skip_a, out).await?;
                    record(
                        &mut report.pulled,
                        &mut report.conflicts,
                        name,
                        a.cas_ref(name, Some(x), merged).await?,
                    );
                    record(
                        &mut report.pushed,
                        &mut report.conflicts,
                        name,
                        b.cas_ref(name, Some(y), merged).await?,
                    );
                } else {
                    report.conflicts.push(name.clone());
                }
            }
            (None, None) => {}
        }
    }
    Ok(report)
}

fn record(updated: &mut Vec<RefName>, conflicts: &mut Vec<RefName>, name: &RefName, swapped: bool) {
    if swapped {
        updated.push(name.clone());
    } else {
        conflicts.push(name.clone());
    }
}

/// Whether `ancestor` is reachable from `descendant`. Both must be in `store`.
pub async fn is_ancestor<S: Store>(store: &S, ancestor: Hash, descendant: Hash) -> Result<bool> {
    let floor = Commit::load(store, ancestor).await?.hlc;
    let mut seen = HashSet::new();
    let mut stack = vec![descendant];
    while let Some(hash) = stack.pop() {
        if hash == ancestor {
            return Ok(true);
        }
        if !seen.insert(hash) {
            continue;
        }
        let commit = Commit::load(store, hash).await?;
        if commit.hlc >= floor {
            stack.extend(commit.parents);
        }
    }
    Ok(false)
}

/// Copy `head` and everything reachable from it that `to` lacks, parents before children.
pub async fn copy_commit<A: Store, B: Store>(from: &A, to: &B, head: Hash) -> Result<()> {
    let limits = Limits::default();
    let report = Report {
        progress: &(),
        direction: Direction::Out,
        limits: &limits,
    };
    copy(from, to, head, &Purges::default(), &Skip::default(), report).await
}

/// Like `copy_commit`, leaving out content `purges` deleted.
async fn copy<A: Store, B: Store>(
    from: &A,
    to: &B,
    head: Hash,
    purges: &Purges,
    skip: &Skip,
    report: Report<'_>,
) -> Result<()> {
    let mut missing: HashMap<Hash, (Bytes, Commit)> = HashMap::new();
    let mut stack = vec![head];
    while let Some(hash) = stack.pop() {
        if missing.contains_key(&hash) || has_one(to, hash).await? {
            continue;
        }
        let bytes = get_verified(from, hash).await?;
        let commit = Commit::decode(&bytes)?;
        stack.extend(commit.parents.iter().copied());
        missing.insert(hash, (bytes, commit));
    }

    let mut skip = skip.clone();
    for (_, commit) in missing.values() {
        for change in &commit.changes {
            purges.spare(&mut skip, &change.path, commit.hlc, &change.entry);
        }
    }

    let mut waiting: HashMap<Hash, usize> = HashMap::new();
    let mut children: HashMap<Hash, Vec<Hash>> = HashMap::new();
    for (hash, (_, commit)) in &missing {
        let mut count = 0;
        for parent in commit.parents.iter().filter(|p| missing.contains_key(p)) {
            children.entry(*parent).or_default().push(*hash);
            count += 1;
        }
        waiting.insert(*hash, count);
    }
    let mut ready: Vec<Hash> = waiting
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(h, _)| *h)
        .collect();
    while let Some(hash) = ready.pop() {
        let (bytes, commit) = &missing[&hash];
        copy_contents(from, to, commit, &skip, report).await?;
        to.put(hash, bytes.clone()).await?;
        for child in children.get(&hash).into_iter().flatten() {
            let count = waiting.get_mut(child).expect("child is missing");
            *count -= 1;
            if *count == 0 {
                ready.push(*child);
            }
        }
    }
    Ok(())
}

async fn copy_contents<A: Store, B: Store>(
    from: &A,
    to: &B,
    commit: &Commit,
    skip: &Skip,
    report: Report<'_>,
) -> Result<()> {
    if !has_one(to, commit.tree).await? {
        copy_map(from, to, commit.tree, Some((skip, String::new())), report).await?;
    }
    report.present("");
    for change in &commit.changes {
        if let Some(Entry::File { blob, .. }) = &change.entry {
            if !skip.contains(&change.path, &blob.hash) && !has_one(to, blob.hash).await? {
                copy_blob_node(from, to, blob.hash, blob.height, &change.path, report).await?;
                report.present(&change.path);
            }
        }
    }
    if let Some(index_hash) = commit.index {
        if !has_one(to, index_hash).await? {
            let bytes = get_verified(from, index_hash).await?;
            let index: Index = postcard::from_bytes(&bytes)?;
            let roots = [
                index.heads,
                index.revs,
                index.sessions,
                index.session_revs,
                index.merged,
            ];
            let have = to.has(&roots).await?;
            for (root, have) in roots.into_iter().zip(have) {
                if !have {
                    copy_map(from, to, root, None, report).await?;
                }
            }
            to.put(index_hash, bytes).await?;
        }
    }
    Ok(())
}

/// Copy a map node `to` lacks. With `dirs`, leaf values are the tree entries of the folder at its
/// path, whose targets are copied unless skipped.
fn copy_map<'a, A: Store, B: Store>(
    from: &'a A,
    to: &'a B,
    hash: Hash,
    dirs: Option<(&'a Skip, String)>,
    report: Report<'a>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        let bytes = get_verified(from, hash).await?;
        match postcard::from_bytes::<Node>(&bytes)? {
            Node::Inner(_, children) => {
                let hashes: Vec<Hash> = children.into_iter().map(|(_, h)| h).collect();
                let have = report.has(to, &hashes).await?;
                let listened = report.progress.wants_present(report.direction);
                let dirs = &dirs;
                stream::iter(hashes.into_iter().zip(have))
                    .map(|(child, have)| async move {
                        match dirs {
                            _ if !have => copy_map(from, to, child, dirs.clone(), report).await,
                            Some((_, folder)) if listened => {
                                report_present(from, child, folder, report).await
                            }
                            _ => Ok(()),
                        }
                    })
                    .buffer_unordered(BRANCHES_AT_ONCE)
                    .try_collect::<()>()
                    .await?;
            }
            Node::Leaf(entries) if dirs.is_some() => {
                let (skip, folder) = dirs.expect("checked above");
                let mut kept = Vec::new();
                for (name, value) in &entries {
                    let path = format!("{folder}{}", String::from_utf8_lossy(name));
                    match tree::decode(value)? {
                        Entry::File { blob, .. } if skip.contains(&path, &blob.hash) => {}
                        entry => kept.push((path, entry)),
                    }
                }
                let entries = kept;
                let hashes: Vec<Hash> = entries
                    .iter()
                    .map(|(_, e)| match e {
                        Entry::File { blob, .. } => blob.hash,
                        Entry::Dir { root } => *root,
                    })
                    .collect();
                let have = report.has(to, &hashes).await?;
                stream::iter(entries.into_iter().zip(have))
                    .map(|((path, entry), have)| async move {
                        match entry {
                            _ if have => {}
                            Entry::File { blob, .. } => {
                                copy_blob_node(from, to, blob.hash, blob.height, &path, report)
                                    .await?
                            }
                            Entry::Dir { root } => {
                                let dirs = Some((skip, format!("{path}/")));
                                copy_map(from, to, root, dirs, report).await?
                            }
                        }
                        report.present(&path);
                        Ok::<_, Error>(())
                    })
                    .buffer_unordered(ENTRIES_AT_ONCE)
                    .try_collect::<()>()
                    .await?;
            }
            Node::Leaf(_) => {}
        }
        to.put(hash, bytes).await
    })
}

/// Report every entry under the folder map node `hash` present.
fn report_present<'a, A: Store>(
    from: &'a A,
    hash: Hash,
    folder: &'a str,
    report: Report<'a>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        match postcard::from_bytes::<Node>(&get_verified(from, hash).await?)? {
            Node::Inner(_, children) => {
                for (_, child) in children {
                    report_present(from, child, folder, report).await?;
                }
            }
            Node::Leaf(entries) => {
                for (name, _) in entries {
                    report.present(&format!("{folder}{}", String::from_utf8_lossy(&name)));
                }
            }
        }
        Ok(())
    })
}

fn copy_blob_node<'a, A: Store, B: Store>(
    from: &'a A,
    to: &'a B,
    hash: Hash,
    height: u8,
    path: &'a str,
    report: Report<'a>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        if height == 0 {
            let _transfer = report.limits.transfers.acquire().await;
            let bytes = get_verified(from, hash).await?;
            let sent = bytes.len() as u64;
            to.put(hash, bytes).await?;
            report.copied(path, sent);
            return Ok(());
        }
        let bytes = get_verified(from, hash).await?;
        let node: BlobNode = postcard::from_bytes(&bytes)?;
        let hashes: Vec<Hash> = node.0.into_iter().map(|(h, _)| h).collect();
        let missing = |have: Vec<bool>| {
            let mut seen = HashSet::new();
            hashes
                .iter()
                .zip(have)
                .filter(|(hash, have)| !have && seen.insert(**hash))
                .map(|(h, _)| *h)
                .collect::<Vec<Hash>>()
        };
        if height == 1 {
            let _transfer = report.limits.transfers.acquire().await;
            let missing = missing(to.has_children(&hashes).await?);
            let chunks = from.get_children(hash, &missing).await?;
            if let Some((chunk, _)) = missing
                .iter()
                .zip(&chunks)
                .find(|(h, b)| Hash::of(b) != **h)
            {
                return Err(Error::Corrupt(*chunk));
            }
            let sent = chunks.iter().map(|chunk| chunk.len() as u64).sum();
            to.put_node(hash, bytes, missing.into_iter().zip(chunks).collect())
                .await?;
            report.copied(path, sent);
            return Ok(());
        }
        let missing = missing(report.has(to, &hashes).await?);
        stream::iter(missing)
            .map(|child| copy_blob_node(from, to, child, height - 1, path, report))
            .buffer_unordered(BRANCHES_AT_ONCE)
            .try_collect::<()>()
            .await?;
        to.put(hash, bytes).await
    })
}
