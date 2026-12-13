//! A `Store` in an S3-compatible bucket: `<prefix>chunks/<hash>`, `<prefix>refs/<name>`, and
//! `<prefix>version`, rewritten after each ref is moved. Refs are swapped with conditional PUTs.

use archival_sync::{Error, Hash, RefName, Result, Store};
use bytes::Bytes;
use futures::{stream, StreamExt, TryStreamExt};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::{header, Method, Response, StatusCode, Url};
use sha2::{Digest, Sha256};
use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};
use web_time::{SystemTime, UNIX_EPOCH};

const CONCURRENT_REQUESTS: usize = 16;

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
}

fn unreached(error: &reqwest::Error) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return error.is_connect() || error.is_timeout();
    #[cfg(target_arch = "wasm32")]
    return error.is_request();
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
        })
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
        let mut extra = Vec::new();
        if let Some(range) = &range {
            if range.start >= range.end {
                return Ok(Bytes::new());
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
            status if status.is_success() => response
                .bytes()
                .await
                .map_err(|e| store_error("chunk body", e)),
            StatusCode::NOT_FOUND => Err(Error::NotFound(hash)),
            StatusCode::RANGE_NOT_SATISFIABLE => Ok(Bytes::new()),
            _ => Err(Self::fail("get", response).await),
        }
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> Result<()> {
        let extra = [(header::IF_NONE_MATCH, "*".to_string())];
        let response = self
            .send(Method::PUT, &self.chunk_key(&hash), &[], &extra, bytes)
            .await?;
        match response.status() {
            status if status.is_success() || status == StatusCode::PRECONDITION_FAILED => Ok(()),
            _ => Err(Self::fail("put", response).await),
        }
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

    async fn delete(&self, hashes: &[Hash]) -> Result<()> {
        stream::iter(hashes.iter().copied())
            .map(|hash| async move {
                let response = self
                    .send(Method::DELETE, &self.chunk_key(&hash), &[], &[], Bytes::new())
                    .await?;
                match response.status() {
                    status if status.is_success() || status == StatusCode::NOT_FOUND => Ok(()),
                    _ => Err(Self::fail("delete", response).await),
                }
            })
            .buffer_unordered(CONCURRENT_REQUESTS)
            .try_collect()
            .await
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
}
