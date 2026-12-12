"""Marks everything in the synced folders with the status the running Archival Sync app reports,
in GNOME Files, Nemo and Caja. The file manager is the one whose extension folder holds this file.
"""

import importlib
import os
import socket

from gi.repository import GLib, GObject

SOCKET = os.path.join(GLib.get_user_runtime_dir(), "app", "dev.archival.sync", "badges.sock")
STATUSES = ("synced", "syncing", "waiting", "checked-out", "error")
EMBLEM = "dev.archival.sync.badge-{}"
OPEN = "Open in Archival Sync"
RETRY_SECONDS = 3
SEEN = 4096

_MANAGERS = {"nautilus-python": "Nautilus", "nemo-python": "Nemo", "caja-python": "Caja"}
_folder = os.path.basename(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
_manager = _MANAGERS.get(_folder)
FileManager = importlib.import_module("gi.repository." + _manager) if _manager else None


def sendable(path):
    """Whether the app can be asked about `path`: its lines are UTF-8, a field to a tab."""
    try:
        path.encode("utf-8")
    except UnicodeEncodeError:
        return False
    return "\t" not in path and "\n" not in path


class Link:
    """A connection to the app's badge socket, made again whenever it drops."""

    def __init__(self, on_roots, on_status):
        self.on_roots = on_roots
        self.on_status = on_status
        self.socket = None
        self.watch = None
        self.unread = b""
        self.connect()

    def connect(self):
        link = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        link.settimeout(1)
        try:
            link.connect(SOCKET)
        except OSError:
            link.close()
            GLib.timeout_add_seconds(RETRY_SECONDS, self.connect)
            return False
        self.socket = link
        conditions = GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR
        self.watch = GLib.io_add_watch(link.fileno(), GLib.PRIORITY_DEFAULT, conditions, self.read)
        self.send("watch")
        return False

    def ask(self, path):
        self.send("status\t" + path)

    def show(self, path):
        self.send("show\t" + path)

    def send(self, line):
        if self.socket is None:
            return
        try:
            self.socket.sendall(line.encode("utf-8") + b"\n")
        except OSError:
            self.dropped()

    def read(self, _descriptor, _condition):
        try:
            received = self.socket.recv(65536)
        except OSError:
            received = b""
        if not received:
            self.dropped()
            return False
        *lines, self.unread = (self.unread + received).split(b"\n")
        for line in lines:
            fields = line.decode("utf-8", "replace").split("\t")
            if fields[0] == "roots":
                self.on_roots(fields[1:])
            elif fields[0] == "status" and len(fields) == 3:
                self.on_status(fields[2], fields[1])
        return True

    def dropped(self):
        if self.socket is None:
            return
        GLib.source_remove(self.watch)
        self.socket.close()
        self.socket = None
        self.unread = b""
        self.on_roots([])
        GLib.timeout_add_seconds(RETRY_SECONDS, self.connect)


class Badges:
    """The status of each path asked about, and which paths to draw again as statuses arrive."""

    def __init__(self, redraw):
        self.redraw = redraw
        self.roots = []
        self.statuses = {}
        # Paths shown while no synced folder held them, to draw again once one does.
        self.seen = {}
        self.link = Link(self.set_roots, self.set_status)

    def within(self, path):
        return any(path == root or path.startswith(root + "/") for root in self.roots)

    def status(self, path):
        """The status to draw for `path` now. One not known yet is asked for and drawn later."""
        if not sendable(path):
            return None
        if not self.within(path):
            self.seen.pop(path, None)
            self.seen[path] = True
            if len(self.seen) > SEEN:
                del self.seen[next(iter(self.seen))]
            return None
        if path not in self.statuses:
            self.statuses[path] = None
            self.link.ask(path)
        return self.statuses[path]

    def set_roots(self, roots):
        self.roots = roots
        dropped = [path for path in self.statuses if not self.within(path)]
        added = [path for path in self.seen if self.within(path)]
        for path in dropped:
            del self.statuses[path]
        for path in added:
            del self.seen[path]
        for path in dropped + added:
            self.redraw(path)

    def set_status(self, path, status):
        status = status if status in STATUSES else None
        if not self.within(path) or self.statuses.get(path) == status:
            return
        self.statuses[path] = status
        self.redraw(path)

    def show(self, path):
        self.link.show(path)


def _path(file):
    if file.get_uri_scheme() != "file":
        return None
    return file.get_location().get_path()


if FileManager is not None:

    class ArchivalSync(GObject.GObject, FileManager.InfoProvider, FileManager.MenuProvider):
        def __init__(self):
            super().__init__()
            self.badges = Badges(self.redraw)

        def redraw(self, path):
            file = FileManager.FileInfo.lookup_for_uri(GLib.filename_to_uri(path, None))
            if file is not None:
                file.invalidate_extension_info()

        def update_file_info(self, file):
            path = _path(file)
            status = self.badges.status(path) if path else None
            if status:
                file.add_emblem(EMBLEM.format(status))
            return FileManager.OperationResult.COMPLETE

        # GNOME Files passes the files alone; Nemo and Caja pass their window first.
        def get_file_items(self, *arguments):
            files = arguments[-1]
            return self.items("file", files[0]) if files else []

        def get_background_items(self, *arguments):
            return self.items("folder", arguments[-1])

        # The two menus' items share the file manager's actions, which go by name.
        def items(self, menu, file):
            path = _path(file)
            if not path or not sendable(path) or not self.badges.within(path):
                return []
            item = FileManager.MenuItem(name="ArchivalSync::open_" + menu, label=OPEN)
            item.connect("activate", lambda _item: self.badges.show(path))
            return [item]
