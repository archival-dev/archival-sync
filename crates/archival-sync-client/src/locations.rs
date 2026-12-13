//! Where the remote's packs hold data chunks, kept beside the folder's state.

use crate::Result;
use archival_sync::Hash;
use archival_sync_s3::{Location, Locations};
use rusqlite::{params, Connection, OptionalExtension};
use std::{path::Path, sync::Mutex};

pub struct StoredLocations(Mutex<Connection>);

impl StoredLocations {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS epoch (id INTEGER PRIMARY KEY CHECK (id = 0), value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS chunks (
                 hash BLOB PRIMARY KEY, pack BLOB NOT NULL, offset INTEGER NOT NULL, len INTEGER NOT NULL
             ) WITHOUT ROWID;",
        )?;
        Ok(StoredLocations(Mutex::new(conn)))
    }
}

/// A failed read is a chunk not known, which is uploaded again; a failed write is one not
/// remembered. A failed removal is caught when the chunk is next used: its pack is looked for first.
impl Locations for StoredLocations {
    fn epoch(&self, epoch: &str) {
        let conn = self.0.lock().unwrap();
        let known: Option<String> = conn
            .query_row("SELECT value FROM epoch", [], |row| row.get(0))
            .optional()
            .unwrap_or(None);
        if known.as_deref() != Some(epoch) {
            let _ = conn.execute_batch("DELETE FROM chunks; DELETE FROM epoch;");
            let _ = conn.execute("INSERT INTO epoch (id, value) VALUES (0, ?1)", [epoch]);
        }
    }

    fn get(&self, hash: &Hash) -> Option<Location> {
        let conn = self.0.lock().unwrap();
        conn.query_row(
            "SELECT pack, offset, len FROM chunks WHERE hash = ?1",
            [hash.as_bytes().as_slice()],
            |row| {
                let pack: [u8; 32] = row.get(0)?;
                Ok(Location {
                    pack: Hash::from_bytes(pack),
                    offset: row.get::<_, i64>(1)? as u64,
                    len: row.get::<_, i64>(2)? as u64,
                })
            },
        )
        .optional()
        .unwrap_or(None)
    }

    fn put(&self, entries: &[(Hash, Location)]) {
        let mut conn = self.0.lock().unwrap();
        let Ok(tx) = conn.transaction() else { return };
        for (hash, at) in entries {
            let _ = tx.execute(
                "INSERT OR REPLACE INTO chunks (hash, pack, offset, len) VALUES (?1, ?2, ?3, ?4)",
                params![
                    hash.as_bytes().as_slice(),
                    at.pack.as_bytes().as_slice(),
                    at.offset as i64,
                    at.len as i64
                ],
            );
        }
        let _ = tx.commit();
    }

    fn remove(&self, hashes: &[Hash]) {
        let mut conn = self.0.lock().unwrap();
        let Ok(tx) = conn.transaction() else { return };
        for hash in hashes {
            let _ = tx.execute(
                "DELETE FROM chunks WHERE hash = ?1",
                [hash.as_bytes().as_slice()],
            );
        }
        let _ = tx.commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_last_until_the_epoch_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locations.db");
        let (chunk, pack) = (Hash::of(b"chunk"), Hash::of(b"pack"));
        let at = Location {
            pack,
            offset: 7,
            len: 9,
        };
        {
            let stored = StoredLocations::open(&path).unwrap();
            stored.epoch("one");
            stored.put(&[(chunk, at)]);
        }
        let stored = StoredLocations::open(&path).unwrap();
        stored.epoch("one");
        assert_eq!(stored.get(&chunk), Some(at));
        stored.remove(&[chunk]);
        assert_eq!(stored.get(&chunk), None);
        stored.put(&[(chunk, at)]);
        stored.epoch("two");
        assert_eq!(stored.get(&chunk), None);
    }
}
