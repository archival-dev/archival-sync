use crate::Result;
use archival_sync::{Entry, Hash, RevId};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use std::{collections::BTreeMap, path::Path};

/// What this machine last recorded for one file on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRow {
    pub path: String,
    pub size: u64,
    pub mtime_ns: i64,
    pub entry: Entry,
    /// The revision the content on disk is.
    pub rev: Option<RevId>,
    /// When this machine last edited the file, 0 if its content came from main.
    pub edited_ms: u64,
}

pub(crate) struct State {
    conn: Connection,
}

fn hash_from(bytes: Vec<u8>) -> rusqlite::Result<Hash> {
    let array: [u8; 32] = bytes
        .try_into()
        .map_err(|_| rusqlite::Error::InvalidQuery)?;
    Ok(Hash::from_bytes(array))
}

impl State {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS files (
                 path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL,
                 entry BLOB NOT NULL, rev BLOB, edited_ms INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS pins (path TEXT PRIMARY KEY, rev BLOB NOT NULL);",
        )?;
        Ok(State { conn })
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(match bytes {
            Some(bytes) => Some(postcard::from_bytes(&bytes)?),
            None => None,
        })
    }

    pub fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let bytes = postcard::to_allocvec(value)?;
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, bytes],
        )?;
        Ok(())
    }

    pub fn files(&self) -> Result<BTreeMap<String, FileRow>> {
        let mut statement = self
            .conn
            .prepare("SELECT path, size, mtime_ns, entry, rev, edited_ms FROM files")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Vec<u8>>(3)?,
                row.get::<_, Option<Vec<u8>>>(4)?
                    .map(hash_from)
                    .transpose()?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (path, size, mtime_ns, entry, rev, edited_ms) = row?;
            let entry = postcard::from_bytes(&entry)?;
            out.insert(
                path.clone(),
                FileRow {
                    path,
                    size: size as u64,
                    mtime_ns,
                    entry,
                    rev,
                    edited_ms: edited_ms as u64,
                },
            );
        }
        Ok(out)
    }

    pub fn put_file(&self, row: &FileRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO files (path, size, mtime_ns, entry, rev, edited_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(path) DO UPDATE SET size = ?2, mtime_ns = ?3, entry = ?4, rev = ?5, edited_ms = ?6",
            params![
                row.path,
                row.size as i64,
                row.mtime_ns,
                postcard::to_allocvec(&row.entry)?,
                row.rev.map(|r| r.as_bytes().to_vec()),
                row.edited_ms as i64
            ],
        )?;
        Ok(())
    }

    pub fn remove_file(&self, path: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM files WHERE path = ?1", [path])?;
        Ok(())
    }

    pub fn pins(&self) -> Result<BTreeMap<String, RevId>> {
        let mut statement = self.conn.prepare("SELECT path, rev FROM pins")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, hash_from(row.get(1)?)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_pin(&self, path: &str, rev: RevId) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pins (path, rev) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET rev = ?2",
            params![path, rev.as_bytes().to_vec()],
        )?;
        Ok(())
    }

    pub fn clear_pin(&self, path: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pins WHERE path = ?1", [path])?;
        Ok(())
    }
}
