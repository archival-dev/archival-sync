import AppKit
import ArchivalSyncKit
import FinderSync
import Observation

typealias AppState = ArchivalSyncKit.State

/// The latest state the engine drew, and the way to send it events. Views keep nothing else.
@MainActor
@Observable
final class Model {
    private(set) var state: AppState
    @ObservationIgnored var showMain: () -> Void = {}
    @ObservationIgnored private let engine: Engine

    init() {
        let shell = Bridge()
        engine = Engine(shell: shell, configDir: Self.configDirectory, badgeSocket: Self.badgeSocket)
        state = engine.state()
        shell.model = self
    }

    func start() async {
        await engine.start()
        state = engine.state()
    }

    func send(_ event: Event) {
        engine.send(event: event)
    }

    func reportBadges() {
        guard let plugins = Bundle.main.builtInPlugInsURL,
              FileManager.default.fileExists(atPath: plugins.appendingPathComponent("ArchivalSyncFinder.appex").path)
        else { return }
        send(.badges(on: FIFinderSyncController.isExtensionEnabled))
    }

    fileprivate func draw(_ next: AppState) {
        let replaced = { (state: AppState) in state.folder?.folders.reduce(0) { $0 + $1.replaced } ?? 0 }
        let rose = replaced(next) > replaced(state)
        state = next
        if rose { showMain() }
    }

    private static var configDirectory: String {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent(Bundle.main.bundleIdentifier ?? "dev.archival.sync").path
    }

    /// An unsandboxed app may bind in the group container only after asking for its URL.
    private static var badgeSocket: String? {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "ArchivalSyncAppGroup") as? String,
              let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
        else { return nil }
        return container.appendingPathComponent("badges.sock").path
    }
}

private final class Bridge: Shell, @unchecked Sendable {
    @MainActor weak var model: Model?

    func render(state: AppState) {
        DispatchQueue.main.async {
            MainActor.assumeIsolated { self.model?.draw(state) }
        }
    }

    func chooseFolder() async -> String? {
        await MainActor.run {
            let panel = NSOpenPanel()
            panel.canChooseDirectories = true
            panel.canChooseFiles = false
            panel.canCreateDirectories = true
            return panel.runModal() == .OK ? panel.url?.path : nil
        }
    }

    func chooseSavePath(name: String) async -> String? {
        await MainActor.run {
            let panel = NSSavePanel()
            panel.nameFieldStringValue = name
            return panel.runModal() == .OK ? panel.url?.path : nil
        }
    }

    func openUrl(url: String) {
        guard let url = URL(string: url) else { return }
        DispatchQueue.main.async { NSWorkspace.shared.open(url) }
    }

    func openBadgeSettings() {
        DispatchQueue.main.async { FIFinderSyncController.showExtensionManagementInterface() }
    }

    func show() {
        DispatchQueue.main.async {
            MainActor.assumeIsolated { self.model?.showMain() }
        }
    }
}
