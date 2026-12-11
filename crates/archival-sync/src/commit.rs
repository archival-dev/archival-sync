use crate::{
    store::{get_verified, put_obj},
    Entry, Hash, Hlc, Result, Store,
};
use serde::{Deserialize, Serialize};

/// Identifies one revision of one path: `hash(commit hash, path)`.
pub type RevId = Hash;

/// A ULID.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
pub struct SessionId(pub u128);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CommitKind {
    Edit,
    Merge,
    Reset,
    Promote,
}

/// One path authored by a commit. `entry: None` deletes the path.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// The revision this change was made on top of.
    pub base: Option<RevId>,
    /// The revision whose content this change restores, for resets and promotions.
    pub source: Option<RevId>,
    pub entry: Option<Entry>,
    /// Made while the path was pinned to an older revision; recorded but never made head.
    pub detached: bool,
    pub new_bytes: u64,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Commit {
    pub tree: Hash,
    pub parents: Vec<Hash>,
    pub changes: Vec<Change>,
    pub machine: String,
    pub user: String,
    pub session: SessionId,
    pub hlc: Hlc,
    pub kind: CommitKind,
    /// Present on main commits.
    pub index: Option<Hash>,
}

#[derive(Serialize)]
enum Encoded<'a> {
    V1(&'a Commit),
}

#[derive(Deserialize)]
enum Decoded {
    V1(Commit),
}

impl Commit {
    pub fn decode(bytes: &[u8]) -> Result<Commit> {
        let Decoded::V1(commit) = postcard::from_bytes(bytes)?;
        Ok(commit)
    }

    pub async fn load<S: Store>(store: &S, hash: Hash) -> Result<Commit> {
        Commit::decode(&get_verified(store, hash).await?)
    }

    pub async fn put<S: Store>(&self, store: &S) -> Result<Hash> {
        put_obj(store, &Encoded::V1(self)).await
    }
}

pub fn rev_id(commit: Hash, path: &str) -> RevId {
    let mut bytes = commit.as_bytes().to_vec();
    bytes.extend_from_slice(path.as_bytes());
    Hash::of(&bytes)
}
