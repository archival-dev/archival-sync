# Archival Sync for Windows

The native Windows app: C# and WinUI 3 over `crates/archival-sync-uniffi`, unpackaged and
self-contained, for Windows 10 1809 (build 17763) and later on x64 and ARM64.

- `ArchivalSync.Core` (net10.0, no WinUI): the C# bindings `build.ps1` writes to `Generated/`,
  the copy helper, which screen shows for a state, the history graph's geometry, and formatting.
- `ArchivalSync.Core.Tests`: xunit tests of those, including one that fails on any copy key the
  app names that `en.json` lacks.
- `ArchivalSync.App`: the notification-area icon, the main window (Activity, Files, History) and
  the Settings window.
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
two DLLs and the installers.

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
