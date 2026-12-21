import ArchivalSyncKit
import SwiftUI

struct MainView: View {
    @Environment(Model.self) private var model

    var body: some View {
        let state = model.state
        Group {
            if state.connected, state.route != .setup {
                FolderView()
            } else if state.folder != nil {
                SetupView()
                    .safeAreaInset(edge: .top, spacing: 0) { Banners() }
                    .navigationTitle(Copy.appTitle)
            } else {
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .navigationTitle(Copy.appTitle)
            }
        }
        .frame(minWidth: 640, minHeight: 400)
        .confirming(.main)
    }
}

private enum Place: Hashable {
    case activity, files, history
}

private struct FolderView: View {
    @Environment(Model.self) private var model

    var body: some View {
        let state = model.state
        NavigationSplitView {
            List(selection: place) {
                Label(Copy.navActivity, systemImage: "clock").tag(Place.activity)
                Label(Copy.navBrowser, systemImage: "folder").tag(Place.files)
                Label(Copy.navGraph, systemImage: "arrow.triangle.branch").tag(Place.history)
            }
            .navigationSplitViewColumnWidth(min: 150, ideal: 180, max: 260)
        } detail: {
            Group {
                switch state.route {
                case .browser: BrowserView()
                case .graph: HistoryView()
                default: ActivityView()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .safeAreaInset(edge: .top, spacing: 0) { Banners() }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if let synced = state.folder?.synced, synced.syncing {
                    VStack(spacing: 0) {
                        Divider()
                        SyncProgressView(progress: synced.progress)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                    }
                    .background(.bar)
                }
            }
        }
        .navigationTitle(state.name ?? Copy.appName)
        .navigationSubtitle(state.folder?.synced.subtitle ?? "")
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                if let synced = state.folder?.synced, synced.failed {
                    SyncProblem(synced: synced)
                }
                if state.owner {
                    Toggle(isOn: showDeleted) {
                        Label(Copy.browserShowDeleted, systemImage: "trash")
                    }
                    .toggleStyle(.button)
                    .help(Copy.browserShowDeleted)
                }
            }
        }
        .busy(state)
    }

    private var showDeleted: Binding<Bool> {
        Binding {
            model.state.showDeleted
        } set: { on in
            model.send(.showDeleted(on: on))
        }
    }

    private var place: Binding<Place?> {
        Binding {
            switch model.state.route {
            case .browser: .files
            case .graph: .history
            default: .activity
            }
        } set: { place in
            switch place {
            case .activity: model.send(.navigate(.activity))
            case .files: model.send(.navigate(.browser(commit: nil, path: "")))
            case .history: model.send(.navigate(.graph(path: "", node: nil)))
            case nil: break
            }
        }
    }
}

/// A screen being read or a change being made, outside the controls' glass so they stay put.
private struct Busy: ViewModifier {
    let state: AppState

    func body(content: Content) -> some View {
        if #available(macOS 26, *) {
            content.toolbar {
                ToolbarItem(placement: .primaryAction) { indicator }
                    .sharedBackgroundVisibility(.hidden)
            }
        } else {
            content.toolbar {
                ToolbarItem(placement: .primaryAction) { indicator }
            }
        }
    }

    @ViewBuilder private var indicator: some View {
        if let progress = state.working?.progress {
            ProgressView(value: progress)
                .frame(width: 90)
                .padding(.horizontal, 8)
        } else if state.loading || state.working != nil {
            ProgressView()
                .controlSize(.small)
                .frame(width: 28, height: 28)
        }
    }
}

private extension View {
    func busy(_ state: AppState) -> some View {
        modifier(Busy(state: state))
    }
}

/// Stays while a retry runs, so its popover stays open to show how the retry went.
private struct SyncProblem: View {
    @Environment(Model.self) private var model
    let synced: Synced
    @State private var open = false

    var body: some View {
        Button {
            open.toggle()
        } label: {
            Label {
                Text(Copy.navSyncFailed)
            } icon: {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red)
            }
        }
        .help(synced.reason ?? synced.text ?? "")
        .popover(isPresented: $open, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 8) {
                Text(synced.text ?? Copy.navSyncFailed).font(.headline)
                if let reason = synced.reason {
                    Text(reason)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !synced.removed {
                    HStack {
                        Spacer()
                        if synced.syncing {
                            ProgressView().controlSize(.small)
                        }
                        Button(Copy.navSyncNow) { model.send(.syncNow) }
                            .disabled(synced.syncing)
                    }
                    .padding(.top, 4)
                }
            }
            .padding(16)
            .frame(width: 320, alignment: .leading)
        }
    }
}

/// The notice, and this machine's revisions that someone else's change replaced.
struct Banners: View {
    @Environment(Model.self) private var model

    var body: some View {
        let state = model.state
        VStack(spacing: 0) {
            if let notice = state.notice {
                banner(tint: .red) {
                    Image(systemName: "exclamationmark.octagon.fill").foregroundStyle(.red)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(notice.kind.text)
                        if !notice.detail.isEmpty {
                            Text(notice.detail)
                                .font(.caption.monospaced())
                                .foregroundStyle(.secondary)
                                .textSelection(.enabled)
                        }
                    }
                    Spacer()
                    Button(Copy.noticeDismiss) { model.send(.dismissNotice) }
                }
            }
            if state.connected {
                ForEach(state.folder?.replaced ?? [], id: \.self) { replaced in
                    banner(tint: .orange) {
                        Image(systemName: "arrow.triangle.swap").foregroundStyle(.orange)
                        Text(replaced.text)
                        Spacer()
                        Button(Copy.replacedOpen) {
                            model.send(.navigate(.graph(path: replaced.path, node: replaced.rev)))
                        }
                        Button(Copy.replacedDismiss) { model.send(.dismissReplaced(path: replaced.path)) }
                    }
                }
            }
        }
    }

    private func banner(tint: Color, @ViewBuilder content: () -> some View) -> some View {
        VStack(spacing: 0) {
            HStack(alignment: .firstTextBaseline, spacing: 10, content: content)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(tint.opacity(0.12))
            Divider()
        }
        .background(.bar)
    }
}

enum ConfirmingPlace {
    case main, settings
}

private struct Confirming: ViewModifier {
    let place: ConfirmingPlace
    @Environment(Model.self) private var model
    @State private var typed = ""

    func body(content: Content) -> some View {
        let confirming = model.state.confirming.flatMap { shows($0) ? $0 : nil }
        content.alert(confirming?.text ?? "", isPresented: .constant(confirming != nil)) {
            if let text = confirming?.typed {
                TextField(Copy.confirmTyped(text: text), text: $typed)
            }
            Button(Copy.confirmOk, role: .destructive) {
                typed = ""
                model.send(.confirm)
            }
            .disabled(confirming?.typed.map { $0 != typed } ?? false)
            Button(Copy.confirmCancel, role: .cancel) {
                typed = ""
                model.send(.cancel)
            }
        }
    }

    /// Stopping a folder is asked for in Settings, so its confirmation is answered there.
    private func shows(_ confirmation: Confirmation) -> Bool {
        if case .removeFolder = confirmation { place == .settings } else { place == .main }
    }
}

extension View {
    func confirming(_ place: ConfirmingPlace) -> some View {
        modifier(Confirming(place: place))
    }
}

struct Breadcrumbs: View {
    let root: String
    let path: String
    let open: (String) -> Void

    var body: some View {
        let parts = path.split(separator: "/").map(String.init)
        HStack(spacing: 4) {
            Button(root) { open("") }
            ForEach(parts.indices, id: \.self) { index in
                Image(systemName: "chevron.right")
                    .font(.caption2)
                    .foregroundStyle(.tertiary)
                Button(parts[index]) { open(parts[...index].joined(separator: "/")) }
            }
        }
        .buttonStyle(.link)
        .lineLimit(1)
    }
}

struct Badge: View {
    let text: String
    let color: Color

    init(_ text: String, _ color: Color) {
        self.text = text
        self.color = color
    }

    var body: some View {
        Text(text)
            .font(.caption)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(color.opacity(0.18), in: Capsule())
    }
}
