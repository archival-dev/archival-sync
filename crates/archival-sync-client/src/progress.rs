//! How far a running sync has got, for an app to show.

use archival_sync::sync::{self, Direction};
use std::{collections::BTreeMap, sync::Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Reading edited files into the local store.
    Reading,
    Uploading,
    Downloading,
    /// Writing others' changes into the folder.
    Writing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub phase: Phase,
    pub bytes: u64,
    pub total_bytes: Option<u64>,
    pub files: u64,
    pub total_files: Option<u64>,
    /// The file being worked on, where there is one.
    pub path: Option<String>,
}

impl Progress {
    fn new(phase: Phase, total_files: Option<u64>, total_bytes: Option<u64>) -> Self {
        Progress {
            phase,
            bytes: 0,
            total_bytes,
            files: 0,
            total_files,
            path: None,
        }
    }
}

#[derive(Default)]
struct Shown {
    /// What was last worked on.
    shown: Option<Progress>,
    upload: Option<Progress>,
    download: Option<Progress>,
    /// While uploading, the size of each file still to reach the remote.
    unsent: BTreeMap<String, u64>,
    /// Bytes sent of each file on its way to the remote.
    partial: BTreeMap<String, u64>,
}

/// Where a client's sync stands, shared with whoever shows it.
#[derive(Default)]
pub(crate) struct Tracker(Mutex<Shown>);

impl Tracker {
    pub(crate) fn get(&self) -> Option<Progress> {
        self.0.lock().expect("progress lock").shown.clone()
    }

    fn with(&self, change: impl FnOnce(&mut Shown)) {
        change(&mut self.0.lock().expect("progress lock"));
    }

    /// Reading or writing `total_files` files of `total_bytes`.
    pub(crate) fn start(&self, phase: Phase, total_files: u64, total_bytes: u64) {
        let progress =
            (total_files > 0).then(|| Progress::new(phase, Some(total_files), Some(total_bytes)));
        self.with(|shown| {
            *shown = Shown {
                shown: progress,
                ..Shown::default()
            }
        });
    }

    /// Syncing with the remote, which `unsent`, each path's size, has yet to reach.
    pub(crate) fn start_sync(&self, unsent: BTreeMap<String, u64>) {
        let (files, bytes) = (unsent.len() as u64, unsent.values().sum());
        let upload = (files > 0).then(|| Progress::new(Phase::Uploading, Some(files), Some(bytes)));
        self.with(|shown| {
            *shown = Shown {
                shown: upload.clone(),
                upload,
                unsent,
                ..Shown::default()
            }
        });
    }

    /// Working on `path` now.
    pub(crate) fn at(&self, path: &str) {
        self.with(|shown| {
            if let Some(progress) = &mut shown.shown {
                progress.path = Some(path.to_string());
            }
        });
    }

    /// A file of `size` is read or written.
    pub(crate) fn file(&self, size: u64) {
        self.with(|shown| {
            if let Some(progress) = &mut shown.shown {
                progress.files += 1;
                progress.bytes += size;
                progress.path = None;
            }
        });
    }

    pub(crate) fn finish(&self) {
        self.with(|shown| *shown = Shown::default());
    }
}

impl sync::Progress for Tracker {
    fn wants_present(&self, direction: Direction) -> bool {
        direction == Direction::Out
    }

    fn present(&self, direction: Direction, path: &str) {
        if direction != Direction::Out {
            return;
        }
        self.with(|shown| {
            let folder = format!("{path}/");
            let sent: Vec<String> = (shown.unsent.range(path.to_string()..))
                .map(|(unsent, _)| unsent)
                .take_while(|unsent| {
                    path.is_empty() || *unsent == path || unsent.starts_with(&folder)
                })
                .cloned()
                .collect();
            let Some(upload) = &mut shown.upload else {
                return;
            };
            if sent.is_empty() {
                return;
            }
            for path in sent {
                let partial = shown.partial.remove(&path).unwrap_or(0);
                upload.files += 1;
                upload.bytes = upload.bytes.saturating_sub(partial);
                upload.bytes += shown.unsent.remove(&path).unwrap_or(0);
            }
            shown.shown = Some(upload.clone());
        });
    }

    fn copied(&self, direction: Direction, path: &str, bytes: u64) {
        self.with(|shown| match direction {
            Direction::Out => {
                let Some(upload) = &mut shown.upload else {
                    return;
                };
                let room = upload
                    .total_bytes
                    .unwrap_or(u64::MAX)
                    .saturating_sub(upload.bytes);
                let bytes = bytes.min(room);
                *shown.partial.entry(path.to_string()).or_default() += bytes;
                upload.bytes += bytes;
                shown.shown = Some(upload.clone());
            }
            Direction::In => {
                let download = (shown.download)
                    .get_or_insert_with(|| Progress::new(Phase::Downloading, None, None));
                download.bytes += bytes;
                shown.shown = Some(download.clone());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use archival_sync::sync::Progress as _;

    #[test]
    fn an_upload_counts_what_reached_the_remote_before_and_during_this_sync() {
        let tracker = Tracker::default();
        let unsent = [("art/1.wav", 10), ("art/2.wav", 20), ("notes.txt", 5)];
        tracker.start_sync(unsent.map(|(path, size)| (path.to_string(), size)).into());
        let shown = || tracker.get().unwrap();
        assert_eq!((shown().files, shown().bytes), (0, 0));
        assert_eq!(
            (shown().total_files, shown().total_bytes),
            (Some(3), Some(35))
        );

        tracker.present(Direction::Out, "art");
        assert_eq!((shown().files, shown().bytes), (2, 30));
        tracker.copied(Direction::Out, "notes.txt", 3);
        assert_eq!(shown().bytes, 33);
        tracker.present(Direction::Out, "notes.txt");
        tracker.present(Direction::Out, "");
        assert_eq!((shown().files, shown().bytes), (3, 35));
        assert_eq!(shown().phase, Phase::Uploading);
    }

    #[test]
    fn files_sent_side_by_side_each_count_once() {
        let tracker = Tracker::default();
        tracker.start_sync([("a.wav".to_string(), 10), ("b.wav".to_string(), 10)].into());
        let bytes = || tracker.get().unwrap().bytes;
        tracker.copied(Direction::Out, "a.wav", 4);
        tracker.copied(Direction::Out, "b.wav", 6);
        tracker.present(Direction::Out, "a.wav");
        assert_eq!(bytes(), 16);
        tracker.copied(Direction::Out, "b.wav", 4);
        tracker.present(Direction::Out, "b.wav");
        assert_eq!(bytes(), 20);
    }

    #[test]
    fn a_download_shows_once_content_comes_in() {
        let tracker = Tracker::default();
        tracker.start_sync(BTreeMap::new());
        assert_eq!(tracker.get(), None);
        tracker.copied(Direction::In, "take.wav", 100);
        let shown = tracker.get().unwrap();
        assert_eq!(
            (shown.phase, shown.bytes, shown.total_bytes),
            (Phase::Downloading, 100, None)
        );
        tracker.finish();
        assert_eq!(tracker.get(), None);
    }
}
