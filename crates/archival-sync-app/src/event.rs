//! What a person can do. A host sends these as they happen and draws the state that follows.

use crate::state::{DeviceKind, Route};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(typescript_type_def::TypeDef))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum Event {
    Navigate(Route),
    /// Close the folder opened from the hosted service.
    Disconnect,
    /// Read the folder again.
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
    /// Delete a file or folder and the content of every revision of it everywhere, once confirmed.
    /// Owners only.
    DeleteWithHistory {
        path: String,
    },
    /// Show or hide files deleted with their history. Owners only.
    ShowDeleted {
        on: bool,
    },
    Confirm,
    Cancel,

    ChooseFolder,
    /// Start syncing the chosen folder, which was set up before.
    OpenFolder,
    /// Sync the chosen folder with a bucket.
    ConnectBucket {
        machine: String,
        user: String,
        bucket: Bucket,
    },
    /// Sync the chosen folder with the hosted service once a member approves this machine in the
    /// browser, as a new folder of theirs or in one they belong to. Changes made in it are
    /// authored by that member.
    ConnectHosted {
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
    /// Show a folder the hosted service holds, with no copy of it on this machine.
    OpenHosted {
        folder: String,
    },
    AcceptInvitation {
        folder: String,
    },
    DeclineInvitation {
        folder: String,
    },
    /// Rename the folder shown.
    RenameFolder {
        name: String,
    },
    /// Offer the folder shown to one of its members, once confirmed.
    OfferOwnership {
        email: String,
    },
    WithdrawOffer,
    /// Become the owner of a folder its owner offered, once confirmed.
    AcceptOwnership {
        folder: String,
    },
    /// End this person's own membership of a folder, once confirmed.
    LeaveFolder {
        folder: String,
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
    /// A device asked this member to approve it. A machine names the folder it syncs.
    Enroll {
        code: String,
        kind: DeviceKind,
        name: String,
        folder: Option<String>,
    },
    /// Approve the waiting device into `folder`, or, without one, a machine into a new folder named
    /// after the one it syncs.
    ApproveEnrollment {
        folder: Option<String>,
    },
    DismissEnrollment,
    /// Start a plan on the page the service sends the member to.
    Subscribe,
    /// Change or end the plan on the page the service sends the member to.
    ManageBilling,
    /// Delete a folder from the hosted service, once confirmed. Copies on machines stay.
    DeleteFolder {
        folder: String,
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
