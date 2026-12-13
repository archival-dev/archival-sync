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

`release.sh` builds the universal Release app signed with the team's Developer ID Application certificate, hardened runtime and a secure timestamp, checks the signature, and writes `build/dist/Archival Sync <version>.dmg`, signed. With `NOTARY_PROFILE` it submits the disk image to Apple's notary service, waits, and staples the ticket. The profile is one stored with `xcrun notarytool store-credentials`. `SIGNING_IDENTITY` picks another certificate. The version comes from `MARKETING_VERSION` in `Config/Config.xcconfig`, which is also the build number (`CFBundleVersion`) Sparkle orders releases by, so every release needs a higher one.

Xcode leaves the helpers inside `Sparkle.framework` (`Autoupdate`, `Updater.app` and the two XPC services) ad hoc signed, so `release.sh` signs each with the Developer ID certificate, then the framework, then the app.

## Updates

The app updates itself with [Sparkle](https://sparkle-project.org). `Config/Config.xcconfig` sets both things it needs:

- `SPARKLE_FEED_URL` (`SUFeedURL`): the appcast on the latest published GitHub release, `appcast-macos.xml`, or `appcast-cloud-macos.xml` when `ARCHIVAL_SYNC_FEATURES` is `cloud`.
- `SPARKLE_PUBLIC_ED_KEY` (`SUPublicEDKey`): the public half of the EdDSA key the appcasts are signed with. While it is empty the app is built without an updater and has no "Check for Updates…" in its menu.

The app is not sandboxed, so it uses none of Sparkle's sandboxing setup. An update replaces the app where it is and opens it again; Finder then loads the new version's extension, which finds the app at the same socket.

The release workflow writes each appcast with `appcast.sh`:

```bash
SPARKLE_ED_PRIVATE_KEY=<private key> ./appcast.sh <disk image> <URL of the folder it will download from> <appcast.xml>
```

It signs the disk image with the private key and fails if that key is not the pair of the `SUPublicEDKey` inside the disk image's app.

### Making the key pair

Once, on a Mac, after a build has fetched Sparkle's tools into `build/`:

```bash
./build/SourcePackages/artifacts/sparkle/Sparkle/bin/generate_keys --account archival-sync
```

That makes the key pair, keeps the private key in the login Keychain and prints the public key: put it in `SPARKLE_PUBLIC_ED_KEY` in `Config/Config.xcconfig` and commit it. Then give the private key to the release workflow as the `SPARKLE_ED_PRIVATE_KEY` secret, and delete the exported file:

```bash
./build/SourcePackages/artifacts/sparkle/Sparkle/bin/generate_keys --account archival-sync -x sparkle-private.key
```

```bash
gh secret set SPARKLE_ED_PRIVATE_KEY --repo archival-dev/archival-sync < sparkle-private.key
```

```bash
rm sparkle-private.key
```

Keep the Keychain item backed up. An installed app only accepts updates signed with the key it was built with, so losing the private key means every installed copy has to be replaced by hand.

## Configuration

`Config/Config.xcconfig` holds the bundle identifier, team, app group, version, update settings and `ARCHIVAL_SYNC_FEATURES`. Leave the features empty for an app that syncs with a bucket; set `cloud` for one that syncs with the hosted service. `ARCHIVAL_SYNC_FEATURES=cloud` in the environment of `build.sh` or `release.sh` does the same for one build. `ARCHIVAL_SYNC_SERVICE` in the app's environment points a `cloud` build at another deployment of the service.

The app and the Finder extension must be signed by the same team: they meet at `badges.sock` in the app group's container.

## Layout

- `App/`: the app. `Model.swift` holds the latest state and implements the engine's `Shell`; `Views/` has one file per screen.
- `Config/`: build settings, Info.plist additions and entitlements for both targets.
- `ArchivalSync.xcodeproj`: two targets, the app and `ArchivalSyncFinder`, which compiles `apps/finder/FinderSync.swift` and is embedded in `Contents/PlugIns`.
- `ArchivalSyncKit/`: the Swift package that wraps the engine's static library.
