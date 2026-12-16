import AppKit
import ArchivalSyncKit
import ServiceManagement
import SwiftUI

typealias State = SwiftUI.State

@main
struct ArchivalSyncApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        MenuBarExtra {
            TrayMenu().environment(delegate.model).environment(delegate.updates)
        } label: {
            Image("Tray")
        }
        Settings {
            SettingsView().environment(delegate.model)
        }
    }
}

private struct TrayMenu: View {
    @Environment(Model.self) private var model
    @Environment(Updates.self) private var updates
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        ForEach(model.state.folder?.folders ?? [], id: \.path) { summary in
            if summary.synced.syncing || summary.synced.failed {
                Text(trayLine(summary))
            }
        }
        if model.state.folder?.folders.contains(where: { $0.synced.syncing || $0.synced.failed }) == true {
            Divider()
        }
        Button(Copy.navSettings) {
            NSApp.activate(ignoringOtherApps: true)
            openSettings()
        }
        .keyboardShortcut(",")
        if updates.enabled {
            Button(updates.waiting.map(Copy.trayUpdatesAvailable(version:)) ?? Copy.trayUpdates) { updates.check() }
                .disabled(!updates.canCheck)
        }
        Divider()
        Button(Copy.trayQuit) { NSApp.terminate(nil) }
            .keyboardShortcut("q")
    }

    private func trayLine(_ summary: FolderSummary) -> String {
        let name = URL(fileURLWithPath: summary.path).lastPathComponent
        let status = summary.synced.text ?? ""
        guard summary.synced.syncing, let progress = summary.synced.progress else {
            return "\(name): \(status)"
        }
        let percent = progress.fraction.map { " " + $0.formatted(.percent.precision(.fractionLength(0))) } ?? ""
        return "\(name): \(status)\(percent)"
    }
}

/// Opening at login: on from the first launch, and the person's to turn off in Settings.
enum LoginItem {
    private static let turnedOn = "loginItemTurnedOn"

    static var on: Bool { SMAppService.mainApp.status == .enabled }

    static func turnOnOnce() {
        #if !DEBUG
        guard !UserDefaults.standard.bool(forKey: turnedOn) else { return }
        UserDefaults.standard.set(true, forKey: turnedOn)
        set(true)
        #endif
    }

    static func set(_ on: Bool) {
        if on {
            try? SMAppService.mainApp.register()
        } else {
            try? SMAppService.mainApp.unregister()
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let model = Model()
    let updates = Updates()
    private var window: NSWindow?
    private var refresh: Timer?

    func applicationDidFinishLaunching(_ notification: Notification) {
        LoginItem.turnOnOnce()
        model.showMain = { [weak self] in self?.showMain() }
        NotificationCenter.default.addObserver(self, selector: #selector(becameActive), name: NSApplication.didBecomeActiveNotification, object: nil)
        refresh = Timer.scheduledTimer(withTimeInterval: 15, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.window?.isVisible == true else { return }
                self.model.send(.refresh)
            }
        }
        Task {
            await model.start()
            model.reportBadges()
            if model.state.folder?.folders.isEmpty ?? true {
                showMain()
            }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        showMain()
        return false
    }

    private func showMain() {
        if window == nil {
            let hosting = NSHostingController(rootView: MainView().environment(model))
            hosting.sceneBridgingOptions = [.toolbars, .title]
            let window = NSWindow(contentViewController: hosting)
            window.styleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
            window.title = Copy.appTitle
            window.toolbarStyle = .unified
            window.titlebarAppearsTransparent = true
            window.isReleasedWhenClosed = false
            window.setContentSize(NSSize(width: 1100, height: 760))
            window.center()
            window.setFrameAutosaveName("main")
            self.window = window
        }
        window?.makeKeyAndOrderFront(nil)
        model.send(.refresh)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc private func becameActive() {
        model.reportBadges()
    }
}
