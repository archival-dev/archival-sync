// Generated from crates/archival-sync-app by `npm run gen-types`.

export type Connection = ("none" | "connecting" | "connected");
export type Route = ({
    "screen": "activity";
} | ({

    /**
     * A folder as of `commit`, or as of main.
     */
    "screen": "browser";
} & {
    "commit": (string | null);
    "path": string;
}) | ({

    /**
     * The history of a file or folder, with the node `node` selected.
     */
    "screen": "graph";
} & {
    "path": string;
    "node": (string | null);
}) | {
    "screen": "members";
} | {

    /**
     * The member's plan, what they store and what a month costs.
     */
    "screen": "usage";
} | {

    /**
     * The bills the member was sent.
     */
    "screen": "invoices";
} | {

    /**
     * The folders this machine keeps synced.
     */
    "screen": "settings";
} | {

    /**
     * Setting up another folder.
     */
    "screen": "setup";
});
export type Machine = {
    "id": string;
    "head": string;
};
export type Network = {
    "main": (string | null);
    "machines": (Machine)[];
};
export type U64 = number;
export type Kind = ("edit" | "merge" | "reset" | "promote");
export type Change = {
    "path": string;
    "rev": string;
    "commit": string;
    "timeMs": U64;
    "kind": Kind;

    /**
     * `None` when the change deleted the file.
     */
    "size": (U64 | null);
    "newBytes": U64;
    "detached": boolean;
};
export type Session = {
    "id": string;
    "machine": string;
    "user": string;
    "firstMs": U64;
    "lastMs": U64;
    "newBytes": U64;

    /**
     * Oldest first.
     */
    "changes": (Change)[];
};
export type ListingEntry = {
    "name": string;
    "path": string;

    /**
     * `None` for a folder.
     */
    "size": (U64 | null);
};
export type Listing = {
    "commit": string;
    "path": string;
    "entries": (ListingEntry)[];
};
export type U32 = number;
export type Node = {
    "id": string;
    "commit": string;
    "row": U32;
    "lane": U32;

    /**
     * Rows of the nodes this one was made from.
     */
    "parents": (U32)[];
    "machine": string;
    "user": string;
    "session": string;
    "timeMs": U64;
    "kind": Kind;

    /**
     * Files the node changed.
     */
    "paths": U32;

    /**
     * Size of the file at this revision; `None` in a folder's graph or when deleted.
     */
    "size": (U64 | null);
    "head": boolean;
    "onMain": boolean;

    /**
     * Not on main and nothing was made from it.
     */
    "tip": boolean;
    "detached": boolean;
};
export type Graph = {
    "path": string;

    /**
     * Nodes are commits in a folder's graph and revisions in a file's.
     */
    "folder": boolean;

    /**
     * Lane 0 is main; the rest are machines.
     */
    "lanes": (string)[];

    /**
     * Newest first.
     */
    "nodes": (Node)[];
};
export type F64 = number;
export type Working = {

    /**
     * 0 to 1, where known.
     */
    "progress": (F64 | null);
};
export type NoticeKind = ("connect-failed" | "load-failed" | "download-failed" | "action-failed" | "setup-failed" | 
/**
 * The chosen folder is, is inside, or holds the synced folder in `detail`.
 */
"folder-overlaps" | "sync-failed" | "account-failed");
export type Notice = {
    "kind": NoticeKind;
    "detail": string;
};
export type Confirmation = (({
    "kind": "reset";
} & {
    "path": string;
    "rev": string;
}) | ({
    "kind": "promote";
} & {
    "path": string;
    "rev": string;
}) | ({
    "kind": "resetFolder";
} & {
    "path": string;
    "commit": string;
}) | ({
    "kind": "removeFolder";
} & {
    "path": string;
}) | ({
    "kind": "removeMember";
} & {
    "email": string;
}) | ({
    "kind": "revokeDevice";
} & {
    "device": string;
    "name": string;
}) | ({
    "kind": "deleteNetwork";
} & {
    "network": string;
    "name": string;
}) | ({
    "kind": "leaveNetwork";
} & {
    "network": string;
    "name": string;
}) | ({
    "kind": "offerNetwork";
} & {
    "email": string;
}) | ({
    "kind": "acceptNetwork";
} & {
    "network": string;
    "name": string;
}) | {
    "kind": "deleteAccount";
});
export type Synced = {
    "atMs": (U64 | null);
    "error": (string | null);

    /**
     * The hosted service no longer counts this machine in the network, and the folder has
     * stopped syncing.
     */
    "removed": boolean;
};
export type FolderSummary = {
    "path": string;
    "synced": Synced;

    /**
     * How many revisions made in it are replaced and not yet dismissed.
     */
    "replaced": U32;
};

/**
 * A revision this machine made of a file that main put other content in place of: a later edit
 * made beside it, a reset, or a promotion.
 */
export type Replaced = {
    "path": string;

    /**
     * This machine's revision, which the file's history can promote.
     */
    "rev": string;

    /**
     * Who put the other content there, and how.
     */
    "user": string;
    "machine": string;
    "kind": Kind;
    "timeMs": U64;
};
export type Plan = ("free" | "paid");

/**
 * Why an owner's networks do not sync, if they do not.
 */
export type Standing = ("ok" | "over-free-limit" | "payment-failed" | "lapsed" | "disabled");

/**
 * The member's plan and what the networks they own store.
 */
export type Billing = {
    "plan": Plan;
    "standing": Standing;
    "bytes": U64;

    /**
     * What an account without a plan may store.
     */
    "freeBytes": U64;

    /**
     * What a plan stores before it bills more.
     */
    "includedBytes": U64;

    /**
     * The size of each block a plan bills beyond that.
     */
    "blockBytes": U64;
    "extraBlocks": U64;

    /**
     * What the plan and each extra block cost a month, in cents.
     */
    "planCents"?: U64;
    "blockCents"?: U64;

    /**
     * What a month costs at what is stored now.
     */
    "billCents"?: U64;

    /**
     * When the networks the member owns are deleted unless the account is paid by then.
     */
    "deletesAtMs"?: (U64 | null);
};

/**
 * The folders this machine keeps synced, the one whose network is shown, and the setup screen
 * for another.
 */
export type Folder = {

    /**
     * Whether setup joins a hosted network; otherwise it connects a bucket.
     */
    "cloud": boolean;
    "folders": (FolderSummary)[];

    /**
     * The folder whose network is shown, and who its changes are authored by.
     */
    "path": (string | null);
    "machine": (string | null);
    "user": (string | null);
    "synced": Synced;

    /**
     * Revisions made in the folder shown that someone else's change replaced on main.
     */
    "replaced": (Replaced)[];

    /**
     * The folder picked on the setup screen.
     */
    "chosen": (string | null);

    /**
     * Joining the chosen folder to a network.
     */
    "settingUp": boolean;

    /**
     * Whether the file manager shows badges; `None` where the person has nothing to turn on.
     */
    "badges": (boolean | null);

    /**
     * The plan and storage of the member the folder shown syncs as, on the hosted service.
     */
    "billing": (Billing | null);
};
export type Membership = ("owner" | "collaborator" | "invited");
export type HostedNetwork = {
    "id": string;
    "name": string;
    "status": Membership;
    "bytes"?: U64;

    /**
     * Whether the owner's plan lets the network sync.
     */
    "standing"?: Standing;

    /**
     * Whether the owner has offered the network to this member.
     */
    "offered"?: boolean;
};
export type Member = {
    "email": string;
    "status": Membership;

    /**
     * Whether the owner has offered the network to this member.
     */
    "offered"?: boolean;
};

/**
 * What a device enrolls as: a machine syncs a folder, a viewer only reads.
 */
export type DeviceKind = ("machine" | "viewer");
export type Device = {
    "id": string;
    "kind": DeviceKind;
    "name": string;
};
export type PendingDevice = {
    "code": string;
    "kind": DeviceKind;
    "name": string;
    "approved": boolean;
};
export type I64 = number;
export type InvoiceStatus = ("open" | "paid" | "uncollectible" | "void");

/**
 * A bill the member was sent.
 */
export type Invoice = {
    "id": string;
    "createdMs": U64;
    "totalCents": I64;
    "status": InvoiceStatus;

    /**
     * The payment provider's page for it.
     */
    "url": (string | null);
};
export type Account = {

    /**
     * `None` until the host reports who is signed in.
     */
    "signedIn": (boolean | null);
    "user": (string | null);
    "networks": ((HostedNetwork)[] | null);
    "invitations": ((HostedNetwork)[] | null);

    /**
     * The network being shown.
     */
    "current": (HostedNetwork | null);
    "opening": boolean;
    "members": ((Member)[] | null);
    "devices": ((Device)[] | null);

    /**
     * A device waiting for this member's approval.
     */
    "enrollment": (PendingDevice | null);
    "billing": (Billing | null);
    "invoices": ((Invoice)[] | null);
};
export type State = {
    "connection": Connection;

    /**
     * The network's name, where it has one.
     */
    "name": (string | null);
    "readOnly": boolean;
    "route": Route;
    "network": (Network | null);
    "sessions": ((Session)[] | null);
    "listing": (Listing | null);
    "graph": (Graph | null);

    /**
     * Paths checked out on this machine and the revision each is held at; `None` where there is
     * no folder to check out into.
     */
    "pins": (Record<string, string> | null);
    "loading": boolean;

    /**
     * A download or a change to main in flight.
     */
    "working": (Working | null);
    "notice": (Notice | null);

    /**
     * A change waiting for the person to confirm it.
     */
    "confirming": (Confirmation | null);

    /**
     * Present in an app that keeps a folder synced.
     */
    "folder": (Folder | null);

    /**
     * Present in an app that signs in to the hosted service.
     */
    "account": (Account | null);
};

/**
 * Which content of a file: a revision of it, or the file as of a commit.
 */
export type At = ({
    "Rev": string;
} | {
    "Commit": string;
});
export type Bucket = {
    "endpoint": string;
    "region": string;
    "bucket": string;
    "prefix": string;
    "accessKeyId": string;
    "secretAccessKey": string;
    "sessionToken": (string | null);
};
export type Event = ({
    "Navigate": Route;
} | 
/**
 * Show the network in a bucket, with changes made here authored by `user`.
 */
"Disconnect" | 
/**
 * Read the network again.
 */
"Refresh" | "DismissNotice" | {
    "Download": {
        "path": string;
        "size": U64;
        "at": At;
    };
} | {

    /**
     * Make an earlier revision of a file main's content, once confirmed.
     */
    "Reset": {
        "path": string;
        "rev": string;
    };
} | {

    /**
     * Put an unmerged revision of a file on main, once confirmed.
     */
    "Promote": {
        "path": string;
        "rev": string;
    };
} | {

    /**
     * Make a folder on main match its state in a commit, once confirmed.
     */
    "ResetFolder": {
        "path": string;
        "commit": string;
    };
} | "Confirm" | "Cancel" | "ChooseFolder" | 
/**
 * Start syncing the chosen folder, which is already a member of a network.
 */
"OpenFolder" | {

    /**
     * Join the chosen folder to the network in a bucket.
     */
    "ConnectBucket": {
        "machine": string;
        "user": string;
        "bucket": Bucket;
    };
} | {

    /**
     * Join the chosen folder to a hosted network a member approves in the browser. Changes made
     * in it are authored by that member.
     */
    "JoinNetwork": {
        "machine": string;
    };
} | 
/**
 * Stop waiting for a member to approve this machine.
 */
"CancelSetup" | {

    /**
     * Show the activity of another folder this machine keeps synced.
     */
    "ShowFolder": {
        "path": string;
    };
} | {

    /**
     * Show the history of the file or folder at an absolute path in a synced folder.
     */
    "ShowPath": {
        "path": string;
    };
} | {

    /**
     * Stop syncing a folder and forget it, once confirmed. What is in it stays.
     */
    "RemoveFolder": {
        "path": string;
    };
} | 
/**
 * Sync every folder now.
 */
"SyncNow" | {

    /**
     * Stop showing that a revision of a file in the folder shown was replaced.
     */
    "DismissReplaced": {
        "path": string;
    };
} | {

    /**
     * The host's report of whether the file manager shows badges.
     */
    "Badges": {
        "on": boolean;
    };
} | 
/**
 * Show the person where the file manager's badges are turned on.
 */
"OpenBadgeSettings" | {

    /**
     * Put an earlier revision of a file on disk and pause syncing it.
     */
    "CheckOut": {
        "path": string;
        "rev": string;
    };
} | {
    "ReturnToMain": {
        "path": string;
    };
} | {

    /**
     * The host's report of who is signed in.
     */
    "Session": {
        "user": (string | null);
    };
} | {

    /**
     * The host could not find out who is signed in.
     */
    "SessionFailed": {
        "detail": string;
    };
} | "SignIn" | "SignOut" | {
    "OpenNetwork": {
        "network": string;
    };
} | {
    "CreateNetwork": {
        "name": string;
    };
} | {
    "AcceptInvitation": {
        "network": string;
    };
} | {
    "DeclineInvitation": {
        "network": string;
    };
} | {

    /**
     * Rename the network shown.
     */
    "RenameNetwork": {
        "name": string;
    };
} | {

    /**
     * Offer the network shown to one of its members, once confirmed.
     */
    "OfferNetwork": {
        "email": string;
    };
} | "WithdrawOffer" | {

    /**
     * Become the owner of a network its owner offered, once confirmed.
     */
    "AcceptNetwork": {
        "network": string;
    };
} | {

    /**
     * End this person's own membership of a network, once confirmed.
     */
    "LeaveNetwork": {
        "network": string;
    };
} | {
    "Invite": {
        "email": string;
    };
} | {

    /**
     * Once confirmed.
     */
    "RemoveMember": {
        "email": string;
    };
} | {

    /**
     * Once confirmed.
     */
    "RevokeDevice": {
        "device": string;
    };
} | {

    /**
     * A device asked this member to approve it.
     */
    "Enroll": {
        "code": string;
        "kind": DeviceKind;
        "name": string;
    };
} | {
    "ApproveEnrollment": {
        "network": string;
    };
} | "DismissEnrollment" | 
/**
 * Start a plan on the page the service sends the member to.
 */
"Subscribe" | 
/**
 * Change or end the plan on the page the service sends the member to.
 */
"ManageBilling" | {

    /**
     * Once confirmed.
     */
    "DeleteNetwork": {
        "network": string;
    };
} | 
/**
 * Once confirmed.
 */
"DeleteAccount");
