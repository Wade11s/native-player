#!/usr/bin/env bash
# Audit a Mach-O executable or dylib for this Mac app:
#   * it must really be Mach-O and contain the required architecture,
#   * every dylib it loads must be /usr/lib/… or /System/Library/… (or an
#     @rpath bundle library named with --allow-rpath and present in --bundle-dir,
#     which is audited recursively),
#   * with --forbid-homebrew-rpath, no LC_RPATH may keep a developer prefix.
#
#   scripts/audit_dylib_deps.sh PATH [--arch arm64|x86_64|universal]
#                                  [--forbid-homebrew-rpath]
#                                  [--allow-rpath NAME] [--bundle-dir DIR]
#
# Exits 0 and prints "OK audit: …" only when every rule passes.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec /usr/bin/python3 "$SCRIPT_DIR/macos_packaging.py" audit-dylib "$@"
