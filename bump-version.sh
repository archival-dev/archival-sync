#!/bin/bash
# Runs the tests, sets the version every app carries, commits it and tags the commit.
# Usage: bump-version.sh X.Y.Z
set -euo pipefail
cd "$(dirname "$0")"

VERSION="${1:-}"
[[ "${VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
  echo "Usage: $0 X.Y.Z" >&2
  exit 1
}
TAG="v${VERSION}"

[ -z "$(git status --porcelain)" ] || { echo "The working tree has uncommitted changes." >&2; exit 1; }
! git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null || { echo "${TAG} already exists." >&2; exit 1; }

cargo test
cargo test -p archival-sync-app --features folder
cargo test -p archival-sync-uniffi --no-default-features --features cloud

sed -i.bak "s/^MARKETING_VERSION = .*/MARKETING_VERSION = ${VERSION}/" apps/macos/Config/Config.xcconfig
sed -i.bak "s:<Version>.*</Version>:<Version>${VERSION}</Version>:" apps/windows/Directory.Build.props
perl -pi.bak -e '$done ||= s/^version = ".*"/version = "'"${VERSION}"'"/' apps/linux/Cargo.toml
rm apps/macos/Config/Config.xcconfig.bak apps/windows/Directory.Build.props.bak apps/linux/Cargo.toml.bak

grep -qx "MARKETING_VERSION = ${VERSION}" apps/macos/Config/Config.xcconfig
grep -q "<Version>${VERSION}</Version>" apps/windows/Directory.Build.props
grep -qx "version = \"${VERSION}\"" apps/linux/Cargo.toml

cargo update --workspace

git add apps/macos/Config/Config.xcconfig apps/windows/Directory.Build.props apps/linux/Cargo.toml Cargo.lock
git commit -m "Release ${VERSION}"
git tag -a "${TAG}" -m "Archival Sync ${VERSION}"

echo "Tagged ${TAG}. Push it to start the release: git push origin HEAD ${TAG}"
