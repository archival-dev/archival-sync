#!/bin/bash
# Writes the Sparkle appcast that offers one disk image as an update, signed with the EdDSA private
# key in SPARKLE_ED_PRIVATE_KEY. The key must be the pair of the SUPublicEDKey the app was built with.
# Usage: SPARKLE_ED_PRIVATE_KEY=… appcast.sh <disk image> <URL of the folder it downloads from> <appcast.xml>
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
DMG="$1"
PREFIX="${2%/}/"
OUT="$3"
GENERATE="${HERE}/build/SourcePackages/artifacts/sparkle/Sparkle/bin/generate_appcast"

[ -n "${SPARKLE_ED_PRIVATE_KEY:-}" ] || { echo "SPARKLE_ED_PRIVATE_KEY is not set." >&2; exit 1; }
[ -x "${GENERATE}" ] || { echo "No ${GENERATE}: build the app first." >&2; exit 1; }

WORK="$(mktemp -d)"
trap 'rm -rf "${WORK}"' EXIT
cp "${DMG}" "${WORK}/"
printf '%s' "${SPARKLE_ED_PRIVATE_KEY}" | "${GENERATE}" --ed-key-file - \
  --download-url-prefix "${PREFIX}" --maximum-deltas 0 -o "${WORK}/appcast.xml" "${WORK}"
grep -q 'sparkle:edSignature=' "${WORK}/appcast.xml" || { echo "The appcast has no signed update in it." >&2; exit 1; }
mv "${WORK}/appcast.xml" "${OUT}"
echo "${OUT}"
