//! Directories as prolly maps of `name -> Entry`. Paths are `/`-separated and relative.

use crate::{map, BlobRef, BoxFut, Error, Hash, Result, Store};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Entry {
    File { blob: BlobRef, mode: u32 },
    Dir { root: Hash },
}

pub(crate) fn encode(entry: &Entry) -> Vec<u8> {
    postcard::to_allocvec(entry).expect("entries serialize")
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Entry> {
    Ok(postcard::from_bytes(bytes)?)
}

fn components(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|c| !c.is_empty())
}

pub async fn empty<S: Store>(store: &S) -> Result<Hash> {
    map::empty(store).await
}

pub async fn get<S: Store>(store: &S, root: Hash, path: &str) -> Result<Option<Entry>> {
    let mut current = Entry::Dir { root };
    for name in components(path) {
        let Entry::Dir { root } = current else {
            return Ok(None);
        };
        match map::get(store, root, name.as_bytes()).await? {
            Some(bytes) => current = decode(&bytes)?,
            None => return Ok(None),
        }
    }
    Ok(Some(current))
}

pub async fn list<S: Store>(store: &S, dir: Hash) -> Result<Vec<(String, Entry)>> {
    map::entries(store, dir)
        .await?
        .into_iter()
        .map(|(name, value)| {
            let name =
                String::from_utf8(name).map_err(|_| Error::Invalid("non-utf8 name".into()))?;
            Ok((name, decode(&value)?))
        })
        .collect()
}

/// Set (`Some`) or remove (`None`) files by path. Directories are created as needed and removed
/// when they become empty.
pub fn apply<'a, S: Store>(
    store: &'a S,
    root: Hash,
    changes: Vec<(String, Option<Entry>)>,
) -> BoxFut<'a, Result<Hash>> {
    Box::pin(async move {
        let mut direct = map::Edits::new();
        let mut nested: BTreeMap<String, Vec<(String, Option<Entry>)>> = BTreeMap::new();
        for (path, entry) in changes {
            let path = path.trim_matches('/');
            match path.split_once('/') {
                None if path.is_empty() => return Err(Error::Invalid("empty path".into())),
                None => {
                    direct.insert(path.as_bytes().to_vec(), entry.as_ref().map(encode));
                }
                Some((head, rest)) => {
                    nested
                        .entry(head.to_string())
                        .or_default()
                        .push((rest.to_string(), entry));
                }
            }
        }
        for (name, changes) in nested {
            let existing = match map::get(store, root, name.as_bytes()).await? {
                Some(bytes) => Some(decode(&bytes)?),
                None => None,
            };
            let child = match existing {
                Some(Entry::Dir { root }) => root,
                _ => empty(store).await?,
            };
            let updated = apply(store, child, changes).await?;
            if updated != map::empty_root() {
                direct.insert(
                    name.into_bytes(),
                    Some(encode(&Entry::Dir { root: updated })),
                );
            } else if matches!(existing, Some(Entry::Dir { .. })) {
                direct.insert(name.into_bytes(), None);
            }
        }
        map::update(store, root, direct).await
    })
}

/// Every file under `root` as `(path, entry)`.
pub async fn files<S: Store>(store: &S, root: Hash) -> Result<Vec<(String, Entry)>> {
    let mut out = Vec::new();
    collect_files(store, root, String::new(), &mut out).await?;
    Ok(out)
}

fn collect_files<'a, S: Store>(
    store: &'a S,
    dir: Hash,
    prefix: String,
    out: &'a mut Vec<(String, Entry)>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        for (name, entry) in list(store, dir).await? {
            let path = format!("{prefix}{name}");
            match entry {
                Entry::Dir { root } => {
                    collect_files(store, root, format!("{path}/"), &mut *out).await?
                }
                file => out.push((path, file)),
            }
        }
        Ok(())
    })
}

pub type FileDiff = (String, Option<Entry>, Option<Entry>);

/// File-level differences between two directories, as `(path, entry in a, entry in b)`.
pub async fn diff<S: Store>(
    store: &S,
    a: Option<Hash>,
    b: Option<Hash>,
    prefix: &str,
) -> Result<Vec<FileDiff>> {
    let mut out = Vec::new();
    let prefix = match prefix.trim_matches('/') {
        "" => String::new(),
        p => format!("{p}/"),
    };
    diff_dirs(store, a, b, prefix, &mut out).await?;
    Ok(out)
}

fn diff_dirs<'a, S: Store>(
    store: &'a S,
    a: Option<Hash>,
    b: Option<Hash>,
    prefix: String,
    out: &'a mut Vec<FileDiff>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        if a == b {
            return Ok(());
        }
        let mut names: BTreeMap<String, (Option<Entry>, Option<Entry>)> = BTreeMap::new();
        if let Some(a) = a {
            for (name, entry) in list(store, a).await? {
                names.entry(name).or_default().0 = Some(entry);
            }
        }
        if let Some(b) = b {
            for (name, entry) in list(store, b).await? {
                names.entry(name).or_default().1 = Some(entry);
            }
        }
        for (name, (x, y)) in names {
            if x == y {
                continue;
            }
            let path = format!("{prefix}{name}");
            let dir = |e: &Option<Entry>| match e {
                Some(Entry::Dir { root }) => Some(*root),
                _ => None,
            };
            let file = |e: Option<Entry>| e.filter(|e| matches!(e, Entry::File { .. }));
            let (dir_x, dir_y) = (dir(&x), dir(&y));
            if dir_x.is_some() || dir_y.is_some() {
                diff_dirs(store, dir_x, dir_y, format!("{path}/"), &mut *out).await?;
            }
            let (file_x, file_y) = (file(x), file(y));
            if file_x != file_y {
                out.push((path, file_x, file_y));
            }
        }
        Ok(())
    })
}
