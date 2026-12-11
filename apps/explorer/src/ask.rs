//! Asks the running app about paths, over the pipe it listens on.

use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    sync::{mpsc, Mutex},
    time::{Duration, Instant},
};

/// How long the synced folders and the last answer are taken to still hold.
const ROOT_HOLDS: Duration = Duration::from_secs(5);
const ANSWER_HOLDS: Duration = Duration::from_millis(500);
/// How long Explorer waits for the app to answer, and how long it then leaves a stalled app be.
const ANSWER_WAIT: Duration = Duration::from_millis(250);
const STALL_HOLDS: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Asked {
    pipe: Option<BufReader<File>>,
    /// Set when the app did not answer in time; nothing is asked until then.
    stalled: Option<Instant>,
    /// The synced folders, each lowercased with a trailing separator.
    roots: Option<(Instant, Vec<String>)>,
    /// The last path asked about; Explorer asks every handler about a path in turn.
    last: Option<(Instant, String, Option<String>)>,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

impl Asked {
    /// Sends one line and reads the fields after `kind` in the answer.
    ///
    /// The pipe is read on a thread of its own, so an app that stops answering costs Explorer
    /// `ANSWER_WAIT` at most; that pipe is then given up, and its thread ends with the app.
    fn exchange(&mut self, kind: &str, line: &str) -> Option<String> {
        if self.stalled.is_some_and(|at| at.elapsed() < STALL_HOLDS) {
            return None;
        }
        self.stalled = None;
        let mut pipe = match self.pipe.take() {
            Some(pipe) => pipe,
            None => {
                let pipe = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(archival_sync_badges::pipe());
                BufReader::new(pipe.ok()?)
            }
        };
        let (sent, answered) = mpsc::channel();
        let line = line.to_string();
        std::thread::spawn(move || {
            let mut answer = String::new();
            let read = pipe
                .get_mut()
                .write_all(line.as_bytes())
                .and_then(|()| pipe.read_line(&mut answer));
            let _ = sent.send(read.is_ok_and(|read| read > 0).then_some((pipe, answer)));
        });
        let (pipe, answer) = match answered.recv_timeout(ANSWER_WAIT) {
            Ok(Some(answered)) => answered,
            Ok(None) => return None,
            Err(_) => {
                self.stalled = Some(Instant::now());
                return None;
            }
        };
        self.pipe = Some(pipe);
        let rest = answer.trim_end_matches('\n').strip_prefix(kind)?;
        if rest.is_empty() {
            return Some(String::new());
        }
        Some(rest.strip_prefix('\t')?.to_string())
    }

    fn roots(&mut self) -> Vec<String> {
        if let Some((at, roots)) = &self.roots {
            if at.elapsed() < ROOT_HOLDS {
                return roots.clone();
            }
        }
        let answer = self.exchange("roots", "roots\n").unwrap_or_default();
        let roots: Vec<String> = answer
            .split('\t')
            .filter(|root| !root.is_empty())
            .map(|root| format!("{}\\", root.to_lowercase().trim_end_matches('\\')))
            .collect();
        self.roots = Some((Instant::now(), roots.clone()));
        roots
    }

    fn status(&mut self, path: &str) -> Option<String> {
        if let Some((at, last, status)) = &self.last {
            if last == path && at.elapsed() < ANSWER_HOLDS {
                return status.clone();
            }
        }
        let lower = format!("{}\\", path.to_lowercase());
        if !self.roots().iter().any(|root| lower.starts_with(root)) {
            return None;
        }
        let answer = self.exchange("status", &format!("status\t{path}\n"));
        let status = answer
            .and_then(|answer| Some(answer.split_once('\t')?.0.to_string()))
            .filter(|status| status != archival_sync_badges::NONE);
        self.last = Some((Instant::now(), path.to_string(), status.clone()));
        status
    }
}

/// The status the app gives `path`, `None` when it has none or the app is not running.
pub fn status(path: &str) -> Option<String> {
    let mut asked = ASKED.lock().ok()?;
    asked.get_or_insert_with(Asked::default).status(path)
}
