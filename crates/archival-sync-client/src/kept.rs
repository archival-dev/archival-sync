//! Where a folder's graph counts are kept between runs, beside its state.

use crate::Result;
use archival_sync::graph::Nodes;
use rusqlite::{params, Connection, OptionalExtension};
use std::{path::Path, sync::Mutex};

pub(crate) struct KeptNodes(Mutex<Connection>);

impl KeptNodes {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS nodes (key BLOB PRIMARY KEY, value BLOB NOT NULL)
             WITHOUT ROWID;",
        )?;
        Ok(KeptNodes(Mutex::new(conn)))
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().expect("kept nodes lock")
    }
}

fn stored(error: rusqlite::Error) -> archival_sync::Error {
    archival_sync::Error::Store(error.to_string())
}

/// The first key past every key that starts with `prefix`, `None` if there is none.
fn past(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < 0xff {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

impl Nodes for KeptNodes {
    fn get(&self, key: &[u8]) -> archival_sync::Result<Option<Vec<u8>>> {
        (self.conn())
            .query_row("SELECT value FROM nodes WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(stored)
    }

    fn prefix(&self, prefix: &[u8]) -> archival_sync::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let conn = self.conn();
        let row = |row: &rusqlite::Row| Ok((row.get(0)?, row.get(1)?));
        let found = match past(prefix) {
            Some(end) => conn
                .prepare("SELECT key, value FROM nodes WHERE key >= ?1 AND key < ?2 ORDER BY key")
                .and_then(|mut found| found.query_map(params![prefix, end], row)?.collect()),
            None => conn
                .prepare("SELECT key, value FROM nodes WHERE key >= ?1 ORDER BY key")
                .and_then(|mut found| found.query_map([prefix], row)?.collect()),
        };
        found.map_err(stored)
    }

    fn write(
        &self,
        clear: bool,
        edits: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    ) -> archival_sync::Result<()> {
        let mut conn = self.conn();
        let written: rusqlite::Result<()> = (|| {
            let tx = conn.transaction()?;
            if clear {
                tx.execute("DELETE FROM nodes", [])?;
            }
            for (key, value) in edits {
                match value {
                    Some(value) => tx.execute(
                        "INSERT INTO nodes (key, value) VALUES (?1, ?2)
                         ON CONFLICT(key) DO UPDATE SET value = ?2",
                        params![key, value],
                    )?,
                    None => tx.execute("DELETE FROM nodes WHERE key = ?1", [key])?,
                };
            }
            tx.commit()
        })();
        written.map_err(stored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_and_writes_are_whole() {
        let dir = tempfile::tempdir().unwrap();
        let nodes = KeptNodes::open(&dir.path().join("history.db")).unwrap();
        let some = |k: &[u8], v: &[u8]| (k.to_vec(), Some(v.to_vec()));
        let edits = vec![
            some(b"a\0\x01", b"1"),
            some(b"a\0\xff", b"2"),
            some(b"a/b\0\x01", b"3"),
            some(b"\xff", b"basis"),
        ];
        nodes.write(false, edits).unwrap();
        let keys = |prefix: &[u8]| -> Vec<Vec<u8>> {
            nodes
                .prefix(prefix)
                .unwrap()
                .into_iter()
                .map(|(k, _)| k)
                .collect()
        };
        assert_eq!(keys(b"a\0"), [b"a\0\x01".to_vec(), b"a\0\xff".to_vec()]);
        assert_eq!(keys(b"\xff"), [b"\xff".to_vec()]);
        nodes
            .write(false, vec![(b"a\0\x01".to_vec(), None)])
            .unwrap();
        assert_eq!(nodes.get(b"a\0\x01").unwrap(), None);
        nodes.write(true, vec![some(b"z\0", b"4")]).unwrap();
        assert_eq!(keys(b""), [b"z\0".to_vec()]);
    }
}
