import ArchivalSyncKit
import Foundation

enum Format {
    static func bytes(_ count: UInt64) -> String {
        Int64(clamping: count).formatted(.byteCount(style: .file, spellsOutZero: false))
    }

    static func time(_ ms: UInt64) -> String {
        date(ms).formatted(date: .abbreviated, time: .shortened)
    }

    static func span(_ first: UInt64, _ last: UInt64) -> String {
        (date(first)..<date(max(first, last))).formatted(date: .abbreviated, time: .shortened)
    }

    static func money(cents: UInt64) -> String {
        (Decimal(cents) / 100).formatted(.currency(code: "USD"))
    }

    static func hash(_ hex: String) -> String {
        String(hex.prefix(10))
    }

    static func parent(of path: String) -> String {
        path.split(separator: "/").dropLast().joined(separator: "/")
    }

    private static func date(_ ms: UInt64) -> Date {
        Date(timeIntervalSince1970: Double(ms) / 1000)
    }
}

extension AppState {
    var connected: Bool { connection == .connected }
}

extension Synced {
    var text: String? {
        if removed { return Copy.navRemoved }
        if syncing { return Copy.navSyncing }
        if error != nil { return Copy.navSyncFailed }
        return atMs.map { Copy.navSynced(time: Format.time($0)) }
    }

    /// The last sync failed, even if another is now running.
    var failed: Bool { removed || error != nil }

    /// `text` reports a failure rather than a sync in progress.
    var failing: Bool { failed && !syncing }

    /// Why the last sync failed; being removed is its own explanation.
    var reason: String? { removed ? nil : error }
}

extension Kind {
    var text: String {
        switch self {
        case .edit: Copy.kindEdit
        case .merge: Copy.kindMerge
        case .reset: Copy.kindReset
        case .promote: Copy.kindPromote
        }
    }
}

extension NoticeKind {
    var text: String {
        switch self {
        case .connectFailed: Copy.noticeConnectFailed
        case .loadFailed: Copy.noticeLoadFailed
        case .downloadFailed: Copy.noticeDownloadFailed
        case .actionFailed: Copy.noticeActionFailed
        case .setupFailed: Copy.noticeSetupFailed
        case .folderOverlaps: Copy.noticeFolderOverlaps
        case .syncFailed: Copy.noticeSyncFailed
        case .accountFailed: Copy.noticeAccountFailed
        }
    }
}

extension Replaced {
    var text: String {
        switch kind {
        case .edit, .merge: Copy.replacedEdit(user: user, path: path)
        case .reset: Copy.replacedReset(user: user, path: path)
        case .promote: Copy.replacedPromote(user: user, path: path)
        }
    }
}

extension Confirmation {
    var text: String {
        switch self {
        case .reset(let path, _): Copy.confirmReset(path: path)
        case .promote(let path, _): Copy.confirmPromote(path: path)
        case .resetFolder(let path, _): Copy.confirmResetFolder(path: path.isEmpty ? Copy.graphRoot : path)
        case .deleteWithHistory(let path, let folder):
            folder ? Copy.confirmDeleteFolderWithHistory(path: path) : Copy.confirmDeleteWithHistory(path: path)
        case .removeFolder(let path): Copy.confirmRemoveFolder(path: path)
        case .removeMember(let email): Copy.confirmRemoveMember(email: email)
        case .revokeDevice(_, let name): Copy.confirmRevokeDevice(name: name)
        case .deleteFolder(_, let name): Copy.confirmDeleteFolder(name: name)
        case .leaveFolder(_, let name): Copy.confirmLeaveFolder(name: name)
        case .offerOwnership(let email): Copy.confirmOfferOwnership(email: email)
        case .acceptOwnership(_, let name): Copy.confirmAcceptOwnership(name: name)
        case .deleteAccount: Copy.confirmDeleteAccount
        }
    }

    /// What the person types before a change that cannot be undone goes ahead.
    var typed: String? {
        if case .deleteFolder(_, let name) = self { name } else { nil }
    }
}

extension Standing {
    var text: String? {
        switch self {
        case .ok: nil
        case .overFreeLimit: Copy.settingsPlanStandingOverFreeLimit
        case .paymentFailed: Copy.settingsPlanStandingPaymentFailed
        case .lapsed: Copy.settingsPlanStandingLapsed
        case .disabled: Copy.settingsPlanStandingDisabled
        }
    }
}
