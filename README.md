# Archival Sync

https://sync.archival.dev

## Technical Description

Archival Sync is a new way of solving for syncing binary files:

- When writing code, we can use git to get granular, attributed, per-file diffs
  when we change things. This makes moving through the history of a repo really
  nice.
- When working on binary data collaboratively (e.g. an ableton live set, a
  davinci resolve project, a photoshop file), it's pretty easy to collaborate on
  the latest version of a file, but pretty hard to see who changed what when.
- When working on binary data alone, it's easy to make irretrievable changes to
  a file. Even when using something like Time Machine, it's hard to see if an
  older revision has something you think you may have accidentally removed.

All these problems are solvable by thinking of file changes as sub-file ranges
of binary edits, and building a tree of changes that syncs as you change it.
Archival Sync groups these changes into "sessions", and actively syncs a local
folder on a per-file basis, and tracks a change tree per file.

## What It Does (for normal humans)

Archival Sync is a little app that runs on your computer and backs up every
change you make to a given folder, then lets you see, download, and restore
every version of the file that ever existed.

## Why?

Years ago I had the wonderful opportunity to work with Attic Labs on a product
called [Noms](https://github.com/attic-labs/noms). This project has always lived
in my memory as a really delightful utility that never found its "killer app".

In the intervening years, I've looked for, found, and was eventually
disappointed by a few syncing services with musical collaboration being their
focus. Splice used to support this, but dropped it as a feature, and the tool I
eventually replaced it with, Boombox, shut down in December 2026. An open source
solution that can't be destroyed, along with a paid service I promise not to
shut down, seemed like a good project for Archival to take on to fill the gap
and offer something that can last forever.

Empowered by an experimental philosophy that [LLMs can act as autocomplete for
writing code behind complex architectural
ideas](https://jesseditson.com/article/llms-are-autoformat) and our "WASM-first"
approach at Archival, I decided to try to re-implement P-trees from Noms in Rust
with heavy LLM assistance, as a proof of concept. This syncing app & product is
a result of that experiment - it syncs fast, and can be built against your own
S3/R2 bucket, or we will backup & sync your files on your behalf with no config,
for super cheap.

## Open Source & Hosted differences

The Open Source app syncs a folder to any S3-API-Compatible bucket (e.g. R2
works out of the box). You can install this app on multiple computers pointed at
the same bucket, and they will stay in sync automatically.

The hosted version has you sign in to your [archival.dev](https://archival.dev)
account and sign up for our managed hosting service, where we'll handle setting
up buckets, collaborators, and allow you to browse/view/download your files from
our web interface and apps.

## Layout

- `crates/archival-sync` — data model, `Store` trait, sync, merge, history
  index, graph layout, and the values the UIs show (`ui`).
- `crates/archival-sync-fs` — `FsStore`, a store in a directory.
- `crates/archival-sync-s3` — `S3Store`, a store in an S3 or R2 bucket.
- `crates/archival-sync-hosted` — the hosted service's API, and a store in a
  folder it hosts.
- `crates/archival-sync-client` — a machine syncing a folder: capture, sync,
  apply main, pins.
- `crates/archival-sync-app` — the app itself: its state, the events a person
  can send it, and everything that happens between the two. Each host below
  draws the state and sends events.
- `crates/archival-sync-badges` — how a file manager's extension asks the running
  app for the status of paths, and the app's end of it.
- `crates/archival-sync-uniffi` — the app for the SwiftUI, WinUI and Kotlin
  hosts, through UniFFI: the desktop app by default, and the hosted service's
  account app for phones when built with `cloud` alone.
- `apps/macos` — the macOS app (SwiftUI).
- `apps/windows` — the Windows app (WinUI 3) and its installer.
- `apps/linux` — the Linux app (GTK 4 and libadwaita).
- `apps/finder` — the Finder Sync extension that badges synced folders on
  macOS.
- `apps/explorer` — the icon overlay handler that badges them in Explorer on
  Windows.
- `copy/en.json` — every string the apps show.

## The app and its hosts

`archival-sync-app` holds all behavior. A host implements `Host` (draw a state,
keep a few values between runs, save a file, pick a folder, open an address),
constructs an `App`, and sends it `Event`s. `State` is everything a UI shows; a
UI keeps nothing of its own.

Features choose what the app does, and a build enables `folder`, `cloud` or
both:

- `folder` — keeps folders on this machine synced, each with its own remote,
  and checks revisions out into them.
- `cloud` — the hosted service in place of a bucket: with `folder`, setup
  enrolls the machine with the service; without, the app signs in and shows the
  account's folders, members and devices.
- `wasm` — the bindings a browser page drives the app through.
- `typescript` — `cargo test -p archival-sync-app --features typescript,folder
  --lib export_types` writes `State` and `Event` as TypeScript to the file
  `ARCHIVAL_SYNC_TYPES` names.
- `uniffi` — `State`, `Event` and what they hold as UniFFI types, which
  `crates/archival-sync-uniffi` exports to the Swift, C# and Kotlin apps.

`archival-sync-uniffi` has the same two features. Its default, `folder`, is the
desktop app, alone or with `cloud`. `--no-default-features --features cloud` is
the mobile build: the account app the web runs, behind a `Shell` that answers
for the member's session and for where a download goes. The iOS and Android
apps that host it are in archival-sync-cloud's `mobile`.

`cargo run -p archival-sync-app --example headless --features folder --
<folder>` runs the app with no window: events arrive as JSON lines on stdin and
each state leaves as a JSON line on stdout.

## Development

```bash
cargo test
cargo test -p archival-sync-app --features folder
cargo test --release -- --ignored
cargo test -p archival-sync-uniffi --no-default-features --features cloud
cargo build --target wasm32-unknown-unknown -p archival-sync-app --features wasm,cloud
```

The S3 tests run when a bucket is configured:

```bash
docker run -d --name archival-sync-minio -p 9100:9000 -e MINIO_ROOT_USER=archival -e MINIO_ROOT_PASSWORD=archival-secret cgr.dev/chainguard/minio:latest server /data
```

```bash
ARCHIVAL_SYNC_S3_ENDPOINT=http://127.0.0.1:9100 ARCHIVAL_SYNC_S3_ACCESS_KEY=archival ARCHIVAL_SYNC_S3_SECRET_KEY=archival-secret cargo test
```

`ARCHIVAL_SYNC_S3_BUCKET` and `ARCHIVAL_SYNC_S3_REGION` name a bucket other than
`archival-sync-test` in `us-east-1`; `ARCHIVAL_SYNC_S3_CREATE_BUCKET=0` uses a
bucket that already exists.

## Connecting a bucket

A folder lives in a bucket: every machine that connects to the same bucket and
prefix syncs it, and replicates it. The desktop app's setup asks for
the bucket's endpoint, region, name, prefix and an access key.

## Collaboration

Every machine syncing a folder can change, reset and promote any file in it. Each machine
records its edits on its own branch, and main is worked out from all of them, so
any two machines with the same commits agree on main.

- **Two edits to one file.** Each edit of a file is a revision made from the one
  the machine had. Main's content for the file is the revision recorded last, by
  the clock of the machine that recorded it and then by commit hash. A revision
  left off main stays in the file's history, where anyone can promote it to
  main. A machine whose clock is wrong wins or loses by that clock.
- **Being replaced.** When main puts other content in place of a revision a
  machine made, other than by an edit made from that revision, the machine
  keeps a notice of who did it and how (a later edit made beside it, a reset, or
  a promotion) until the person dismisses it or promotes their revision. The
  desktop app opens its window when a notice arrives and links each one to the
  revision in the file's history.
- **Work in progress.** Main does not overwrite a file while another program
  has it open, while the machine holds edits to it that main lacks, or while
  the machine's session that edited it is open (15 minutes after its last edit).
- **Reset and promote.** Either is a new revision that any machine can itself
  reset.
- **Names.** A change carries the machine's id and the name of who made it. In a
  bucket both are typed at setup and nothing checks them, and everyone holding
  the bucket's key is an equal member until the key is changed. On the hosted
  service the machine's id is its device's and the name is that of the member
  who approved it.
- **Removal from a hosted folder.** A machine whose device is revoked, or whose
  member leaves or is removed, stops syncing the folder when the service next
  refuses it credentials, and shows that it was removed. Its files stay, and so
  does what it had pushed.

## Desktop apps

Each platform has its own app, and all three draw the same `State` and send the
same `Event`s. The app lives in the menu bar on macOS and the system tray on
Windows and Linux, and keeps any number of folders synced, each with its own
remote. Its window, which shows one folder at a time, opens by itself only while
no folder is set up. Setup asks for a folder, then either connects it to a
bucket (storing the access key in the folder's `.archival-sync`) or opens a
folder that was set up before. A folder cannot be a synced folder, be inside
one, or hold one.

Settings is a window of its own. It lists the synced folders, shows another
one, adds a folder, and stops syncing one. A folder that is no longer synced
keeps its files and its `.archival-sync`, has no badges, and can be added again
as a folder that was set up before.

## macOS app

`apps/macos` is the macOS app: SwiftUI over `archival-sync-uniffi`, with the
Finder extension in `Contents/PlugIns`. `apps/macos/README.md` covers its build,
release and configuration.

```bash
./apps/macos/build.sh
```

The app updates itself with [Sparkle](https://sparkle-project.org). It checks
once a day, and on "Check for Updates…" in its menu, for an appcast on the
latest published GitHub release: `appcast-macos.xml`, or
`appcast-cloud-macos.xml` for the hosted service's app. The update is that
release's disk image, and the app installs it only if its EdDSA signature
matches the public key the app was built with.

## Windows app

`apps/windows` is the native Windows app: C# and WinUI 3 over
`archival-sync-uniffi`, unpackaged and self-contained, for Windows 10 1809 and
later on x64 and ARM64. It starts with only a notification-area icon; the main
window (Activity, Files, History) opens from it, by itself when no folder is set
up, and when a revision of yours is replaced. Settings is a window of its own.
The windows draw the engine's latest `State` and send it every action as an
`Event`; they keep only what is being typed and where they are scrolled.

```powershell
./apps/windows/build.ps1               # x64 and ARM64
./apps/windows/build.ps1 -Arch x64 -NoInstaller
```

`build.ps1` builds the Rust libraries, writes the C# bindings to
`ArchivalSync.Core/Generated` with `uniffi-bindgen-cs` (the `archival-dev` fork,
pinned by commit in the script), runs `ArchivalSync.Core.Tests`, publishes the
app, and makes `apps/windows/dist/ArchivalSync-<arch>-setup.exe` with Inno
Setup. It signs what it builds when `ARCHIVAL_SIGN_THUMBPRINT` names a
code-signing certificate. A build needs Visual Studio's C++ tools (and their
ARM64 tools for ARM64), the Windows SDK, the .NET 10 SDK, Rust with the
`x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` targets, NASM, CMake and
Inno Setup 6.

The installer is per-machine: it registers the Explorer overlay handler, starts
the app at sign-in with `--background` (listed in Settings > Apps > Startup),
and restarts Explorer so it loads the handlers. The app keeps the synced folders
in `%APPDATA%\dev.archival.sync`. Its words are `copy/en.json`, embedded in `ArchivalSync.Core`: XAML uses
`{copy:T Key=…}` and code `Copy.T(key, …)`, and a test fails on any key the app
names that the file lacks.

The app updates itself. It reads a signed Sparkle appcast from the latest
published release when it starts and once a day, and "Check for Updates…" in
the notification-area menu reads it at once. A newer version opens the update
window; installing it downloads that release's installer, verifies its Ed25519
signature against the `UpdatePublicKey` in `apps/windows/Directory.Build.props`,
and runs it silently, which asks for administrator approval and starts the app
again. An empty `UpdatePublicKey` builds an app without an updater.
`apps/windows/README.md` covers the feeds and the key.

## Linux app

`apps/linux` is the app for Linux: GTK 4 and libadwaita widgets that draw each
state of `archival-sync-app` and send it events. It needs GTK 4.14 and
libadwaita 1.5 or later.

```bash
cargo run -p archival-sync-linux                    # add --features cloud for the hosted service
cargo deb -p archival-sync-linux                    # a .deb, with cargo-deb
flatpak-builder --user --install build apps/linux/flatpak/dev.archival.sync.yml
```

It shows a status icon where the desktop has a StatusNotifierItem host (KDE
Plasma, XFCE, and GNOME with the AppIndicator extension) and then starts without
a window once a folder is set up. Elsewhere it opens its window when launched,
keeps syncing after the window is closed, and opens the window again when
launched again. The window refreshes when it is shown and every 15 seconds
while it is. Its header bar shows a spinner while the app is loading or
working, and a warning whose tooltip is the error when the folder's last sync
failed. Settings is its own window, opened from the status icon's menu or the
window's menu; choosing a folder there shows that folder in the main window. The Flatpak has access to the home folder, because a folder is watched
in place.

The `.deb` also installs the file manager extension and its emblems, described
under File manager badges.

`apps/linux/Dockerfile` builds an image with the minimum GTK and libadwaita and
a virtual display, for building and running the app from another system:

```bash
docker build -t archival-sync-linux-dev apps/linux
docker run --rm -v "$PWD":/src archival-sync-linux-dev cargo build -p archival-sync-linux
```

## File manager badges

Every file and folder in a synced folder has a status, and Finder, Explorer,
GNOME Files, Nemo and Caja badge it:

- `synced` — the content on disk is recorded, pushed, and main's.
- `syncing` — the content on disk is not recorded or not pushed yet.
- `waiting` — main has other content, held back while the file is open in
  another program or was edited in this machine's open session.
- `checked-out` — held at an older revision.
- `error` — not recorded or pushed, and the last sync failed.

A folder has the least settled status of anything in it. Nothing in a folder
has a status while its remote cannot be reached; any other failed sync, a
hosted folder whose owner's plan does not let it sync included, is `error`. In
Finder and the Linux file managers, the menu of anything in a synced folder has
an item that opens its history in the app. The app works the
statuses out (`App::file_status`, `Host::statuses_changed`); each app
serves them to the extensions with `archival-sync-badges`, whose `lib.rs`
describes the messages.

On macOS, the app's Xcode project compiles `apps/finder/FinderSync.swift` into
`ArchivalSyncFinder.appex`, and the bundle carries it in `Contents/PlugIns`. The
extension is sandboxed, so it reaches the app through a socket in an app group
container, and macOS lets the app into that container only when both are signed
by the group's team. The group is `<team>.dev.archival.sync`, set in
`apps/macos/Config/Config.xcconfig`. A person turns the extension on in System
Settings; while it is off, Settings says so and has a button that opens the
list of Finder extensions (`Event::Badges`, `Event::OpenBadgeSettings`).

On Windows, `apps/windows/build.ps1` builds `archival_sync_explorer.dll`; the
installer carries it with its icons and registers it under
`HKEY_LOCAL_MACHINE`, which is why it installs for all users. The handler asks
the app over a named pipe.

On Linux, the app listens on
`$XDG_RUNTIME_DIR/app/dev.archival.sync/badges.sock`. That directory is the one
part of the runtime directory a Flatpak shares with programs outside its
sandbox, so the socket is at the same path for every kind of build.
`apps/linux/extensions/archival-sync.py` is the extension for GNOME Files 43 and
later (through nautilus-python), Nemo (nemo-python) and Caja (python-caja): the
same file goes in each one's extension folder, draws a status as the emblem
`dev.archival.sync.badge-<status>`, and adds the menu item. The `.deb` installs
it for all three with the emblems in the hicolor icon theme, and recommends the
Python bindings (`python3-nautilus`, `nemo-python` or `python3-caja`). The
Flatpak exports the emblems. A Flatpak cannot add an extension to a file manager
or install its Python bindings, so with the Flatpak, or an app run from a
checkout, the extension is installed by hand and the file manager restarted:

```bash
# nemo-python or caja-python in place of nautilus-python for Nemo or Caja
install -Dm644 apps/linux/extensions/archival-sync.py ~/.local/share/nautilus-python/extensions/archival-sync.py
# an app run from a checkout has no emblems installed either
for status in synced syncing waiting checked-out error; do
  install -Dm644 apps/finder/badges/$status.svg ~/.local/share/icons/hicolor/scalable/emblems/dev.archival.sync.badge-$status.svg
done
```

While no file manager's extension folder holds the extension, Settings says so
and has a button that opens these instructions.

The badge images are drawn in `apps/finder/badges/<status>.svg`, rendered to
`<status>.png` beside them for Finder and to `apps/explorer/badges/<status>.ico`
for Explorer, where the badge sits in the icon's lower left quarter. The Linux
packages install the SVGs themselves as the emblems. Their labels are the
`badge.<status>` strings in `copy/en.json`.

## Cloud builds

The `cloud` feature builds an app for the hosted service
(https://sync.archival.dev): in place of bucket settings, its setup opens the
browser for a member to approve the machine, either into a new folder of theirs
named after the one it syncs or into a folder they belong to, and the service
mints the bucket credentials the machine syncs with. A hosted folder is only
made this way. `ARCHIVAL_SYNC_SERVICE` names a
deployment other than https://sync.archival.dev.

On macOS set `ARCHIVAL_SYNC_FEATURES = cloud` in
`apps/macos/Config/Config.xcconfig` or in the environment of `build.sh`; on
Windows pass `-Cloud` to `build.ps1`; on Linux build with `--features cloud`.

## Releases

Pushing a `v<version>` tag runs `.github/workflows/release.yml`, which builds
both variants of each app and attaches them to a draft GitHub release. The tag
is the version in `apps/macos/Config/Config.xcconfig`,
`apps/windows/Directory.Build.props` and `apps/linux/Cargo.toml`.

The macOS jobs also attach each disk image's Sparkle appcast, signed with the
EdDSA private key in the `SPARKLE_ED_PRIVATE_KEY` secret. Installed Mac apps
read the appcast from `releases/latest/download/`, which only serves a
published release that is not a prerelease, so they are offered a version once
its draft is published. `apps/macos/README.md` covers making the key pair.

For the Windows app's updates, the `windows` job signs each installer and writes
its appcast (`appcast-windows-<arch>.xml` and `appcast-cloud-windows-<arch>.xml`,
each with a `.signature`) with the Ed25519 private key in the
`SPARKLE_ED_PRIVATE_KEY` secret, and the job fails if `UpdatePublicKey` is set
and the feeds are missing. The appcasts are release assets, so installed apps
see a release only once it is published, and never a prerelease.
