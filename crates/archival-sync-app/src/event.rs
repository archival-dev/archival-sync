//! What a person can do. A host sends these as they happen and draws the state that follows.

use crate::state::{DeviceKind, Route};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum Event {
    Navigate(Route),
    /// Show the network in a bucket, with changes made here authored by `user`.
    Disconnect,
    /// Read the network again.
    Refresh,
    DismissNotice,
    Download {
        path: String,
        size: u64,
        at: At,
    },
    /// Make an earlier revision of a file main's content, once confirmed.
    Reset {
        path: String,
        rev: String,
    },
    /// Put an unmerged revision of a file on main, once confirmed.
    Promote {
        path: String,
        rev: String,
    },
    /// Make a folder on main match its state in a commit, once confirmed.
    ResetFolder {
        path: String,
        commit: String,
    },
    Confirm,
    Cancel,

    ChooseFolder,
    /// Start syncing the chosen folder, which is already a member of a network.
    OpenFolder,
    /// Join the chosen folder to the network in a bucket.
    ConnectBucket {
        machine: String,
        user: String,
        bucket: Bucket,
    },
    /// Join the chosen folder to a hosted network a member approves in the browser. Changes made
    /// in it are authored by that member.
    JoinNetwork {
        machine: String,
    },
    /// Stop waiting for a member to approve this machine.
    CancelSetup,
    /// Show the activity of another folder this machine keeps synced.
    ShowFolder {
        path: String,
    },
    /// Show the history of the file or folder at an absolute path in a synced folder.
    ShowPath {
        path: String,
    },
    /// Stop syncing a folder and forget it, once confirmed. What is in it stays.
    RemoveFolder {
        path: String,
    },
    /// Sync every folder now.
    SyncNow,
    /// Stop showing that a revision of a file in the folder shown was replaced.
    DismissReplaced {
        path: String,
    },
    /// The host's report of whether the file manager shows badges.
    Badges {
        on: bool,
    },
    /// Show the person where the file manager's badges are turned on.
    OpenBadgeSettings,
    /// Put an earlier revision of a file on disk and pause syncing it.
    CheckOut {
        path: String,
        rev: String,
    },
    ReturnToMain {
        path: String,
    },

    /// The host's report of who is signed in.
    Session {
        user: Option<String>,
    },
    /// The host could not find out who is signed in.
    SessionFailed {
        detail: String,
    },
    SignIn,
    SignOut,
    OpenNetwork {
        network: String,
    },
    CreateNetwork {
        name: String,
    },
    AcceptInvitation {
        network: String,
    },
    DeclineInvitation {
        network: String,
    },
    /// Rename the network shown.
    RenameNetwork {
        name: String,
    },
    /// Offer the network shown to one of its members, once confirmed.
    OfferNetwork {
        email: String,
    },
    WithdrawOffer,
    /// Become the owner of a network its owner offered, once confirmed.
    AcceptNetwork {
        network: String,
    },
    /// End this person's own membership of a network, once confirmed.
    LeaveNetwork {
        network: String,
    },
    Invite {
        email: String,
    },
    /// Once confirmed.
    RemoveMember {
        email: String,
    },
    /// Once confirmed.
    RevokeDevice {
        device: String,
    },
    /// A device asked this member to approve it.
    Enroll {
        code: String,
        kind: DeviceKind,
        name: String,
    },
    ApproveEnrollment {
        network: String,
    },
    DismissEnrollment,
    /// Start a plan on the page the service sends the member to.
    Subscribe,
    /// Change or end the plan on the page the service sends the member to.
    ManageBilling,
    /// Once confirmed.
    DeleteNetwork {
        network: String,
    },
    /// Once confirmed.
    DeleteAccount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
}

/// Which content of a file: a revision of it, or the file as of a commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum At {
    Rev(String),
    Commit(String),
}
