# ADR 0038: Multi-Platform Ad-hoc GitHub Releases (macOS, Linux, Windows)

- **Status**: accepted
- **Date**: 2027-01-03
- **Related**: ADR `0003` (update strategy), ADR `0027` (macOS packaging and signing), ADR `0037` (NSH 0.12.0 upgrade), [`docs/RELEASING.md`](../RELEASING.md)

## 1. Context

NativePlayer's initial release pipeline (ADR `0003`, ADR `0027`) was macOS-only and blocked any `v*` GitHub Release unless all six Apple Developer ID + App Store Connect notarization secrets were configured. It also ran two sequential `macos-15` jobs on tag push (`build` followed by `release`), doubling macOS runner queue time and rebuild cost.

The owner chose to:
1. Publish releases directly on **GitHub Releases** (no Homebrew tap) with **ad-hoc / unsigned** builds by default (while preserving the optional Developer ID notarization path if Apple secrets are configured later);
2. Ship binaries for **macOS (`arm64`)**, **Linux (`x86_64`: `.tar.gz`, `.deb`, `.AppImage`)**, and **Windows (`x86_64`: `.zip` with bundled `libmpv-2.dll`)**;
3. Begin public distribution with a prerelease **`v0.1.0-rc.1`**.

## 2. Cross-Platform `player-core` Enablement

- **`ext/player-core/src/ffi/library.rs`**: added platform-specific `libmpv` candidate search and loading (`libmpv.2.dylib` on macOS, `libmpv.so.2`/`libmpv.so` on Linux, `libmpv-2.dll`/`mpv-2.dll` via `libloading::Library::new` on Windows).
- **`ext/player-core/src/platform/videotoolbox.rs`**: moved the pure hwdec classifier out of `platform/macos/` (re-exported on macOS for compatibility) and mapped software-render hardware decode to `videotoolbox-copy` on macOS and `auto-copy` on Linux/Windows (`VAAPI`/`D3D11VA` copy-back with automatic CPU fallback).
- **`ext/player-core/src/platform/panel.rs`**: implemented the non-macOS `Panel` backend via NSH 0.12.0's built-in `nsh_core::prelude::file_dialog()` (native GTK and Win32 dialogs).
- **`ext/player-core/src/diagnostics/{probe.rs,report.rs}`, `ext/player-core/src/render/registry.rs`, `ext/player-core/src/snapshot/{finder.rs,bridge.rs}`**: guarded macOS frameworks (`VideoToolbox`) and Unix libc calls (`sysctlbyname`, `statvfs`, `localtime_r`, `getrusage`), added Linux `/etc/os-release` & `/proc/cpuinfo`, Windows `GetDiskFreeSpaceExW`, `xdg-open`/`explorer.exe`, and a consistent `Snapshot.writeClipboardFile` stub on non-macOS targets.

## 3. Multi-Platform Packaging & Release Workflow

- **macOS (`build-macos`, `macos-15`)**: single runner pass — fetches/audits MPVKit 1.1.1, runs full checks/tests, packages `NativePlayer-<ver>-arm64.dmg` (ad-hoc by default; Developer ID + notarized if all 6 Apple secrets exist).
- **Linux (`build-linux`, `ubuntu-24.04`)**: installs GTK4/WebKitGTK/libmpv dev packages and SHA-256-pinned `appimagetool`, runs checks/tests, and packages `.tar.gz`, `.deb`, and `.AppImage` via `scripts/package_linux.py`.
- **Windows (`build-windows`, `windows-latest`)**: runs checks/tests, fetches and SHA-256-verifies the pinned `shinchiro/mpv-winbuild-cmake` archive (`packaging/mpv-windows.lock.json`), bundles `libmpv-2.dll` and `LICENSE` beside `NativePlayer.exe`, and packages `NativePlayer-<ver>-windows-x86_64.zip` via `scripts/package_windows.py`.
- **Unified `publish` job (`ubuntu-24.04`)**: verifies version equality across `nsh.json`, `ext/player-core/Cargo.toml`, `src/features/shell/appInfo.ts`, and tag (`scripts/bump_version.py --check`), generates unified `SHA256SUMS.txt` and (stable tags only) multi-platform `latest.json` (`macos_arm64`, `linux_x86_64`, `windows_x86_64`), appends ad-hoc/unsigned install instructions when Apple signing is absent, and creates/updates the GitHub Release (marked `--prerelease` for `-rc.*` tags without publishing `latest.json`).

## 4. Consequences

- Releases are no longer blocked on Apple Developer Program credentials; ad-hoc macOS DMGs and unsigned Linux/Windows packages ship together in one GitHub Release with explicit Gatekeeper/SmartScreen notes.
- `macos-15` is acquired once per release instead of twice, cutting macOS runner wait time and timeout risk in half.
- Adding Apple Developer ID secrets later upgrades macOS releases to notarized builds automatically without changing the workflow.
