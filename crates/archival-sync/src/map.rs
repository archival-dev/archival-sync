//! Prolly map: an ordered key/value map stored as a tree of chunks whose shape depends only on
//! its contents. An item ends a node when a hash of the item matches a fixed pattern, so equal
//! maps have equal root hashes and an edit rewrites only the nodes on its path.

use crate::{
    store::{get_obj, put_obj},
    BoxFut, Hash, Result, Store,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

const FANOUT: u32 = 64;

pub type Key = Vec<u8>;
pub type Value = Vec<u8>;
pub type Edits = BTreeMap<Key, Option<Value>>;

#[derive(Serialize, Deserialize)]
pub(crate) enum Node {
    Leaf(Vec<(Key, Value)>),
    /// Level (>= 1) and `(last key under child, child hash)`.
    Inner(u8, Vec<(Key, Hash)>),
}

fn is_boundary<T: Serialize>(item: &T) -> bool {
    let bytes = postcard::to_allocvec(item).expect("map items serialize");
    Hash::of(&bytes).prefix_u32().is_multiple_of(FANOUT)
}

pub fn empty_root() -> Hash {
    Hash::of(&postcard::to_allocvec(&Node::Leaf(Vec::new())).expect("empty node serializes"))
}

pub async fn empty<S: Store>(store: &S) -> Result<Hash> {
    put_obj(store, &Node::Leaf(Vec::new())).await
}

struct Builder<'s, S> {
    store: &'s S,
    leaf: Vec<(Key, Value)>,
    /// `inner[i]` buffers descriptors of finished level-`i` nodes.
    inner: Vec<Vec<(Key, Hash)>>,
}

impl<'s, S: Store> Builder<'s, S> {
    fn new(store: &'s S) -> Self {
        Builder {
            store,
            leaf: Vec::new(),
            inner: Vec::new(),
        }
    }

    /// True when an existing node at `level` can be appended without re-chunking.
    fn aligned(&self, level: usize) -> bool {
        self.leaf.is_empty() && self.inner.iter().take(level).all(Vec::is_empty)
    }

    async fn push_entry(&mut self, key: Key, value: Value) -> Result<()> {
        let item = (key, value);
        let boundary = is_boundary(&item);
        self.leaf.push(item);
        if boundary {
            self.flush_leaf().await?;
        }
        Ok(())
    }

    async fn flush_leaf(&mut self) -> Result<()> {
        if self.leaf.is_empty() {
            return Ok(());
        }
        let items = std::mem::take(&mut self.leaf);
        let last = items.last().expect("non-empty").0.clone();
        let hash = put_obj(self.store, &Node::Leaf(items)).await?;
        self.push_node(0, last, hash).await
    }

    async fn push_node(&mut self, mut level: usize, mut key: Key, mut hash: Hash) -> Result<()> {
        loop {
            if self.inner.len() <= level {
                self.inner.resize_with(level + 1, Vec::new);
            }
            let item = (key, hash);
            let boundary = is_boundary(&item);
            self.inner[level].push(item);
            if !boundary {
                return Ok(());
            }
            (key, hash) = self.flush_inner(level).await?;
            level += 1;
        }
    }

    async fn flush_inner(&mut self, i: usize) -> Result<(Key, Hash)> {
        let items = std::mem::take(&mut self.inner[i]);
        let last = items.last().expect("non-empty").0.clone();
        let hash = put_obj(self.store, &Node::Inner(i as u8 + 1, items)).await?;
        Ok((last, hash))
    }

    async fn finish(mut self) -> Result<Hash> {
        self.flush_leaf().await?;
        let mut root = None;
        let mut i = 0;
        while i < self.inner.len() {
            if !self.inner[i].is_empty() {
                let top = self.inner[i + 1..].iter().all(Vec::is_empty);
                if top && self.inner[i].len() == 1 {
                    root = Some(self.inner[i][0].1);
                    break;
                }
                let (key, hash) = self.flush_inner(i).await?;
                self.push_node(i + 1, key, hash).await?;
            }
            i += 1;
        }
        let mut root = match root {
            Some(root) => root,
            None => empty(self.store).await?,
        };
        loop {
            match get_obj::<_, Node>(self.store, root).await? {
                Node::Inner(_, items) if items.len() == 1 => root = items[0].1,
                _ => return Ok(root),
            }
        }
    }
}

/// Build a map from entries sorted by key.
pub async fn build<S: Store>(store: &S, entries: Vec<(Key, Value)>) -> Result<Hash> {
    let mut builder = Builder::new(store);
    for (key, value) in entries {
        builder.push_entry(key, value).await?;
    }
    builder.finish().await
}

/// Apply inserts (`Some`) and deletes (`None`), reusing every node the edits do not touch.
pub async fn update<S: Store>(store: &S, root: Hash, edits: Edits) -> Result<Hash> {
    if edits.is_empty() {
        return Ok(root);
    }
    let edits: Vec<(Key, Option<Value>)> = edits.into_iter().collect();
    let mut builder = Builder::new(store);
    walk(&mut builder, root, None, &edits, true).await?;
    builder.finish().await
}

fn walk<'b, 's: 'b, S: Store>(
    builder: &'b mut Builder<'s, S>,
    hash: Hash,
    known: Option<(usize, &'b Key)>,
    edits: &'b [(Key, Option<Value>)],
    rightmost: bool,
) -> BoxFut<'b, Result<()>> {
    Box::pin(async move {
        if let Some((level, last_key)) = known {
            if edits.is_empty() && builder.aligned(level) {
                return builder.push_node(level, last_key.clone(), hash).await;
            }
        }
        match get_obj::<_, Node>(builder.store, hash).await? {
            Node::Leaf(entries) => {
                let mut edits = edits.iter().peekable();
                for (key, value) in entries {
                    while let Some((edit_key, edit_value)) = edits.next_if(|(k, _)| *k < key) {
                        if let Some(v) = edit_value {
                            builder.push_entry(edit_key.clone(), v.clone()).await?;
                        }
                    }
                    match edits.next_if(|(k, _)| *k == key) {
                        Some((_, Some(v))) => builder.push_entry(key, v.clone()).await?,
                        Some((_, None)) => {}
                        None => builder.push_entry(key, value).await?,
                    }
                }
                for (edit_key, edit_value) in edits {
                    if let Some(v) = edit_value {
                        builder.push_entry(edit_key.clone(), v.clone()).await?;
                    }
                }
            }
            Node::Inner(level, children) => {
                let mut rest = edits;
                let count = children.len();
                for (i, (last_key, child)) in children.iter().enumerate() {
                    let last = i + 1 == count && rightmost;
                    let split = if last {
                        rest.len()
                    } else {
                        rest.partition_point(|(k, _)| k <= last_key)
                    };
                    let (mine, tail) = rest.split_at(split);
                    rest = tail;
                    let known = Some((level as usize - 1, last_key));
                    walk(&mut *builder, *child, known, mine, last).await?;
                }
            }
        }
        Ok(())
    })
}

pub async fn get<S: Store>(store: &S, root: Hash, key: &[u8]) -> Result<Option<Value>> {
    let mut hash = root;
    loop {
        match get_obj::<_, Node>(store, hash).await? {
            Node::Leaf(mut entries) => {
                return Ok(entries
                    .binary_search_by(|(k, _)| k.as_slice().cmp(key))
                    .ok()
                    .map(|i| entries.swap_remove(i).1));
            }
            Node::Inner(_, children) => {
                let i = children.partition_point(|(k, _)| k.as_slice() < key);
                match children.get(i) {
                    Some((_, child)) => hash = *child,
                    None => return Ok(None),
                }
            }
        }
    }
}

/// Entries with `start <= key < end`, in key order.
pub async fn range<S: Store>(
    store: &S,
    root: Hash,
    start: &[u8],
    end: Option<&[u8]>,
) -> Result<Vec<(Key, Value)>> {
    let mut out = Vec::new();
    collect(store, root, start, end, &mut out).await?;
    Ok(out)
}

/// The first key past every key that starts with `prefix`, `None` if there is none.
fn past(prefix: &[u8]) -> Option<Key> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < 0xff {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

pub async fn prefix<S: Store>(store: &S, root: Hash, prefix: &[u8]) -> Result<Vec<(Key, Value)>> {
    range(store, root, prefix, past(prefix).as_deref()).await
}

/// The last `n` entries whose keys start with `prefix`, in key order, reading only the nodes
/// that hold them.
pub async fn last<S: Store>(
    store: &S,
    root: Hash,
    prefix: &[u8],
    n: usize,
) -> Result<Vec<(Key, Value)>> {
    let mut out = Vec::new();
    collect_last(store, root, prefix, past(prefix).as_deref(), n, &mut out).await?;
    out.reverse();
    Ok(out)
}

fn collect_last<'a, S: Store>(
    store: &'a S,
    hash: Hash,
    start: &'a [u8],
    end: Option<&'a [u8]>,
    n: usize,
    out: &'a mut Vec<(Key, Value)>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        let past_end = |key: &[u8]| end.is_some_and(|e| key >= e);
        match get_obj::<_, Node>(store, hash).await? {
            Node::Leaf(entries) => {
                for (key, value) in entries.into_iter().rev() {
                    if out.len() == n || key.as_slice() < start {
                        break;
                    }
                    if !past_end(&key) {
                        out.push((key, value));
                    }
                }
            }
            Node::Inner(_, children) => {
                for (i, (last_key, child)) in children.iter().enumerate().rev() {
                    if out.len() == n || last_key.as_slice() < start {
                        break;
                    }
                    if i > 0 && past_end(&children[i - 1].0) {
                        continue;
                    }
                    collect_last(store, *child, start, end, n, &mut *out).await?;
                }
            }
        }
        Ok(())
    })
}

pub async fn entries<S: Store>(store: &S, root: Hash) -> Result<Vec<(Key, Value)>> {
    range(store, root, &[], None).await
}

fn collect<'a, S: Store>(
    store: &'a S,
    hash: Hash,
    start: &'a [u8],
    end: Option<&'a [u8]>,
    out: &'a mut Vec<(Key, Value)>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        let past_end = |key: &[u8]| end.is_some_and(|e| key >= e);
        match get_obj::<_, Node>(store, hash).await? {
            Node::Leaf(entries) => {
                for (key, value) in entries {
                    if past_end(&key) {
                        break;
                    }
                    if key.as_slice() >= start {
                        out.push((key, value));
                    }
                }
            }
            Node::Inner(_, children) => {
                for (last_key, child) in children {
                    if last_key.as_slice() < start {
                        continue;
                    }
                    collect(store, child, start, end, &mut *out).await?;
                    if past_end(&last_key) {
                        break;
                    }
                }
            }
        }
        Ok(())
    })
}

fn leaves<'a, S: Store>(
    store: &'a S,
    hash: Hash,
    out: &'a mut Vec<Hash>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        match get_obj::<_, Node>(store, hash).await? {
            Node::Leaf(_) => out.push(hash),
            Node::Inner(1, children) => out.extend(children.into_iter().map(|(_, h)| h)),
            Node::Inner(_, children) => {
                for (_, child) in children {
                    leaves(store, child, &mut *out).await?;
                }
            }
        }
        Ok(())
    })
}

/// Keys whose value differs between `a` and `b`, as `(key, value in a, value in b)`.
pub async fn diff<S: Store>(
    store: &S,
    a: Hash,
    b: Hash,
) -> Result<Vec<(Key, Option<Value>, Option<Value>)>> {
    if a == b {
        return Ok(Vec::new());
    }
    let (mut leaves_a, mut leaves_b) = (Vec::new(), Vec::new());
    leaves(store, a, &mut leaves_a).await?;
    leaves(store, b, &mut leaves_b).await?;
    let set_a: HashSet<Hash> = leaves_a.iter().copied().collect();
    let set_b: HashSet<Hash> = leaves_b.iter().copied().collect();

    let mut merged: BTreeMap<Key, (Option<Value>, Option<Value>)> = BTreeMap::new();
    for hash in leaves_a.into_iter().filter(|h| !set_b.contains(h)) {
        if let Node::Leaf(entries) = get_obj(store, hash).await? {
            for (key, value) in entries {
                merged.entry(key).or_default().0 = Some(value);
            }
        }
    }
    for hash in leaves_b.into_iter().filter(|h| !set_a.contains(h)) {
        if let Node::Leaf(entries) = get_obj(store, hash).await? {
            for (key, value) in entries {
                merged.entry(key).or_default().1 = Some(value);
            }
        }
    }
    Ok(merged
        .into_iter()
        .filter(|(_, (x, y))| x != y)
        .map(|(key, (x, y))| (key, x, y))
        .collect())
}
