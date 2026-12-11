import Cocoa
import FinderSync

/// Badges everything in the synced folders with the status the running app reports for it.
@objc(FinderSync)
final class FinderSync: FIFinderSync {
    private static let statuses = ["synced", "syncing", "waiting", "checked-out", "error"]
    private let controller = FIFinderSyncController.default()
    private let labels = FinderSync.labels()
    private var link: Link?

    override init() {
        super.init()
        for status in Self.statuses {
            let image = Bundle.main.image(forResource: status) ?? NSImage()
            controller.setBadgeImage(image, label: labels["badge.\(status)"], forBadgeIdentifier: status)
        }
        guard let socket = Self.socket() else {
            NSLog("no app group container to reach the app through")
            return
        }
        link = Link(path: socket) { [controller] message in
            switch message {
            case .roots(let roots):
                controller.directoryURLs = Set(roots)
            case .status(let status, let url):
                controller.setBadgeIdentifier(Self.statuses.contains(status) ? status : "", for: url)
            }
        }
    }

    override func requestBadgeIdentifier(for url: URL) {
        link?.ask(url)
    }

    override func menu(for menuKind: FIMenuKind) -> NSMenu? {
        guard menuKind == .contextualMenuForItems || menuKind == .contextualMenuForContainer,
              let title = labels["badge.open"]
        else { return nil }
        let menu = NSMenu(title: "")
        menu.addItem(withTitle: title, action: #selector(showApp(_:)), keyEquivalent: "")
        return menu
    }

    @objc private func showApp(_ sender: Any?) {
        if let url = controller.selectedItemURLs()?.first ?? controller.targetedURL() {
            link?.show(url)
        }
    }

    private static func labels() -> [String: String] {
        guard let file = Bundle.main.url(forResource: "copy", withExtension: "json"),
              let data = try? Data(contentsOf: file),
              let labels = try? JSONDecoder().decode([String: String].self, from: data)
        else { return [:] }
        return labels
    }

    private static func socket() -> String? {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "ArchivalSyncAppGroup") as? String else {
            return nil
        }
        let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
        return container?.appendingPathComponent("badges.sock").path
    }
}

enum Message {
    /// The synced folders.
    case roots([URL])
    case status(String, URL)
}

/// A connection to the app's badge socket, made again whenever it drops.
final class Link {
    private static let retry: TimeInterval = 3
    private let path: String
    private let receive: (Message) -> Void
    private let queue = DispatchQueue(label: "dev.archival.sync.finder.link")
    private var reading: DispatchSourceRead?
    private var unread = Data()

    init(path: String, receive: @escaping (Message) -> Void) {
        self.path = path
        self.receive = receive
        queue.async { self.connect() }
    }

    func ask(_ url: URL) {
        queue.async { self.send("status\t\(url.path)\n") }
    }

    func show(_ url: URL) {
        queue.async { self.send("show\t\(url.path)\n") }
    }

    private func connect() {
        let descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let capacity = MemoryLayout.size(ofValue: address.sun_path)
        guard descriptor >= 0, path.utf8.count < capacity else {
            close(descriptor)
            return
        }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.utf8) }
        var on: Int32 = 1
        setsockopt(descriptor, SOL_SOCKET, SO_NOSIGPIPE, &on, socklen_t(MemoryLayout<Int32>.size))
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connected == 0 else {
            close(descriptor)
            queue.asyncAfter(deadline: .now() + Self.retry) { self.connect() }
            return
        }
        let source = DispatchSource.makeReadSource(fileDescriptor: descriptor, queue: queue)
        source.setEventHandler { self.read(descriptor) }
        source.setCancelHandler { close(descriptor) }
        reading = source
        source.resume()
        send("watch\n")
    }

    private func send(_ line: String) {
        guard let reading else { return }
        let descriptor = Int32(reading.handle)
        let sent = line.utf8CString.withUnsafeBytes { write(descriptor, $0.baseAddress, $0.count - 1) }
        if sent < 0 { dropped() }
    }

    private func read(_ descriptor: Int32) {
        var bytes = [UInt8](repeating: 0, count: 16384)
        let count = Darwin.read(descriptor, &bytes, bytes.count)
        guard count > 0 else {
            dropped()
            return
        }
        unread.append(contentsOf: bytes[..<count])
        while let end = unread.firstIndex(of: 0x0A) {
            let line = String(decoding: unread[unread.startIndex..<end], as: UTF8.self)
            unread.removeSubrange(unread.startIndex...end)
            if line == "roots" || line.hasPrefix("roots\t") {
                let paths = line.split(separator: "\t").dropFirst()
                deliver(.roots(paths.map { URL(fileURLWithPath: String($0)) }))
                continue
            }
            let fields = line.split(separator: "\t", maxSplits: 2, omittingEmptySubsequences: false).map(String.init)
            switch (fields.first, fields.count) {
            case ("status", 3):
                deliver(.status(fields[1], URL(fileURLWithPath: fields[2])))
            default:
                break
            }
        }
    }

    private func dropped() {
        reading?.cancel()
        reading = nil
        unread.removeAll()
        deliver(.roots([]))
        queue.asyncAfter(deadline: .now() + Self.retry) { self.connect() }
    }

    private func deliver(_ message: Message) {
        DispatchQueue.main.async { self.receive(message) }
    }
}
