#!/bin/bash
# Builds crates/archival-sync-uniffi for macOS and writes its Swift bindings into ArchivalSyncKit.
# Debug builds the host architecture; Release builds a universal library.
set -euo pipefail

HERE="$(cd "$(dirname "$0")/.." && pwd)"
ROOT="$(cd "${HERE}/../.." && pwd)"
KIT="${HERE}/ArchivalSyncKit"
export PATH="${HOME}/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:${PATH}"
export MACOSX_DEPLOYMENT_TARGET=14.0

FLAGS=()
if [ "${CONFIGURATION:-Debug}" = "Release" ]; then
  PROFILE=release
  FLAGS+=(--release)
  TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
else
  PROFILE=debug
  case "$(uname -m)" in
    arm64) TARGETS=(aarch64-apple-darwin) ;;
    *) TARGETS=(x86_64-apple-darwin) ;;
  esac
fi
if [ -n "${ARCHIVAL_SYNC_FEATURES:-}" ]; then
  FLAGS+=(--features "${ARCHIVAL_SYNC_FEATURES}")
fi

cd "${ROOT}"
TARGET_DIR="${CARGO_TARGET_DIR:-${ROOT}/target}"
LIBRARIES=()
for target in "${TARGETS[@]}"; do
  cargo build -p archival-sync-uniffi --lib --target "${target}" ${FLAGS[@]+"${FLAGS[@]}"}
  LIBRARIES+=("${TARGET_DIR}/${target}/${PROFILE}/libarchival_sync_uniffi.a")
done

GENERATED="${TARGET_DIR}/archival-sync-uniffi-swift"
LIBRARY="${GENERATED}/libarchival_sync_uniffi.a"
mkdir -p "${GENERATED}/headers" "${KIT}/Sources/ArchivalSyncKit"
lipo -create "${LIBRARIES[@]}" -output "${LIBRARY}.new"
if [ -d "${KIT}/ArchivalSyncFFI.xcframework" ] && cmp -s "${LIBRARY}.new" "${LIBRARY}"; then
  exit 0
fi
mv "${LIBRARY}.new" "${LIBRARY}"
rm -rf "${KIT}/ArchivalSyncFFI.xcframework"
cargo run -q -p archival-sync-uniffi --features bindgen --bin uniffi-bindgen -- generate \
  --library "${LIBRARIES[0]}" --language swift --out-dir "${GENERATED}"
rm -f "${GENERATED}/headers/"* "${KIT}/Sources/ArchivalSyncKit/"*.swift
mv "${GENERATED}/"*FFI.h "${GENERATED}/headers/"
cat "${GENERATED}/"*FFI.modulemap > "${GENERATED}/headers/module.modulemap"
mv "${GENERATED}/"*.swift "${KIT}/Sources/ArchivalSyncKit/"
xcodebuild -create-xcframework \
  -library "${LIBRARY}" -headers "${GENERATED}/headers" \
  -output "${KIT}/ArchivalSyncFFI.xcframework" >/dev/null
