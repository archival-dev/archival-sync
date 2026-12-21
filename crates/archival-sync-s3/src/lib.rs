//! A `Store` in an S3-compatible bucket: `<prefix>chunks/<hash>`, `<prefix>refs/<name>`, and
//! `<prefix>version`, rewritten after each ref is moved. Refs are swapped with conditional PUTs.
//!
//! In a bucket with a `<prefix>format` object, the data chunks a blob node lists are written
//! together as `<prefix>packs/<hash of the pack>`, and the node's `x-amz-meta-packs` says where
//! each is: runs of `<first child>:<pack>:<offset>`, or `sidecar` when the runs are in
//! `<prefix>runs/<node>`. A chunk no pack holds is at `<prefix>chunks/<hash>`: one written before
//! the bucket kept packs, or one that outlived the rest of its pack when that was deleted.

use archival_sync::{blob, Error, Hash, MaybeSend, RefName, Result, Store};
use bytes::Bytes;
use futures::{stream, StreamExt, TryStreamExt};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{header, Method, Response, StatusCode, Url};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use web_time::{SystemTime, UNIX_EPOCH};

const CONCURRENT_REQUESTS: usize = 16;
const CONCURRENT_PACK_READS: usize = 4;
const PACK_READ_BYTES: u64 = 16 << 20;
/// S3 allows 2 KB of object metadata.
const RUNS_HEADER_BYTES: usize = 1500;
const RUNS_HEADER: header::HeaderName = header::HeaderName::from_static("x-amz-meta-packs");
const SIDECAR: &str = "sidecar";
const ATTEMPTS: u32 = 5;
const FIRST_RETRY: Duration = Duration::from_millis(250);

/// Where a pack holds a data chunk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Location {
    pub pack: Hash,
    pub offset: u64,
    pub len: u64,
}

/// Where the bucket's packs hold the data chunks this machine has seen placed. A chunk is only
/// written again when it is not here, so what outlives the process saves uploads.
pub trait Locations: MaybeSend {
    /// Forget everything unless it was learned from the bucket with this epoch.
    fn epoch(&self, epoch: &str);
    fn get(&self, hash: &Hash) -> Option<Location>;
    fn put(&self, entries: &[(Hash, Location)]);
    fn remove(&self, hashes: &[Hash]);
}

#[derive(Default)]
pub struct MemoryLocations(Mutex<(String, HashMap<Hash, Location>)>);

impl Locations for MemoryLocations {
    fn epoch(&self, epoch: &str) {
        let mut state = self.0.lock().unwrap();
        if state.0 != epoch {
            *state = (epoch.to_string(), HashMap::new());
        }
    }

    fn get(&self, hash: &Hash) -> Option<Location> {
        self.0.lock().unwrap().1.get(hash).copied()
    }

    fn put(&self, entries: &[(Hash, Location)]) {
        self.0.lock().unwrap().1.extend(entries.iter().copied());
    }

    fn remove(&self, hashes: &[Hash]) {
        let mut state = self.0.lock().unwrap();
        for hash in hashes {
            state.1.remove(hash);
        }
    }
}

fn encode_runs(children: &[Location]) -> String {
    let mut runs = Vec::new();
    let mut end: Option<(Hash, u64)> = None;
    for (i, at) in children.iter().enumerate() {
        if end != Some((at.pack, at.offset)) {
            runs.push(format!("{i}:{}:{}", at.pack.to_hex(), at.offset));
        }
        end = Some((at.pack, at.offset + at.len));
    }
    runs.join(",")
}

fn decode_runs(runs: &str, children: &[(Hash, u64)]) -> Option<Vec<(Hash, Location)>> {
    let mut starts = HashMap::new();
    for run in runs.split(',').filter(|r| !r.is_empty()) {
        let mut parts = run.split(':');
        let first: usize = parts.next()?.parse().ok()?;
        let pack = Hash::from_hex(parts.next()?)?;
        let offset: u64 = parts.next()?.parse().ok()?;
        starts.insert(first, (pack, offset));
    }
    let mut out = Vec::new();
    let mut at: Option<(Hash, u64)> = None;
    for (i, (hash, len)) in children.iter().enumerate() {
        if let Some(start) = starts.get(&i) {
            at = Some(*start);
        }
        if let Some((pack, offset)) = at {
            out.push((
                *hash,
                Location {
                    pack,
                    offset,
                    len: *len,
                },
            ));
            at = Some((pack, offset + len));
        }
    }
    Some(out)
}

#[derive(Clone, Debug)]
pub struct S3Config {
    /// For example `https://<account>.r2.cloudflarestorage.com` or `http://localhost:9000`.
    pub endpoint: String,
    /// `auto` for R2.
    pub region: String,
    pub bucket: String,
    /// Prepended to every key; empty or ending in `/`.
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
}

pub struct S3Store {
    config: S3Config,
    http: reqwest::Client,
    endpoint: Url,
    offline: AtomicBool,
    locations: Arc<dyn Locations>,
    /// The bucket's epoch if it keeps packs, once read.
    packs: Mutex<Option<Option<String>>>,
}

fn unreached(error: &reqwest::Error) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return error.is_connect() || error.is_timeout();
    #[cfg(target_arch = "wasm32")]
    return error.is_request();
}

/// S3 and R2 ask clients to retry these.
fn transient(status: StatusCode) -> bool {
    matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504)
}

fn jittered(wait: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let half = wait / 2;
    half + Duration::from_nanos(u64::from(nanos) % half.as_nanos().max(1) as u64)
}

fn store_error(context: &str, error: impl std::fmt::Display) -> Error {
    Error::Store(format!("{context}: {error}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("hmac accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b'/' if !encode_slash => out.push('/'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// `(YYYYMMDD, YYYYMMDDTHHMMSSZ)` for seconds since the Unix epoch.
fn amz_date(secs: u64) -> (String, String) {
    let days = (secs / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let date = format!("{year:04}{month:02}{day:02}");
    let rest = secs % 86_400;
    let time = format!(
        "{date}T{:02}{:02}{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    );
    (date, time)
}

fn xml_values(xml: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        let value = after[..end]
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        out.push(value);
        rest = &after[end + close.len()..];
    }
    out
}

impl S3Store {
    pub fn new(config: S3Config) -> Result<Self> {
        let endpoint = Url::parse(&config.endpoint).map_err(|e| store_error("endpoint", e))?;
        if !config.prefix.is_empty() && !config.prefix.ends_with('/') {
            return Err(Error::Invalid("prefix must be empty or end in /".into()));
        }
        Ok(S3Store {
            config,
            http: reqwest::Client::new(),
            endpoint,
            offline: AtomicBool::new(false),
            locations: Arc::new(MemoryLocations::default()),
            packs: Mutex::new(None),
        })
    }

    pub fn prefix(&self) -> &str {
        &self.config.prefix
    }

    pub fn with_locations(mut self, locations: Arc<dyn Locations>) -> Self {
        self.locations = locations;
        self
    }

    fn format_key(&self) -> String {
        format!("{}format", self.config.prefix)
    }

    fn pack_key(&self, pack: &Hash) -> String {
        format!("{}packs/{}", self.config.prefix, pack.to_hex())
    }

    fn runs_key(&self, node: &Hash) -> String {
        format!("{}runs/{}", self.config.prefix, node.to_hex())
    }

    /// From now on, write data chunks to this bucket in packs. Every machine that syncs with it
    /// must read packs first.
    pub async fn enable_packs(&self) -> Result<()> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let epoch = Hash::of(format!("{nanos}{}", self.config.prefix).as_bytes()).to_hex();
        let extra = [(header::IF_NONE_MATCH, "*".to_string())];
        let body = Bytes::from(format!("packs {epoch}"));
        let response = self
            .send(Method::PUT, &self.format_key(), &[], &extra, body)
            .await?;
        *self.packs.lock().unwrap() = None;
        match response.status() {
            status if status.is_success() || status == StatusCode::PRECONDITION_FAILED => Ok(()),
            _ => Err(Self::fail("put format", response).await),
        }
    }

    /// Whether data chunks are written to this bucket in packs.
    pub async fn packs(&self) -> Result<bool> {
        if let Some(known) = self.packs.lock().unwrap().as_ref() {
            return Ok(known.is_some());
        }
        let response = self
            .send(Method::GET, &self.format_key(), &[], &[], Bytes::new())
            .await?;
        let epoch = match response.status() {
            status if status.is_success() => {
                let text = response
                    .text()
                    .await
                    .map_err(|e| store_error("format body", e))?;
                let epoch = text
                    .strip_prefix("packs ")
                    .ok_or_else(|| Error::Store(format!("unknown bucket format {text:?}")))?;
                Some(epoch.trim().to_string())
            }
            StatusCode::NOT_FOUND => None,
            _ => return Err(Self::fail("get format", response).await),
        };
        if let Some(epoch) = &epoch {
            self.locations.epoch(epoch);
        }
        let packs = epoch.is_some();
        *self.packs.lock().unwrap() = Some(epoch);
        Ok(packs)
    }

    /// Where the bucket holds the children of `node`, from what the node object carries.
    async fn learn(&self, node: Hash, body: &[u8], runs: &str) -> Result<HashMap<Hash, Location>> {
        let runs = if runs == SIDECAR {
            let response = self
                .send(Method::GET, &self.runs_key(&node), &[], &[], Bytes::new())
                .await?;
            if !response.status().is_success() {
                return Err(Self::fail("get runs", response).await);
            }
            response
                .text()
                .await
                .map_err(|e| store_error("runs body", e))?
        } else {
            runs.to_string()
        };
        self.packs().await?;
        let placed = decode_runs(&runs, &blob::children(body)?)
            .ok_or_else(|| Error::Store(format!("malformed runs of {node}")))?;
        self.locations.put(&placed);
        Ok(placed.into_iter().collect())
    }

    async fn learn_node(&self, node: Hash) -> Result<HashMap<Hash, Location>> {
        let (body, runs) = self.get_chunk(node, None).await?;
        match runs {
            Some(runs) => self.learn(node, &body, &runs).await,
            None => Ok(HashMap::new()),
        }
    }

    /// `range` of the chunk at `at`, or `None` if the pack is gone.
    async fn get_packed(&self, at: Location, range: Option<Range<u64>>) -> Result<Option<Bytes>> {
        let range = range.unwrap_or(0..at.len);
        let range = range.start.min(at.len)..range.end.min(at.len);
        if range.start >= range.end {
            return Ok(Some(Bytes::new()));
        }
        self.get_pack_range(at.pack, at.offset + range.start..at.offset + range.end)
            .await
    }

    async fn get_pack_range(&self, pack: Hash, range: Range<u64>) -> Result<Option<Bytes>> {
        let extra = [(
            header::RANGE,
            format!("bytes={}-{}", range.start, range.end - 1),
        )];
        let response = self
            .send(
                Method::GET,
                &self.pack_key(&pack),
                &[],
                &extra,
                Bytes::new(),
            )
            .await?;
        match response.status() {
            status if status.is_success() => Ok(Some(
                response
                    .bytes()
                    .await
                    .map_err(|e| store_error("pack body", e))?,
            )),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::fail("get pack", response).await),
        }
    }

    /// A loose chunk and, for a whole blob node, the runs it carries.
    async fn get_chunk(
        &self,
        hash: Hash,
        range: Option<Range<u64>>,
    ) -> Result<(Bytes, Option<String>)> {
        let mut extra = Vec::new();
        if let Some(range) = &range {
            if range.start >= range.end {
                return Ok((Bytes::new(), None));
            }
            extra.push((
                header::RANGE,
                format!("bytes={}-{}", range.start, range.end - 1),
            ));
        }
        let response = self
            .send(
                Method::GET,
                &self.chunk_key(&hash),
                &[],
                &extra,
                Bytes::new(),
            )
            .await?;
        match response.status() {
            status if status.is_success() => {
                let runs = response
                    .headers()
                    .get(RUNS_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                let body = response
                    .bytes()
                    .await
                    .map_err(|e| store_error("chunk body", e))?;
                Ok((body, runs))
            }
            StatusCode::NOT_FOUND => Err(Error::NotFound(hash)),
            StatusCode::RANGE_NOT_SATISFIABLE => Ok((Bytes::new(), None)),
            _ => Err(Self::fail("get", response).await),
        }
    }

    /// Whether a loose chunk exists and, if it does, the runs it carries.
    async fn head_runs(&self, hash: Hash) -> Result<Option<Option<String>>> {
        let response = self
            .send(Method::HEAD, &self.chunk_key(&hash), &[], &[], Bytes::new())
            .await?;
        match response.status() {
            status if status.is_success() => Ok(Some(
                response
                    .headers()
                    .get(RUNS_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string),
            )),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::fail("head", response).await),
        }
    }

    async fn pack_len(&self, pack: Hash) -> Result<Option<u64>> {
        let response = self
            .send(Method::HEAD, &self.pack_key(&pack), &[], &[], Bytes::new())
            .await?;
        match response.status() {
            status if status.is_success() => response
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .map(Some)
                .ok_or_else(|| Error::Store("pack has no length".into())),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::fail("head pack", response).await),
        }
    }

    async fn delete_object(&self, key: &str) -> Result<()> {
        let response = self
            .send(Method::DELETE, key, &[], &[], Bytes::new())
            .await?;
        match response.status() {
            status if status.is_success() || status == StatusCode::NOT_FOUND => Ok(()),
            _ => Err(Self::fail("delete", response).await),
        }
    }

    /// Delete `pack` if it holds a doomed chunk, first putting the chunks it holds that are not
    /// doomed at `chunks/<hash>`. `held` is what the deleted nodes place in it, by offset; a pack
    /// they do not account for in full is left alone.
    async fn delete_from_pack(
        &self,
        pack: Hash,
        held: HashMap<u64, (Hash, u64)>,
        doomed: &HashSet<Hash>,
    ) -> Result<()> {
        if !held.values().any(|(hash, _)| doomed.contains(hash)) {
            return Ok(());
        }
        let Some(len) = self.pack_len(pack).await? else {
            return Ok(());
        };
        let mut members: Vec<(u64, Hash, u64)> =
            held.into_iter().map(|(o, (h, l))| (o, h, l)).collect();
        members.sort();
        let mut end = 0;
        for (offset, _, len) in &members {
            if *offset != end {
                return Ok(());
            }
            end += len;
        }
        if end != len {
            return Ok(());
        }
        for (offset, hash, len) in &members {
            if doomed.contains(hash) || *len == 0 {
                continue;
            }
            let bytes = self
                .get_pack_range(pack, *offset..offset + len)
                .await?
                .ok_or(Error::NotFound(*hash))?;
            if Hash::of(&bytes) != *hash {
                return Err(Error::Corrupt(*hash));
            }
            self.put(*hash, bytes).await?;
        }
        self.delete_object(&self.pack_key(&pack)).await?;
        let hashes: Vec<Hash> = members.into_iter().map(|(_, hash, _)| hash).collect();
        self.locations.remove(&hashes);
        Ok(())
    }

    async fn put_object(
        &self,
        context: &str,
        key: &str,
        extra: &[(header::HeaderName, String)],
        body: Bytes,
    ) -> Result<()> {
        let response = self.send(Method::PUT, key, &[], extra, body).await?;
        match response.status() {
            status if status.is_success() || status == StatusCode::PRECONDITION_FAILED => Ok(()),
            _ => Err(Self::fail(context, response).await),
        }
    }

    /// Whether the last request never reached the bucket.
    pub fn offline(&self) -> bool {
        self.offline.load(Ordering::Relaxed)
    }

    fn chunk_key(&self, hash: &Hash) -> String {
        format!("{}chunks/{}", self.config.prefix, hash.to_hex())
    }

    fn version_key(&self) -> String {
        format!("{}version", self.config.prefix)
    }

    async fn send(
        &self,
        method: Method,
        key: &str,
        query: &[(&str, &str)],
        extra: &[(header::HeaderName, String)],
        body: Bytes,
    ) -> Result<Response> {
        let mut wait = FIRST_RETRY;
        for _ in 1..ATTEMPTS {
            let response = self
                .send_once(method.clone(), key, query, extra, body.clone())
                .await?;
            if !transient(response.status()) {
                return Ok(response);
            }
            futures_timer::Delay::new(jittered(wait)).await;
            wait *= 2;
        }
        self.send_once(method, key, query, extra, body).await
    }

    async fn send_once(
        &self,
        method: Method,
        key: &str,
        query: &[(&str, &str)],
        extra: &[(header::HeaderName, String)],
        body: Bytes,
    ) -> Result<Response> {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (date, timestamp) = amz_date(secs);
        let payload_hash = hex(&Sha256::digest(&body));

        let host = match self.endpoint.port() {
            Some(port) => format!("{}:{port}", self.endpoint.host_str().unwrap_or_default()),
            None => self.endpoint.host_str().unwrap_or_default().to_string(),
        };
        let base = self.endpoint.path().trim_end_matches('/');
        let mut path = format!("{base}/{}", uri_encode(&self.config.bucket, true));
        if !key.is_empty() {
            path = format!("{path}/{}", uri_encode(key, false));
        }
        let mut pairs: Vec<String> = query
            .iter()
            .map(|(k, v)| format!("{}={}", uri_encode(k, true), uri_encode(v, true)))
            .collect();
        pairs.sort();
        let canonical_query = pairs.join("&");

        let mut signed = vec![
            ("host", host.clone()),
            ("x-amz-content-sha256", payload_hash.clone()),
            ("x-amz-date", timestamp.clone()),
        ];
        if let Some(token) = &self.config.session_token {
            signed.push(("x-amz-security-token", token.clone()));
        }
        for (name, value) in extra {
            if name.as_str().starts_with("x-amz-") {
                signed.push((name.as_str(), value.clone()));
            }
        }
        signed.sort();
        let canonical_headers: String = signed.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
        let signed_names = signed.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(";");
        let canonical_request =
            format!("{method}\n{path}\n{canonical_query}\n{canonical_headers}\n{signed_names}\n{payload_hash}");

        let scope = format!("{date}/{}/s3/aws4_request", self.config.region);
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{timestamp}\n{scope}\n{}",
            hex(&Sha256::digest(canonical_request.as_bytes()))
        );
        let mut key_bytes = hmac(
            format!("AWS4{}", self.config.secret_access_key).as_bytes(),
            date.as_bytes(),
        );
        for part in [self.config.region.as_str(), "s3", "aws4_request"] {
            key_bytes = hmac(&key_bytes, part.as_bytes());
        }
        let signature = hex(&hmac(&key_bytes, to_sign.as_bytes()));
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_names}, Signature={signature}",
            self.config.access_key_id
        );

        let mut url = format!("{}://{host}{path}", self.endpoint.scheme());
        if !canonical_query.is_empty() {
            url = format!("{url}?{canonical_query}");
        }
        let mut request = self
            .http
            .request(method, url)
            .header(header::AUTHORIZATION, authorization)
            .header("x-amz-content-sha256", payload_hash)
            .header("x-amz-date", timestamp);
        if let Some(token) = &self.config.session_token {
            request = request.header("x-amz-security-token", token);
        }
        for (name, value) in extra {
            request = request.header(name, value);
        }
        let sent = request.body(body).send().await;
        let offline = sent.as_ref().is_err_and(unreached);
        self.offline.store(offline, Ordering::Relaxed);
        sent.map_err(|e| store_error("request", e))
    }

    async fn fail(context: &str, response: Response) -> Error {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        Error::Store(format!(
            "{context}: {status} {}",
            body.chars().take(300).collect::<String>()
        ))
    }

    /// Create the bucket if it does not exist.
    pub async fn create_bucket(&self) -> Result<()> {
        let response = self.send(Method::PUT, "", &[], &[], Bytes::new()).await?;
        match response.status() {
            status if status.is_success() || status == StatusCode::CONFLICT => Ok(()),
            _ => Err(Self::fail("create bucket", response).await),
        }
    }

    async fn head(&self, hash: Hash) -> Result<bool> {
        let response = self
            .send(Method::HEAD, &self.chunk_key(&hash), &[], &[], Bytes::new())
            .await?;
        match response.status() {
            status if status.is_success() => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            _ => Err(Self::fail("head", response).await),
        }
    }

    /// A ref's value and the ETag of the object holding it.
    async fn read_ref(&self, key: &str) -> Result<Option<(Hash, String)>> {
        let response = self.send(Method::GET, key, &[], &[], Bytes::new()).await?;
        match response.status() {
            status if status.is_success() => {
                let etag = response
                    .headers()
                    .get(header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
                    .ok_or_else(|| Error::Store("ref has no ETag".into()))?;
                let text = response
                    .text()
                    .await
                    .map_err(|e| store_error("ref body", e))?;
                let hash = Hash::from_hex(text.trim())
                    .ok_or_else(|| Error::Store(format!("malformed ref {key}")))?;
                Ok(Some((hash, etag)))
            }
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::fail("get ref", response).await),
        }
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>> {
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(token) = &token {
                query.push(("continuation-token", token));
            }
            let response = self
                .send(Method::GET, "", &query, &[], Bytes::new())
                .await?;
            if !response.status().is_success() {
                return Err(Self::fail("list", response).await);
            }
            let xml = response
                .text()
                .await
                .map_err(|e| store_error("list body", e))?;
            keys.extend(xml_values(&xml, "Key"));
            token = xml_values(&xml, "NextContinuationToken").pop();
            if token.is_none() {
                return Ok(keys);
            }
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl Store for S3Store {
    async fn has(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        stream::iter(hashes.iter().copied())
            .map(|hash| self.head(hash))
            .buffered(CONCURRENT_REQUESTS)
            .try_collect()
            .await
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> Result<Bytes> {
        let whole = range.is_none();
        let (body, runs) = self.get_chunk(hash, range).await?;
        if let Some(runs) = runs.filter(|_| whole) {
            self.learn(hash, &body, &runs).await?;
        }
        Ok(body)
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> Result<()> {
        let extra = [(header::IF_NONE_MATCH, "*".to_string())];
        self.put_object("put", &self.chunk_key(&hash), &extra, bytes)
            .await
    }

    async fn delete(&self, hashes: &[Hash]) -> Result<()> {
        let doomed: HashSet<Hash> = hashes.iter().copied().collect();
        let loose: Vec<(Hash, Option<String>)> = stream::iter(hashes.iter().copied())
            .map(|hash| async move {
                Ok::<_, Error>(self.head_runs(hash).await?.map(|runs| (hash, runs)))
            })
            .buffered(CONCURRENT_REQUESTS)
            .try_filter_map(|found| async move { Ok(found) })
            .try_collect()
            .await?;

        let mut packs: HashMap<Hash, HashMap<u64, (Hash, u64)>> = HashMap::new();
        for (node, runs) in &loose {
            let Some(runs) = runs else { continue };
            let (body, _) = self.get_chunk(*node, None).await?;
            for (child, at) in self.learn(*node, &body, runs).await? {
                packs
                    .entry(at.pack)
                    .or_default()
                    .insert(at.offset, (child, at.len));
            }
        }
        let doomed = &doomed;
        stream::iter(packs)
            .map(|(pack, held)| self.delete_from_pack(pack, held, doomed))
            .buffer_unordered(CONCURRENT_REQUESTS)
            .try_collect::<()>()
            .await?;

        stream::iter(loose)
            .map(|(hash, runs)| async move {
                if runs.as_deref() == Some(SIDECAR) {
                    self.delete_object(&self.runs_key(&hash)).await?;
                }
                self.delete_object(&self.chunk_key(&hash)).await
            })
            .buffer_unordered(CONCURRENT_REQUESTS)
            .try_collect::<()>()
            .await?;
        self.locations.remove(hashes);
        Ok(())
    }

    async fn has_children(&self, hashes: &[Hash]) -> Result<Vec<bool>> {
        if !self.packs().await? {
            return self.has(hashes).await;
        }
        Ok(hashes
            .iter()
            .map(|hash| self.locations.get(hash).is_some())
            .collect())
    }

    async fn put_node(&self, hash: Hash, bytes: Bytes, missing: Vec<(Hash, Bytes)>) -> Result<()> {
        if !self.packs().await? {
            stream::iter(missing)
                .map(|(child, chunk)| self.put(child, chunk))
                .buffer_unordered(CONCURRENT_REQUESTS)
                .try_collect::<()>()
                .await?;
            return self.put(hash, bytes).await;
        }
        let mut body = Vec::new();
        let mut offsets = HashMap::new();
        for (child, chunk) in &missing {
            offsets.entry(*child).or_insert_with(|| {
                let offset = body.len() as u64;
                body.extend_from_slice(chunk);
                offset
            });
        }
        let pack = Hash::of(&body);
        let unconditional = [(header::IF_NONE_MATCH, "*".to_string())];
        if !body.is_empty() {
            self.put_object(
                "put pack",
                &self.pack_key(&pack),
                &unconditional,
                body.into(),
            )
            .await?;
        }
        let mut placed = Vec::new();
        for (child, len) in blob::children(&bytes)? {
            let at = match offsets.get(&child) {
                Some(offset) => Location {
                    pack,
                    offset: *offset,
                    len,
                },
                None => self
                    .locations
                    .get(&child)
                    .ok_or_else(|| Error::Store(format!("no pack holds {child}")))?,
            };
            placed.push((child, at));
        }
        let reused: HashSet<Hash> = placed
            .iter()
            .map(|(_, at)| at.pack)
            .filter(|p| *p != pack)
            .collect();
        for reused in reused {
            if self.pack_len(reused).await?.is_none() {
                let gone: Vec<Hash> = placed
                    .iter()
                    .filter(|(_, at)| at.pack == reused)
                    .map(|(child, _)| *child)
                    .collect();
                self.locations.remove(&gone);
                return Err(Error::Store(format!("pack {reused} was deleted")));
            }
        }
        let locations: Vec<Location> = placed.iter().map(|(_, at)| *at).collect();
        let mut runs = encode_runs(&locations);
        if runs.len() > RUNS_HEADER_BYTES {
            self.put_object("put runs", &self.runs_key(&hash), &[], runs.into())
                .await?;
            runs = SIDECAR.to_string();
        }
        let extra = [
            (header::IF_NONE_MATCH, "*".to_string()),
            (RUNS_HEADER, runs),
        ];
        self.put_object("put", &self.chunk_key(&hash), &extra, bytes)
            .await?;
        self.locations.put(&placed);
        Ok(())
    }

    async fn get_child(
        &self,
        parent: Hash,
        hash: Hash,
        range: Option<Range<u64>>,
    ) -> Result<Bytes> {
        let mut at = self.locations.get(&hash);
        let mut learned = false;
        loop {
            if let Some(at) = at {
                if let Some(bytes) = self.get_packed(at, range.clone()).await? {
                    return Ok(bytes);
                }
            }
            if learned {
                return Ok(self.get_chunk(hash, range).await?.0);
            }
            at = self.learn_node(parent).await?.get(&hash).copied();
            learned = true;
        }
    }

    async fn get_children(&self, parent: Hash, hashes: &[Hash]) -> Result<Vec<Bytes>> {
        let mut at: Vec<Option<Location>> = hashes.iter().map(|h| self.locations.get(h)).collect();
        if at.iter().any(Option::is_none) {
            let learned = self.learn_node(parent).await?;
            at = hashes.iter().map(|h| learned.get(h).copied()).collect();
        }
        let mut order: Vec<(usize, Location)> = at
            .iter()
            .enumerate()
            .filter_map(|(i, at)| at.map(|at| (i, at)))
            .collect();
        order.sort_by_key(|(_, at)| (at.pack, at.offset));
        let mut reads: Vec<(Hash, Range<u64>, Vec<(usize, Location)>)> = Vec::new();
        for (i, at) in order {
            match reads.last_mut() {
                Some((pack, range, members))
                    if *pack == at.pack
                        && range.end == at.offset
                        && range.end - range.start < PACK_READ_BYTES =>
                {
                    range.end += at.len;
                    members.push((i, at));
                }
                _ => reads.push((at.pack, at.offset..at.offset + at.len, vec![(i, at)])),
            }
        }
        let mut out: Vec<Option<Bytes>> = vec![None; hashes.len()];
        let mut fetched = stream::iter(reads)
            .map(|(pack, range, members)| async move {
                let start = range.start;
                let bytes = if range.is_empty() {
                    Some(Bytes::new())
                } else {
                    self.get_pack_range(pack, range).await?
                };
                Ok::<_, Error>((bytes, start, members))
            })
            .buffer_unordered(CONCURRENT_PACK_READS);
        while let Some((bytes, start, members)) = fetched.try_next().await? {
            let Some(bytes) = bytes else { continue };
            for (i, at) in members {
                let from = (at.offset - start) as usize;
                if let Some(chunk) = bytes.get(from..from + at.len as usize) {
                    out[i] = Some(bytes.slice_ref(chunk));
                }
            }
        }
        drop(fetched);
        let rest: Vec<usize> = (0..hashes.len()).filter(|i| out[*i].is_none()).collect();
        let lacking: Vec<Hash> = rest.iter().map(|i| hashes[*i]).collect();
        let loose: Vec<Bytes> = stream::iter(lacking)
            .map(|hash| self.get_child(parent, hash, None))
            .buffered(CONCURRENT_REQUESTS)
            .try_collect()
            .await?;
        for (i, bytes) in rest.into_iter().zip(loose) {
            out[i] = Some(bytes);
        }
        Ok(out.into_iter().flatten().collect())
    }

    async fn refs(&self) -> Result<Vec<(RefName, Hash)>> {
        let prefix = format!("{}refs/", self.config.prefix);
        let keys = self.list(&prefix).await?;
        let mut refs: Vec<(RefName, Hash)> =
            stream::iter(keys)
                .map(|key| {
                    let name = RefName(key[prefix.len()..].to_string());
                    async move {
                        Ok::<_, Error>(self.read_ref(&key).await?.map(|(hash, _)| (name, hash)))
                    }
                })
                .buffered(CONCURRENT_REQUESTS)
                .try_filter_map(|found| async move { Ok(found) })
                .try_collect()
                .await?;
        refs.sort();
        Ok(refs)
    }

    async fn cas_ref(&self, name: &RefName, old: Option<Hash>, new: Hash) -> Result<bool> {
        let key = format!(
            "{}refs/{}",
            self.config.prefix,
            name.parts()?.collect::<Vec<_>>().join("/")
        );
        let condition = match (old, self.read_ref(&key).await?) {
            (None, None) => (header::IF_NONE_MATCH, "*".to_string()),
            (Some(old), Some((current, etag))) if old == current => (header::IF_MATCH, etag),
            _ => return Ok(false),
        };
        let response = self
            .send(
                Method::PUT,
                &key,
                &[],
                &[condition],
                Bytes::from(new.to_hex()),
            )
            .await?;
        match response.status() {
            status if status.is_success() => {
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos());
                let body = Bytes::from(format!("{} {nanos}", new.to_hex()));
                // Readers still sync in full every few minutes, so a version left unchanged only
                // delays them.
                let _ = self
                    .send(Method::PUT, &self.version_key(), &[], &[], body)
                    .await;
                Ok(true)
            }
            StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT => Ok(false),
            _ => Err(Self::fail("put ref", response).await),
        }
    }

    async fn version(&self) -> Result<Option<String>> {
        let response = self
            .send(Method::HEAD, &self.version_key(), &[], &[], Bytes::new())
            .await?;
        match response.status() {
            status if status.is_success() => Ok(response
                .headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)),
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(Self::fail("head version", response).await),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(amz_date(0), ("19700101".into(), "19700101T000000Z".into()));
        assert_eq!(
            amz_date(1_369_353_600),
            ("20130524".into(), "20130524T000000Z".into())
        );
        assert_eq!(
            amz_date(1_709_210_096),
            ("20240229".into(), "20240229T123456Z".into())
        );
        assert_eq!(
            amz_date(4_102_444_799),
            ("20991231".into(), "20991231T235959Z".into())
        );
    }

    #[test]
    fn encoding_and_xml() {
        assert_eq!(uri_encode("a b/c~d", false), "a%20b/c~d");
        assert_eq!(uri_encode("a/b=c", true), "a%2Fb%3Dc");
        let xml = "<R><Contents><Key>p/refs/main</Key></Contents><Contents><Key>p/refs/machines/a&amp;b</Key></Contents><IsTruncated>false</IsTruncated></R>";
        assert_eq!(
            xml_values(xml, "Key"),
            ["p/refs/main", "p/refs/machines/a&b"]
        );
        assert!(xml_values(xml, "NextContinuationToken").is_empty());
    }

    #[test]
    fn runs_roundtrip() {
        let (a, b) = (Hash::of(b"a"), Hash::of(b"b"));
        let at = |pack, offset, len| Location { pack, offset, len };
        let placed = [
            at(a, 0, 10),
            at(a, 10, 5),
            at(b, 7, 3),
            at(a, 15, 1),
            at(a, 40, 2),
        ];
        let runs = encode_runs(&placed);
        assert_eq!(runs.split(',').count(), 4);
        let children: Vec<(Hash, u64)> = placed
            .iter()
            .enumerate()
            .map(|(i, at)| (Hash::of(&[i as u8]), at.len))
            .collect();
        let decoded = decode_runs(&runs, &children).unwrap();
        assert_eq!(
            decoded.iter().map(|(_, at)| *at).collect::<Vec<_>>(),
            placed
        );
        assert!(decode_runs("", &children).unwrap().is_empty());
        assert!(decode_runs("0:zz:1", &children).is_none());
    }
}
