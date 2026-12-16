//! What the app shows. A host draws the latest state and keeps none of its own.

use archival_sync::ui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub connection: Connection,
    /// The folder's name, where it has one.
    pub name: Option<String>,
    pub read_only: bool,
    /// Whether this person may delete files with their history and see them once deleted: the
    /// owner of a hosted folder, or anyone syncing a bucket.
    pub owner: bool,
    /// Whether files deleted with their history are shown; never for those who are not owners.
    pub show_deleted: bool,
    pub route: Route,
    pub heads: Option<ui::Heads>,
    pub sessions: Option<Vec<ui::Session>>,
    pub listing: Option<ui::Listing>,
    pub graph: Option<ui::Graph>,
    /// Paths checked out on this machine and the revision each is held at; `None` where there is
    /// no folder to check out into.
    pub pins: Option<Pins>,
    pub loading: bool,
    /// A download or a change to main in flight.
    pub working: Option<Working>,
    pub notice: Option<Notice>,
    /// A change waiting for the person to confirm it.
    pub confirming: Option<Confirmation>,
    /// Present in an app that keeps a folder synced.
    pub folder: Option<Folder>,
    /// Present in an app that signs in to the hosted service.
    pub account: Option<Account>,
}

pub type Pins = BTreeMap<String, String>;

#[cfg(feature = "uniffi")]
uniffi::custom_type!(Pins, std::collections::HashMap<String, String>, {
    remote,
    lower: |pins| pins.into_iter().collect(),
    try_lift: |pins| Ok(pins.into_iter().collect()),
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "camelCase")]
pub enum Connection {
    #[default]
    None,
    Connecting,
    Connected,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(tag = "screen", rename_all = "camelCase")]
pub enum Route {
    #[default]
    Activity,
    /// A folder as of `commit`, or as of main.
    Browser {
        commit: Option<String>,
        path: String,
    },
    /// The history of a file or folder, with the node `node` selected.
    Graph {
        path: String,
        node: Option<String>,
    },
    Members,
    /// The member's plan, what they store and what a month costs.
    Usage,
    /// The bills the member was sent.
    Invoices,
    /// The folders this machine keeps synced.
    Settings,
    /// Setting up another folder.
    Setup,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Working {
    /// 0 to 1, where known.
    pub progress: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: NoticeKind,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "kebab-case")]
pub enum NoticeKind {
    ConnectFailed,
    LoadFailed,
    DownloadFailed,
    ActionFailed,
    SetupFailed,
    /// The chosen folder is, is inside, or holds the synced folder in `detail`.
    FolderOverlaps,
    SyncFailed,
    AccountFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Confirmation {
    Reset { path: String, rev: String },
    Promote { path: String, rev: String },
    ResetFolder { path: String, commit: String },
    DeleteWithHistory { path: String, folder: bool },
    RemoveFolder { path: String },
    RemoveMember { email: String },
    RevokeDevice { device: String, name: String },
    DeleteFolder { folder: String, name: String },
    LeaveFolder { folder: String, name: String },
    OfferOwnership { email: String },
    AcceptOwnership { folder: String, name: String },
    DeleteAccount,
}

/// The folders this machine keeps synced, the one shown, and the setup screen for another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    /// Whether setup connects the hosted service; otherwise it connects a bucket.
    pub cloud: bool,
    pub folders: Vec<FolderSummary>,
    /// The folder shown, and who its changes are authored by.
    pub path: Option<String>,
    pub machine: Option<String>,
    pub user: Option<String>,
    pub synced: Synced,
    /// Revisions made in the folder shown that someone else's change replaced on main.
    pub replaced: Vec<Replaced>,
    /// The folder picked on the setup screen.
    pub chosen: Option<String>,
    /// Connecting the chosen folder.
    pub setting_up: bool,
    /// Whether the file manager shows badges; `None` where the person has nothing to turn on.
    pub badges: Option<bool>,
    /// The plan and storage of the member the folder shown syncs as, on the hosted service.
    pub billing: Option<Billing>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct FolderSummary {
    pub path: String,
    pub synced: Synced,
    /// How many revisions made in it are replaced and not yet dismissed.
    pub replaced: u32,
}

/// A revision this machine made of a file that main put other content in place of: a later edit
/// made beside it, a reset, or a promotion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Replaced {
    pub path: String,
    /// This machine's revision, which the file's history can promote.
    pub rev: String,
    /// Who put the other content there, and how.
    pub user: String,
    pub machine: String,
    pub kind: ui::Kind,
    pub time_ms: u64,
}

/// Where a file or folder inside a synced folder stands, least settled last. A folder has the
/// least settled status of anything in it. Nothing in a folder has a status while its remote
/// cannot be reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileStatus {
    /// The content on disk is recorded, pushed, and main's.
    Synced,
    /// Held at an older revision.
    CheckedOut,
    /// Main has other content, held back while the file is open or in this machine's open
    /// session.
    Waiting,
    /// The content on disk is not recorded or not pushed yet.
    Syncing,
    /// Not recorded or pushed, and the last sync failed.
    Error,
}

impl FileStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            FileStatus::Synced => "synced",
            FileStatus::CheckedOut => "checked-out",
            FileStatus::Waiting => "waiting",
            FileStatus::Syncing => "syncing",
            FileStatus::Error => "error",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Synced {
    /// A sync is running.
    pub syncing: bool,
    pub at_ms: Option<u64>,
    pub error: Option<String>,
    /// This machine no longer has access to the folder on the hosted service, and the folder has
    /// stopped syncing.
    pub removed: bool,
    /// How far the running sync has got, once it has something to show.
    pub progress: Option<SyncProgress>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub phase: SyncPhase,
    pub bytes: u64,
    pub total_bytes: Option<u64>,
    pub files: u64,
    pub total_files: Option<u64>,
    /// The file being worked on, where there is one.
    pub path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "camelCase")]
pub enum SyncPhase {
    /// Reading edited files into the folder's store.
    Reading,
    Uploading,
    Downloading,
    /// Writing others' changes into the folder.
    Writing,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// `None` until the host reports who is signed in.
    pub signed_in: Option<bool>,
    pub user: Option<String>,
    pub folders: Option<Vec<HostedFolder>>,
    pub invitations: Option<Vec<HostedFolder>>,
    /// The folder being shown.
    pub current: Option<HostedFolder>,
    pub opening: bool,
    pub members: Option<Vec<Member>>,
    pub devices: Option<Vec<Device>>,
    /// A device waiting for this member's approval.
    pub enrollment: Option<PendingDevice>,
    pub billing: Option<Billing>,
    pub invoices: Option<Vec<Invoice>>,
}

/// A bill the member was sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Invoice {
    pub id: String,
    pub created_ms: u64,
    pub total_cents: i64,
    pub status: InvoiceStatus,
    /// The payment provider's page for it.
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "kebab-case")]
pub enum InvoiceStatus {
    Open,
    Paid,
    Uncollectible,
    Void,
}

/// The member's plan and what the folders they own store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Billing {
    pub plan: Plan,
    pub standing: Standing,
    pub bytes: u64,
    /// What an account without a plan may store.
    pub free_bytes: u64,
    /// What a plan stores before it bills more.
    pub included_bytes: u64,
    /// The size of each block a plan bills beyond that.
    pub block_bytes: u64,
    pub extra_blocks: u64,
    /// What the plan and each extra block cost a month, in cents.
    #[serde(default)]
    pub plan_cents: u64,
    #[serde(default)]
    pub block_cents: u64,
    /// What a month costs at what is stored now.
    #[serde(default)]
    pub bill_cents: u64,
    /// When what the folders the member owns store is deleted unless the account is paid by then.
    #[serde(default)]
    pub deletes_at_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "kebab-case")]
pub enum Plan {
    Free,
    Paid,
}

/// Why an owner's folders do not sync, if they do not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "kebab-case")]
pub enum Standing {
    #[default]
    Ok,
    OverFreeLimit,
    PaymentFailed,
    Lapsed,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct HostedFolder {
    pub id: String,
    pub name: String,
    pub status: Membership,
    #[serde(default)]
    pub bytes: u64,
    /// Whether the owner's plan lets the folder sync.
    #[serde(default)]
    pub standing: Standing,
    /// Whether the owner has offered the folder to this member.
    #[serde(default)]
    pub offered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "kebab-case")]
pub enum Membership {
    Owner,
    Collaborator,
    Invited,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub email: String,
    pub status: Membership,
    /// Whether the owner has offered the folder to this member.
    #[serde(default)]
    pub offered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub kind: DeviceKind,
    pub name: String,
}

/// What a device enrolls as: a machine syncs a folder, a viewer only reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
#[serde(rename_all = "kebab-case")]
pub enum DeviceKind {
    Machine,
    Viewer,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct PendingDevice {
    pub code: String,
    pub kind: DeviceKind,
    pub name: String,
    /// The name of the folder a machine syncs, which approving it can make a new folder under.
    #[serde(default)]
    pub folder: Option<String>,
    pub approved: bool,
}
