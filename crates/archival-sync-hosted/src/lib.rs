//! The hosted service: its control plane's API, device enrollment, and a folder's bucket prefix
//! as a store reached with short-lived credentials.

use archival_sync::{Hash, MaybeSend, RefName, Store};
use archival_sync_s3::{Locations, MemoryLocations, S3Config, S3Store};
use bytes::Bytes;
use serde::{de::DeserializeOwned, Deserialize};
#[cfg(not(target_arch = "wasm32"))]
use sha2::{Digest, Sha256};
use std::{
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use web_time::{SystemTime, UNIX_EPOCH};

pub use reqwest::Method;

#[cfg(all(feature = "listen", not(target_arch = "wasm32")))]
mod listen;
#[cfg(all(feature = "listen", not(target_arch = "wasm32")))]
pub use listen::{Heard, Stopped};

pub const DEFAULT_SERVICE: &str = "https://sync.archival.dev";

const RENEW_BEFORE_MS: u64 = 5 * 60 * 1000;

#[derive(Debug, thiserror::Error)]
#[error("hosted service: {0}")]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

fn unavailable(error: impl std::fmt::Display) -> Error {
    Error(error.to_string())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Supplies the token a request to the service is made with: a device's own, or a signed-in
/// member's session.
#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
pub trait Bearer: MaybeSend {
    async fn bearer(&self) -> Result<String>;
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl Bearer for String {
    async fn bearer(&self) -> Result<String> {
        Ok(self.clone())
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl<B: Bearer + ?Sized> Bearer for Arc<B> {
    async fn bearer(&self) -> Result<String> {
        (**self).bearer().await
    }
}

/// The control plane at an address.
#[derive(Clone)]
pub struct Service {
    base: String,
    http: reqwest::Client,
}

impl Service {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            http: reqwest::Client::new(),
        }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> reqwest::Result<reqwest::Response> {
        let mut request = self
            .http
            .request(method, format!("{}/api{path}", self.base));
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        request.send().await
    }

    /// Calls `/api<path>`, answering with the service's own message when it refuses.
    pub async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> Result<T> {
        self.answer(method, path, token, body)
            .await
            .map_err(|(_, error)| error)
    }

    /// As [`Service::call`], with how the call went wrong.
    async fn answer<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> std::result::Result<T, (Refused, Error)> {
        let response = match self.request(method, path, token, body).await {
            Ok(response) => response,
            Err(error) => {
                #[cfg(not(target_arch = "wasm32"))]
                let unreached = error.is_connect() || error.is_timeout();
                #[cfg(target_arch = "wasm32")]
                let unreached = error.is_request();
                let refused = if unreached {
                    Refused::Unreached
                } else {
                    Refused::Unreadable
                };
                return Err((refused, unavailable(error)));
            }
        };
        let status = response.status();
        if status.is_success() {
            let read = response.json().await;
            return read.map_err(|e| (Refused::Unreadable, unavailable(e)));
        }
        #[derive(Deserialize)]
        struct Refusal {
            error: String,
        }
        let error = match response.json::<Refusal>().await {
            Ok(refusal) => Error(refusal.error),
            Err(_) => unavailable(status),
        };
        Err((Refused::Status(status.as_u16()), error))
    }
}

enum Refused {
    /// The request never reached the service.
    Unreached,
    Status(u16),
    Unreadable,
}

/// What a device enrolls as: a machine syncs a folder, a viewer only reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Machine,
    Viewer,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Machine => "machine",
            Kind::Viewer => "viewer",
        }
    }
}

/// A device waiting for a signed-in member to approve it at `url`.
pub struct Enrollment {
    pub url: String,
    service: Service,
    secret: String,
    code: String,
    kind: Kind,
    name: String,
}

/// A folder as the hosted service lists it for a signed-in member.
#[derive(Clone, Debug, Deserialize)]
pub struct HostedFolder {
    pub id: String,
    pub name: String,
    pub status: String,
}

/// The folders the member holding `session_token` belongs to.
pub async fn folders(service: &str, session_token: &str) -> Result<Vec<HostedFolder>> {
    Service::new(service)
        .call(Method::GET, "/folders", Some(session_token), None)
        .await
}

/// The folder an approval puts a device in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A folder the approving member belongs to, by id.
    Existing(String),
    /// A new folder, owned by the approving member, under this name. Only a machine makes one.
    New(String),
}

#[derive(Debug, Deserialize)]
pub struct Enrolled {
    pub token: String,
    /// The device's id, which is also its machine id in the folder.
    pub device: String,
    /// The name of the member who approved the device, who its changes are authored by.
    pub user: String,
    pub folder: EnrolledFolder,
}

#[derive(Debug, Deserialize)]
pub struct EnrolledFolder {
    pub id: String,
    pub name: String,
}

impl Enrollment {
    /// Begin enrolling this device under the name members will see. A machine gives the name of
    /// the folder it syncs, which the member can approve it into as a new folder.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn begin(service: &str, kind: Kind, name: &str, folder: Option<&str>) -> Self {
        let service = Service::new(service);
        let secret = format!("{}{}", ulid::Ulid::generate(), ulid::Ulid::generate());
        let code: String = Sha256::digest(secret.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut url = format!(
            "{}/?enroll={code}&kind={}&name={}",
            service.base(),
            kind.as_str(),
            query_value(name)
        );
        if let Some(folder) = folder {
            url.push_str(&format!("&folder={}", query_value(folder)));
        }
        Self {
            url,
            service,
            secret,
            code,
            kind,
            name: name.to_string(),
        }
    }

    /// Approves this enrollment into `folder` as the member holding `session_token`, for a
    /// device its owner is signed in on.
    pub async fn approve(&self, session_token: &str, folder: &str) -> Result<()> {
        approve(
            &self.service,
            session_token,
            &self.code,
            &Target::Existing(folder.to_string()),
            self.kind,
            &self.name,
        )
        .await
    }

    /// The device's token once the enrollment is approved; `None` until then.
    pub async fn poll(&self) -> Result<Option<Enrolled>> {
        let body = serde_json::json!({ "secret": self.secret });
        let response = self
            .service
            .request(Method::POST, "/enroll/token", None, Some(body))
            .await
            .map_err(unavailable)?;
        match response.status().as_u16() {
            200 => Ok(Some(response.json().await.map_err(unavailable)?)),
            404 => Ok(None),
            status => Err(unavailable(format!("enrollment returned {status}"))),
        }
    }

    /// The location of the enrolled folder, for [`HostedStore::new`].
    pub fn location(&self, enrolled: &Enrolled) -> String {
        format!("hosted+{}/{}", self.service.base(), enrolled.folder.id)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn query_value(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Approves the device that shows `code` into a folder, as the member holding `session_token`.
pub async fn approve(
    service: &Service,
    session_token: &str,
    code: &str,
    target: &Target,
    kind: Kind,
    name: &str,
) -> Result<()> {
    let mut body = serde_json::json!({
        "code": code,
        "kind": kind.as_str(),
        "name": name,
    });
    match target {
        Target::Existing(folder) => body["folder"] = folder.as_str().into(),
        Target::New(named) => body["newFolder"] = named.as_str().into(),
    }
    service
        .call::<serde_json::Value>(
            Method::POST,
            "/enroll/approve",
            Some(session_token),
            Some(body),
        )
        .await
        .map(|_| ())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Minted {
    endpoint: String,
    region: String,
    bucket: String,
    prefix: String,
    access_key_id: String,
    secret_access_key: String,
    session_token: Option<String>,
    expires_at_ms: u64,
    #[serde(default)]
    owner: bool,
}

/// A folder's bucket prefix, with credentials minted for `bearer` and renewed before they
/// expire.
pub struct HostedStore<B> {
    service: Service,
    folder: String,
    bearer: B,
    current: Mutex<Option<(Arc<S3Store>, u64)>>,
    owner: AtomicBool,
    locations: Arc<dyn Locations>,
    removed: AtomicBool,
    unreached: AtomicBool,
}

impl<B: Bearer> HostedStore<B> {
    /// `location` is `<service address>/<folder id>`.
    pub fn new(location: &str, bearer: B) -> Result<Self> {
        let (service, folder) = location
            .rsplit_once('/')
            .filter(|(service, folder)| service.contains("://") && !folder.is_empty())
            .ok_or_else(|| Error(format!("no folder in {location}")))?;
        Ok(Self {
            service: Service::new(service),
            folder: folder.to_string(),
            bearer,
            current: Mutex::new(None),
            owner: AtomicBool::new(false),
            locations: Arc::new(MemoryLocations::default()),
            removed: AtomicBool::new(false),
            unreached: AtomicBool::new(false),
        })
    }

    pub async fn enable_packs(&self) -> archival_sync::Result<()> {
        self.store().await?.enable_packs().await
    }

    pub async fn packs(&self) -> archival_sync::Result<bool> {
        self.store().await?.packs().await
    }

    pub fn with_locations(mut self, locations: Arc<dyn Locations>) -> Self {
        self.locations = locations;
        self
    }

    /// Whether the service last refused credentials because the bearer no longer has access to
    /// the folder: a device that was revoked, or a member who left or was removed.
    pub fn removed(&self) -> bool {
        self.removed.load(Ordering::Relaxed)
    }

    /// Whether the bearer's member owns the folder.
    pub async fn owner(&self) -> archival_sync::Result<bool> {
        self.store().await?;
        Ok(self.owner.load(Ordering::Relaxed))
    }

    /// Whether the last request never reached the service or the bucket.
    pub fn offline(&self) -> bool {
        let current = self.current.lock().unwrap();
        self.unreached.load(Ordering::Relaxed)
            || current.as_ref().is_some_and(|(store, _)| store.offline())
    }

    #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
    async fn store(&self) -> archival_sync::Result<Arc<S3Store>> {
        let current = self.current.lock().unwrap().clone();
        if let Some((store, expires_at_ms)) = current {
            if now_ms() + RENEW_BEFORE_MS < expires_at_ms {
                return Ok(store);
            }
        }
        let failed =
            |error: Error| archival_sync::Error::Store(format!("hosted credentials: {}", error.0));
        let token = self.bearer.bearer().await.map_err(failed)?;
        let path = format!("/folders/{}/credentials", self.folder);
        let minted = self
            .service
            .answer::<Minted>(Method::POST, &path, Some(&token), None)
            .await;
        let gone = matches!(minted, Err((Refused::Status(401 | 404), _)));
        self.removed.store(gone, Ordering::Relaxed);
        let unreached = matches!(minted, Err((Refused::Unreached, _)));
        self.unreached.store(unreached, Ordering::Relaxed);
        let minted = minted.map_err(|(_, error)| failed(error))?;
        let store = Arc::new(
            S3Store::new(S3Config {
                endpoint: minted.endpoint,
                region: minted.region,
                bucket: minted.bucket,
                prefix: minted.prefix,
                access_key_id: minted.access_key_id,
                secret_access_key: minted.secret_access_key,
                session_token: minted.session_token,
            })?
            .with_locations(self.locations.clone()),
        );
        self.owner.store(minted.owner, Ordering::Relaxed);
        *self.current.lock().unwrap() = Some((store.clone(), minted.expires_at_ms));
        Ok(store)
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl<B: Bearer> Store for HostedStore<B> {
    async fn has(&self, hashes: &[Hash]) -> archival_sync::Result<Vec<bool>> {
        self.store().await?.has(hashes).await
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> archival_sync::Result<Bytes> {
        self.store().await?.get(hash, range).await
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> archival_sync::Result<()> {
        self.store().await?.put(hash, bytes).await
    }

    async fn refs(&self) -> archival_sync::Result<Vec<(RefName, Hash)>> {
        self.store().await?.refs().await
    }

    async fn cas_ref(
        &self,
        name: &RefName,
        old: Option<Hash>,
        new: Hash,
    ) -> archival_sync::Result<bool> {
        self.store().await?.cas_ref(name, old, new).await
    }

    async fn version(&self) -> archival_sync::Result<Option<String>> {
        self.store().await?.version().await
    }

    async fn delete(&self, hashes: &[Hash]) -> archival_sync::Result<()> {
        self.store().await?.delete(hashes).await
    }

    async fn has_children(&self, hashes: &[Hash]) -> archival_sync::Result<Vec<bool>> {
        self.store().await?.has_children(hashes).await
    }

    async fn put_node(
        &self,
        hash: Hash,
        bytes: Bytes,
        missing: Vec<(Hash, Bytes)>,
    ) -> archival_sync::Result<()> {
        self.store().await?.put_node(hash, bytes, missing).await
    }

    async fn get_child(
        &self,
        parent: Hash,
        hash: Hash,
        range: Option<Range<u64>>,
    ) -> archival_sync::Result<Bytes> {
        self.store().await?.get_child(parent, hash, range).await
    }

    async fn get_children(
        &self,
        parent: Hash,
        hashes: &[Hash],
    ) -> archival_sync::Result<Vec<Bytes>> {
        self.store().await?.get_children(parent, hashes).await
    }
}
