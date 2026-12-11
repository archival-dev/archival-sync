#![cfg(unix)]

use archival_sync_badges::Server;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

#[tokio::test(flavor = "multi_thread")]
async fn an_extension_asks_for_statuses_and_watches_them_change() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("badges.sock");
    let shown: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let showing = shown.clone();
    let server = Server::new(
        |path| (path == Path::new("/sync/mix.bin")).then_some("synced"),
        move |path| showing.lock().unwrap().push(path.to_path_buf()),
    );
    server.set_roots(&[PathBuf::from("/sync"), PathBuf::from("/more")]);
    tokio::spawn(server.clone().serve(socket.clone()));

    let stream = loop {
        match UnixStream::connect(&socket).await {
            Ok(stream) => break stream,
            Err(_) => tokio::task::yield_now().await,
        }
    };
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let mut ask = async |line: &str| {
        write.write_all(line.as_bytes()).await.unwrap();
        lines.next_line().await.unwrap().unwrap()
    };

    assert_eq!(
        ask("status\t/sync/mix.bin\n").await,
        "status\tsynced\t/sync/mix.bin"
    );
    assert_eq!(ask("status\t/else\n").await, "status\tnone\t/else");
    assert_eq!(
        ask("show\t/sync/mix.bin\nroots\n").await,
        "roots\t/sync\t/more"
    );
    assert_eq!(*shown.lock().unwrap(), [PathBuf::from("/sync/mix.bin")]);
    assert_eq!(ask("watch\n").await, "roots\t/sync\t/more");

    server.changed(Path::new("/sync/mix.bin"), Some("syncing"));
    server.changed(Path::new("/sync/gone.bin"), None);
    server.set_roots(&[]);
    assert_eq!(ask("").await, "status\tsyncing\t/sync/mix.bin");
    assert_eq!(ask("").await, "status\tnone\t/sync/gone.bin");
    assert_eq!(ask("").await, "roots");
}
