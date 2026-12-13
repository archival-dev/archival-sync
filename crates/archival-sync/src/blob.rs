//! File content as content-defined chunks under a prolly index of `(chunk hash, length)`.

use crate::{
    store::{get_obj, put_obj},
    BoxFut, Error, Hash, Result, Store,
};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Read, ops::Range};

pub const MIN_CHUNK: u32 = 16 * 1024;
pub const AVG_CHUNK: u32 = 64 * 1024;
pub const MAX_CHUNK: u32 = 256 * 1024;

const FANOUT: u32 = 128;
const PENDING_CHUNKS: usize = 32;

/// `height` 0 means `hash` is the file's single data chunk; otherwise it is an index node.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct BlobRef {
    pub hash: Hash,
    pub height: u8,
    pub size: u64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct BlobNode(pub(crate) Vec<(Hash, u64)>);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct WriteStats {
    pub chunks: u64,
    pub new_chunks: u64,
    pub new_bytes: u64,
}

fn is_boundary(hash: &Hash) -> bool {
    hash.prefix_u32().is_multiple_of(FANOUT)
}

pub struct BlobWriter<'s, S> {
    store: &'s S,
    pending: Vec<(Hash, Bytes)>,
    /// `levels[i]` buffers references to items of height `i`.
    levels: Vec<Vec<(Hash, u64)>>,
    size: u64,
    stats: WriteStats,
}

impl<'s, S: Store> BlobWriter<'s, S> {
    pub fn new(store: &'s S) -> Self {
        BlobWriter {
            store,
            pending: Vec::new(),
            levels: Vec::new(),
            size: 0,
            stats: WriteStats::default(),
        }
    }

    /// Append one content-defined chunk.
    pub async fn push(&mut self, chunk: Bytes) -> Result<()> {
        if chunk.is_empty() {
            return Ok(());
        }
        let hash = Hash::of(&chunk);
        let len = chunk.len() as u64;
        self.size += len;
        self.stats.chunks += 1;
        self.pending.push((hash, chunk));
        if self.pending.len() >= PENDING_CHUNKS {
            self.flush_pending().await?;
        }
        self.push_item(0, hash, len).await
    }

    async fn flush_pending(&mut self) -> Result<()> {
        let pending = std::mem::take(&mut self.pending);
        if pending.is_empty() {
            return Ok(());
        }
        let hashes: Vec<Hash> = pending.iter().map(|(h, _)| *h).collect();
        let have = self.store.has(&hashes).await?;
        let mut seen = HashSet::new();
        let mut puts = Vec::new();
        for ((hash, bytes), have) in pending.into_iter().zip(have) {
            if have || !seen.insert(hash) {
                continue;
            }
            self.stats.new_chunks += 1;
            self.stats.new_bytes += bytes.len() as u64;
            puts.push(self.store.put(hash, bytes));
        }
        futures::future::try_join_all(puts).await?;
        Ok(())
    }

    async fn push_item(&mut self, mut level: usize, mut hash: Hash, mut len: u64) -> Result<()> {
        loop {
            if self.levels.len() <= level {
                self.levels.resize_with(level + 1, Vec::new);
            }
            self.levels[level].push((hash, len));
            if !is_boundary(&hash) {
                return Ok(());
            }
            (hash, len) = self.flush_level(level).await?;
            level += 1;
        }
    }

    async fn flush_level(&mut self, level: usize) -> Result<(Hash, u64)> {
        self.flush_pending().await?;
        let items = std::mem::take(&mut self.levels[level]);
        let len = items.iter().map(|(_, l)| l).sum();
        let hash = put_obj(self.store, &BlobNode(items)).await?;
        Ok((hash, len))
    }

    pub async fn finish(mut self) -> Result<(BlobRef, WriteStats)> {
        self.flush_pending().await?;
        let mut found = None;
        let mut i = 0;
        while i < self.levels.len() {
            if !self.levels[i].is_empty() {
                let top = self.levels[i + 1..].iter().all(Vec::is_empty);
                if top && self.levels[i].len() == 1 {
                    found = Some((self.levels[i][0].0, i));
                    break;
                }
                let (hash, len) = self.flush_level(i).await?;
                self.push_item(i + 1, hash, len).await?;
            }
            i += 1;
        }
        let (mut hash, mut height) = match found {
            Some(found) => found,
            None => {
                let empty = Bytes::new();
                let hash = Hash::of(&empty);
                self.store.put(hash, empty).await?;
                (hash, 0)
            }
        };
        while height > 0 {
            let node: BlobNode = get_obj(self.store, hash).await?;
            if node.0.len() != 1 {
                break;
            }
            hash = node.0[0].0;
            height -= 1;
        }
        Ok((
            BlobRef {
                hash,
                height: height as u8,
                size: self.size,
            },
            self.stats,
        ))
    }
}

/// Chunk `reader` and store it. Only chunks the store lacks are uploaded.
pub async fn write<S: Store, R: Read + Send>(
    store: &S,
    reader: R,
) -> Result<(BlobRef, WriteStats)> {
    let mut writer = BlobWriter::new(store);
    for chunk in fastcdc::v2020::StreamCDC::new(reader, MIN_CHUNK, AVG_CHUNK, MAX_CHUNK) {
        let chunk = chunk.map_err(|e| Error::Invalid(format!("chunking: {e}")))?;
        writer.push(Bytes::from(chunk.data)).await?;
    }
    writer.finish().await
}

/// A slice of one data chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub hash: Hash,
    pub range: Range<u64>,
    pub chunk_len: u64,
    /// The index node that lists the chunk, if one does.
    pub parent: Option<Hash>,
}

/// The `(hash, length)` of each child of an encoded index node.
pub fn children(node: &[u8]) -> Result<Vec<(Hash, u64)>> {
    Ok(postcard::from_bytes::<BlobNode>(node)?.0)
}

/// The data chunks covering `range`, loading only index nodes.
pub async fn spans<S: Store>(store: &S, blob: &BlobRef, range: Range<u64>) -> Result<Vec<Span>> {
    let range = range.start.min(blob.size)..range.end.min(blob.size);
    let mut out = Vec::new();
    if range.start < range.end {
        visit(
            store,
            blob.hash,
            None,
            blob.height,
            0,
            blob.size,
            &range,
            &mut out,
        )
        .await?;
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn visit<'a, S: Store>(
    store: &'a S,
    hash: Hash,
    parent: Option<Hash>,
    height: u8,
    offset: u64,
    len: u64,
    range: &'a Range<u64>,
    out: &'a mut Vec<Span>,
) -> BoxFut<'a, Result<()>> {
    Box::pin(async move {
        if height == 0 {
            let start = range.start.saturating_sub(offset);
            let end = (range.end - offset).min(len);
            out.push(Span {
                hash,
                range: start..end,
                chunk_len: len,
                parent,
            });
            return Ok(());
        }
        let node: BlobNode = get_obj(store, hash).await?;
        let mut child_offset = offset;
        for (child, child_len) in node.0 {
            if child_offset >= range.end {
                break;
            }
            if child_offset + child_len > range.start {
                visit(
                    store,
                    child,
                    Some(hash),
                    height - 1,
                    child_offset,
                    child_len,
                    range,
                    &mut *out,
                )
                .await?;
            }
            child_offset += child_len;
        }
        Ok(())
    })
}

pub async fn read_span<S: Store>(store: &S, span: &Span) -> Result<Bytes> {
    let whole = span.range == (0..span.chunk_len);
    let range = (!whole).then(|| span.range.clone());
    let bytes = match span.parent {
        Some(parent) => store.get_child(parent, span.hash, range).await?,
        None => store.get(span.hash, range).await?,
    };
    if whole && Hash::of(&bytes) != span.hash {
        return Err(Error::Corrupt(span.hash));
    }
    Ok(bytes)
}

pub async fn read<S: Store>(store: &S, blob: &BlobRef, range: Range<u64>) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for span in spans(store, blob, range).await? {
        out.extend_from_slice(&read_span(store, &span).await?);
    }
    Ok(out)
}
