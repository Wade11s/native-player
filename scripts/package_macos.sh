#!/usr/bin/env bash
# Build the distributable macOS app: bundle MPVKit's libmpv, fix run paths and
# Info.plist, sign inside-out, and write a UDZO DMG with the /Applications
# symlink. Ad-hoc by default; Developer ID + notarization when configured.
#
#   scripts/package_macos.sh [--app PATH] [--libmpv PATH] [--out-dir DIR]
#                            [--arch arm64|x86_64] [--nsh-json FILE]
#
# Configuration is read from environment variables only:
#   SIGN_IDENTITY       unset/"-" = ad-hoc; a "Developer ID Application: …"
#                       identity = hardened runtime + timestamp + entitlements
#   NOTARYTOOL_PROFILE  keychain profile for `xcrun notarytool` (Developer ID
#                       only; unset means "signed but not notarized")
#   REQUIRE_NOTARIZATION=1  fail when the profile is missing (release CI)
#   MPVKIT_CACHE_DIR    where component zips are cached
#   TARGET_ARCH         arm64 (default) or x86_64
#
# Without --app the script runs `nsh package --target macos --sign -`; it never
# passes the launch flag and never mutates the source bundle (it copies first).
# Without --libmpv it runs scripts/fetch_libmpv.sh and audits the result.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec /usr/bin/python3 "$SCRIPT_DIR/macos_packaging.py" package "$@"
