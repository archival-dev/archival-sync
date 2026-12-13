# Archival Sync for Windows

The native Windows app: C# and WinUI 3 over `crates/archival-sync-uniffi`, unpackaged and
self-contained, for Windows 10 1809 (build 17763) and later on x64 and ARM64.

- `ArchivalSync.Core` (net10.0, no WinUI): the C# bindings `build.ps1` writes to `Generated/`,
  the copy helper, which screen shows for a state, the history graph's geometry, formatting, and
  the updater.
- `ArchivalSync.Core.Tests`: xunit tests of those, including one that fails on any copy key the
  app names that `en.json` lacks.
- `ArchivalSync.App`: the notification-area icon, the main window (Activity, Files, History),
  the Settings window and the update window.
- `ArchivalSync.Appcast`: the tool `build.ps1` runs to write and sign the update feeds.
- `installer/archival-sync.iss`: the per-machine Inno Setup installer.

## What a build needs

- Visual Studio 2022 (or its Build Tools) with the C++ tools for x64, plus a Windows 10/11 SDK.
  ARM64 builds also need the `Microsoft.VisualStudio.Component.VC.Tools.ARM64` component and
  the C++ Clang compiler (`Microsoft.VisualStudio.Component.VC.Llvm.Clang`): `aws-lc-sys`
  assembles its ARM64 code with `clang-cl`, which MSVC cannot do.
- The .NET 10 SDK.
- Rust (rustup) with the `x86_64-pc-windows-msvc` target, and `aarch64-pc-windows-msvc` for ARM64.
- NASM and CMake on the path (for `aws-lc-sys`).
- Inno Setup 6 (`ISCC.exe` on the path or in its default install folder).

`build.ps1` installs `uniffi-bindgen-cs` itself, from the `archival-dev` fork at the commit the
script pins, into `target/tools`.

## Building

```powershell
./build.ps1                      # x64 and ARM64, bucket setup
./build.ps1 -Arch x64 -NoInstaller
./build.ps1 -Cloud               # the hosted service's app: setup connects the hosted service
```

It builds `archival-sync-uniffi` and `archival-sync-explorer` per architecture, writes the C#
bindings, runs `ArchivalSync.Core.Tests`, publishes the app to `dist/<arch>/app`, and makes
`dist/ArchivalSync-<arch>-setup.exe` (`ArchivalSync-cloud-<arch>-setup.exe` with `-Cloud`).
Setting `ARCHIVAL_SIGN_THUMBPRINT` to a code-signing certificate's thumbprint signs the app, the
two DLLs and the installers. With an `UpdatePublicKey` in `Directory.Build.props` and its private
half in `SPARKLE_ED_PRIVATE_KEY`, it also writes each installer's update feed to `dist`; see
[Updates](#updates).

For a quick run while working on the app, after one `./build.ps1 -Arch x64 -NoInstaller`:

```powershell
dotnet build ArchivalSync.App -p:Platform=x64 -p:NativeDir=..\..\target\x86_64-pc-windows-msvc\release
```

## How it behaves

It matches the macOS app. The process starts with only the notification-area icon (Open Archival
Sync, Settings, Quit). The main window opens by itself when no folder is set up, when a revision
of yours is replaced, and when Explorer asks to show a path; a second launch opens the first
instance's main window. Settings is a window of its own and answers the confirmation to stop
syncing a folder; every other confirmation is answered in the main window. The windows draw the
engine's latest `State` and send every action as an `Event`; the main window sends `Refresh` when
it opens and every 15 seconds while it is visible.

The installer is per-machine: it registers `archival_sync_explorer.dll` (the Explorer overlay
handlers), starts the app at sign-in with `--background`, adds a Start menu shortcut, and restarts
Explorer so it loads the handlers. The synced folders are kept in `%APPDATA%\dev.archival.sync`;
errors the app cannot show are written to `%LOCALAPPDATA%\dev.archival.sync\error.log`.

## Updates

The app updates itself as the macOS app does with Sparkle: it reads a Sparkle appcast, and both
the appcast and the installer it names must be signed with the project's Ed25519 key.
[NetSparkle](https://github.com/NetSparkleUpdater/NetSparkle) reads the feed, compares versions,
downloads and verifies; `Updater` in `ArchivalSync.Core` wraps it without its windows, since it
has none for WinUI 3, and the app draws its own.

- **Which feed.** NetSparkle does not choose between architectures, so each edition and
  architecture has a feed of its own: `appcast-windows-x64.xml`, `appcast-windows-arm64.xml`,
  `appcast-cloud-windows-x64.xml` and `appcast-cloud-windows-arm64.xml`, each with a
  `.signature` file beside it. An app follows the one for the edition `build.ps1` built it as and
  the architecture it runs as, at
  `https://github.com/archival-dev/archival-sync/releases/latest/download/<feed>`. That address
  only ever leads to a release that is published and not a prerelease, so a draft is not offered.
- **When.** Thirty seconds after the app starts, however it was started, and then whenever a day
  has passed since the feed was last read. Nothing shows unless a newer version is found; then
  the update window opens and the notification-area menu says "Update to <version>…". "Check for
  Updates…" in that menu checks at once and says so when the app is up to date.
- **Installing.** "Install and Restart" downloads the installer to
  `%LOCALAPPDATA%\dev.archival.sync\updates`, verifies its signature, and runs it with
  `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH`. Windows asks for administrator approval,
  because the installer is per-machine; the installer then closes the app, replaces it, restarts
  Explorer, and, for `/RELAUNCH`, starts the app again with `--background` as the person who
  was running it. "Skip This Version" stops the scheduled check from offering that version.
- **Without a key.** An app built with an empty `UpdatePublicKey` has no updater and no menu
  entry, and `build.ps1` writes no feeds.

### The key

One Ed25519 key pair signs the feeds of the macOS and Windows apps. The public key is base64 of
its 32 bytes: `UpdatePublicKey` in `Directory.Build.props` here, `SUPublicEDKey` on macOS. The
private key is base64 of its 32-byte seed, the form Sparkle's `generate_keys -x <file>` exports,
and is only ever the `SPARKLE_ED_PRIVATE_KEY` secret of the GitHub repository:

```bash
gh secret set SPARKLE_ED_PRIVATE_KEY < <file>
```

Sparkle's `generate_keys` makes the pair and prints the public key. Without Sparkle, OpenSSL
makes the same two values:

```bash
openssl genpkey -algorithm ed25519 -out key.pem
openssl pkey -in key.pem -outform DER | tail -c 32 | base64            # SPARKLE_ED_PRIVATE_KEY
openssl pkey -in key.pem -pubout -outform DER | tail -c 32 | base64    # UpdatePublicKey
rm key.pem
```

Apps only accept feeds signed with the key they were built with, so the key cannot be replaced
for apps already installed. `ArchivalSync.Appcast` refuses to sign when the private key is not
the other half of `UpdatePublicKey`.

To try an update by hand, build and install with a lower `<Version>`, then build the real version
with `SPARKLE_ED_PRIVATE_KEY` set, and serve `dist` where `UpdateFeed.Releases` points.
