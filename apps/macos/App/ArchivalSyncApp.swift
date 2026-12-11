import AppKit
import ArchivalSyncKit
import SwiftUI

typealias State = SwiftUI.State

@main
struct ArchivalSyncApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

    var body: some Scene {
        MenuBarExtra {
            TrayMenu().environment(delegate.model)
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
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        Button(Copy.navSettings) {
            NSApp.activate(ignoringOtherApps: true)
            openSettings()
        }
        .keyboardShortcut(",")
        Divider()
        Button(Copy.trayQuit) { NSApp.terminate(nil) }
            .keyboardShortcut("q")
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let model = Model()
    private var window: NSWindow?
    private var refresh: Timer?

    func applicationDidFinishLaunching(_ notification: Notification) {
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
