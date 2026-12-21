//! Deleting a file or folder with its history. A purge takes it off main and deletes the content of
//! every revision of it, or of anything under it, recorded up to then, in every store, while the
//! revisions' records stay.
//!
//! A purge's record is published under `purges/<id>` before any content is deleted, so every sync
//! that sees it stops copying that content. A store gets `purged/<id>` once the content is gone
//! from it; that ref is the store's own and is never synced.

use crate::{
    blob::BlobNode,
    commit::{Change, Commit, CommitKind, RevId},
    index::{Index, RevRecord},
    merge::{self, Author},
    store::{get_ref, get_verified, put_obj},
    tree, BlobRef, Entry, Error, Hash, Hlc, RefName, Result, Store,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const PUBLISHED: &str = "purges/";
const APPLIED: &str = "purged/";

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Purge {
    pub path: String,
    /// Whether `path` is a folder, whose files' revisions are purged rather than its own.
    pub folder: bool,
    /// Revisions recorded at or before this lose their content.
    pub hlc: Hlc,
    pub machine: String,
    pub user: String,
    /// The content purged when the purge was published.
    pub blobs: Vec<BlobRef>,
}

#[derive(Serialize)]
enum Encoded<'a> {
    V1(&'a Purge),
}

#[derive(Deserialize)]
enum Decoded {
    V1(Purge),
}

pub fn published(id: Hash) -> RefName {
    RefName(format!("{PUBLISHED}{}", id.to_hex()))
}

pub fn applied(id: Hash) -> RefName {
    RefName(format!("{APPLIED}{}", id.to_hex()))
}

pub(crate) fn is_published(name: &RefName) -> bool {
    name.0.starts_with(PUBLISHED)
}

pub(crate) fn is_applied(name: &RefName) -> bool {
    name.0.starts_with(APPLIED)
}

impl Purge {
    pub fn hides(&self, path: &str, hlc: Hlc) -> bool {
        self.covers(path) && hlc <= self.hlc
    }

    fn covers(&self, path: &str) -> bool {
        if self.folder {
            under(path, &self.path)
        } else {
            path == self.path
        }
    }

    pub async fn load<S: Store>(store: &S, id: Hash) -> Result<Purge> {
        let Decoded::V1(purge) = postcard::from_bytes(&get_verified(store, id).await?)?;
        Ok(purge)
    }

    async fn put<S: Store>(&self, store: &S) -> Result<Hash> {
        put_obj(store, &Encoded::V1(self)).await
    }
}

/// The purges published in one or more stores.
#[derive(Clone, Default, Debug)]
pub struct Purges {
    purges: Vec<(Hash, Purge)>,
}

fn under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Content not to copy: whatever lies at a purged path, unless a revision the purges spared holds
/// it there.
#[derive(Clone, Default)]
pub(crate) struct Skip {
    covered: Vec<(String, bool)>,
    kept: HashSet<(String, Hash)>,
}

impl Skip {
    fn covers(&self, path: &str) -> bool {
        self.covered.iter().any(|(covered, folder)| {
            if *folder {
                under(path, covered)
            } else {
                path == covered
            }
        })
    }

    pub(crate) fn contains(&self, path: &str, blob: &Hash) -> bool {
        self.covers(path) && !self.kept.contains(&(path.to_string(), *blob))
    }
}

impl Purges {
    pub async fn load<S: Store>(store: &S) -> Result<Purges> {
        let mut purges = Purges::default();
        purges.add(store, &store.refs().await?).await?;
        Ok(purges)
    }

    /// Add the purges published among `refs`, read from `store`.
    pub(crate) async fn add<S: Store>(
        &mut self,
        store: &S,
        refs: &[(RefName, Hash)],
    ) -> Result<()> {
        for (name, id) in refs {
            if is_published(name) && !self.purges.iter().any(|(have, _)| have == id) {
                self.purges.push((*id, Purge::load(store, *id).await?));
            }
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.purges.is_empty()
    }

    /// The purges' ids, in order.
    pub fn ids(&self) -> Vec<Hash> {
        let mut ids: Vec<Hash> = self.purges.iter().map(|(id, _)| *id).collect();
        ids.sort();
        ids
    }

    /// Whether the revision of `path` recorded at `hlc` lost its content.
    pub fn hides(&self, path: &str, hlc: Hlc) -> bool {
        self.purges.iter().any(|(_, p)| p.hides(path, hlc))
    }

    /// Whether `record` lost its content, or took off main content that did.
    pub async fn hides_record<S: Store>(
        &self,
        store: &S,
        index: &Index,
        record: &RevRecord,
    ) -> Result<bool> {
        let base = match self.deciding_base(record) {
            Some(base) => index.revision(store, &record.path, base).await?,
            None => None,
        };
        Ok(self.hides_on(record, base.as_ref()))
    }

    /// [`Purges::hides_record`], given every revision of the record's path.
    pub fn hides_among(&self, record: &RevRecord, revisions: &[RevRecord]) -> bool {
        let base =
            (self.deciding_base(record)).and_then(|base| revisions.iter().find(|r| r.rev == base));
        self.hides_on(record, base)
    }

    /// The revision a deletion was made on, where whether that lost its content decides whether
    /// the deletion is hidden.
    fn deciding_base(&self, record: &RevRecord) -> Option<RevId> {
        let (None, Some(base)) = (&record.entry, record.base) else {
            return None;
        };
        let covered = self.purges.iter().any(|(_, p)| p.covers(&record.path));
        (covered && !self.hides(&record.path, record.hlc)).then_some(base)
    }

    fn hides_on(&self, record: &RevRecord, base: Option<&RevRecord>) -> bool {
        self.hides(&record.path, record.hlc)
            || base.is_some_and(|base| self.hides(&base.path, base.hlc))
    }

    /// Whether the folder at `path`, as of `hlc`, is one a purge deleted or lies within one.
    pub fn hides_folder(&self, path: &str, hlc: Hlc) -> bool {
        self.purges
            .iter()
            .any(|(_, p)| p.folder && hlc <= p.hlc && (path == p.path || under(path, &p.path)))
    }

    /// Whether `path` holding `blob` is content purges deleted: no revision `index` records of it
    /// was spared, or, if `index` records none, a purge listed it.
    pub async fn lost<S: Store>(
        &self,
        store: &S,
        index: &Index,
        path: &str,
        blob: &Hash,
    ) -> Result<bool> {
        if !self.purges.iter().any(|(_, p)| p.covers(path)) {
            return Ok(false);
        }
        let holding: Vec<Hlc> = index
            .revisions(store, path)
            .await?
            .into_iter()
            .filter(|r| matches!(&r.entry, Some(Entry::File { blob: b, .. }) if b.hash == *blob))
            .map(|r| r.hlc)
            .collect();
        if holding.is_empty() {
            return Ok(self
                .purges
                .iter()
                .any(|(_, p)| p.covers(path) && p.blobs.iter().any(|b| b.hash == *blob)));
        }
        Ok(holding.iter().all(|hlc| self.hides(path, *hlc)))
    }

    /// What not to copy out of `store`.
    pub(crate) async fn skip<S: Store>(&self, store: &S) -> Result<Skip> {
        let mut skip = Skip {
            covered: self
                .purges
                .iter()
                .map(|(_, p)| (p.path.clone(), p.folder))
                .collect(),
            kept: HashSet::new(),
        };
        if self.is_empty() {
            return Ok(skip);
        }
        let index = match get_ref(store, &RefName::main()).await? {
            Some(main) => Some(Index::of_commit(store, &Commit::load(store, main).await?).await?),
            None => None,
        };
        if let Some(index) = &index {
            for (_, purge) in &self.purges {
                let records = if purge.folder {
                    index.revisions_under(store, &purge.path).await?
                } else {
                    index.revisions(store, &purge.path).await?
                };
                for record in records {
                    self.spare(&mut skip, &record.path, record.hlc, &record.entry);
                }
            }
        }
        for (name, head) in store.refs().await? {
            let Some(machine) = name.machine_id() else {
                continue;
            };
            let merged = match &index {
                Some(index) => index.merged(store, machine).await?,
                None => None,
            };
            for (_, commit) in merge::unmerged(store, head, merged).await? {
                for change in &commit.changes {
                    self.spare(&mut skip, &change.path, commit.hlc, &change.entry);
                }
            }
        }
        Ok(skip)
    }

    /// Let `skip` copy what `entry` holds at `path`, if the revision recorded at `hlc` was spared.
    pub(crate) fn spare(&self, skip: &mut Skip, path: &str, hlc: Hlc, entry: &Option<Entry>) {
        if let Some(Entry::File { blob, .. }) = entry {
            if skip.covers(path) && !self.hides(path, hlc) {
                skip.kept.insert((path.to_string(), blob.hash));
            }
        }
    }
}

/// Take the file or folder at `path` off main and delete its content and its history's from
/// `store`. Returns the purge's id.
pub async fn start<S: Store>(store: &S, author: &Author, path: &str) -> Result<Hash> {
    let path = path.trim_matches('/');
    if path.is_empty() {
        return Err(Error::Invalid(
            "the top folder can't be deleted with its history".into(),
        ));
    }
    let main_hash = merge::merge_settled(store)
        .await?
        .ok_or_else(|| Error::Invalid("the folder has no main".into()))?;
    let main = Commit::load(store, main_hash).await?;
    let index = Index::of_commit(store, &main).await?;
    let entry = tree::get(store, main.tree, path).await?;
    let file_history = index.revisions(store, path).await?;
    let folder = match entry {
        Some(Entry::Dir { .. }) => true,
        Some(Entry::File { .. }) => false,
        None => file_history.is_empty(),
    };
    let history = if folder {
        index.revisions_under(store, path).await?
    } else {
        file_history
    };
    let latest = history
        .iter()
        .map(|r| r.hlc)
        .max()
        .ok_or_else(|| Error::Invalid(format!("{path} has no history")))?;
    let mut author = author.clone();
    author.hlc = author.hlc.after(latest);
    let removed: Vec<String> = match entry {
        Some(Entry::File { .. }) => vec![path.to_string()],
        Some(Entry::Dir { root }) => tree::diff(store, Some(root), None, path)
            .await?
            .into_iter()
            .map(|(path, _, _)| path)
            .collect(),
        None => Vec::new(),
    };
    let hlc = if removed.is_empty() {
        author.hlc
    } else {
        let mut changes = Vec::new();
        for path in &removed {
            changes.push(Change {
                path: path.clone(),
                base: index.head(store, path).await?.map(|h| h.rev),
                source: None,
                entry: None,
                detached: false,
                new_bytes: 0,
            });
        }
        let entries = removed.into_iter().map(|path| (path, None)).collect();
        let tree = tree::apply(store, main.tree, entries).await?;
        let commit = merge::commit(store, &author, CommitKind::Reset, tree, changes).await?;
        merge::merge_settled(store).await?;
        Commit::load(store, commit).await?.hlc
    };
    let mut purge = Purge {
        path: path.to_string(),
        folder,
        hlc,
        machine: author.machine,
        user: author.user,
        blobs: Vec::new(),
    };
    purge.blobs = split(store, &purge).await?.0.into_values().collect();
    let id = purge.put(store).await?;
    store.cas_ref(&published(id), None, id).await?;
    let (doomed, _) = plan(store, &purge).await?;
    finish(store, id, &doomed).await?;
    Ok(id)
}

/// Take off main, in a commit by `author`, every file whose head lost its content: a file can reach
/// main from a commit its purger had not seen. Returns whether there was any.
pub async fn tidy<S: Store>(store: &S, author: &Author) -> Result<bool> {
    let purges = Purges::load(store).await?;
    if purges.is_empty() {
        return Ok(false);
    }
    let Some(main_hash) = merge::merge_settled(store).await? else {
        return Ok(false);
    };
    let main = Commit::load(store, main_hash).await?;
    let index = Index::of_commit(store, &main).await?;
    let mut author = author.clone();
    let mut changes: Vec<Change> = Vec::new();
    for (_, purge) in &purges.purges {
        let paths: Vec<String> = match tree::get(store, main.tree, &purge.path).await? {
            Some(Entry::Dir { root }) if purge.folder => {
                tree::diff(store, Some(root), None, &purge.path)
                    .await?
                    .into_iter()
                    .map(|(path, _, _)| path)
                    .collect()
            }
            Some(Entry::File { .. }) if !purge.folder => vec![purge.path.clone()],
            _ => continue,
        };
        for path in paths {
            let Some(head) = index.head(store, &path).await? else {
                continue;
            };
            if purge.hides(&path, head.hlc) && !changes.iter().any(|c| c.path == path) {
                author.hlc = author.hlc.after(head.hlc);
                changes.push(Change {
                    path,
                    base: Some(head.rev),
                    source: None,
                    entry: None,
                    detached: false,
                    new_bytes: 0,
                });
            }
        }
    }
    if changes.is_empty() {
        return Ok(false);
    }
    let entries = changes.iter().map(|c| (c.path.clone(), None)).collect();
    let tree = tree::apply(store, main.tree, entries).await?;
    merge::commit(store, &author, CommitKind::Reset, tree, changes).await?;
    merge::merge_settled(store).await?;
    Ok(true)
}

/// Apply every purge published in either store: first to `remote`, then, once `remote` holds none
/// of a purge's content, to `local`. Before `local` deletes it, any chunk that content shared with
/// what `local` keeps is put back in `remote`, in case `remote` deleted it while a commit using it
/// was on its way.
pub async fn settle<L: Store, R: Store>(local: &L, remote: &R) -> Result<()> {
    let remote_refs = remote.refs().await?;
    let mut done = applied_ids(&remote_refs);
    for (name, id) in &remote_refs {
        if is_published(name) && !done.contains(id) {
            let (doomed, _) = plan(remote, &Purge::load(remote, *id).await?).await?;
            finish(remote, *id, &doomed).await?;
            done.insert(*id);
        }
    }
    let local_refs = local.refs().await?;
    let done_here = applied_ids(&local_refs);
    for (name, id) in &local_refs {
        if !is_published(name) || done_here.contains(id) || !done.contains(id) {
            continue;
        }
        let (doomed, shared) = plan(local, &Purge::load(local, *id).await?).await?;
        for hash in shared {
            match get_verified(local, hash).await {
                Ok(bytes) => remote.put(hash, bytes).await?,
                Err(Error::NotFound(_)) => {}
                Err(e) => return Err(e),
            }
        }
        finish(local, *id, &doomed).await?;
    }
    Ok(())
}

fn applied_ids(refs: &[(RefName, Hash)]) -> HashSet<Hash> {
    refs.iter()
        .filter(|(name, _)| is_applied(name))
        .map(|(_, id)| *id)
        .collect()
}

async fn finish<S: Store>(store: &S, id: Hash, doomed: &[Hash]) -> Result<()> {
    store.delete(doomed).await?;
    store.cas_ref(&applied(id), None, id).await?;
    Ok(())
}

/// The chunks `store` can delete for `purge`, and those its content shares with what is kept.
async fn plan<S: Store>(store: &S, purge: &Purge) -> Result<(Vec<Hash>, Vec<Hash>)> {
    let (purged, kept) = split(store, purge).await?;
    if purged.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let purged = nodes(store, purged.into_values()).await?;
    let kept = nodes(store, kept.into_values()).await?;
    Ok(purged.into_iter().partition(|hash| !kept.contains(hash)))
}

/// The content `store` records for revisions `purge` hides, and for every other revision: on main
/// and in commits not merged yet.
async fn split<S: Store>(
    store: &S,
    purge: &Purge,
) -> Result<(HashMap<Hash, BlobRef>, HashMap<Hash, BlobRef>)> {
    let mut purged = HashMap::new();
    let mut kept = HashMap::new();
    let mut sort = |path: &str, hlc: Hlc, entry: &Option<Entry>| {
        if let Some(Entry::File { blob, .. }) = entry {
            let side = if purge.hides(path, hlc) {
                &mut purged
            } else {
                &mut kept
            };
            side.insert(blob.hash, *blob);
        }
    };
    if let Some(main) = get_ref(store, &RefName::main()).await? {
        let index = Index::of_commit(store, &Commit::load(store, main).await?).await?;
        for record in index.revisions_under(store, "").await? {
            sort(&record.path, record.hlc, &record.entry);
        }
        for (name, head) in store.refs().await? {
            let Some(machine) = name.machine_id() else {
                continue;
            };
            let merged = index.merged(store, machine).await?;
            for (_, commit) in merge::unmerged(store, head, merged).await? {
                for change in &commit.changes {
                    sort(&change.path, commit.hlc, &change.entry);
                }
            }
        }
    }
    purged.extend(purge.blobs.iter().map(|b| (b.hash, *b)));
    purged.retain(|hash, _| !kept.contains_key(hash));
    Ok((purged, kept))
}

/// Every chunk of `blobs`: index nodes and data. Index nodes `store` lacks are skipped.
async fn nodes<S: Store>(
    store: &S,
    blobs: impl IntoIterator<Item = BlobRef>,
) -> Result<HashSet<Hash>> {
    let mut out = HashSet::new();
    let mut stack: Vec<(Hash, u8)> = blobs.into_iter().map(|b| (b.hash, b.height)).collect();
    while let Some((hash, height)) = stack.pop() {
        if !out.insert(hash) || height == 0 {
            continue;
        }
        let bytes = match get_verified(store, hash).await {
            Ok(bytes) => bytes,
            Err(Error::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        let node: BlobNode = postcard::from_bytes(&bytes)?;
        stack.extend(node.0.into_iter().map(|(child, _)| (child, height - 1)));
    }
    Ok(out)
}
