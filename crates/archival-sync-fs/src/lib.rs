//! A `Store` in a directory: `chunks/ab/cdef…`, `refs/<name>`, and `version`, rewritten after
//! each ref is moved.

use archival_sync::{Error, Hash, RefName, Result, Store};
use bytes::Bytes;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub struct FsStore {
    root: PathBuf,
    counter: AtomicU64,
}

impl FsStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        for dir in ["chunks", "refs", "tmp"] {
            fs::create_dir_all(root.join(dir))?;
        }
        Ok(FsStore {
            root,
            counter: AtomicU64::new(0),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn chunk_path(&self, hash: &Hash) -> PathBuf {
        let hex = hash.to_hex();
        self.root.join("chunks").join(&hex[..2]).join(&hex[2..])
    }

    fn ref_path(&self, name: &RefName) -> Result<PathBuf> {
        let mut path = self.root.join("refs");
        path.extend(name.parts()?);
        Ok(path)
    }

    fn write_atomic(&self, dest: &Path, bytes: &[u8]) -> io::Result<()> {
        let unique = self.counter.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .root
            .join("tmp")
            .join(format!("{}-{unique}", std::process::id()));
        fs::write(&tmp, bytes)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&tmp, dest)
    }

    fn collect_refs(&self, dir: &Path, prefix: &str, out: &mut Vec<(RefName, Hash)>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                self.collect_refs(&entry.path(), &format!("{name}/"), out)?;
            } else {
                out.push((
                    RefName(name),
                    read_ref(&entry.path())?.ok_or_else(|| Error::Store("ref vanished".into()))?,
                ));
            }
        }
        Ok(())
    }
}

fn read_ref(path: &Path) -> Result<Option<Hash>> {
    match fs::read_to_string(path) {
        Ok(text) => Hash::from_hex(text.trim())
            .map(Some)
            .ok_or_else(|| Error::Store(format!("malformed ref {}", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[async_trait::async_trait]
impl Store for FsStore {
    async fn has(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        Ok(hashes.iter().map(|h| self.chunk_path(h).exists()).collect())
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> Result<Bytes> {
        let mut file = match File::open(self.chunk_path(&hash)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Error::NotFound(hash)),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        match range {
            Some(range) => {
                file.seek(SeekFrom::Start(range.start))?;
                file.take(range.end.saturating_sub(range.start))
                    .read_to_end(&mut out)?;
            }
            None => {
                file.read_to_end(&mut out)?;
            }
        }
        Ok(out.into())
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> Result<()> {
        let path = self.chunk_path(&hash);
        if !path.exists() {
            self.write_atomic(&path, &bytes)?;
        }
        Ok(())
    }

    async fn refs(&self) -> Result<Vec<(RefName, Hash)>> {
        let mut out = Vec::new();
        self.collect_refs(&self.root.join("refs"), "", &mut out)?;
        out.sort();
        Ok(out)
    }

    async fn cas_ref(&self, name: &RefName, old: Option<Hash>, new: Hash) -> Result<bool> {
        let path = self.ref_path(name)?;
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(self.root.join("refs.lock"))?;
        lock.lock()?;
        if read_ref(&path)? != old {
            return Ok(false);
        }
        self.write_atomic(&path, new.to_hex().as_bytes())?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let version = format!("{} {nanos}", new.to_hex());
        self.write_atomic(&self.root.join("version"), version.as_bytes())?;
        Ok(true)
    }

    async fn version(&self) -> Result<Option<String>> {
        match fs::read_to_string(self.root.join("version")) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    async fn delete(&self, hashes: &[Hash]) -> Result<()> {
        for hash in hashes {
            match fs::remove_file(self.chunk_path(hash)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_and_refs() {
        futures::executor::block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let store = FsStore::open(dir.path()).unwrap();
            let data = Bytes::from_static(b"hello world");
            let hash = Hash::of(&data);

            assert_eq!(store.has(&[hash]).await.unwrap(), [false]);
            assert!(matches!(
                store.get(hash, None).await,
                Err(Error::NotFound(_))
            ));
            store.put(hash, data.clone()).await.unwrap();
            assert_eq!(store.has(&[hash]).await.unwrap(), [true]);
            assert_eq!(store.get(hash, None).await.unwrap(), data);
            assert_eq!(store.get(hash, Some(6..100)).await.unwrap(), &b"world"[..]);

            let name = RefName::machine("laptop-1");
            let other = Hash::of(b"other");
            assert_eq!(store.version().await.unwrap(), None);
            assert!(!store.cas_ref(&name, Some(other), hash).await.unwrap());
            assert_eq!(store.version().await.unwrap(), None);
            assert!(store.cas_ref(&name, None, hash).await.unwrap());
            let first = store.version().await.unwrap();
            assert!(first.is_some());
            assert!(!store.cas_ref(&name, None, other).await.unwrap());
            assert_eq!(store.version().await.unwrap(), first);
            assert!(store.cas_ref(&name, Some(hash), other).await.unwrap());
            assert_ne!(store.version().await.unwrap(), first);
            assert!(store.cas_ref(&RefName::main(), None, hash).await.unwrap());
            assert_eq!(
                store.refs().await.unwrap(),
                [
                    (RefName::machine("laptop-1"), other),
                    (RefName::main(), hash)
                ]
            );
            assert!(store
                .cas_ref(&RefName("../escape".into()), None, hash)
                .await
                .is_err());

            let reopened = FsStore::open(dir.path()).unwrap();
            assert_eq!(reopened.refs().await.unwrap().len(), 2);
        });
    }
}
