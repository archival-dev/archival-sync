# Archival Sync for macOS

A SwiftUI app over the engine crate. It draws each `State` the engine gives it and sends `Event`s back; it keeps nothing of its own beyond text being typed into a form.

## Build

```bash
./build.sh
```

```bash
./build.sh Release
```

`build.sh` runs `scripts/prebuild.sh` and then `xcodebuild`. Debug links the engine for this Mac's architecture; Release links a universal library. Run `scripts/prebuild.sh` once before opening `ArchivalSync.xcodeproj` in Xcode: the project needs the files it generates. After that, the scheme runs it before every build.

`scripts/prebuild.sh` generates:

- `ArchivalSyncKit/ArchivalSyncFFI.xcframework` and the Swift files in `ArchivalSyncKit/Sources/ArchivalSyncKit/`: `crates/archival-sync-uniffi` and its UniFFI Swift bindings.
- `App/Generated/Localizable.xcstrings` and `App/Generated/Copy.swift`: the wording in `copy/en.json`, as a String Catalog and one Swift accessor per key.
- `Config/FinderCopy.json`: the badge labels the Finder extension shows.

It needs Rust with the `aarch64-apple-darwin` and `x86_64-apple-darwin` targets, Node and Xcode.

## Release

```bash
NOTARY_PROFILE=<profile> ./release.sh
```

`release.sh` builds the universal Release app signed with the team's Developer ID Application certificate, hardened runtime and a secure timestamp, checks the signature, and writes `build/dist/Archival Sync <version>.dmg`, signed. With `NOTARY_PROFILE` it submits the disk image to Apple's notary service, waits, and staples the ticket. The profile is one stored with `xcrun notarytool store-credentials`. `SIGNING_IDENTITY` picks another certificate. The version comes from `MARKETING_VERSION` and `CURRENT_PROJECT_VERSION` in `Config/Config.xcconfig`.

## Configuration

`Config/Config.xcconfig` holds the bundle identifier, team, app group, version and `ARCHIVAL_SYNC_FEATURES`. Leave the features empty for an app that syncs with a bucket; set `cloud` for one that syncs with the hosted service. `ARCHIVAL_SYNC_FEATURES=cloud` in the environment of `build.sh` or `release.sh` does the same for one build. `ARCHIVAL_SYNC_SERVICE` in the app's environment points a `cloud` build at another deployment of the service.

The app and the Finder extension must be signed by the same team: they meet at `badges.sock` in the app group's container.

## Layout

- `App/`: the app. `Model.swift` holds the latest state and implements the engine's `Shell`; `Views/` has one file per screen.
- `Config/`: build settings, Info.plist additions and entitlements for both targets.
- `ArchivalSync.xcodeproj`: two targets, the app and `ArchivalSyncFinder`, which compiles `apps/finder/FinderSync.swift` and is embedded in `Contents/PlugIns`.
- `ArchivalSyncKit/`: the Swift package that wraps the engine's static library.
