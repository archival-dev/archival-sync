use std::{collections::BTreeMap, fs, io, path::Path, time::UNIX_EPOCH};

pub(crate) const STATE_DIR: &str = ".archival-sync";
pub(crate) const TMP_PREFIX: &str = ".archival-sync-tmp-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stat {
    pub size: u64,
    pub mtime_ns: i64,
    pub mode: u32,
}

fn ignored(name: &str) -> bool {
    name == STATE_DIR || name == ".DS_Store" || name.starts_with(TMP_PREFIX)
}

fn stat_of(meta: &fs::Metadata) -> Stat {
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64);
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777;
    #[cfg(not(unix))]
    let mode = 0o644;
    Stat {
        size: meta.len(),
        mtime_ns,
        mode,
    }
}

/// The stat of a regular file, `None` if there is no such file.
pub(crate) fn stat(path: &Path) -> io::Result<Option<Stat>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(stat_of(&meta))),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Every tracked regular file under `root`, keyed by `/`-separated relative path.
pub(crate) fn walk(root: &Path) -> io::Result<BTreeMap<String, Stat>> {
    let mut out = BTreeMap::new();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if ignored(&name) {
                continue;
            }
            let meta = match fs::symlink_metadata(entry.path()) {
                Ok(meta) => meta,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let path = format!("{prefix}{name}");
            if meta.is_dir() {
                pending.push((entry.path(), format!("{path}/")));
            } else if meta.is_file() {
                out.insert(path, stat_of(&meta));
            }
        }
    }
    Ok(out)
}

/// What the folder at `dir` holds, by name: a file's size, or `None` for a folder.
pub(crate) fn children(dir: &Path) -> io::Result<BTreeMap<String, Option<u64>>> {
    let mut out = BTreeMap::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if ignored(&name) {
            continue;
        }
        match fs::symlink_metadata(entry.path()) {
            Ok(meta) if meta.is_dir() => {
                out.insert(name, None);
            }
            Ok(meta) if meta.is_file() => {
                out.insert(name, Some(meta.len()));
            }
            _ => {}
        }
    }
    Ok(out)
}
