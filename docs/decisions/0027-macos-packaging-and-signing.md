# 0027 — macOS packaging: one pinned MPVKit dylib, inside-out signing, DMG

**Status:** accepted (P3.7, issue #31).

**Builds on** ADR [`0000`](0000-libmpv-dynamic-loading.md) (libmpv is loaded
dynamically through `libloading`, never linked at build time), ADR
[`0006`](0006-macos-video-pipeline.md) (the macOS render pipeline this bundle
ships) and SPEC §12.1–§12.6 (release libmpv, dependency audit, run paths,
signing order, DMG layout, GPL).

**Measured on:** Apple Silicon (`arm64`) macOS development host with Xcode
Command Line Tools, `nsh` 0.10.1, `clang`/`codesign`/`hdiutil` from the OS,
Homebrew mpv `0.42.0_1` present but never used by the bundle.

**Evidence:** `docs/spike/p3.7-packaging-verification.md` (commands, log paths
and the measured numbers), `scripts/test_macos_packaging.py` (45 tests: real
`cc`/`ar`/`codesign`/`hdiutil`, a loopback HTTP server, PATH stubs for the
credentialed path), `packaging/mpvkit.lock.json`, and the real
`/tmp/np-i31-mpvkit-out/libmpv.2.dylib` built from all 30 locked components.

## 1. Context: what has to be true for a Homebrew-free Mac

The development machine runs Homebrew mpv `0.42.0_1`, and `player-core` loads
`libmpv` at runtime from the first candidate that exists: an explicit override,
the app bundle's `Contents/Frameworks/libmpv.2.dylib`, then
`/opt/homebrew/lib`, `/usr/local/lib`, and finally the loader's own search path
(`ext/player-core/src/ffi/library.rs`). A release artifact therefore has three
independent problems to solve:

1. it must **carry** a libmpv that needs nothing Homebrew installed;
2. it must be **found before** any Homebrew copy (`Contents/Frameworks` is
   candidate 2, so this is already the loader's rule — packaging must not fight
   it by linking the library into the executable);
3. it must pass Gatekeeper on a user's Mac, which means a correctly ordered
   signature, hardened runtime for Developer ID, and a DMG that survives
   notarization.

Upstream GridPlayer links MPVKit's static xcframeworks into one dylib per
architecture (`scripts/macos/make_libmpv.sh`). This ADR keeps that recipe and
turns it into something pinned, auditable and reproducible here.

## 2. Decision: pin MPVKit 1.1.1 and build one audited dylib

`packaging/mpvkit.lock.json` pins **MPVKit `1.1.1`**: mpv **`0.42.0`**, FFmpeg
**`n9.1`**, minimum macOS **`12.0`**, 30 components, each with the archive URL
and the SHA-256 that SwiftPM's `Package.swift` declares (cross-checked against
the GitHub release digests at pin time: 30/30 match, 0 mismatch).

Why `1.1.1` rather than the `1.1.0-n9.0.2` line upstream used: `0.42.0` is the
release line this project develops against and the one the P2 rendering work is
measured on; the `0.40`/`0.41` line carried a GL fence leak that `0.42`
addresses, so the shipped dylib should not be older than the renderer it feeds.
The GPL build is required because FFmpeg is linked inside (SPEC §12.1), and the
GPL obligations are recorded in SPEC §12.6.

The 30 archives are **universal static archives**, not bare `.a` files: in
1.1.1 they live at
`<Name>.xcframework/macos-arm64_x86_64/<Name>.framework/Versions/A/<Name>`
(and `MoltenVK` ships `libMoltenVK.a`). `scripts/macos_packaging.py` finds the
macOS slice by platform directory, confirms it with `lipo -archs`, prefers the
real framework binary over decoy files, and fails loudly on an ambiguous match
instead of guessing. Each slice is `lipo -thin`ned to the target architecture.

Linking follows upstream's recipe exactly: `-force_load` on `Libmpv-GPL.a` (so
mpv's own entry points survive), the other 29 archives as ordinary inputs,
`-Wl,-exported_symbols_list` with `_mpv_*` (mpv's API and nothing else),
`-Wl,-dead_strip_dylibs`, the SDK and toolchain Swift search paths,
`-Wl,-rpath,/usr/lib/swift`, the 21 system frameworks and 7 system libraries.
Post-link gates refuse a dylib that lacks `@rpath/libmpv.2.dylib`, lacks
`mpv_create`, is not thin `arm64`, or needs anything outside `/usr/lib/` and
`/System/Library/`.

Measured result: 54,843,600 bytes, `arm64` only, 54 exported `mpv_*` symbols,
50 dependencies (all system), one `LC_RPATH` (`/usr/lib/swift`), and
`ctypes.CDLL(..., RTLD_NOW)` in a throwaway process resolves every symbol and
answers `mpv_client_api_version() == 0x20006` (2.6), matching the header's
`MPV_CLIENT_API_VERSION MPV_MAKE_VERSION(2, 6)`.

## 3. Decision: no link-time dependency, only a bundle file and a run path

The app does **not** link libmpv into `Contents/MacOS/NativePlayer`. It keeps
using `libloading`, and packaging drops the dylib into
`Contents/Frameworks/libmpv.2.dylib`. This is what makes the library
replaceable (a GPL/libmpv expectation) and it is why no `LC_LOAD_DYLIB` entry,
no `-force_load`, and no `--deep` signing workaround is needed.

`@executable_path/../Frameworks` is added for **every** binary in the workspace
by the new root `.cargo/config.toml`, not by a crate's `rustc-link-arg`: NSH's
own `nsh run`, `nsh check` and `nsh test` hosts are built by Cargo and would
otherwise miss the run path (`nshm.md`, "Wrapping a native SDK"). The packaging
script re-reads `otool -l`, adds the run path if it is missing (idempotently),
and deletes `/opt/homebrew`, `/usr/local` and `/opt/local` run paths when a
prebuilt bundle carries them. System run paths such as `/usr/lib/swift` are
left alone.

This also means the DMG's behaviour does not depend on the machine that built
it: `otool -L` on the shipped executable lists only system frameworks and
`/usr/lib` libraries, and the only non-system dependency of the bundle is the
dylib it carries, reached through the run path.

## 4. Decision: inside-out signing, minimal entitlements, ad-hoc by default

Two modes, selected only by `SIGN_IDENTITY` (never by a committed secret):

- **Ad-hoc** (default, `SIGN_IDENTITY` unset or `-`): `codesign --force --sign -`
  for the dylib, the app and the DMG. No `--timestamp`, no `--options runtime`,
  and `notarytool`/`stapler`/`spctl` are never invoked.
- **Developer ID** (`SIGN_IDENTITY="Developer ID Application: …"`):
  `--options runtime --timestamp` on the dylib and the app, entitlements on the
  app only, and `--timestamp` on the DMG signature.

Order is fixed: dylib first, app last, **never** `--deep` while signing.
Verification then uses `codesign --verify --deep --strict --verbose=2`, inspects
`codesign -dvv` (runtime flag in Developer ID mode, `Signature=adhoc` in ad-hoc
mode), and reads the entitlements back to prove the sandbox key is absent.

`packaging/entitlements.plist` is deliberately an empty dictionary:
`com.apple.security.app-sandbox` must not be true (SPEC §12.5: non-sandboxed
direct distribution; absolute playlist paths must work), and
`com.apple.security.cs.disable-library-validation` is **not** added. Every
nested dylib is signed with the same identity inside-out, so library validation
is satisfied without weakening the hardened runtime. The criterion for ever
adding the exception is a logged native-cloud run that proves an unsigned inner
library is required; nothing has shown that.

## 5. Decision: notarization is a strict chain, and a DMG built by `hdiutil`

Developer ID mode with `NOTARYTOOL_PROFILE` runs:

`notarytool submit <dmg> --keychain-profile <profile> --wait` →
require `status: Accepted` → `stapler staple` → `stapler validate` →
`spctl -a -vv -t exec <app>` → `spctl -a -vv -t open --context
context:primary-signature <dmg>`.

A status other than `Accepted` fails the run **before** stapling (never staple
an invalid build). Both Gatekeeper assessments must print `accepted` and
`source=Notarized Developer ID`; the parser rejects `Unnotarized Developer ID`
explicitly. The keychain profile keeps the password out of `ps` and out of logs;
the script never prints environment values, never enables shell tracing and
never passes `--password`.

The DMG is built natively with
`hdiutil create -volname NativePlayer -srcfolder <staging> -ov -format UDZO`,
with a staging directory that holds the signed app and an
`Applications -> /Applications` symlink. No ImageMagick, no `create-dmg`, no
AppleScript. After signing, the script mounts the image `-nobrowse -readonly`
into a unique directory under the output work dir, verifies the app and the
symlink and `codesign --verify`, then detaches in a `finally` block (with a
`-force` fallback) and removes the mount directory, so no volume and no Finder
window is left behind. `Contents/Info.plist` is completed idempotently:
version/build cross-checked against `nsh.json`, icon file, GPL-3.0 copyright,
`public.app-category.video`, and any document-type extension from `nsh.json`
that NSH did not already declare (measured: NSH already writes all 16, so the
merge is a no-op on a real bundle and the check still proves coverage).

## 6. Verification matrix (what this PR proves, and what it cannot)

| Acceptance item (issue #31) | Status in this PR | Evidence |
| --- | --- | --- |
| `fetch_libmpv.sh` verifies SHA-256 and fails clearly on a corrupted file | **verified locally** | `test_sha_mismatch_fails_without_leaving_artifacts`, `test_corrupt_cached_zip_is_refetched`; real 30/30 SHA verification in `/tmp/np-i31-real-mpvkit-fetch.log` |
| `audit_dylib_deps.sh` fails on `/opt/homebrew` and `/usr/local` test dylibs, passes on the pinned dylib | **verified locally** | real `cc`-built dylibs in `AuditTests`; `/tmp/np-i31-real-mpvkit-audit.log` (exit 0, 50 system deps, 0 non-system) |
| Root `.cargo/config.toml` rpath does not break `nsh run`/`check`/`test` | **check/test verified locally**; `nsh run` deliberate (headless policy, AGENTS.md §4) | `nsh check` 0 warnings, full `nsh test` 1499/1499, `cargo test --locked` 1126/1126; the real `nsh package` bundle carries `@executable_path/../Frameworks` |
| Ad-hoc `.app` launches, plays several videos, Checkup shows the bundled dylib | **deferred to native-cloud** (launching an app is forbidden on the active Mac) | static proof: bundled dylib first in `ffi/library.rs` candidate order; bundle path audit; DMG verified |
| Packaged app plays with Homebrew libmpv moved aside | **deferred to a disposable VM** (command with `trap` restore in `packaging/README.md`) | bundle needs only `/usr/lib` + `/System/Library` (audit), `RTLD_NOW` load succeeds with zero unresolved symbols |
| `codesign --verify --deep --strict`, `Info.plist`, DMG mount + `/Applications` symlink, `.gpls` double-click | **codesign/plist/DMG verified locally**; `.gpls` double-click **deferred to native-cloud** | `/tmp/np-i31-adhoc-dmg-e2e.log`, `/tmp/np-i31-real-nsh-bundle-e2e.log`, `test_adhoc_package_and_dmg` |
| Developer ID: notarization `Accepted`, stapler, `spctl` accepted with `Notarized Developer ID`, quarantined open | **external-credential only** (implemented and stub-tested, never run against Apple here) | command builders + PATH-stub sequencing tests (`StubbedDeveloperIdTests`), abort-on-`Invalid` test |

Local policy note: AGENTS.md §4 forbids `nsh test --target`, `nsh run`, launching
any app or using `open` on this machine, so the rows marked deferred are not
"unfinished code" — the code paths exist and are tested as far as they can be
without a display or credentials. Nothing in this PR ever launched the built
app, and no screenshot is claimed.

## 7. Consequences and risks

- **Download reproducibility**: the lock pins component archives, not the
  final dylib. Two Xcode/SDK versions can produce different bytes from the
  same archives; the dylib's SHA-256 is logged, not asserted. This matches
  upstream's model and avoids a pin that would break on every toolchain update.
- **Disk and time**: the first fetch is ~450 MB of zips and ~1.9 GB of cache
  before cleaning, and the link takes a few minutes. The cache directory is
  overridable (`MPVKIT_CACHE_DIR` / `--cache-dir`) and is gitignored
  (`packaging/vendor/`).
- **Ad-hoc strict verification**: Apple's `--strict` check can report the
  missing designated requirement on some ad-hoc bundles (observed for a bundle
  with a non-binary plist; the real NSH bundles here pass). The script accepts
  that one message only in ad-hoc mode, verifies deeply without `--strict`, and
  logs the reason; Developer ID builds must pass `--strict`.
- **`nsh package` is initial ad-hoc only**: packaging always re-signs
  inside-out afterwards, because bundling a dylib and editing `Info.plist`
  invalidates NSH's seal. Developer ID mode therefore never asks NSH to sign
  with the identity, which keeps the final signature order under this script's
  control.
- **App Store `pkg` is intentionally not used**: v1 is non-sandboxed direct
  distribution (SPEC §12.5). `nsh.json` gains exactly one key,
  `"icon": "packaging/icon.png"`; every other packaging key is applied after
  `nsh package` so NSH's reserved keys are not fought.
- **Homebrew fallback remains** for development builds: `ffi/library.rs` keeps
  `/opt/homebrew` and `/usr/local` after the bundle candidate. The release
  artifact simply satisfies candidate 2 first; a future regression in bundle
  contents would be visible in Checkup rather than silently falling back.
- **The extraction cache is provenance-keyed.** Each cached component tree
  carries a `.np-extracted` marker whose exact content is
  `f"{tag}:{sha256}\n"` (`extraction_marker_text`). Reuse requires that exact
  text *and* a still-valid macOS archive inside the tree; a new tag, a same-tag
  re-pin with a different archive digest, a marker in the older bare-tag format,
  a missing marker or a truncated directory all force a fresh extraction into a
  sibling staging directory under the owned `<cache>/x` root, which then
  replaces `<cache>/x/<name>` atomically (`replace_extraction_dir` refuses any
  path that is not a direct child of that root) and gets its marker written last.
  Without this key a documented pin bump would download the new zips, skip
  extraction because a marker existed, and link the previous pin's archives
  while logging the new tag. Covered by
  `test_extraction_cache_rekeys_on_tag_and_component_sha`,
  `test_bare_tag_marker_from_r1_is_not_trusted` and
  `test_partial_extraction_dir_without_marker_is_rebuilt`.
- **Ad-hoc plus `REQUIRE_NOTARIZATION=1` is a hard error, not a warning.** A
  release job wired with `SIGN_IDENTITY=-` fails at the start of `cmd_package`
  with a `PackagingError` that names the contradiction, before any fetch, any
  `codesign`, any `hdiutil` work and any notarization attempt, and leaves no
  output DMG. `REQUIRE_NOTARIZATION` is parsed by one helper (`env_flag`: `1`,
  `true`, `yes`, `on`); an ad-hoc build can therefore never exit 0 while
  producing an unnotarized artifact that looks like a release. Covered by
  `test_adhoc_with_require_notarization_fails_before_any_work` and
  `test_require_notarization_flag_parsing`.
- **Loopback HTTP is opt-in per run.** `fetch-libmpv` accepts plain HTTP only
  from a loopback host and only with the explicit `--allow-loopback-http` flag
  (`store_true`, default `False`, read through `getattr` so older programmatic
  callers stay HTTPS-only); every other `http://` URL is rejected before a
  socket is opened. The flag exists for the test suite's `127.0.0.1` synthetic
  zips; the committed lock is all HTTPS. Covered by
  `test_loopback_http_requires_the_explicit_flag` and the URL policy tests.

## 8. Residual notes raised by independent review (r1)

These are deliberate dispositions, recorded so the next reviewer does not have
to rediscover them.

- **Packaging tests are local/CI-optional here.**
  `scripts/test_macos_packaging.py` (45 tests) compiles C stubs with `cc`/`ar`
  and drives real `codesign`/`hdiutil`, so it is not part of
  `scripts/ci-verify.sh` or `.github/workflows/ci.yml` in this PR. #32's
  `release.yml` should invoke `python3 scripts/test_macos_packaging.py`
  explicitly on its macOS release runner before it builds release artifacts.
- **Redirect scheme is not re-checked, integrity is.** `download_file` uses the
  default `urllib` redirect handling, so a compromised HTTPS→HTTP redirect would
  be followed. Content integrity never depends on transport: every byte is
  hashed against the lock's `sha256` before extraction or linking, a mismatch is
  a hard `PackagingError`, and the lock URLs are official `https://github.com/`
  release assets.
- **The cache is ~1.9 GB by design.** Extracted trees are kept for fast repeat
  builds; the default location `packaging/vendor/` is gitignored and overridable
  with `MPVKIT_CACHE_DIR` or `--cache-dir`, so CI can point it at a throwaway
  directory.
- **`.gpls` `LSHandlerRank` is `Alternate`.** That value comes from NSH's
  generated plist and is preserved verbatim rather than fought by the merge;
  `Owner` would be the stronger claim for our own format once the association is
  proven. The `.gpls` double-click row is deferred to native-cloud verification
  (`docs/spike/p3.7-packaging-verification.md` §9) and can be revisited through
  `nsh.json` metadata if NSH exposes it.
