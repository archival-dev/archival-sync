use archival_sync::{Error, Hash, Store};
use archival_sync_s3::{S3Config, S3Store};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    thread,
};

const INTERNAL_ERROR: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Error><Code>InternalError</Code><Message>We encountered an internal error. Please try again.</Message></Error>"#;

/// A bucket that answers its nth request with `answer(n)`, and how many it has had.
fn bucket(
    answer: impl Fn(usize) -> (u16, &'static str) + Send + 'static,
) -> (S3Store, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = Arc::new(AtomicUsize::new(0));
    let count = served.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                line.clear();
            }
            let (status, body) = answer(count.fetch_add(1, Ordering::SeqCst));
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let store = S3Store::new(S3Config {
        endpoint: format!("http://127.0.0.1:{port}"),
        region: "auto".into(),
        bucket: "bucket".into(),
        prefix: String::new(),
        access_key_id: "key".into(),
        secret_access_key: "secret".into(),
        session_token: None,
    })
    .unwrap();
    (store, served)
}

#[tokio::test]
async fn an_internal_error_is_retried() {
    let (store, served) = bucket(|n| {
        if n == 0 {
            (500, INTERNAL_ERROR)
        } else {
            (200, "chunk")
        }
    });
    let got = store.get(Hash::of(b"chunk"), None).await.unwrap();
    assert_eq!(&got[..], b"chunk");
    assert_eq!(served.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_lasting_internal_error_fails_after_five_tries() {
    let (store, served) = bucket(|_| (500, INTERNAL_ERROR));
    let failed = store.get(Hash::of(b"chunk"), None).await.unwrap_err();
    assert!(matches!(&failed, Error::Store(message) if message.contains("InternalError")));
    assert_eq!(served.load(Ordering::SeqCst), 5);
}

#[tokio::test]
async fn a_missing_chunk_is_not_retried() {
    let (store, served) = bucket(|_| (404, ""));
    let hash = Hash::of(b"chunk");
    assert!(matches!(store.get(hash, None).await, Err(Error::NotFound(h)) if h == hash));
    assert_eq!(served.load(Ordering::SeqCst), 1);
}
