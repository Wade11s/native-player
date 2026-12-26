# Scenario — Diagnostics: Checkup, file log and support bundle (P3.6, issue #30)

What a human (or the native-cloud workflow) walks through to accept the
diagnostics screen. The automated halves live in
`ext/player-core/tests/diagnostics_*` and `src/features/diagnostics/*.test.ts(x)`;
this file is the part that needs a display, and it says exactly which rows are
**N** (native-cloud only — not runnable on the development Mac under AGENTS.md
§4's owner rule: no `--target`, no `open`, no GUI launches).

Setup: a release build (`nsh build --release`), a clean `--user-data-dir` (never
the developer's real settings), and at least four local video files.

## 1. The Checkup screen

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Open the Checkup from the menu | the dialog lists Environment / Playback / Storage; every row shows `[ -- ]` and `Not run` | `nsh test src/features/diagnostics/CheckupDialog.test.tsx` | **N** |
| Press **Run Checks** | rows fill in one by one; the progress text counts `k/11 - m:ss`; the button becomes **Run Again** | same file + `checkupController.test.ts` | **N** |
| Read the summary line | `All good`, or `Nothing failed, 1 to look at`, or `N failed[, M to look at]` | `cargo test --test diagnostics_oracle` (upstream's 256 cases) + headless | **N** |
| Press **Run Again** while a run is in flight | the second run's answers win; the older run never overwrites a row | `checkupController.test.ts › a stale run never overwrites a newer one` | — |
| Watch the dialog beside four playing videos | no dropped frame, no stutter while the self-check decodes and the bundle is written | — | **N** |
| Take light and dark screenshots of the pending, running and completed states | tokens only, no raw colours, status readable as text | — | **N** (deferred) |

## 2. The rows themselves

| row | expected on this Mac | local | native-cloud |
| --- | --- | --- | --- |
| App and hardware | `0.1.0 on macOS 27.3 Apple M2 (aarch64), NSH 0.10.1, N display(s) at 2x` | `cargo test --test diagnostics_probe the_app_probe_names_this_mac` | **N** |
| Data directory | `…/Application Support/com.wade11s.nativeplayer (shell and store agree)` | headless (`diagnosticsBridge.test.ts`) | **N** |
| libmpv library | path, client API, and the rule (`Homebrew (Apple Silicon)` here) | `cargo test --test diagnostics_probe the_library_probe_names_the_rule_that_resolved_the_dylib` | **N** |
| libmpv runtime | `mpv v0.42.0, FFmpeg 9.1, API 2.6, /opt/homebrew/lib/libmpv.2.dylib` | `cargo test --test diagnostics_probe -- --nocapture` | **N** |
| Filters and effects | counts, `with zimg`, `software frames are bgra`; a warning naming `sofalizer` (this build has none) | same | **N** |
| Decode self-check | `picture and sound decoded (position … of 1.00s, N frames, M ms)` | same | **N** |
| VideoToolbox support | `H.264 true, HEVC true` | `cargo test --test diagnostics_probe videotoolbox_*` | **N** |
| Settings file / Logs folder / Screenshots folder | the resolved paths; "not created yet" is a pass, not a failure | `cargo test --test diagnostics_probe` + headless | **N** |
| Free disk space | `NN.N GB free` (a warning under 1 GB) | `cargo test --lib diagnostics::probe` | — |

## 3. The report and the clipboard

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Press **Copy Report to Clipboard** | the full plain-text report is on the clipboard | headless: the injected clipboard port receives the text | **N** |
| Paste into TextEdit | the same text, line for line, `[ ok ]`/`[warn]`/`[fail]`/`[skip]`/`[ -- ]` tags included | `cargo test --test diagnostics_oracle` (130 report cases) | **N** |
| Press **Open Logs Folder** | a Finder window at `<dataDir>/logs` | headless asserts the path | **N** |
| Press **Open Data Folder** | a Finder window at `<dataDir>` | headless asserts the path | **N** |

## 4. The support bundle

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Press **Export Support Bundle…** | a save panel suggests `nativeplayer-diagnostics-YYYYMMDD-HHMMSS.zip` | headless (`checkupController.test.ts`, `CheckupDialog.test.tsx`) | **N** |
| Cancel the panel | no file, no error, the line says "Export cancelled." | headless | — |
| Save | the archive holds `report.txt`, `settings.json`, up to three `nativeplayer.log*`, `panic.log` when present | `cargo test --test diagnostics_bundle` (Rust + Python + `unzip -t`) | **N** |
| Tick **Include current playlist (contains local file paths)** and export | `playlist.gpls` is in the archive, byte-identical; untick and export | `cargo test --test diagnostics_bundle` (marker absent/present) | **N** |
| Open the `.zip` in Archive Utility | it opens and shows the same entries | `unzip -l` lists them; the GUI is deferred | **N** |
| Export to a read-only folder | an inline reason naming the path; no partial `.zip` left | `cargo test --lib diagnostics::bundle` + `diagnostics_privacy.rs` | **N** |
| Press **Reveal in Finder** | Finder selects the new archive | headless asserts the path | **N** |

## 5. The file log

| step | expected | local | native-cloud |
| --- | --- | --- | --- |
| Launch with debug logging on | `<dataDir>/logs/nativeplayer.log` gets `2026-…T…Z [INFO] [diagnostics] …` lines | `cargo test --test diagnostics_logging` | **N** |
| Tick **Debug logging** in the Checkup, then restart | `settings.json` holds `"player/debug_logging": true`, the log gains `[DEBUG]` lines, and the switch is still on after the restart (unticking writes `false`) | headless (`checkupController.test.ts`, `CheckupDialog.test.tsx`) + `cargo test --test diagnostics_settings` | — |
| Log a token | the file holds `token=<redacted>`, never the value | same | — |
| Grow past 10 MB | `.1`, `.2`, `.3` appear, oldest dropped, the current file keeps the newest lines | `cargo test --lib diagnostics::logging` (small thresholds) | — |
| Crash on purpose after the first `Diagnostics.installLogging(dataDir)` | `<dataDir>/logs/panic.log` names the thread, the message and the location; the app still prints the crash; the file is also in the next support bundle | `cargo test --test diagnostics_logging_bridge` (real install, twice, one record) | **N** |
| Attach the bundle to a bug report | it opens on another machine | `unzip -t`, Python `zipfile`, Rust `ZipArchive` | — |
