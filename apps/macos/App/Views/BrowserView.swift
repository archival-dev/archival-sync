import ArchivalSyncKit
import SwiftUI

struct BrowserView: View {
    @Environment(Model.self) private var model

    var body: some View {
        if case .browser(let commit, let path) = model.state.route {
            let listing = model.state.listing.flatMap { $0.path == path ? $0 : nil }
            VStack(spacing: 0) {
                HStack(spacing: 12) {
                    Breadcrumbs(root: Copy.browserRoot, path: path) { prefix in
                        model.send(.navigate(.browser(commit: commit, path: prefix)))
                    }
                    Spacer()
                    Text(commit.map { Copy.browserAtCommit(commit: Format.hash($0)) } ?? Copy.browserAtMain)
                        .foregroundStyle(.secondary)
                    if commit != nil {
                        Button(Copy.browserBackToMain) {
                            model.send(.navigate(.browser(commit: nil, path: path)))
                        }
                    }
                    Button(Copy.browserHistory) {
                        model.send(.navigate(.graph(path: path, node: nil)))
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                Divider()
                Group {
                    if let listing {
                        if listing.entries.isEmpty, listing.commit.isEmpty {
                            ContentUnavailableView(Copy.browserFirstSync, systemImage: "arrow.triangle.2.circlepath")
                        } else if listing.entries.isEmpty {
                            ContentUnavailableView(Copy.browserEmpty, systemImage: "folder")
                        } else {
                            List(listing.entries, id: \.path) { entry in
                                row(entry, commit: commit, listed: listing.commit)
                            }
                            .listStyle(.inset)
                        }
                    } else {
                        Loading(title: Copy.browserLoading, systemImage: "folder")
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private func row(_ entry: ListingEntry, commit: String?, listed: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: entry.size == nil ? "folder.fill" : "doc")
                .foregroundStyle(entry.size == nil ? Color.accentColor : .secondary)
                .frame(width: 18)
            Button {
                if entry.size == nil {
                    model.send(.navigate(.browser(commit: commit, path: entry.path)))
                } else {
                    model.send(.navigate(.graph(path: entry.path, node: nil)))
                }
            } label: {
                Text(entry.name)
                    .fontWeight(entry.size == nil ? .semibold : .regular)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            if entry.deleted {
                Badge(Copy.browserPurged, .red)
            }
            if entry.syncing {
                SyncingLabel(entry: entry)
            }
            if let size = entry.size {
                Text(Format.bytes(size))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                if !entry.deleted, !listed.isEmpty {
                    Button(Copy.browserDownload) {
                        model.send(.download(path: entry.path, size: size, at: .commit(listed)))
                    }
                    .disabled(model.state.working != nil)
                }
            }
        }
    }
}

/// How a file or folder that has not all reached main yet is getting there.
private struct SyncingLabel: View {
    @Environment(Model.self) private var model
    let entry: ListingEntry

    var body: some View {
        let synced = model.state.folder?.synced
        let progress = synced?.syncing == true ? synced?.progress : nil
        Group {
            if let progress, let path = progress.path, holds(path) {
                Label {
                    Text(progress.title)
                } icon: {
                    ProgressView().controlSize(.mini)
                }
            } else if synced?.syncing == true {
                Label {
                    Text(Copy.browserSyncing)
                } icon: {
                    ProgressView().controlSize(.mini)
                }
            } else {
                Label(Copy.browserSyncing, systemImage: "arrow.triangle.2.circlepath")
            }
        }
        .font(.callout)
        .foregroundStyle(.secondary)
    }

    private func holds(_ path: String) -> Bool {
        path == entry.path || (entry.size == nil && path.hasPrefix(entry.path + "/"))
    }
}
