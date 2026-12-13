//! One scenario suite, run with the remote as a store directory and as an S3 bucket.
//!
//! The S3 runs need `ARCHIVAL_SYNC_S3_ENDPOINT`, `ARCHIVAL_SYNC_S3_ACCESS_KEY` and
//! `ARCHIVAL_SYNC_S3_SECRET_KEY`; without them they pass without running.

use archival_sync::{CommitKind, Store};
use archival_sync_client::{init, Client, Deferred, Identity, Options, Outcome, Replaced};
use archival_sync_fs::FsStore;
use archival_sync_s3::{S3Config, S3Store};
use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;

trait Backend {
    type Remote: Store;
    fn open(&self) -> Self::Remote;
    /// Bytes held by the remote, where that is cheap to measure.
    fn stored_bytes(&self) -> Option<u64>;
}

struct FsBackend(TempDir);

impl Backend for FsBackend {
    type Remote = FsStore;
    fn open(&self) -> FsStore {
        FsStore::open(self.0.path()).unwrap()
    }
    fn stored_bytes(&self) -> Option<u64> {
        Some(dir_size(self.0.path()))
    }
}

struct S3Backend(S3Config);

impl S3Backend {
    async fn from_env() -> Option<S3Backend> {
        let config = S3Config {
            endpoint: env::var("ARCHIVAL_SYNC_S3_ENDPOINT").ok()?,
            region: env::var("ARCHIVAL_SYNC_S3_REGION").unwrap_or_else(|_| "us-east-1".into()),
            bucket: env::var("ARCHIVAL_SYNC_S3_BUCKET")
                .unwrap_or_else(|_| "archival-sync-test".into()),
            prefix: format!("test-{}/", ulid::Ulid::generate()),
            access_key_id: env::var("ARCHIVAL_SYNC_S3_ACCESS_KEY").ok()?,
            secret_access_key: env::var("ARCHIVAL_SYNC_S3_SECRET_KEY").ok()?,
            session_token: env::var("ARCHIVAL_SYNC_S3_SESSION_TOKEN").ok(),
        };
        if env::var("ARCHIVAL_SYNC_S3_CREATE_BUCKET").map_or(true, |v| v != "0") {
            S3Store::new(config.clone())
                .unwrap()
                .create_bucket()
                .await
                .unwrap();
        }
        Some(S3Backend(config))
    }
}

impl Backend for S3Backend {
    type Remote = S3Store;
    fn open(&self) -> S3Store {
        S3Store::new(self.0.clone()).unwrap()
    }
    fn stored_bytes(&self) -> Option<u64> {
        None
    }
}

struct Peer<R> {
    dir: TempDir,
    client: Client<R>,
}

impl<R: Store> Peer<R> {
    fn new<B: Backend<Remote = R>>(backend: &B, name: &str, session_idle: Duration) -> Peer<R> {
        let dir = tempfile::tempdir().unwrap();
        init(
            dir.path(),
            &Identity {
                machine: name.into(),
                user: format!("{name}-user"),
            },
        )
        .unwrap();
        let options = Options {
            settle: Duration::ZERO,
            session_idle,
        };
        let client = Client::open(dir.path(), backend.open(), options).unwrap();
        Peer { dir, client }
    }

    fn write(&self, path: &str, content: &[u8]) {
        let absolute = self.dir.path().join(path);
        fs::create_dir_all(absolute.parent().unwrap()).unwrap();
        fs::write(absolute, content).unwrap();
        std::thread::sleep(Duration::from_millis(5));
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        fs::read(self.dir.path().join(path)).ok()
    }

    async fn sync(&self) -> Vec<(String, Outcome)> {
        let summary = self.client.sync().await.unwrap();
        assert!(summary.conflicts.is_empty(), "{:?}", summary.conflicts);
        summary.applied
    }
}

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        mod fs_remote {
            $(
                #[tokio::test]
                async fn $name() {
                    super::$name(super::FsBackend(tempfile::tempdir().unwrap())).await;
                }
            )*
        }

        mod s3_remote {
            $(
                #[tokio::test]
                async fn $name() {
                    match super::S3Backend::from_env().await {
                        Some(backend) => super::$name(backend).await,
                        None => eprintln!("no S3 endpoint configured"),
                    }
                }
            )*
        }
    };
}

scenarios!(
    edits_and_deletes_reach_the_other_machine_as_deltas,
    concurrent_edits_later_wins_and_the_other_is_promotable,
    a_file_edited_in_the_open_session_is_left_alone,
    an_open_file_is_overwritten_only_after_it_closes,
    a_pin_holds_while_main_advances_and_return_converges,
    offline_commits_flush_on_reconnect,
    reset_creates_a_new_tip_and_both_machines_converge,
    two_machines_syncing_at_once_agree,
    a_purged_file_leaves_every_machine_and_the_remote,
);

fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn dir_size(path: &Path) -> u64 {
    fs::read_dir(path)
        .unwrap()
        .flatten()
        .map(|e| {
            if e.path().is_dir() {
                dir_size(&e.path())
            } else {
                e.metadata().unwrap().len()
            }
        })
        .sum()
}

const NO_IDLE: Duration = Duration::ZERO;

async fn edits_and_deletes_reach_the_other_machine_as_deltas<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);

    let mut mix = noise(1, 2_000_000);
    a.write("song/mix.wav", &mix);
    a.sync().await;
    assert_eq!(
        b.sync().await,
        [("song/mix.wav".to_string(), Outcome::Applied)]
    );
    assert_eq!(b.read("song/mix.wav").unwrap(), mix);

    let before = backend.stored_bytes();
    mix[1_000_000] ^= 0xff;
    a.write("song/mix.wav", &mix);
    a.sync().await;
    if let (Some(before), Some(after)) = (before, backend.stored_bytes()) {
        assert!(
            after - before < 600_000,
            "a one-byte edit uploaded {} bytes",
            after - before
        );
    }
    b.sync().await;
    assert_eq!(b.read("song/mix.wav").unwrap(), mix);

    fs::remove_file(a.dir.path().join("song/mix.wav")).unwrap();
    a.sync().await;
    b.sync().await;
    assert_eq!(b.read("song/mix.wav"), None);
    assert!(!b.dir.path().join("song").exists());
    assert!(a.sync().await.is_empty() && b.sync().await.is_empty());
}

async fn concurrent_edits_later_wins_and_the_other_is_promotable<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);
    a.write("f.bin", b"base");
    a.sync().await;
    b.sync().await;

    a.write("f.bin", b"from a");
    b.write("f.bin", b"from b");
    a.sync().await;
    assert!(b.client.sync().await.unwrap().replaced.is_empty());
    let lost = a.client.sync().await.unwrap().replaced;
    assert_eq!(a.read("f.bin").unwrap(), b"from b");
    assert_eq!(b.read("f.bin").unwrap(), b"from b");

    let graph = a.client.graph("f.bin").await.unwrap();
    let tips: Vec<_> = graph.nodes.iter().filter(|n| n.tip).collect();
    assert_eq!(tips.len(), 1);
    assert_eq!(tips[0].machine, "a");
    assert_eq!(graph.lanes, ["main", "a"]);
    let told = |replaced: &[Replaced]| -> Vec<_> {
        let each = replaced.iter();
        each.map(|r| (r.path.clone(), r.rev, r.user.clone(), r.kind))
            .collect()
    };
    assert_eq!(
        told(&lost),
        [(
            "f.bin".to_string(),
            tips[0].id,
            "b-user".to_string(),
            CommitKind::Edit
        )]
    );
    assert_eq!(a.client.replaced().unwrap(), lost);

    a.client.promote("f.bin", tips[0].id).await.unwrap();
    assert_eq!(a.client.replaced().unwrap(), []);
    let lost = b.client.sync().await.unwrap().replaced;
    assert_eq!(a.read("f.bin").unwrap(), b"from a");
    assert_eq!(b.read("f.bin").unwrap(), b"from a");
    let graph = b.client.graph("f.bin").await.unwrap();
    assert_eq!(graph.nodes[0].kind, CommitKind::Promote);
    assert!(graph.nodes.iter().all(|n| !n.tip));
    assert_eq!(
        told(&lost),
        [(
            "f.bin".to_string(),
            graph.nodes[1].id,
            "a-user".to_string(),
            CommitKind::Promote
        )]
    );
    b.client.dismiss_replaced("f.bin").unwrap();
    assert_eq!(b.client.replaced().unwrap(), []);

    b.write("f.bin", b"from b, on top");
    b.sync().await;
    assert!(a.client.sync().await.unwrap().replaced.is_empty());
    assert_eq!(a.read("f.bin").unwrap(), b"from b, on top");
}

async fn a_file_edited_in_the_open_session_is_left_alone<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", Duration::from_secs(3600));
    b.write("f", b"from b");
    b.sync().await;
    a.sync().await;
    a.write("f", b"from a, later");
    a.sync().await;

    assert_eq!(
        b.sync().await,
        [("f".to_string(), Outcome::Deferred(Deferred::ActiveSession))]
    );
    assert_eq!(b.read("f").unwrap(), b"from b");
}

async fn an_open_file_is_overwritten_only_after_it_closes<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);
    a.write("doc.psd", b"v1");
    a.sync().await;
    b.sync().await;

    let held = fs::File::open(b.dir.path().join("doc.psd")).unwrap();
    let mut holder = Command::new("sleep")
        .arg("60")
        .stdin(Stdio::from(held))
        .spawn()
        .unwrap();
    a.write("doc.psd", b"v2");
    a.sync().await;

    assert_eq!(
        b.sync().await,
        [("doc.psd".to_string(), Outcome::Deferred(Deferred::Open))]
    );
    assert_eq!(b.read("doc.psd").unwrap(), b"v1");

    holder.kill().unwrap();
    holder.wait().unwrap();
    assert_eq!(b.sync().await, [("doc.psd".to_string(), Outcome::Applied)]);
    assert_eq!(b.read("doc.psd").unwrap(), b"v2");
}

async fn a_pin_holds_while_main_advances_and_return_converges<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);
    a.write("f", b"v1");
    a.sync().await;
    a.write("f", b"v2");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.read("f").unwrap(), b"v2");

    let graph = b.client.graph("f").await.unwrap();
    let v1 = graph.nodes.last().unwrap().id;
    b.client.checkout("f", v1).await.unwrap();
    assert_eq!(b.read("f").unwrap(), b"v1");

    a.write("f", b"v3");
    a.sync().await;
    assert_eq!(
        b.sync().await,
        [("f".to_string(), Outcome::Deferred(Deferred::Pinned))]
    );
    assert_eq!(b.read("f").unwrap(), b"v1");

    b.write("f", b"tweaked v1");
    b.sync().await;
    a.sync().await;
    assert_eq!(a.read("f").unwrap(), b"v3");

    b.client.return_to_main("f").await.unwrap();
    assert_eq!(b.read("f").unwrap(), b"v3");
    assert!(b.client.pins().unwrap().is_empty());

    let graph = a.client.graph("f").await.unwrap();
    let detached: Vec<_> = graph.nodes.iter().filter(|n| n.detached).collect();
    assert_eq!(detached.len(), 1);
    assert!(detached[0].tip && detached[0].machine == "b");
    assert_eq!(graph.nodes[detached[0].parents[0] as usize].id, v1);
}

async fn offline_commits_flush_on_reconnect<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);
    a.write("f", b"one");
    assert!(a.client.capture().await.unwrap().is_some());
    a.write("f", b"two");
    a.write("g", b"other");
    assert!(a.client.capture().await.unwrap().is_some());
    assert!(a.client.capture().await.unwrap().is_none());
    assert!(backend.open().refs().await.unwrap().is_empty());

    a.sync().await;
    b.sync().await;
    assert_eq!(b.read("f").unwrap(), b"two");
    assert_eq!(b.read("g").unwrap(), b"other");
    assert_eq!(b.client.graph("f").await.unwrap().nodes.len(), 2);
}

async fn reset_creates_a_new_tip_and_both_machines_converge<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", Duration::from_secs(3600));
    let b = Peer::new(&backend, "b", NO_IDLE);
    for version in [&b"v1"[..], b"v2", b"v3"] {
        a.write("dir/f", version);
        a.sync().await;
    }
    b.sync().await;

    let v1 = a
        .client
        .graph("dir/f")
        .await
        .unwrap()
        .nodes
        .last()
        .unwrap()
        .id;
    a.client.reset("dir/f", v1).await.unwrap();
    assert_eq!(a.read("dir/f").unwrap(), b"v1");
    b.sync().await;
    assert_eq!(b.read("dir/f").unwrap(), b"v1");

    let graph = b.client.graph("dir/f").await.unwrap();
    assert_eq!(graph.nodes.len(), 4);
    assert!(graph.nodes[0].head && graph.nodes[0].kind == CommitKind::Reset);
    assert_eq!(graph.nodes[0].parents, [1, 3]);
    assert_eq!(a.client.graph("dir").await.unwrap().nodes.len(), 4);
}

async fn two_machines_syncing_at_once_agree<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);
    for round in 0..4u8 {
        a.write("shared", &[b'a', round]);
        a.write(&format!("a-{round}"), &[round]);
        b.write("shared", &[b'b', round]);
        b.write(&format!("b-{round}"), &[round]);
        let (from_a, from_b) = tokio::join!(a.client.sync(), b.client.sync());
        from_a.unwrap();
        from_b.unwrap();
    }
    for _ in 0..3 {
        a.sync().await;
        b.sync().await;
    }
    let refs = backend.open().refs().await.unwrap();
    assert_eq!(refs.len(), 3);
    assert_eq!(a.read("shared").unwrap(), [b'b', 3]);
    assert_eq!(b.read("shared").unwrap(), [b'b', 3]);
    for round in 0..4u8 {
        assert_eq!(a.read(&format!("b-{round}")).unwrap(), [round]);
        assert_eq!(b.read(&format!("a-{round}")).unwrap(), [round]);
    }
    assert!(a.sync().await.is_empty() && b.sync().await.is_empty());
}

async fn a_purged_file_leaves_every_machine_and_the_remote<B: Backend>(backend: B) {
    let a = Peer::new(&backend, "a", NO_IDLE);
    let b = Peer::new(&backend, "b", NO_IDLE);
    let secret = noise(7, 1_500_000);
    a.write("keys/secret.bin", &secret);
    a.write("notes.txt", b"hello");
    a.sync().await;
    b.sync().await;
    assert_eq!(b.read("keys/secret.bin").unwrap(), secret);
    let replica = |peer: &Peer<B::Remote>| dir_size(&peer.dir.path().join(".archival-sync/store"));
    let (remote_before, a_before, b_before) = (backend.stored_bytes(), replica(&a), replica(&b));

    a.client.purge("keys/secret.bin").await.unwrap();
    assert_eq!(a.read("keys/secret.bin"), None);
    b.sync().await;
    assert_eq!(b.read("keys/secret.bin"), None);
    assert_eq!(b.read("notes.txt").unwrap(), b"hello");

    if let (Some(before), Some(after)) = (remote_before, backend.stored_bytes()) {
        assert!(
            before > after + 1_000_000,
            "the remote kept {after} of {before} bytes"
        );
    }
    assert!(a_before > replica(&a) + 1_000_000);
    assert!(b_before > replica(&b) + 1_000_000);
    assert!(a.sync().await.is_empty() && b.sync().await.is_empty());
}
