#!/bin/bash
# Everything the Xcode project needs generated before it builds.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
export PATH="/opt/homebrew/bin:/usr/local/bin:${PATH}"
node "${HERE}/copy.mjs"
"${HERE}/build-rust.sh"
