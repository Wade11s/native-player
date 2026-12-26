# macOS packaging

Everything needed to turn a built `NativePlayer.app` into something a Mac
without Homebrew can run: the pinned MPVKit `libmpv` dylib, the dependency
audit, the run-path rules, an original app icon, the signing order and the DMG.

| File | Purpose |
| --- | --- |
| `mpvkit.lock.json` | Pinned MPVKit release: tag, mpv/FFmpeg versions, and the SHA-256 of all 30 component archives. The single source of truth for what gets downloaded. |
| `entitlements.plist` | Minimal, non-sandboxed entitlements (an empty dictionary). |
| `icon.svg` | Original NativePlayer mark (2×2 video grid, mint play triangle). Not GridPlayer's logo. |
| `icon.png` | 1024×1024 PNG rendered from `icon.svg`; `nsh.json` points at it so NSH writes `AppIcon.icns` into the bundle. |
| `.env.example` | Template for `packaging/.env` (gitignored): identity and notarytool profile names only, never secrets in the repo. |

Scripts live in `scripts/`:

| Script | Purpose |
| --- | --- |
| `fetch_libmpv.sh` | Downloads the 30 locked zips over HTTPS, verifies every SHA-256, slices the macOS static archives, links one `libmpv.2.dylib` and refuses to finish unless it exports `mpv_create` and needs only system libraries. |
| `audit_dylib_deps.sh` | Fails a Mach-O file that needs a non-system dylib (Homebrew, `/usr/local`, any developer path), lacks the target architecture, or (with `--forbid-homebrew-rpath`) keeps a developer `LC_RPATH`. |
| `package_macos.sh` | Bundles the dylib, fixes run paths and `Info.plist`, signs inside-out, builds and mounts the DMG, and optionally notarizes. |
| `macos_packaging.py` | The implementation of all three; also `verify-lock` and `dlopen-probe`. |
| `test_macos_packaging.py` | 45 unit/integration tests that run real `cc`, `ar`, `codesign`, `hdiutil` and a loopback HTTP server; no credentials, no network. |

## Prerequisites

- macOS 14 or later. NSH 0.10.1 packages macOS apps with
  `LSMinimumSystemVersion = 14.0`; the MPVKit dylib itself is built for
  macOS 12.0, so the app requirement is the stricter one.
- Xcode Command Line Tools (`xcode-select --install`) for `clang`, `codesign`,
  `sips`, `iconutil`, `hdiutil`, `otool`, `lipo`, `install_name_tool`,
  `plutil`.
- `nsh` 0.10.1 (the project pin) and a Rust toolchain for the app's crate.
- No Homebrew packages are required at runtime; the app loads the dylib it
  carries first.

## Ad-hoc build (default, no Apple account)

```sh
scripts/package_macos.sh --out-dir dist
```

or, when a bundle has already been built:

```sh
nsh package --target macos --sign - -o /tmp/nativeplayer-build
scripts/package_macos.sh --app /tmp/nativeplayer-build/NativePlayer.app --out-dir dist
```

`--libmpv PATH` skips the fetch and uses an already-built dylib (it is still
audited). Without `--app`, the script runs `nsh package --target macos --sign -`
itself. It never launches the app.

Output:

```
dist/NativePlayer.app
dist/NativePlayer-<version>-<arch>.dmg
```

The script

1. audits `libmpv.2.dylib` (architecture and non-system dependencies) and
   copies it to `Contents/Frameworks/libmpv.2.dylib`, normalizing its install
   name to `@rpath/libmpv.2.dylib`;
2. deletes `/opt/homebrew`, `/usr/local` and `/opt/local` run paths from the
   main executable and adds `@executable_path/../Frameworks` if missing;
3. keeps NSH's `AppIcon.icns`, or generates it from `packaging/icon.png` with
   `sips` + `iconutil` when it is missing;
4. completes `Info.plist`: version/build, `CFBundleIconFile`, the GPL-3.0
   `NSHumanReadableCopyright`, `LSApplicationCategoryType =
   public.app-category.video`, and any `CFBundleDocumentTypes` extension from
   `nsh.json` that NSH did not already declare (idempotent, never duplicates);
5. signs inside-out: `libmpv.2.dylib` first, then the `.app` with
   `--entitlements packaging/entitlements.plist`. Signing never uses `--deep`;
6. verifies with `codesign --verify --deep --strict --verbose=2`, checks
   `codesign -dvv`, and reads the entitlements back;
7. builds `NativePlayer-<version>-<arch>.dmg` with `hdiutil` (UDZO), containing
   `NativePlayer.app` and an `Applications -> /Applications` symlink, signs the
   DMG, mounts it `-nobrowse -readonly` to verify the contents and the
   signature, and always detaches it again.

Ad-hoc mode never passes `--timestamp`, never calls `notarytool`, `stapler` or
`spctl`. An ad-hoc signed bundle normally passes `codesign --verify --deep
--strict`; if Apple's tool reports the missing designated requirement that some
bundle layouts produce, the script verifies deeply without `--strict` and logs
why. Developer ID mode must pass `--strict`.

## Developer ID release (maintainer with credentials)

```sh
cp packaging/.env.example packaging/.env        # gitignored; edit values
export SIGN_IDENTITY="Developer ID Application: Your Name (TEAM_ID)"
export NOTARYTOOL_PROFILE="NativePlayer-notary"

# once, interactively — the password goes to the Keychain, never to argv:
xcrun notarytool store-credentials "$NOTARYTOOL_PROFILE" \
  --apple-id "you@example.com" --team-id "TEAM_ID"

scripts/package_macos.sh --out-dir dist
```

Release mode (`SIGN_IDENTITY` other than `-`) adds `--options runtime` and
`--timestamp` to every signature and passes the entitlements to the app. With
`NOTARYTOOL_PROFILE` set the script submits the DMG with
`xcrun notarytool submit --keychain-profile … --wait`, requires `status:
Accepted`, then staples, validates, and asserts both Gatekeeper assessments:
`spctl -a -vv -t exec NativePlayer.app` and `spctl -a -vv -t open --context
context:primary-signature NativePlayer-….dmg` must report `accepted` with
source `Notarized Developer ID`. A status other than `Accepted` aborts before
stapling.

`REQUIRE_NOTARIZATION=1` turns a missing profile into a hard failure (use it in
release CI). Without the profile a Developer ID build is signed but not
notarized, and the script says so.

`REQUIRE_NOTARIZATION=1` is a **Developer ID only** switch: with an ad-hoc
identity (`SIGN_IDENTITY` unset, empty or `-`) the packaging run aborts at its
first step with `REQUIRE_NOTARIZATION=1 requires Developer ID signing`, before
any fetch, signature or DMG — no Apple tool is invoked and no output is left
that could be mistaken for a notarized release. Keep
`REQUIRE_NOTARIZATION=0` (the `packaging/.env.example` default) for ad-hoc
builds; a truthy value is `1`, `true`, `yes` or `on`.

A keychain profile is used on purpose: `notarytool` then reads the credential
from the Keychain, so no password appears in `ps` or in any log. The script
never prints environment values and never enables shell tracing. The App Store
Connect API-key form (`--key`/`--key-id`/`--issuer`) can be used by a CI job
instead; this script only supports the profile.

## Gatekeeper and quarantine

- **Notarized Developer ID build**: a DMG downloaded through a browser is
  quarantined but opens normally after the user drags the app to
  `/Applications`; Gatekeeper sees a stapled ticket.
- **Ad-hoc build**: Gatekeeper will not accept a quarantined ad-hoc app by
  double-clicking. Documented options for local testers are right-click →
  **Open**, or `xattr -d com.apple.quarantine <app>`. This is the same caveat
  upstream GridPlayer gives for its unsigned DMG. Ad-hoc builds are for local
  testing and CI artifacts, not public releases.

## MPVKit pin

`mpvkit.lock.json` pins **MPVKit `1.1.1`**: mpv **0.42.0**, FFmpeg **n9.1**,
minimum macOS **12.0**, 30 components, every archive with its upstream SHA-256
(the same checksums SwiftPM declares; verified against the GitHub release
digests — see `scripts/macos_packaging.py verify-lock --verify-against-github`).

`fetch_libmpv.sh` links the components into one dylib with mpv's own recipe:
`-force_load` on `Libmpv-GPL.a`, an `_mpv_*` export list, `-dead_strip_dylibs`,
the Swift runtime search paths, and the system frameworks/libraries. The result
is a self-contained `libmpv.2.dylib` whose `otool -L` lists only
`/usr/lib/…` and `/System/Library/…`.

To move to a new MPVKit tag: read the new `Package.swift`, regenerate the
component list (URL + `checksum`) into the lock, run
`scripts/fetch_libmpv.sh --cache-dir /tmp/mpvkit-cache --out-dir /tmp/mpvkit-out`,
then `scripts/audit_dylib_deps.sh` and a `dlopen-probe` on the result before
bumping the pin. The dylib's own SHA-256 is informational: the lock pins the
component archives, and local toolchain versions change the linked bytes.

The cache is keyed by provenance, not by directory presence: every extracted
component carries a `.np-extracted` marker holding `tag:sha256` of its lock
entry. A new tag, a same-tag re-pin with a different archive digest, a
missing/old-format marker or a truncated tree makes the next run re-extract that
component into a fresh staging directory, replace `<cache>/x/<name>` atomically
and write the marker last — so an extraction cache can never silently relink the
previous pin's archives.

`fetch-libmpv` downloads over HTTPS only. `--allow-loopback-http` exists for
this repository's tests, which serve synthetic component zips from
`http://127.0.0.1:<port>`; it is never needed for the committed lock (all 30
URLs are `https://github.com/…`), and plain HTTP to any non-loopback host stays
rejected even with the flag.

Why one dynamic dylib: libmpv's licence asks that users can replace it, and a
dynamically linked copy in `Contents/Frameworks` can be replaced and re-signed.
`player-core` loads it with `libloading`, trying
`<exe dir>/../Frameworks/libmpv.2.dylib` before any Homebrew path
(`ext/player-core/src/ffi/library.rs`), so no link-time `LC_LOAD_DYLIB` and no
`--deep` signing trick is needed.

## Run paths

`@executable_path/../Frameworks` is set once for every binary in this workspace
by the root `.cargo/config.toml`, because a crate's `rustc-link-arg` does not
reach `nsh run`, `nsh check` or `nsh test`. The packaging script re-checks the
final executable with `otool -l` and removes developer run paths.

## Entitlements

`packaging/entitlements.plist` is an empty dictionary: no App Sandbox (this is
non-sandboxed direct distribution, SPEC §12.5) and no
`com.apple.security.cs.disable-library-validation`. The latter is unnecessary
while every nested dylib is signed with the same identity inside-out; it is to
be added only if a logged native-cloud run proves an unsigned inner library is
required, with the reason recorded in ADR 0027.

## Verification you can re-run locally

```sh
/usr/bin/python3 scripts/test_macos_packaging.py -v      # 45 tests
scripts/fetch_libmpv.sh --cache-dir /tmp/mpvkit-cache --out-dir /tmp/mpvkit-out
scripts/audit_dylib_deps.sh /tmp/mpvkit-out/libmpv.2.dylib --arch arm64
/usr/bin/python3 scripts/macos_packaging.py dlopen-probe /tmp/mpvkit-out/libmpv.2.dylib
scripts/package_macos.sh --app <a .app> --libmpv /tmp/mpvkit-out/libmpv.2.dylib --out-dir /tmp/out
```

Local verification under AGENTS.md's headless policy never launches the app and
never opens a window. The checks that need a launched app are listed below.

## Deferred to a disposable CI/VM Mac (never do these on a working machine)

The following acceptance steps need a real launched GUI, a clean Mac, or Apple
credentials, so they are written down here instead of being claimed as run:

**Native-cloud only — packaged app launch and playback.** On a
`macos-15` GitHub runner (or a disposable VM, never this development Mac):

1. Copy `NativePlayer-<version>-arm64.dmg` to the VM, attach it with
   `hdiutil attach -nobrowse -readonly "<dmg>"`, copy `NativePlayer.app` to a
   temporary folder.
2. Simulate a browser download:
   `xattr -w com.apple.quarantine "0083;$(date +%s);Safari;" <copy>/NativePlayer.app`
   then open the copy through Launch Services (not by running its binary).
   A notarized build must open with no Gatekeeper block; an ad-hoc build must
   show the documented right-click **Open** path.
3. Open three local videos and a `.gpls` playlist; confirm playback and that
   Checkup reports `NativePlayer.app/Contents/Frameworks/libmpv.2.dylib`.
4. Double-click a `.gpls` file and confirm Launch Services routes it to
   NativePlayer.

**Disposable VM only — Homebrew-aside self-containment test.**

```sh
# RUN ONLY ON A DISPOSABLE CI / VM MAC. Never on a machine you use.
set -euo pipefail
brew_libmpv=/opt/homebrew/lib/libmpv.2.dylib
moved="${brew_libmpv}.np-test-moved"
[ ! -e "$moved" ]
cleanup() { [ -e "$moved" ] && mv "$moved" "$brew_libmpv"; }
trap cleanup EXIT INT TERM
mv "$brew_libmpv" "$moved"
# launch the packaged app (Launch Services) and play the videos from step 3
# then quit the app; the trap puts Homebrew's library back even on Ctrl-C.
```

This is deliberately never run on the active development Mac: moving a
Homebrew file under another project's feet is not recoverable by this
repository.

**Developer ID only — real Apple notarization.** With the maintainer's
certificate and keychain profile:

```sh
export SIGN_IDENTITY="Developer ID Application: Your Name (TEAM_ID)"
export NOTARYTOOL_PROFILE="NativePlayer-notary"
export REQUIRE_NOTARIZATION=1
scripts/package_macos.sh --out-dir dist
codesign -dvv dist/NativePlayer.app          # flags=0x10000(runtime)
spctl -a -vv -t exec dist/NativePlayer.app   # accepted, Notarized Developer ID
xcrun stapler validate dist/NativePlayer-*.dmg
```

Those commands are implemented and unit-tested against recording stubs, but the
real `Accepted` result, the hardened-runtime flag on a real Developer ID
signature and the Gatekeeper verdict require credentials this repository does
not hold. ADR 0027 tracks them as external-credential items.
