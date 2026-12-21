import ArchivalSyncKit
import SwiftUI

struct ActivityView: View {
    @Environment(Model.self) private var model

    var body: some View {
        if let sessions = model.state.sessions {
            if sessions.isEmpty {
                ContentUnavailableView {
                    Label(Copy.activityTitle, systemImage: "clock")
                } description: {
                    Text(model.state.heads?.main == nil ? Copy.activityFirstSync : Copy.activityEmpty)
                }
            } else {
                List {
                    ForEach(sessions, id: \.id) { session in
                        Section {
                            ForEach(session.changes.reversed(), id: \.self) { change in
                                Button {
                                    model.send(.navigate(.graph(path: change.path, node: change.rev)))
                                } label: {
                                    row(change)
                                }
                                .buttonStyle(.plain)
                            }
                            if session.earlier > 0 {
                                Text(Copy.activitySessionEarlier(count: Int(session.earlier)))
                                    .foregroundStyle(.tertiary)
                            }
                        } header: {
                            header(session)
                        }
                    }
                }
                .listStyle(.inset)
            }
        } else {
            Loading(title: Copy.activityLoading, systemImage: "clock")
        }
    }

    private func header(_ session: Session) -> some View {
        HStack(spacing: 10) {
            Text(session.machine).fontWeight(.semibold).foregroundStyle(.primary)
            Text(session.user)
            Text(Format.span(session.firstMs, session.lastMs))
            Spacer()
            Text(Copy.activitySessionChanges(count: Int(session.changeCount)))
            Text(Copy.activitySessionAdded(size: Format.bytes(session.newBytes)))
        }
        .lineLimit(1)
    }

    private func row(_ change: Change) -> some View {
        HStack(spacing: 12) {
            HStack(spacing: 8) {
                Text(change.path)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if change.deleted {
                    Badge(Copy.activityChangePurged, .red).fixedSize()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(change.kind.text)
                .frame(width: 80, alignment: .leading)
            Text(change.size.map(Format.bytes) ?? Copy.activityChangeDeleted)
                .frame(width: 80, alignment: .trailing)
            Text(change.newBytes > 0 ? Copy.activityChangeAdded(size: Format.bytes(change.newBytes)) : "")
                .frame(width: 80, alignment: .trailing)
            Text(Format.time(change.timeMs))
                .frame(width: 160, alignment: .trailing)
        }
        .monospacedDigit()
        .foregroundStyle(.secondary)
        .contentShape(Rectangle())
    }
}
