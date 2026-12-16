#[cfg(feature = "cloud")]
use crate::hosted::HostedStore;
use crate::{Error, Result};
use archival_sync::{Hash, RefName, Store};
use archival_sync_fs::FsStore;
use archival_sync_s3::{Locations, S3Config, S3Store};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::{env, ops::Range, path::Path, sync::Arc};

/// What an `s3://` location needs besides its bucket and prefix.
#[derive(Clone, Serialize, Deserialize)]
pub struct S3Access {
    /// Defaults to AWS S3 in `region`.
    pub endpoint: Option<String>,
    pub region: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
}

/// Supplies what a location needs to be opened.
pub trait Credentials {
    fn s3(&self) -> Result<S3Access>;
    /// The token this device was enrolled with, for a `hosted+http(s)://` location.
    #[cfg(feature = "cloud")]
    fn device_token(&self) -> Result<String> {
        Err(Error::Invalid("this device is not enrolled".into()))
    }
}

/// Credentials from the environment (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, and optionally
/// `AWS_ENDPOINT_URL`, `AWS_REGION`, `AWS_SESSION_TOKEN`), or else the ones stored in the folder.
pub struct LocalCredentials<'a>(pub &'a Path);

fn required(name: &str) -> Result<String> {
    env::var(name).map_err(|_| Error::Invalid(format!("{name} is not set")))
}

impl Credentials for LocalCredentials<'_> {
    fn s3(&self) -> Result<S3Access> {
        if env::var_os("AWS_ACCESS_KEY_ID").is_none() {
            if let Some(stored) = crate::s3_access(self.0)? {
                return Ok(stored);
            }
        }
        Ok(S3Access {
            endpoint: env::var("AWS_ENDPOINT_URL").ok(),
            region: env::var("AWS_REGION").unwrap_or_else(|_| "us-east-1".into()),
            access_key_id: required("AWS_ACCESS_KEY_ID")?,
            secret_access_key: required("AWS_SECRET_ACCESS_KEY")?,
            session_token: env::var("AWS_SESSION_TOKEN").ok(),
        })
    }

    #[cfg(feature = "cloud")]
    fn device_token(&self) -> Result<String> {
        crate::device_token(self.0)?
            .ok_or_else(|| Error::Invalid("this folder is not enrolled".into()))
    }
}

/// A remote named by a location: a store directory path, `s3://bucket/prefix`, or, with the
/// `cloud` feature, `hosted+http(s)://service/folder` on the hosted service.
pub enum Remote {
    Fs(FsStore),
    S3(Box<S3Store>),
    #[cfg(feature = "cloud")]
    Hosted(Box<HostedStore<String>>),
}

impl Remote {
    /// Whether the hosted service last answered that this device lost access to the folder.
    pub fn removed(&self) -> bool {
        match self {
            #[cfg(feature = "cloud")]
            Remote::Hosted(store) => store.removed(),
            _ => false,
        }
    }

    /// Whether the last request never reached the remote: this machine is offline, or the
    /// remote is.
    pub fn offline(&self) -> bool {
        match self {
            Remote::Fs(_) => false,
            Remote::S3(store) => store.offline(),
            #[cfg(feature = "cloud")]
            Remote::Hosted(store) => store.offline(),
        }
    }

    /// Keep what the remote's packs hold in `locations`.
    pub fn with_locations(self, locations: Arc<dyn Locations>) -> Remote {
        match self {
            Remote::Fs(store) => Remote::Fs(store),
            Remote::S3(store) => Remote::S3(Box::new(store.with_locations(locations))),
            #[cfg(feature = "cloud")]
            Remote::Hosted(store) => Remote::Hosted(Box::new(store.with_locations(locations))),
        }
    }

    /// Have a remote nothing has synced with yet keep data chunks in packs. One that holds refs
    /// stays as it is: a machine already syncing with it may not read packs.
    pub async fn pack_if_new(&self) -> archival_sync::Result<()> {
        let packed = match self {
            Remote::Fs(_) => return Ok(()),
            Remote::S3(store) => store.packs().await?,
            #[cfg(feature = "cloud")]
            Remote::Hosted(store) => store.packs().await?,
        };
        if packed || !self.refs().await?.is_empty() {
            return Ok(());
        }
        match self {
            Remote::Fs(_) => Ok(()),
            Remote::S3(store) => store.enable_packs().await,
            #[cfg(feature = "cloud")]
            Remote::Hosted(store) => store.enable_packs().await,
        }
    }

    pub fn open(location: &str, credentials: &impl Credentials) -> Result<Remote> {
        match location.split_once("://") {
            None => Ok(Remote::Fs(FsStore::open(location)?)),
            Some(("s3", rest)) => {
                let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
                if bucket.is_empty() {
                    return Err(Error::Invalid(format!("no bucket in {location}")));
                }
                let prefix = match prefix.trim_end_matches('/') {
                    "" => String::new(),
                    prefix => format!("{prefix}/"),
                };
                let access = credentials.s3()?;
                let endpoint = access
                    .endpoint
                    .unwrap_or_else(|| format!("https://s3.{}.amazonaws.com", access.region));
                Ok(Remote::S3(Box::new(S3Store::new(S3Config {
                    endpoint,
                    region: access.region,
                    bucket: bucket.into(),
                    prefix,
                    access_key_id: access.access_key_id,
                    secret_access_key: access.secret_access_key,
                    session_token: access.session_token,
                })?)))
            }
            #[cfg(feature = "cloud")]
            Some(("hosted+http" | "hosted+https", _)) => {
                let hosted = HostedStore::new(
                    location.trim_start_matches("hosted+"),
                    credentials.device_token()?,
                );
                Ok(Remote::Hosted(Box::new(
                    hosted.map_err(|e| Error::Invalid(e.to_string()))?,
                )))
            }
            #[cfg(not(feature = "cloud"))]
            Some(("hosted+http" | "hosted+https", _)) => Err(Error::Invalid(
                "This folder syncs with the Archival Sync service. Install Archival Sync for the \
                 hosted service to sync it; this edition syncs only with your own bucket."
                    .into(),
            )),
            Some((scheme, _)) => Err(Error::Invalid(format!(
                "unsupported remote scheme {scheme}"
            ))),
        }
    }
}

impl Remote {
    pub async fn owner(&self) -> crate::Result<bool> {
        match self {
            #[cfg(feature = "cloud")]
            Remote::Hosted(hosted) => Ok(hosted.owner().await?),
            _ => Ok(true),
        }
    }
}

macro_rules! each {
    ($self:ident, $store:ident => $call:expr) => {
        match $self {
            Remote::Fs($store) => $call,
            Remote::S3($store) => $call,
            #[cfg(feature = "cloud")]
            Remote::Hosted($store) => $call,
        }
    };
}

#[async_trait::async_trait]
impl Store for Remote {
    async fn has(&self, hashes: &[Hash]) -> archival_sync::Result<Vec<bool>> {
        each!(self, store => store.has(hashes).await)
    }

    async fn get(&self, hash: Hash, range: Option<Range<u64>>) -> archival_sync::Result<Bytes> {
        each!(self, store => store.get(hash, range).await)
    }

    async fn put(&self, hash: Hash, bytes: Bytes) -> archival_sync::Result<()> {
        each!(self, store => store.put(hash, bytes).await)
    }

    async fn refs(&self) -> archival_sync::Result<Vec<(RefName, Hash)>> {
        each!(self, store => store.refs().await)
    }

    async fn cas_ref(
        &self,
        name: &RefName,
        old: Option<Hash>,
        new: Hash,
    ) -> archival_sync::Result<bool> {
        each!(self, store => store.cas_ref(name, old, new).await)
    }

    async fn version(&self) -> archival_sync::Result<Option<String>> {
        each!(self, store => store.version().await)
    }

    async fn delete(&self, hashes: &[Hash]) -> archival_sync::Result<()> {
        each!(self, store => store.delete(hashes).await)
    }

    async fn has_children(&self, hashes: &[Hash]) -> archival_sync::Result<Vec<bool>> {
        each!(self, store => store.has_children(hashes).await)
    }

    async fn put_node(
        &self,
        hash: Hash,
        bytes: Bytes,
        missing: Vec<(Hash, Bytes)>,
    ) -> archival_sync::Result<()> {
        each!(self, store => store.put_node(hash, bytes, missing).await)
    }

    async fn get_child(
        &self,
        parent: Hash,
        hash: Hash,
        range: Option<Range<u64>>,
    ) -> archival_sync::Result<Bytes> {
        each!(self, store => store.get_child(parent, hash, range).await)
    }

    async fn get_children(
        &self,
        parent: Hash,
        hashes: &[Hash],
    ) -> archival_sync::Result<Vec<Bytes>> {
        each!(self, store => store.get_children(parent, hashes).await)
    }
}
