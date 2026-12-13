#!/bin/bash
# Builds a signed apt repository from .deb files, using the secret key in the GPG keyring.
# Usage: GPG_PASSPHRASE=… apt-repo.sh OUTPUT_DIR PACKAGE.deb…
set -euo pipefail
out="$1"
shift
mkdir -p "${out}/pool/main" "${out}/dists/stable/main"
cp "$@" "${out}/pool/main/"
cd "${out}"

for arch in amd64 arm64; do
  dir="dists/stable/main/binary-${arch}"
  mkdir -p "${dir}"
  apt-ftparchive --arch "${arch}" packages pool/main > "${dir}/Packages"
  grep -q '^Package: ' "${dir}/Packages" || { echo "No ${arch} package." >&2; exit 1; }
  gzip -9nk "${dir}/Packages"
done

release="$(apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=Archival \
  -o APT::FTPArchive::Release::Label=Archival \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Components=main \
  -o "APT::FTPArchive::Release::Architectures=amd64 arm64" \
  release dists/stable)"
printf '%s\n' "${release}" > dists/stable/Release

gpg --batch --pinentry-mode loopback --passphrase-fd 0 --clearsign \
  --output dists/stable/InRelease dists/stable/Release <<< "${GPG_PASSPHRASE}"
