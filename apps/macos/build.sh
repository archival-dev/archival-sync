#!/bin/bash
# Builds Archival Sync.app into apps/macos/build. Usage: [ARCHIVAL_SYNC_FEATURES=cloud] build.sh [Debug|Release] [xcodebuild settings…]
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
export CONFIGURATION="${1:-Debug}"
"${HERE}/scripts/prebuild.sh"
xcodebuild -project "${HERE}/ArchivalSync.xcodeproj" -scheme "Archival Sync" \
  -configuration "${CONFIGURATION}" -derivedDataPath "${HERE}/build" \
  ${ARCHIVAL_SYNC_FEATURES:+"ARCHIVAL_SYNC_FEATURES=${ARCHIVAL_SYNC_FEATURES}"} "${@:2}" build
echo "${HERE}/build/Build/Products/${CONFIGURATION}/Archival Sync.app"
