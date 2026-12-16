import ArchivalSyncKit
import SwiftUI

struct SettingsView: View {
    @Environment(Model.self) private var model
    @State private var openAtLogin = LoginItem.on

    var body: some View {
        let folder = model.state.folder
        Form {
            Section(Copy.settingsFoldersTitle) {
                if folder?.folders.isEmpty ?? true {
                    Text(Copy.settingsFoldersEmpty).foregroundStyle(.secondary)
                }
                ForEach(folder?.folders ?? [], id: \.path) { summary in
                    row(summary)
                }
                Button(Copy.settingsFoldersAdd) {
                    model.send(.navigate(.setup))
                    model.showMain()
                }
            }
            if let billing = folder?.billing {
                Section(Copy.settingsPlanTitle) {
                    plan(billing)
                }
            }
            if folder?.badges == false {
                Section(Copy.settingsBadgesTitle) {
                    Text(Copy.settingsBadgesIntro)
                    Button(Copy.settingsBadgesOpen) { model.send(.openBadgeSettings) }
                }
            }
            Section {
                Toggle(Copy.settingsLoginOpen, isOn: Binding {
                    openAtLogin
                } set: { on in
                    LoginItem.set(on)
                    openAtLogin = LoginItem.on
                })
            }
        }
        .formStyle(.grouped)
        .frame(width: 580)
        .frame(minHeight: 260)
        .navigationTitle(Copy.settingsTitle)
        .confirming(.settings)
        .onAppear {
            openAtLogin = LoginItem.on
            // The engine reads the plan only on its Settings route.
            if folder?.cloud == true { model.send(.navigate(.settings)) }
        }
    }

    private func row(_ summary: FolderSummary) -> some View {
        HStack(spacing: 10) {
            Button {
                model.send(.showFolder(path: summary.path))
                model.showMain()
            } label: {
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(summary.path)
                            .font(.body.monospaced())
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if let status = summary.synced.text {
                            Text(status)
                                .font(.callout)
                                .foregroundStyle(summary.synced.failing ? Color.red : .secondary)
                        }
                        if let reason = summary.synced.reason {
                            Text(reason)
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .lineLimit(3)
                        }
                        if summary.synced.syncing, let progress = summary.synced.progress {
                            SyncProgressView(progress: progress).padding(.top, 2)
                        }
                        if summary.replaced > 0 {
                            Text(Copy.settingsFoldersReplaced(count: String(summary.replaced)))
                                .font(.callout)
                                .foregroundStyle(.red)
                        }
                    }
                    Spacer()
                    Image(systemName: "chevron.right").foregroundStyle(.tertiary)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Button(Copy.settingsFoldersRemove, role: .destructive) {
                model.send(.removeFolder(path: summary.path))
            }
        }
    }

    @ViewBuilder
    private func plan(_ billing: Billing) -> some View {
        let stored = Format.bytes(billing.bytes)
        let total = Format.money(cents: billing.billCents)
        switch billing.plan {
        case .free:
            LabeledContent {
                Button(Copy.settingsPlanUpgrade) { model.send(.subscribe) }
            } label: {
                Text(Copy.settingsPlanFree).fontWeight(.semibold)
            }
            Text(Copy.settingsPlanUsageFree(stored: stored, limit: Format.bytes(billing.freeBytes)))
        case .paid:
            LabeledContent {
                Button(Copy.settingsPlanCancel) { model.send(.manageBilling) }
            } label: {
                Text(Copy.settingsPlanPaid).fontWeight(.semibold)
            }
            Text(Copy.settingsPlanUsagePaid(stored: stored, included: Format.bytes(billing.includedBytes)))
            if billing.extraBlocks == 0 {
                Text(Copy.settingsPlanBill(total: total))
            } else {
                Text(Copy.settingsPlanBillExtra(
                    total: total,
                    blocks: String(billing.extraBlocks),
                    size: Format.bytes(billing.blockBytes)
                ))
            }
        }
        if let standing = billing.standing.text {
            Text(standing).foregroundStyle(.red)
        }
    }
}
