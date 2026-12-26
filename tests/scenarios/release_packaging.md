# Scenario — release packaging and first launch (P3.7, issue #31)

What a human (or the `macos-15` native-cloud workflow) walks through to accept
the packaged app. The automated halves live in
`scripts/test_macos_packaging.py` and the repo gates; this file is the part that
needs a display, a clean Mac, or Apple credentials, and it says exactly which
rows are **N** (native/VM only, not runnable on the development Mac under
AGENTS.md §4's local rule) or **C** (external credentials).

Setup: a built `dist/NativePlayer.app` and `dist/NativePlayer-0.1.0-arm64.dmg`
from `scripts/package_macos.sh`, on a Mac without Homebrew mpv for the rows that
say so, with a fresh `--user-data-dir` (never the developer's real settings).

## 1. Self-containment on a Mac without Homebrew

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Copy the DMG to a clean Mac, attach it, drag `NativePlayer.app` to `/Applications` | volume shows `NativePlayer.app` and the `Applications` symlink; copy succeeds | mount + symlink asserted by `scripts/test_macos_packaging.py` and `audit_dylib_deps.sh` | **N** |
| Launch the copied app | window opens; no "library not loaded" dialog | — | **N** |
| Play three local videos (H.264, HEVC, VP9) in a 2×2 grid | all three play; audio only from the audible cells | — | **N** |
| Open Checkup | the libmpv row names `NativePlayer.app/Contents/Frameworks/libmpv.2.dylib`, mpv `0.42.0`, client API 2.6 | static proof: `ffi/library.rs` candidate 2 is the bundle; the real dylib answers `0x20006` under `RTLD_NOW` | **N** |
| Move `/opt/homebrew/lib/libmpv.2.dylib` aside with the documented `trap` restore, relaunch, play | still plays; Checkup still names the bundled dylib | — | **N** (disposable VM only, never the dev Mac) |
| Drag-and-drop a folder of videos | cells fill per the drag rules; no dialog about missing libraries | headless intake tests | **N** |

## 2. Gatekeeper and quarantine

| step | expected | local | native-cloud / credentials |
| --- | --- | --- | --- |
| Quarantine the copied app (`xattr -w com.apple.quarantine "0083;<time>;Safari;"`) and open it through Launch Services | notarized build: opens with no block. Ad-hoc build: the documented right-click **Open** path is required, then it opens | — | **N** (needs `open`) |
| Double-click a `.gpls` playlist from Finder | Launch Services routes it to NativePlayer, which loads the grid and the playlist | headless playlist tests + `Info.plist` association coverage | **N** (needs Launch Services) |
| `spctl -a -vv -t exec NativePlayer.app` | `accepted`, `source=Notarized Developer ID` | command built and output parsed by unit tests with stubs | **C** |
| `spctl -a -vv -t open --context context:primary-signature NativePlayer-….dmg` | `accepted`, `source=Notarized Developer ID` | same | **C** |

## 3. Developer ID release

| step | expected | local | credentials |
| --- | --- | --- | --- |
| `codesign -dvv dist/NativePlayer.app` after a Developer ID run | `flags=0x10000(runtime)` and the authority line | stub tests assert the `--options runtime --timestamp` argv and the flag parser | **C** |
| `xcrun notarytool submit … --wait` | `status: Accepted` | parser tested for text and JSON, and `Invalid` aborts before stapling | **C** |
| `xcrun stapler staple` then `stapler validate` | ticket stapled and validated | order asserted with recording stubs | **C** |
| Install from the quarantined DMG and launch | no Gatekeeper prompt (notarized and stapled) | — | **C** + **N** |

## 4. Packaging hygiene (automatable)

| step | expected | local |
| --- | --- | --- |
| Corrupt one component archive in the cache, re-run `fetch_libmpv.sh` | clear SHA-256 error, no dylib produced, no corrupt archive left | `test_sha_mismatch_fails_without_leaving_artifacts`, `test_corrupt_cached_zip_is_refetched` |
| Point `audit_dylib_deps.sh` at a dylib that needs `/opt/homebrew/lib` or `/usr/local/lib` | non-zero exit naming the offending dependency | `AuditTests` |
| Package a bundle whose executable has a Homebrew run path | output executable has only `@executable_path/../Frameworks` | `test_adhoc_package_and_dmg`, real `install_name_tool` |
| Package a bundle missing `NSHumanReadableCopyright` / category / icon file | all keys written once, `plutil -lint` clean, re-running changes nothing | `test_required_keys_and_extension_coverage`, `test_update_is_idempotent_and_preserves_custom_keys` |
| Run the packaging script twice on the same output directory | same app and DMG, no duplicated document types, no duplicated rpath | idempotency tests |
| Inspect a mounted DMG | `NativePlayer.app` + `Applications -> /Applications`, signature verifies, nothing left mounted | `test_adhoc_package_and_dmg` (`hdiutil info` check) |

Rows marked **N** need a display or a clean OS; rows marked **C** need an Apple
Developer ID certificate and a `notarytool` keychain profile. Neither is
available during this implementation, so they are recorded here and in ADR 0027
rather than claimed.
