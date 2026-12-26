# Native window and OS-global behavior verification on the owner's Mac (non-headless)

Status: executed locally on the owner's Mac with **non-headless AppKit windows** (`nsh test --target macos` **without** `--headless`) under the owner's explicit one-round authorization. The repository's default pure-headless local rule (`AGENTS.md` §4) is unchanged for future routine runs; nothing in production code, `ext/`, `Cargo.*` or `nsh.json` was changed by this round.

## 1. Environment and safety constraints held

- Base commit: `0e2f080ccd6a8ea67a61fd60b8c716fe3302a5fe` (`main` after shell integration PR #74), run in dedicated worktree `/Users/hwj/Desktop/SI/worktrees/np-native-round` (branch `test/native-window-os-round`).
- Host: Apple Silicon Mac, primary `"Built-in Retina Display"` (`1470×956` pt bounds, `visibleBounds` origin `y = 33` below menu bar, `scaleFactor = 2.0`, read from `Window.state()` JSON in the real native app).
- NSH `0.10.1` (pinned). Native AppKit development host binary: `nsh-app-player-core-macos-host`.
- **Visibility mode**: `nsh test --target macos` without `--headless` draws real windows on screen. By default NSH sets `NSApplicationActivationPolicyProhibited` (`nsh-platform-macos` `app.rs:192–198`, `338`), so windows show on the desktop **without taking keyboard focus** from the app the user was using. One `Window.native.test.tsx` run also used `--foreground`.
- **Owner red lines kept throughout**:
  - No real user `settings.json`, `QSettings`, `~/Library` profile, user media files or real user Trash touched (`~/Library/Application Support` native dirs snapshot identical before and after app/package launches).
  - Every real libmpv session opened with audio disabled: `SILENT_OPTIONS` (`ao="null"`, `volume="0"`, `muted="yes"`) and `VideoGrid.openSource(path, true)` (`ao=null`). Test clips were synthesized locally by `scripts/make_test_media.sh` into gitignored `testdata/` (silent `anullsrc` AAC track) — zero network and zero audible playback.
  - Real Now Playing (`native: true`) tested briefly inside the app process and explicitly disposed (`dispose()` plus `cleanup` and `Drop` backstops). Rust `MacosAdapter::teardown` (`ext/player-core/src/media_session/macos.rs:276`) removes every command target, sets `MPNowPlayingInfoCenter.nowPlayingInfo` to `None` and `playbackState` to `STATE_STOPPED`, and is idempotent and also called from `Drop`.
  - No real external browser opened: `openUrl` verified through `app.openedUrls()` whose official JSDoc states "`recorded, never opened`". No `sudo`, keychain mutation, `spctl`, `notarytool`, Homebrew modification or Launch Services `open` invocation.
  - Cleanup after every file: `pressClose()` + `app.dispose()` inside `finally` (`Window.native.test.tsx` also runs its own `Normalize` in `finally` restoring cursor/window/sessions). Orphan sweep verified process executable `comm` only (never `args`, avoiding self-matching) and checked exact PIDs. **After all runs: `0` `macos-host` processes and `0` test windows in `CGWindowList`.**

## 2. Non-headless native test results (`nsh test --target macos`, no `--headless`)

| Test file / mode | Result | Wall / test time | What ran for real on the Mac |
|---|---|---|---|
| `App.test.tsx` (integrated root `App.tsx` cross-mode) | **8 passed, 0 failed** | 16.2 s test (`18.0s` total) | Real native windows, light/dark native screenshots, Settings/Checkup/Shortcuts open/close, theme toggle, mute switch, volume slider drag, reduced motion, intake intents & gated Move to Trash |
| `src/features/nativeCheck/NativeOsBehavior.native.test.tsx` (new in this PR, **final committed file run**) | **4 passed, 0 failed** | 14.0 s wall (`✓ 4 tests: 4 passed, 0 failed (13.1s)`) | Real native Now Playing / command targets driving silent libmpv, native AppKit panel inspect, `openUrl` recorded only, integrated root App light/dark screenshots + real keyboard Escape closing Settings |
| `src/features/intake/Intake.native.test.tsx` | **4 passed, 0 failed** | 5.3 s test (`6.0s` total) | Real `Library` natural order (`clip2` before `clip10`, hidden `.hidden.mp4` skipped), recursive scan, streaming URL refusal with local file placed, native panel screenshots |
| `src/features/overlay/Overlay.native.test.tsx` | **17 passed, 0 failed** | 57.1 s test (`58.2s` total) | Overlay tiers, transport isolation from cell behind, double-click Single Mode, single-click pause delay, overlay timeout, error Retry/Close, loading chip, stall buffering logic, seek bar preview & release, disposed-timer safety, light/dark native screenshots |
| `src/features/spike/SpikeVideo.test.tsx` | **1 passed, 0 failed** | 2 m 45 s test (`166.3s` total) | **Four real libmpv clips decoded into `gpuView` simultaneously**, decoded screenshot pixel assertions, native context menu matrix, system `AlertDialog`, drops; real PNG screenshots verified below |
| `src/features/window/Window.native.test.tsx` (non-headless, background default) | **7 passed, 4 failed** (reported honestly) | 1 m 29 s (`90.1s` total) | Passed 7 listed below; 4 failed on `minimized: yes` / `window in bridge: yes` (analysis below and in §3.2) |
| `src/features/window/Window.native.test.tsx --foreground` (non-headless, foreground) | **7 passed, 4 failed** (reported honestly) | 1 m 26 s (`88.3s` total) | Identical 7 passes and identical 4 failures as background non-headless |

### `Window.native.test.tsx` breakdown (non-headless)

Passed (7):
- `the window title follows the grid and the playlist, change only (3.4s)`
- `Always on Top and a playlist's window state go through the window (1.9s)`
- `the cursor hides over a playing video and shows again at once (5.9s)`
- `the controller's cell visibility drives the real renderer (30.5s)`
- `the preview stays usable at larger text and the minimum window size (5.6s)`
- `the preview keeps working with reduced motion (4.0s)`
- `the preview renders in light and dark with real screenshots (7.0s)`

Failed (4, all related to on-screen minimize / preview bridge signal):
- `real sessions: minimizing pauses the playing cell and restore resumes only it (7.1s)`
- `closing the preview's sessions then normalizing keeps the proof they are gone (6.2s)`
- `the display sleep mode follows real playback and the window state (7.6s)`
- `every control on the screen acts when it is pressed (9.9s)`

Additional **off-screen reference run** (explicitly **not** counted in the non-headless totals): running the same `Window.native.test.tsx` with `nsh test --target macos --headless` (its designed environment per `WindowPreview.tsx` header text `"The off-screen host for the window tests"`) produced **10 passed / 1 failed**: the minimize-and-pause session test **passed in 4.6 s off-screen**, while `closing the preview's sessions then normalizing keeps the proof they are gone` also failed its initial `window in bridge: yes` assertion off-screen. Running each of the 4 non-headless failing tests **in its own isolated `nsh test` process** on non-headless still failed (`minimized: yes` / `window in bridge: yes`), ruling out cross-test order. Root cause is split between (a) the preview's off-screen assumptions (module-level `windowInBridge` signal refreshed only on button `refresh()` calls, 2 s miniaturize/restore timer) and (b) NSH dev-host `<Window>` `miniaturize` behavior analyzed in §3.2.

## 3. Independent OS-level cross-checks (outside the app processes)

### 3.1 `CGWindowList` OS window server sampling

A small read-only Swift CLI compiled into `/tmp` (`CGWindowListCopyWindowInfo` with `.optionOnScreenOnly` and `.excludeDesktopElements`) sampled the macOS window server every 0.35–1 s during native runs:

- Round 1 observed **81** distinct native windows owned by test host processes (`alpha = 1`); round 2 observed **77** distinct windows owned by test hosts. Sampled titles/bounds included:
  - `'NativePlayer'` `1440×923` (integrated root shell window, plus dialog child windows `~453×290`);
  - `'Native OS Check Probe'` `1280×892` (our OS probe window);
  - `'Sunset - NativePlayer'`, `'preview.gpls'`, `'preview.gpls*'`, `'Sunset - preview.gpls*'` (real `WindowPreview` AppKit title-bar updates and dirty-marker transitions observed externally);
  - `'clip-1.mp4 - mpv'` (`944×532` / `956×538`).
- Post-run `CGWindowList` snapshots confirmed **0 leftover test windows**.

### 3.2 Controlled `WindowRef` command experiment in a real `nsh run` foreground app

To test whether `WindowRequest` commands route to real AppKit windows at all, a temporary entry (not committed) in a foreground `nsh run` app called `win.hide()` at 1.5 s, `win.show()` at 3.5 s, `win.minimize()` at 5.5 s and `win.restore()` at 8 s while an external process sampled `CGWindowList` every 0.25 s:

- After `win.hide()`: window count on screen dropped `1 → 0` and stayed `0` for ~2.3 s (`t = 4.22` to `6.16` s samples);
- After `win.show()`: window count returned `0 → 1` (`t = 6.81` s) and stayed `1`;
- Across `win.minimize()` → `win.restore()`: window count stayed `1` and `Window.state()` reported `"minimized": false` throughout.

Conclusion: the `WindowRequest` pipeline and `WindowRef` routing **work** (proven by `hide`/`show` and `SetAttributes` title / `Always on Top` passing on OS). `WindowRequest::Minimize` calls `window.miniaturize(None)` (`nsh-platform-macos` `window.rs:1426–1429`) with `minimizable` defaulting to `true` (`styleMask` includes `Miniaturizable`), yet on NSH development-host `<Window>` windows AppKit miniaturization is not entered (reproduced under `nsh test` default background where `Prohibited` activation policy also applies, `nsh test --foreground`, `nsh run` and `Menu.perform("minimize")`). By contrast NSH's raw `NSWindow` unit test (`window_hover.rs` `miniaturize_clears`) miniaturizes a directly constructed `NSWindow`. This is recorded as an **upstream NSH `0.10.1` development-host `<Window>` miniaturize observation** (nothing under `~/.cargo` or NSH was modified), separate from player `pause_minimized` policy logic (which passed off-screen).

### 3.3 Real Now Playing / command targets and silent decode (`native: true`)

Executed inside the real native host app process (`NativeOsBehavior.native.test.tsx`, **4.9 s** in the final run):
- Opened a real silent libmpv session via `PlayerEngine.createSession` (`ao=null, volume=0, muted=yes`) and verified `status` playing with decoded `w=1920 h=1080` dimensions.
- Created production `MediaSessionController` with `native: true` over `createRustMediaSessionPort()` (`MediaSession.createNative` in Rust `bridge.rs:553`), `setEnabled(true)` and `setContext` fed with the live session's position/rate: controller reported `sessionActive=true`, **`targets=6`** registered media-key command targets and `nowPlayingInfo.title = "Native Round Probe"`. In-app `MediaSession.count()` (rendered from host UI) exceeded baseline handle count.
- `handleCommand("pauseCommand")` (invokes this session's own command handler — never broadcasts keys into other apps on the Mac) produced effect `playback.pause` and caused **both** the real libmpv session (`playback=paused`) and Now Playing snapshot (`playbackRate` `0`) to reflect pause; `handleCommand("playCommand")` resumed `playback=playing`.
- `dispose()` removed targets and released the OS center (Rust `MacosAdapter::teardown`: removes all targets, sets `nowPlayingInfo = None`, `playbackState = STATE_STOPPED`); host process `MediaSession.count()` returned exactly to baseline.

## 4. Native AppKit panels and URL hand-off

Verified on native host (`2.1 s`):
- `Panel.inspectOpenPanelDefaults()`: configures and reads a **real AppKit `NSOpenPanel` without showing it**: `kind="open"`, `appRunning=true`, `canChooseFiles=true`, `allowsMultipleSelection=true`, `allowedFileTypes` contains `"mp4"` and `"mkv"`.
- `Panel.inspectSavePanelDefaults("NativeProbe.gpls")`: real `NSSavePanel` without showing: `kind="save"`, `appRunning=true`, `nameFieldValue="NativeProbe.gpls"`, `allowedFileTypes` contains `"gpls"`. Zero modal panels popped up on the user's screen.
- `openUrl("https://native-round.invalid/probe")` was **recorded** in `app.openedUrls()` (`recorded, never opened` per `test.d.ts`) — **0 browser tabs/windows opened**.

## 5. Packaged ad-hoc `.app` real launch smoke

Built with `nsh package` (`--target macos --sign - --id com.wade11s.nativeplayer.probe --name NativeOSProbe --icon packaging/icon.png -o /tmp/np-native-pkg-out src/features/nativeCheck/NativeOsCheckHost.tsx`, CLI overrides so `nsh.json` stayed 0 diff):

- Package result: `rc = 0` (2.0 s with warm release runner); bundle `/tmp/np-native-pkg-out/NativeOSProbe.app`.
- Read-only signature check: `codesign --verify --deep` exit code **0** (`Signature=adhoc` from `codesign -dvv`).
- Launched **directly via the `.app` Mach-O executable** (`Popen`, `start_new_session=True`, isolated `HOME` and `NATIVEPLAYER_DATA_DIR` in `/tmp` — **no Launch Services `open`** so Launch Services database was not touched):
  - OS `CGWindowList` found window owned by **exact PID 92312** with bounds `{"Height": 892, "Width": 1280, "X": 135, "Y": 64}`, `alpha = 1`, name `"Native OS Check Probe"` (owner `"NativeOSProbe"`).
  - App remained alive after 4 s (`alive_after_4s = True`).
  - Clean shutdown by our `SIGTERM` to the exact PID: exit code `-15` (terminated by SIGTERM as expected); windows for that PID remaining afterwards: **0**.
  - User `~/Library/Application Support` NativePlayer-related directories before/after snapshot identical: **True**.
  - Remaining `macos-host` processes after final cleanup: **0**.

## 6. Real native screenshots and pixel checks

Five curated screenshots are committed under `docs/screenshots/native-round/` (resized copies of real NSH native `app.screenshot` PNGs, ≤1200 px wide per `AGENTS.md` §4.4; no PNG was fabricated). Original PNG stats below are saved verbatim in `/tmp/np-native-evidence/spike-png-stats.json` for cross-checking:

| File | Source run | Pixel facts measured on original native PNG |
|---|---|---|
| `root-shell-light.png` | `App.test.tsx` / `NativeOsBehavior` on non-headless native AppKit | Original `2880×1782` (Retina 2×), `333271` bytes, mean luma `249.4`, luma std dev `20.6` |
| `root-shell-dark.png` | Same real App switched via app-scoped theme toggle | Original `2880×1782`, `323914` bytes, mean luma `22.1`, luma std dev `20.8` (true light→dark transition) |
| `four-videos-overlay.png` | `SpikeVideo.test.tsx` on non-headless native AppKit (`ao=null` silent) | Original `2560×1600`, `592743` bytes, **33.2%** sampled pixels high-saturation colourful (`4960` sampled), **164** quantized colour levels (real `testsrc2` decoded video in 4 cells) |
| `dialog-over-videos.png` | `SpikeVideo.test.tsx` real `src/ui` `Dialog` over 4 playing video cells | Original `2560×1600`, `613307` bytes, **30.8%** colourful sampled pixels (`4960` sampled), **169** quantized colour levels |
| `intake-panel-native.png` | `Intake.native.test.tsx` on native host | Real native panel render (`IntakePanel` mounted over real `Library`) |

All five PNGs were **visually inspected** by the agent with an image reader:

- Integrated shell renders cleanly in light and dark with crisp typography, full button group, disabled `Move to Trash` state, real `IntakePanel` and working volume slider (`80%`) and Mute switch.
- Four video cells display distinct moving colour-bar test patterns with working overlay badges (`PAUSED · MUTED`, `PLAYING`), transport buttons, seek sliders and switches, and the `"Cell parameters"` dialog composites cleanly above the active `gpuView` surfaces.
- **Honest non-blocking UI polish observations from real native pixels** (production code intentionally left untouched in this test/evidence PR):
  1. In root `AppShell`, the bottom of the inner `Active session` box in the `"Audio and session"` card slightly overlaps/touches the top edge of the footer status card below it.
  2. Root `AppShell`'s footer status block currently displays developer probe fields (`grid=... applyRes=...`, `probe=off`, `mediaNotice=...`) to the end user; gating those behind debug mode or trimming to user-facing status lines would polish the production surface.
  3. `IntakePreview`'s narrow fixed-width host card touches the right edge of the `"Intake demo"` probe button label (test-host-only layout, not `IntakePanel` itself).

## 7. Pure-headless CI gate proof (so GitHub `check` stays green without libmpv/ffmpeg)

All native-only tests skip their bodies on pure headless using the screenshot probe guard (`"needs a real platform"` / `"ERR_NSH_TEST_UNSUPPORTED"`), and `App.test.tsx` no longer calls `player-core` native modules from the test VM (so it passes **both** pure headless and `--target`, fixing a cross-mode failure observed on `--target` where NSH rejects native module calls from the test file). `handleLifecycle.headless.test.tsx` verifies real `SettingsStore.count()` and `MediaSession.count()` returning to exact baseline on pure headless and skips on `--target`.

Unmodified default `./scripts/ci-verify.sh` run **fresh after the final non-`.md` edit** (`/tmp/np-native-pr-ci-verify-r2-default.log`):
- Exit 0, `OK: no warnings, all checks and tests passed`, **0** warning lines (`scan` recorded `SCAN EXIT:0` in `/tmp/np-native-pr-ci-verify-r2-default-scan.log`).
- Pure headless TS **`✓ 2826 tests: 2826 passed, 0 failed (1m 43s)`**.
- `cargo test --locked` **`1832` passed / `0` failed across `76` suites** (`0` local skips; libmpv suites self-skip on GitHub `macos-15`).
- Log mtime ordering: max non-`.md` file mtime `1798305175.688` < `ci-verify` log mtime `1798305692.056` (margin `+516.4 s`) ≤ `scan` log mtime `1798305694.537`. Only `.md` documents were written after those logs.

### Transparent note on local real-libmpv parallel flakes seen during local gate runs

Because this Mac has Homebrew libmpv/ffmpeg installed while GitHub `macos-15` does not, local `cargo test` executes real-libmpv suites that self-skip on CI. Two intermediate `ci-verify` attempts (`/tmp/np-native-pr-ci-verify-1.log` earlier on `main` and `/tmp/np-native-pr-ci-verify-r2.log` on this branch) hit pre-existing, **0-diff vs `origin/main`** real-libmpv timing/parallelism flakes:
- `ext/player-core/tests/loop_seek_real.rs` `the_native_ab_loop_and_the_time_ahead_mark_loop_land_on_the_same_frame` (`EVENT_TIMEOUT = 20s` wall-clock window counting 10 wraps of a 500 ms loop; reported `only 8 of 10` / `7 of 10 wraps happened` under desktop CPU bursts). Guarded by `libmpv_available` / `ffmpeg_available` (lines 53/81). Verified passing **3 consecutive isolated serial runs** (`--exact --test-threads=1`, `1 passed` each in `/tmp/np-loop-iso-attempt-1.log` to `-3.log`).
- `ext/player-core/tests/real_session.rs` `a_real_file_loads_reports_its_duration_and_closes_without_hanging` (`timed out after 20s waiting for the paused state` only in parallel `cargo test` phase). Guarded similarly. Verified passing isolated in **0.09 s** (`1 passed` in `/tmp/np-realsession-iso-1.log`).
The subsequent unmodified default `ci-verify.sh` run then passed **all `1,832` Cargo tests with 0 skips** and all `2,826` TS tests with 0 failures. GitHub CI is unaffected because its runners carry neither libmpv nor ffmpeg and every real-libmpv test uses the canonical self-skip guard.
