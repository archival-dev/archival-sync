import ArchivalSyncKit
import SwiftUI

/// A running sync: how far it has got, or that it is still working out what to do.
struct SyncProgressView: View {
    let progress: SyncProgress?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let fraction = progress?.fraction {
                ProgressView(value: fraction)
            } else {
                ProgressView().progressViewStyle(.linear)
            }
            HStack(spacing: 8) {
                Text(progress?.title ?? Copy.syncChecking)
                Spacer()
                if let progress {
                    Text(progress.detail).monospacedDigit()
                }
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            if let path = progress?.path {
                Text(path)
                    .font(.caption)
                    .foregroundStyle(.tertiary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
    }
}

/// Stands in for a screen while it is read for the first time, or once reading it failed.
struct Loading: View {
    @Environment(Model.self) private var model
    let title: String
    let systemImage: String

    var body: some View {
        let state = model.state
        Group {
            if state.loading || state.notice?.kind != .loadFailed {
                VStack(spacing: 12) {
                    ProgressView()
                    Text(title).foregroundStyle(.secondary)
                }
            } else {
                ContentUnavailableView {
                    Label(Copy.noticeLoadFailed, systemImage: systemImage)
                } actions: {
                    Button(Copy.noticeRetry) { model.send(.navigate(state.route)) }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
