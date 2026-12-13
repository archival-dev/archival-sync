//! Folding authored commits into `main`.
//!
//! The head of a path is its latest non-detached revision by `(hlc, commit hash)`. That makes main
//! a pure function of the set of authored commits, so any peer can merge and all peers agree.

use crate::{
    commit::{Change, Commit, CommitKind, RevId, SessionId},
    index::{dec, Index, IndexState, Merged, RevRecord},
    map,
    purge::Purges,
    store::get_ref,
    tree, Entry, Error, Hash, Hlc, RefName, Result, Store,
};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MergeOutcome {
    UpToDate,
    Merged(Hash),
    /// Another peer moved main first; merge again.
    Raced,
}

#[derive(Clone, Debug)]
pub struct Author {
    pub machine: String,
    pub user: String,
    pub session: SessionId,
    pub hlc: Hlc,
}

pub(crate) async fn unmerged<S: Store>(
    store: &S,
    head: Hash,
    merged: Option<Merged>,
) -> Result<Vec<(Hash, Commit)>> {
    let mut out = Vec::new();
    let mut next = Some(head);
    while let Some(hash) = next {
        if merged.is_some_and(|m| m.commit == hash) {
            break;
        }
        let commit = Commit::load(store, hash).await?;
        if merged.is_some_and(|m| commit.hlc <= m.hlc) {
            break;
        }
        next = commit.parents.first().copied();
        out.push((hash, commit));
    }
    Ok(out)
}

/// Fold every machine ref's unmerged commits into main.
pub async fn merge<S: Store>(store: &S) -> Result<MergeOutcome> {
    let refs = store.refs().await?;
    let main_hash = refs
        .iter()
        .find(|(n, _)| *n == RefName::main())
        .map(|(_, h)| *h);
    let main = match main_hash {
        Some(hash) => Some(Commit::load(store, hash).await?),
        None => None,
    };
    let mut state = IndexState::open(store, main.as_ref()).await?;

    let mut pending = Vec::new();
    let mut heads = Vec::new();
    for (name, head) in &refs {
        let Some(machine) = name.machine_id() else {
            continue;
        };
        let commits = unmerged(store, *head, state.merged(machine).await?).await?;
        let Some((_, newest)) = commits.first() else {
            continue;
        };
        state
            .set_merged(
                machine,
                Merged {
                    commit: *head,
                    hlc: newest.hlc,
                },
            )
            .await?;
        heads.push(*head);
        pending.extend(commits);
    }
    if pending.is_empty() {
        return Ok(MergeOutcome::UpToDate);
    }

    pending.sort_by_key(|(hash, commit)| (commit.hlc, *hash));
    let mut hlc = main.as_ref().map(|m| m.hlc).unwrap_or_default();
    for (hash, commit) in &pending {
        hlc = hlc.max(commit.hlc);
        for change in &commit.changes {
            state
                .apply_rev(RevRecord::new(*hash, commit, change))
                .await?;
        }
    }
    let (tree, index) = state.finish().await?;

    heads.sort();
    let mut parents: Vec<Hash> = main_hash.into_iter().collect();
    parents.extend(heads);
    let hash = merge_commit(tree, parents, hlc, index).put(store).await?;
    if store.cas_ref(&RefName::main(), main_hash, hash).await? {
        Ok(MergeOutcome::Merged(hash))
    } else {
        Ok(MergeOutcome::Raced)
    }
}

fn merge_commit(tree: Hash, parents: Vec<Hash>, hlc: Hlc, index: Hash) -> Commit {
    Commit {
        tree,
        parents,
        changes: Vec::new(),
        machine: String::new(),
        user: String::new(),
        session: SessionId(0),
        hlc,
        kind: CommitKind::Merge,
        index: Some(index),
    }
}

/// Merge until main reflects every machine ref. Returns main.
pub async fn merge_settled<S: Store>(store: &S) -> Result<Option<Hash>> {
    loop {
        match merge(store).await? {
            MergeOutcome::Raced => continue,
            MergeOutcome::Merged(hash) => return Ok(Some(hash)),
            MergeOutcome::UpToDate => return get_ref(store, &RefName::main()).await,
        }
    }
}

/// Append a commit to the author's machine ref.
pub async fn commit<S: Store>(
    store: &S,
    author: &Author,
    kind: CommitKind,
    tree: Hash,
    changes: Vec<Change>,
) -> Result<Hash> {
    let name = RefName::machine(&author.machine);
    let parent = get_ref(store, &name).await?;
    let hlc = match parent {
        Some(parent) => author.hlc.after(Commit::load(store, parent).await?.hlc),
        None => author.hlc,
    };
    let commit = Commit {
        tree,
        parents: parent.into_iter().collect(),
        changes,
        machine: author.machine.clone(),
        user: author.user.clone(),
        session: author.session,
        hlc,
        kind,
        index: None,
    };
    let hash = commit.put(store).await?;
    if !store.cas_ref(&name, parent, hash).await? {
        return Err(Error::Invalid(format!("ref {} moved", name.0)));
    }
    Ok(hash)
}

async fn main_state<S: Store>(store: &S) -> Result<(Hash, Commit, Index)> {
    let hash = get_ref(store, &RefName::main())
        .await?
        .ok_or_else(|| Error::Invalid("the folder has no main".into()))?;
    let commit = Commit::load(store, hash).await?;
    let index = Index::of_commit(store, &commit).await?;
    Ok((hash, commit, index))
}

async fn restore<S: Store>(
    store: &S,
    author: &Author,
    kind: CommitKind,
    path: &str,
    rev: RevId,
) -> Result<Hash> {
    let (_, main, index) = main_state(store).await?;
    let record = index
        .revision(store, path, rev)
        .await?
        .ok_or_else(|| Error::Invalid(format!("no revision {rev} of {path}")))?;
    if Purges::load(store).await?.hides(path, record.hlc) {
        return Err(Error::Invalid(format!(
            "{path} was deleted with its history"
        )));
    }
    let head = index.head(store, path).await?;
    let mut author = author.clone();
    if let Some(head) = head {
        author.hlc = author.hlc.after(head.hlc);
    }
    let change = Change {
        path: path.to_string(),
        base: head.map(|h| h.rev),
        source: Some(rev),
        entry: record.entry.clone(),
        detached: false,
        new_bytes: 0,
    };
    let tree = tree::apply(store, main.tree, vec![(path.to_string(), record.entry)]).await?;
    commit(store, &author, kind, tree, vec![change]).await?;
    merge_settled(store)
        .await?
        .ok_or_else(|| Error::Invalid("merge produced no main".into()))
}

/// Make an earlier revision of a file the new head of main. Returns main.
pub async fn reset<S: Store>(store: &S, author: &Author, path: &str, rev: RevId) -> Result<Hash> {
    restore(store, author, CommitKind::Reset, path, rev).await
}

/// Put an unmerged revision of a file on main. Returns main.
pub async fn promote<S: Store>(store: &S, author: &Author, path: &str, rev: RevId) -> Result<Hash> {
    restore(store, author, CommitKind::Promote, path, rev).await
}

/// Make a folder on main match its state in `source`, any commit in its history. Returns main.
pub async fn reset_tree<S: Store>(
    store: &S,
    author: &Author,
    folder: &str,
    source: Hash,
) -> Result<Hash> {
    let (main_hash, main, index) = main_state(store).await?;
    let source = Commit::load(store, source).await?;
    let dir = |entry: Option<Entry>| match entry {
        Some(Entry::Dir { root }) => Ok(Some(root)),
        None => Ok(None),
        Some(Entry::File { .. }) => Err(Error::Invalid(format!("{folder} is a file"))),
    };
    let current = dir(tree::get(store, main.tree, folder).await?)?;
    let target = dir(tree::get(store, source.tree, folder).await?)?;
    let purges = Purges::load(store).await?;
    let mut diffs = Vec::new();
    for diff in tree::diff(store, current, target, folder).await? {
        if let (path, _, Some(Entry::File { blob, .. })) = &diff {
            if purges.lost(store, &index, path, &blob.hash).await? {
                continue;
            }
        }
        diffs.push(diff);
    }
    if diffs.is_empty() {
        return Ok(main_hash);
    }

    let mut author = author.clone();
    let mut changes = Vec::new();
    let mut entries = Vec::new();
    for (path, _, want) in diffs {
        let head = index.head(store, &path).await?;
        if let Some(head) = head {
            author.hlc = author.hlc.after(head.hlc);
        }
        entries.push((path.clone(), want.clone()));
        changes.push(Change {
            path,
            base: head.map(|h| h.rev),
            source: None,
            entry: want,
            detached: false,
            new_bytes: 0,
        });
    }
    let tree = tree::apply(store, main.tree, entries).await?;
    commit(store, &author, CommitKind::Reset, tree, changes).await?;
    merge_settled(store)
        .await?
        .ok_or_else(|| Error::Invalid("merge produced no main".into()))
}

/// Combine two mains that diverged on different peers. Both commits must be in `store`.
pub async fn merge_mains<S: Store>(store: &S, x: Hash, y: Hash) -> Result<Hash> {
    if x == y {
        return Ok(x);
    }
    let (lo, hi) = if x < y { (x, y) } else { (y, x) };
    let commit_lo = Commit::load(store, lo).await?;
    let commit_hi = Commit::load(store, hi).await?;
    let index_lo = Index::of_commit(store, &commit_lo).await?;
    let index_hi = Index::of_commit(store, &commit_hi).await?;

    let mut state = IndexState::open(store, Some(&commit_lo)).await?;
    for (_, in_lo, in_hi) in map::diff(store, index_lo.revs, index_hi.revs).await? {
        if let (None, Some(bytes)) = (in_lo, in_hi) {
            state.apply_rev(dec(&bytes)?).await?;
        }
    }
    for (machine, bytes) in map::entries(store, index_hi.merged).await? {
        let machine =
            String::from_utf8(machine).map_err(|_| Error::Invalid("machine id".into()))?;
        state.set_merged(&machine, dec(&bytes)?).await?;
    }
    let (tree, index) = state.finish().await?;
    let hlc = commit_lo.hlc.max(commit_hi.hlc);
    merge_commit(tree, vec![lo, hi], hlc, index)
        .put(store)
        .await
}

/// Recompute `(tree, index)` for `main` from the commits alone.
pub async fn rebuild<S: Store>(store: &S, main: Hash) -> Result<(Hash, Hash)> {
    let mut authored = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![main];
    while let Some(hash) = stack.pop() {
        if !seen.insert(hash) {
            continue;
        }
        let commit = Commit::load(store, hash).await?;
        stack.extend(commit.parents.iter().copied());
        if commit.kind != CommitKind::Merge {
            authored.push((hash, commit));
        }
    }
    authored.sort_by_key(|(hash, commit)| (commit.hlc, *hash));

    let mut state = IndexState::open(store, None).await?;
    for (hash, commit) in &authored {
        state
            .set_merged(
                &commit.machine,
                Merged {
                    commit: *hash,
                    hlc: commit.hlc,
                },
            )
            .await?;
        for change in &commit.changes {
            state
                .apply_rev(RevRecord::new(*hash, commit, change))
                .await?;
        }
    }
    state.finish().await
}
