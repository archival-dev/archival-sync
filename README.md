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
  network it hosts.
- `crates/archival-sync-client` — a machine in a network: capture, sync, apply
  main, pins.
- `crates/archival-sync-app` — the app itself: its state, the events a person
  can send it, and everything that happens between the two. Each host below
  draws the state and sends events.
- `crates/archival-sync-badges` — how a file manager's extension asks the running
  app for the status of paths, and the app's end of it.
- `crates/archival-sync-uniffi` — the app for the SwiftUI and WinUI hosts,
  through UniFFI.
- `apps/ui` — the UI, as views of the app's state.
- `apps/desktop` — the host that runs the app in a tray icon and a window that
  shows the UI.
- `apps/finder` — the Finder Sync extension that badges synced folders on
  macOS.
- `apps/explorer` — the icon overlay handler that badges them in Explorer on
  Windows.
- `apps/windows` — the native Windows app (WinUI 3) and its installer.

## The app and its hosts

`archival-sync-app` holds all behavior. A host implements `Host` (draw a state,
keep a few values between runs, save a file, pick a folder, open an address),
constructs an `App`, and sends it `Event`s. `State` is everything a UI shows; a
UI keeps nothing of its own.

Features choose what the app does, and a build enables `folder`, `cloud` or
both:

- `folder` — keeps folders on this machine synced, each with its own network,
  and checks revisions out into them.
- `cloud` — the hosted service in place of a bucket: with `folder`, setup
  enrolls the machine with the service; without, the app signs in and shows the
  account's networks, members and devices.
- `wasm` — the bindings a browser page drives the app through.
- `typescript` — `npm run gen-types` in `apps/ui` writes `State` and `Event` to
  `src/brain.d.ts`.
- `uniffi` — `State`, `Event` and what they hold as UniFFI types, which
  `crates/archival-sync-uniffi` exports to the Swift and C# apps.

`cargo run -p archival-sync-app --example headless --features folder --
<folder>` runs the app with no window: events arrive as JSON lines on stdin and
each state leaves as a JSON line on stdout.

## Development

```bash
cargo test
cargo test -p archival-sync-app --features folder
cargo test --release -- --ignored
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

A network lives in a bucket: every machine that connects to the same bucket and
prefix is a member of it, and replicates it. The desktop app's setup asks for
the bucket's endpoint, region, name, prefix and an access key.

## Collaboration

Every machine in a network can change, reset and promote any file. Each machine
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
- **Removal from a hosted network.** A machine whose device is revoked, or whose
  member leaves or is removed, stops syncing its folder when the service next
  refuses it credentials, and shows that it is no longer in the network. Its
  files stay, and so does what it had pushed.

## Desktop app

```bash
cd apps/desktop && npm install && npm run dev
```

The app lives in the menu bar on macOS and the system tray on Windows and Linux,
with no dock or taskbar entry, and keeps any number of folders synced, each with
its own network. Its window, which shows one folder's network at a time, opens
from the tray menu, and by itself only while no folder is set up. Setup asks for
a folder, then either connects it to a bucket (storing the access key in the
folder's `.archival-sync`) or opens a folder that is already a member of a
network. A folder cannot be a synced folder, be inside one, or hold one.

Settings lists the synced folders, shows another one's network, adds a folder,
and stops syncing one. A folder that is no longer synced keeps its files and its
`.archival-sync`, has no badges, and can be added again as a folder that is
already a member of a network. `npm run build` makes the installable app.

## Windows app

`apps/windows` is the native Windows app: C# and WinUI 3 over
`archival-sync-uniffi`, unpackaged and self-contained, for Windows 10 1809 and
later on x64 and ARM64. It starts with only a notification-area icon; the main
window (Activity, Files, History) opens from it, by itself when no folder is set
up, and when a revision of yours is replaced. Settings is a window of its own.
The windows draw the brain's latest `State` and send it every action as an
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
in `%APPDATA%\dev.archival.sync`, where the Tauri app keeps them, and serves the
same badge pipe, so the two cannot run at once. Its words are
`apps/ui/copy/en.json`, embedded in `ArchivalSync.Core`: XAML uses
`{copy:T Key=…}` and code `Copy.T(key, …)`, and a test fails on any key the app
names that the file lacks.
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
launched again. Settings is its own window, opened from the window's menu. The
Flatpak has access to the home folder, because a folder is watched in place.

`apps/linux/Dockerfile` builds an image with the minimum GTK and libadwaita and
a virtual display, for building and running the app from another system:

```bash
docker build -t archival-sync-linux-dev apps/linux
docker run --rm -v "$PWD":/src archival-sync-linux-dev cargo build -p archival-sync-linux
```

## File manager badges

Every file and folder in a synced folder has a status, and Finder and Explorer
badge it:

- `synced` — the content on disk is recorded, pushed, and main's.
- `syncing` — the content on disk is not recorded or not pushed yet.
- `waiting` — main has other content, held back while the file is open in
  another program or was edited in this machine's open session.
- `checked-out` — held at an older revision.
- `error` — not recorded or pushed, and the last sync failed.

A folder has the least settled status of anything in it. Nothing in a folder
has a status while its network cannot be reached; any other failed sync, a
network whose owner's plan does not let it sync included, is `error`. In
Finder, the menu of anything in a synced folder has an item that opens its history in the app. The app works the
statuses out (`App::file_status`, `Host::statuses_changed`); the desktop app
serves them to the extensions with `archival-sync-badges`, whose `lib.rs`
describes the messages.

On macOS, `npm run build` in `apps/desktop` runs `apps/finder/build.mjs`, which
compiles `FinderSync.swift` into `ArchivalSyncFinder.appex` and signs it, and the
bundle carries it in `Contents/PlugIns`. The extension is sandboxed, so it
reaches the app through a socket in an app group container, and macOS lets the
app into that container only when both are signed by the group's team:

```bash
cd apps/desktop && APPLE_SIGNING_IDENTITY="Developer ID Application: …" npm run build
```

The group is `<team>.dev.archival.sync`, or `ARCHIVAL_SYNC_APP_GROUP`. A build
without an identity carries an extension signed ad hoc, which Finder lists and
which badges nothing. A person turns the extension on in System Settings; while
it is off, the settings screen says so and has a button that opens the list of
Finder extensions (`Event::Badges`, `Event::OpenBadgeSettings`).

On Windows, `npm run build` runs `apps/explorer/build.mjs`, which builds
`archival_sync_explorer.dll`; the NSIS installer carries it with its icons and
registers it with `regsvr32`, which writes to `HKEY_LOCAL_MACHINE` and so needs
an installer running for all users. The handler asks the app over a named pipe.

The badge images are drawn in `apps/finder/badges/<status>.svg`, rendered to
`<status>.png` beside them for Finder and to `apps/explorer/badges/<status>.ico`
for Explorer, where the badge sits in the icon's lower left quarter. Their labels are the `badge.<status>`
strings in `apps/ui/copy/en.json`.

## UI

```bash
cd apps/ui && npm install && npm run build
```

`npm run build` makes the bundle the desktop app's window shows, and `npm run
gen-types` regenerates its TypeScript types after a change to the app's state or
events. Every string the UI shows lives in `apps/ui/copy/en.json`; `npm run
copy:todo` lists the ones still holding a placeholder and where each appears.

`src/app.ts` exports `start`, which takes the views and copy for any screens a
page adds markup for.

## Cloud builds

The `cloud` feature builds the desktop app for the hosted service
(https://sync.archival.dev): in place of bucket settings, its setup opens the
browser for a member of a network to approve the machine, and the service mints
the bucket credentials the machine syncs with. `ARCHIVAL_SYNC_SERVICE` names a
deployment other than https://sync.archival.dev.

```bash
cd apps/desktop && npm run build:cloud
```
