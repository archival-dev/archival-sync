#!/bin/bash
# Builds, signs and packages Archival Sync for download: a Developer ID signed universal app in a
# disk image. When NOTARY_PROFILE names a `notarytool store-credentials` profile, both the app and the
# disk image are notarized and stapled.
# Usage: [NOTARY_PROFILE=…] [SIGNING_IDENTITY="Developer ID Application: …"] release.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
IDENTITY="${SIGNING_IDENTITY:-Developer ID Application}"

security find-identity -v -p codesigning | grep -q "${IDENTITY}" || {
  echo "No \"${IDENTITY}\" certificate in the keychain." >&2
  exit 1
}

"${HERE}/build.sh" Release \
  CODE_SIGN_IDENTITY="${IDENTITY}" \
  CODE_SIGN_INJECT_BASE_ENTITLEMENTS=NO \
  OTHER_CODE_SIGN_FLAGS="--timestamp"

APP="${HERE}/build/Build/Products/Release/Archival Sync.app"
VERSION="$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "${APP}/Contents/Info.plist")"

# Xcode signs Sparkle.framework but leaves the helpers inside it ad hoc signed. Each one gets the
# Developer ID signature, innermost first, and then everything that seals a re-signed bundle.
sign() {
  codesign --force --sign "${IDENTITY}" --options runtime --timestamp "$@"
}
SPARKLE="${APP}/Contents/Frameworks/Sparkle.framework"
sign "${SPARKLE}/Versions/B/XPCServices/Installer.xpc"
sign --preserve-metadata=entitlements "${SPARKLE}/Versions/B/XPCServices/Downloader.xpc"
sign "${SPARKLE}/Versions/B/Autoupdate"
sign "${SPARKLE}/Versions/B/Updater.app"
sign "${SPARKLE}"
sign --preserve-metadata=entitlements "${APP}"
codesign --verify --deep --strict --verbose=2 "${APP}"

DIST="${HERE}/build/dist"
STAGE="${DIST}/stage"
DMG="${DIST}/Archival Sync ${VERSION}.dmg"
mkdir -p "${DIST}"

if [ -n "${NOTARY_PROFILE:-}" ]; then
  APP_ZIP="${DIST}/Archival Sync ${VERSION}.zip"
  rm -f "${APP_ZIP}"
  ditto -c -k --keepParent "${APP}" "${APP_ZIP}"
  xcrun notarytool submit "${APP_ZIP}" --keychain-profile "${NOTARY_PROFILE}" --wait
  rm -f "${APP_ZIP}"
  xcrun stapler staple "${APP}"
fi

[ ! -e "${STAGE}" ] || mv "${STAGE}" "${STAGE}.$(date +%s)"
[ ! -e "${DMG}" ] || mv "${DMG}" "${DMG}.$(date +%s)"
mkdir -p "${STAGE}"
ditto "${APP}" "${STAGE}/Archival Sync.app"
ln -s /Applications "${STAGE}/Applications"
hdiutil create -volname "Archival Sync" -srcfolder "${STAGE}" -format UDZO -ov "${DMG}"
codesign --sign "${IDENTITY}" --timestamp "${DMG}"

if [ -n "${NOTARY_PROFILE:-}" ]; then
  xcrun notarytool submit "${DMG}" --keychain-profile "${NOTARY_PROFILE}" --wait
  xcrun stapler staple "${DMG}"
  spctl --assess --type open --context context:primary-signature --verbose=2 "${DMG}"
else
  echo "Not notarized: set NOTARY_PROFILE to submit it." >&2
fi
echo "${DMG}"
