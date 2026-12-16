import ArchivalSyncKit
import SwiftUI

struct SyncProgressView: View {
    let progress: SyncProgress

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let fraction = progress.fraction {
                ProgressView(value: fraction)
            } else {
                ProgressView().progressViewStyle(.linear)
            }
            HStack(spacing: 8) {
                Text(progress.title)
                Spacer()
                Text(progress.detail).monospacedDigit()
            }
            .font(.callout)
            .foregroundStyle(.secondary)
            if let path = progress.path {
                Text(path)
                    .font(.caption)
                    .foregroundStyle(.tertiary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
    }
}
