#!/usr/bin/env bash
# Installs this release's prebuilt Wrenn binary, .desktop entry and icons for the current user
# (~/.local by default), or removes them with --uninstall. Your library is never touched.
#
# Usage: ./install.sh [--prefix DIR] | ./install.sh --uninstall [--prefix DIR]
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "$here/scripts/install-desktop" --bin "$here/wrenn" "$@"
