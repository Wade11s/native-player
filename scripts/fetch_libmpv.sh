#!/usr/bin/env bash
# Download, SHA-256 verify, slice and link MPVKit's 30 static components into
# one self-contained libmpv.2.dylib for macOS (see packaging/mpvkit.lock.json).
#
#   scripts/fetch_libmpv.sh --out-dir DIR [--cache-dir DIR] [--arch arm64|x86_64] [--lock FILE]
#
# All argument handling, verification, extraction and linking live in
# scripts/macos_packaging.py so it is unit-testable; this wrapper only locates
# the interpreter. Never reads credentials and never touches the network except
# for the locked component archives over HTTPS.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec /usr/bin/python3 "$SCRIPT_DIR/macos_packaging.py" fetch-libmpv "$@"
