# ADR 0030: The root playback canvas — real multi-video cells on `VideoGrid`

Status: accepted (issue #79, on the shell of ADR 0028/0029 and the loop rule of
ADR 0002).

## 1. Context

Up to PR #78 the integrated root shell (`src/features/shell/AppShell.tsx`)
rendered toolbar, intake, audio/session and dialogs, but the window had **no
video**: `App.tsx` opened no player, the `gpuView("nativeplayer/video")` renderer
was only driven by the P1.4 spike hosts (`GridGpuViewApp.tsx`,
`WindowPreview.tsx`), and the action registry's engine adapter still resolved
`cell-…` ids against `PlayerEngine` sessions nothing created. Issue #79 asks for
the user-visible outcome: local files, folders and `.gpls` playlists open into a
real multi-video grid inside the root window, with transport, layout and the
already shipped per-cell overlay.

The two candidate foundations were not equivalent:

| | `PlayerEngine` (`engine/bridge.rs`) | `VideoGrid` (`render/mod.rs`) |
|---|---|---|
| Frame path | none — sessions have no render context | `VideoGpuRenderer` draws `SourceRegistry` sources |
| `gpuView` binding | no | yes (`sourceId`, `cells`, `visible`) |
| Threads | own `mpv_wait_event` loop per session | own event thread **and** render worker per source |
| Options | `pre_init_options` + session options | `playback_options` + pre-init options |

Attaching a `VideoSource` event thread to a `PlayerEngine` handle would put two
event threads on one mpv core, which SPEC §7.3.3 forbids, and a
`PlayerEngine` session could still not draw. A second unrendered engine pool next
to the drawn one would also mean two owners for one cell.

## 2. Decision: the canvas is `VideoGrid`, extended in place

`VideoGrid` / `SourceRegistry` / `VideoSource` gain the control plane a shell
needs, with **every existing method, signature and default kept byte-compatible**
(`GridGpuView.test.tsx`, `SpikeScreen.tsx`, `bench/` and `videoSession.ts` call
them):

- `open_source(path, silent)` — unchanged; it now delegates to the same
  options-aware constructor with `PlaybackOpenOptions { silent }`, and
  `render::source_control::default_options_keep_the_exact_legacy_option_set`
  proves the produced option vector is identical to the old `playback_options`.
- `open_source_with_options(path, options_json)` — new. The JSON is
  `PlaybackOpenOptions` (`silent`, `hwdec`, `hwdecExtraFrames`, `loopFile`,
  `volumePercent`, `muted`, `volumeMaxPercent`), validated before any handle is
  created (unknown `hwdec`, non-numeric or out-of-range `hwdec-extra-frames`, an
  unsupported `loop-file`, a non-finite volume → `Err`). The shell's canvas fills
  `volume-max=200` when it names none.
- `statuses()` — new, `Vec<SourceStatus>` read from cached atomics only.
- Transport: `play`, `pause`, `toggle_pause`, `stop_source`, `seek_absolute`,
  `seek_relative`, `set_volume_percent`, `set_muted`, `toggle_mute`, `set_rate`,
  `select_track`, `set_loop_range`, `clear_loop`, `set_source_property`,
  `run_source_command`.

`SourceStatus` is a **separate** `JsObject` from `SourceMetrics`: external
`SourceMetrics { … }` struct literals exist, so adding fields to it would break
them. `.nsh/types` exposes `SourceStatus` exactly as `{ id, path, sourceWidth,
sourceHeight, timePosMs, durationMs, paused, muted, volumePercent, rate, loaded,
eof, framesRendered, error }` (JS object fields are camelCased by the bridge),
which is what `SourceStatusWire` and `RustPlaybackBridge` use verbatim.

### 2.1 The JS thread never blocks on mpv

Every control method follows the one non-blocking path `engine/real.rs` proved:

```rust
if self.shared.closing.load(SeqCst) { return false; }      // inside the lock order
let Some(handle) = self.handle() else { return false };     // Mutex clone
handle.command_async(0, &["set", "pause", "yes"])           // and ["seek", secs, flags]
```

- `seek` uses `"absolute"`, `"absolute+exact"`, `"relative"` or `"relative+exact"`
  with `format!("{:.3}", ms as f64 / 1000.0)`.
- Property writes are `["set", name, value]` (one uniform async route).
- Nothing is called from the render worker or from a callback; `statuses()`
  reads atomics, so a 2 Hz poll per cell is free.

`set_source_property` and `run_source_command` are **allowlisted** — a named
property in its **real mpv spelling** (`video-aspect-override`, `panscan`,
`video-pan-x`/`y`, `video-zoom`, `video-rotate`, `brightness`, `contrast`, and
`loop-file` for a cell's end action) or the one command `["sub-add", path]`. The
shell never forwards an arbitrary string to libmpv, and an upstream spelling
that is not an mpv property (`rotate`, `aspect`) is refused —
`the_allowlist_names_mpv_properties_not_their_upstream_spellings` proves both
halves. The volume **cap** is deliberately not an mpv property here: mpv's
`volume-max` is fixed at 200 at open time and the shell enforces the user's cap
itself (§7).

### 2.2 Optimistic, then observed

`play`/`pause`/`toggle_pause`/`set_muted`/`toggle_mute`/`set_volume_percent`/
`set_rate` store the new value in the cached atomics **before** the command is
queued, and `toggle_*` flips with `fetch_xor`. The `pause`/`mute`/`volume`/
`speed` observers confirm within one event tick, so a poll that runs in between
sees the value the user just chose rather than the previous one (which would
flip a toggle back on screen). The TS controller mirrors the same rule with a
1.2 s `optimisticUntil` window.

### 2.3 New observations always take the next id

`event_worker` keeps `time-pos` 1, `pause` 2, `width` 3, `height` 4 and adds
`duration` 5, `mute` 6, `volume` 7, `speed` 8. Renumbering 1–4 would make a
hot-reloaded shell read a duration as a position.

## 3. A-B looping: never `ab-loop-*`, never a JS timer (ADR 0002)

`src/looping/mod.rs` and ADR 0002 forbid libmpv's native `ab-loop-a`/`ab-loop-b`
and any `setTimeout` loop. The canvas obeys both:

- `set_loop_range`/`clear_loop` only store bounds on a per-source `LoopShared`
  (`enabled`, `start_ms`, `end_ms`, `next_allowed_jump_ms`) and wake a worker.
- The worker (`loop_worker`, spawned lazily on the first range and joined in
  `shutdown`) sleeps on a `Condvar` with a bounded timeout, reads the cached
  `time_pos_ms` atomic (never a blocking `mpv_get_property`) and asks the pure
  `source_control::decide_loop` whether to `Wait { timeout_ms }` or
  `Jump { target_ms }`.
- A jump is exactly one **non-blocking** `command_async(["seek", secs,
  "absolute+exact"])` to the range's start, then a 250 ms cooldown
  (`LOOP_JUMP_COOLDOWN_MS`): one end position can never fire a burst of seeks.
- `decide_loop` is deterministic and unit-tested (`source_control.rs`): jump
  within 40 ms of the end, jump forward when the position is more than 500 ms
  before the range, otherwise sleep at most 100 ms.
- `ext/player-core/tests/render_transport.rs ::
  the_a_b_loop_wraps_by_seeking_and_never_touches_ab_loop` proves the wrap on a
  real 30 fps clip (`ao=null`), and `grep -rn "ab-loop" ext/player-core/src`
  finds no setter anywhere.

## 4. The TypeScript seam: one port, two bridges

`src/features/playback/`:

| File | Role |
|---|---|
| `PlaybackBridge.ts` | The port: `nativeViews`, `testMedia`, open/close/status, the transport set, the loop set, `setProperty`/`command`; plus `isLocalPlaybackPath`/`toLocalPath`. |
| `RustPlaybackBridge.ts` | `player-core`'s `VideoGrid`; maps `SourceStatus` → `SourceStatusWire`; converts `file://` to a path and refuses any other scheme. |
| `InMemoryPlaybackBridge.ts` | A pure TS simulation (no `player-core`, no file, no mpv) that records every call in `log` and keeps a complete simulated status, so overlay/transport behaviour is genuinely testable. |
| `PlaybackController.ts` | The one owner of the cells, the private layout, the polls and the active-cell store. |
| `PlaybackCanvas.tsx` | The stage body: `gpuView` cells (real bridge only), hit layers, direct per-cell control bars (`src/ui` `Button`/`Slider` in `pointerEvents: "auto"` layers above hit and `gpuView`), the empty state and the summary pill. |

`InMemoryPlaybackBridge` is a **second implementation of the port**, not a
`memoryPorts`/`fakes` test double: `createProductionShellDeps` instantiates it for
`nativePlayback: false` (an embedding host that owns the video), and
`createMemoryShellDeps` gives the preview host the same class. ADR 0028 §2's rule
(production modules never import `memoryPorts`/`fakes`) is therefore intact.

## 5. The controller's contracts

- **A private layout handle.** `createPlaybackController` takes a `GridLayoutPort`
  (default: the real `GridEngine` with `gridStore.ts`'s settings defaults) and
  creates **its own** handle. `src/features/grid/gridStore.ts`'s module handle is
  never touched, so the canvas and the P1.4 spike host can coexist. The handle is
  created on the **first cell** — an idle mount calls no `GridEngine` method at
  all — and destroyed in `dispose()`.
- **Deterministic cell ids** `c1`, `c2`, … so `canvas-cell-c1`,
  `canvas-hit-c1`, `overlay-play-pause-c1` are stable selectors.
- **Batched opens.** A real `openSource` creates an mpv core, a render context and
  two threads; opens therefore run one per macrotask (`setTimeout(…, 0)` chain)
  behind a generation token, so `Close All`, `dispose` or a second intake cancels
  what has not opened yet.
- **One status poll (500 ms) while cells exist**, cleared when the last cell
  closes and on `dispose`. It merges cached statuses, reports the video's shape to
  the layout (`setShape`) and mirrors each cell into `activeCellStore`
  (`setCells`, `onCellLoaded`, `onCellClosed`, `setActiveCell`,
  `setCellActionState`). The store is reset (`resetActionStore`) only when the
  **last** mounted canvas unmounts, so a test host that mounts two windows cannot
  wipe the other one.
- **Only owned sources are closed** (`bridge.closeSource(id)` per cell); the
  controller never calls `bridge.closeAll()`, which would close another mount's
  sources.
- **Intake plan mapping** (`applyIntakePlan`, defensive over `unknown`):
  1. a placement whose `cell_id` names an existing cell replaces that cell;
  2. placements sharing a `group_index` while `is_list` is true become one cell's
     list, in placement order, opening at the first placement's `list_index`;
  3. every other placement becomes its own new cell, in placement order;
  4. a non-local `uri` is dropped before it reaches a bridge;
  5. `null`/`undefined`/`{}`/no-placements is a no-op (a cancelled picker).
- **`.gpls` open** adopts the file's `gridState` on the private layout, opens its
  local videos in order, skips remote entries, and reads `rate`/`volume`/
  `muted`/`end_action` per entry when present. Opening a playlist as the **first**
  action still adopts its layout: the parsed state is kept in
  `pendingGridStateJson` and the next `createLayout` (the one the first cell
  triggers) passes it to `GridEngine.create(json, settingsJson)`. The rule is
  *consume once*: the first layout creation clears it, so a later user layout
  action starts from the layout in force; a subsequent `applyGridState(null)`
  clears a state adopted earlier.
- **Document sync**: structural changes call the shell's `onDocumentChange`
  (`playlistSession.setVideos` + `setGridState`), so Save writes what is on
  screen. An **idle** mount writes nothing, and opening a `.gpls` does not mark it
  dirty (the session resets its fingerprint baseline right after `applyPlaylist`;
  ADR 0012).

### 5.1 Per-cell control bars: direct `src/ui` controls over the picture, no hide timers

`PlaybackCanvasStage` renders one `CanvasCell` per cell (`<Each of={cells()}
key={(cell) => cell.cellId}>`). Each `CanvasCell` draws:

1. the `gpuView` (`sourceId` from the live source; a plain `bg-video-bg` surface
   when `nativeViews` is false);
2. a hit layer (`testID="canvas-hit-<id>"`) for focusing the Active Cell and
   opening its context menu (`onContextMenu` with `event.pagePosition`);
3. **top and bottom control bars** built directly from `src/ui` `Button` and
   `Slider` inside `pointerEvents: "auto"` boxes (`zIndex` 50) above both:
   - top bar: file title and Prev/Next (only for a list with > 1 entry),
     Mute/Unmute and Close;
   - bottom bar: Play/Pause, a seek `Slider` (maps 0–100 % to `onSeek`), the live
     `m:ss` time pair, and a Single Mode toggle.

Buttons invoke the cell's `controller.overlayActions(cellId)` callbacks — the
same controller callbacks unit-tested in `playbackController.test.ts` and wired
to the menus and shortcuts — and keep the `overlay-play-pause-<id>` and
`overlay-close-<id>` test ids. Bars stay visible while a cell is open (no
3 s auto-hide timer racing input or screenshots). Clicking a bar button never
falls through to the hit layer.

**Why not `CellOverlay` inside the root canvas.** During local non-headless
visual acceptance we measured that `<CellOverlay>`'s `pointerEvents: "box-none"`
wrapper chain let AppKit clicks fall through to the hit layer below (pressing
`overlay-close-c4` focused `c4` and paused it instead of closing it), and its
`overlay_timeout` hide cycle raced status waits. `PlaybackController`'s
`overlayState`/`overlayActions` methods and their unit tests are retained, but
the root stage renders its own direct `src/ui` bars.

## 6. Launch flags and safe test launches

`ShellLaunchOverrides` gains four documented fields (defaults in parentheses):

| Flag | Default | Meaning |
|---|---|---|
| `nativePlayback` | `true` | Open real libmpv sources for the canvas (`false` → the in-memory bridge, used by every OS-behaviour test). |
| `playbackSilent` | `false` | `ao=null` + `mute=yes` for every source (every automated run passes `true`). **A production launch leaves it `false`, so the user hears real CoreAudio output; `ao` is not overridden.** |
| `autoOpenTestClips` | `0` | Open that many `VideoGrid.testMedia()` clips on launch, numerically sorted (`clip-2` before `clip-10`). `0` enumerates no clip and never loads libmpv. |
| `autoOpenPlaylistPath` | `null` | Open that `.gpls` through `playlistSession.openPath` on launch. |

`App.test.tsx`'s and `AppShellVisual.native.test.tsx`'s `safeLaunch` and test 4 of
`NativeOsBehavior.native.test.tsx` add `nativePlayback: false, playbackSilent:
true`, so no existing suite can spawn an mpv core by accident.

`RootPlaybackVisual.native.test.tsx` is the one file that needs the opposite. It
detects the target **before** opening anything:

```ts
function isTargetHost(): boolean {            // no libmpv, no file, no window
  try { GridEngine.defaults(); return false; } // pure headless: a native module works
  catch (error) {
    if (String(error).includes("is not available in the test file under --target")) return true;
    throw error;
  }
}
```

On pure headless it returns before `open`, so `Libmpv` is never loaded and no clip
is enumerated; on a target it opens `App.tsx` with `autoOpenTestClips: 4` (or the
playlist fixture) and writes PNGs to `/tmp/np-playback-visual-evidence/`.

### 6.1 The decode policy a cell opens with

The canvas reads the decoding dialog's own policy (`decodeController.
sessionOpenOptions()`) so a cell decodes like a `PlayerEngine` session, but only
the policies that end in system memory are usable with the software render
context: `no`, `auto-safe`, `auto-copy`, `videotoolbox-copy`. Anything else
(a GPU-resident `videotoolbox`) falls back to `hwdec=no` rather than black-screen a
cell.

The same four values are what the **Rust boundary** admits:
`render::source_control::ALLOWED_HWDEC` is exactly that set, so
`VideoGrid.open_source_with_options` refuses `auto`, `videotoolbox`, `vaapi`,
`cuda` and any other GPU-resident mode before a handle is created — the shell's
clamp is a convenience, not the guarantee
(`only_copy_back_hardware_decoding_is_accepted`).

## 7. What this ADR does **not** claim

Honest limits, so no reader thinks the canvas is further than it is:

- **End actions.** A cell opens with `loop-file=inf` unless its `.gpls` entry
  says another `end_action`; the menu's change writes `loop-file` (`inf` for
  `loop_file`, `no` for every other action) to the live source and is remembered
  for that cell's next open (`nextFile`/`previousFile` re-open in place). The
  state mirrored into `CellActionState.endAction` starts at `loop_file`, so the
  Loop File checkmark is true from the first render. The list-navigation actions
  (`next_file`, `previous_file`, `shuffle_file`) and `pause`/`stop`/`close` are
  **not auto-run** by the canvas yet: they all mean "do not loop", and
  **Next/Previous** and the list stepping stay manual and wrap.
- **Volume cap.** `setVolumeMax` updates the cell's own cap (clamped 100–200) and
  every volume set is clamped to it, so the Maximum Volume checkmark and what is
  heard agree; lowering the cap below the current volume brings the volume down
  with it. The cell bars have no separate volume slider (cell Mute is on the top
  bar; volume is on the shell's `Audio and session` card). Open-time mpv
  `volume-max` is set from the launch settings cap (`video_defaults/volume_max`,
  default 100): raising a cell's cap via the menu above that setting's open-time
  value lets the shell send values mpv still caps until the cell reopens (status
  polling corrects the displayed volume within one tick). Recorded from review
  r2 L-b; enforcing `volume-max=200` unconditionally at open is a future small
  refinement.
- **Picture transforms.** The aspect override (`video-aspect-override`), the zoom
  (`video-zoom`) and the 90°/180°/270° rotations (`video-rotate`) are applied to
  the live source. Horizontal/vertical flips are recorded in `CellActionState`
  (so the menu checkmark is honest) but no `vf` chain is added yet.
- **Track lists.** `audioTracks`/`subtitleTracks` stay empty (the Rust status has
  no track list), and `select_track` is best-effort.
- **Drag and drop.** Not wired onto the stage (`IntakePanel` and the toolbar
  remain the intake paths); the hit layer has no `onFileDrop`.
- **Trash.** The action stays disabled (`trashActionState` is the production
  hardcoded `false`), as ADR 0028 shipped it.
- **One accepted, bounded race (L1).** `VideoSource::run_async` checks
  `closing` and then clones the `Arc<MpvHandle>` under the mutex; a command that
  races `shutdown` between those two steps can hold a transient clone while
  `Arc::try_unwrap` runs, in which case the core is logged
  (`nativeplayer: a handle reference outlived its threads`) and left to that
  thread instead of being destroyed under it. The window is microseconds, the
  behaviour matches the pool's pre-existing stuck-worker allowance, and no
  `nativeplayer:` line appeared across any full `cargo test` run on this branch.
  Holding the mutex across the check and the clone would close the window at the
  cost of a lock the render thread shares; the accepted trade-off is recorded
  here.

## 8. Layout budget and stage containment

`AppShell` renders an outer full-height wrapper (`relative h-full flex-1
bg-background`) containing:

1. **`shell-main-column`** — the visible column (`height: "100%"`,
   `flexShrink: 0` set inline so Yoga never computes its basis from siblings),
   holding only: header card `shell-card` → the direct JSX stage wrapper
   `<View testID="playback-canvas" class="relative flex-1 ...">` (`onLayout`
   reporting container size) → the bounded workspace `Scroll` (`max-h-44`
   holding `IntakePanel` and the compact single-row `Audio and session` card) →
   the footer (`shell-footer-status` in production, `shell-diagnostics` in the
   preview host);
2. **the dialog components as siblings after `shell-main-column`** (inside the
   outer wrapper, outside the body flex column).

Both structural rules were verified by native layout probes during visual
acceptance:

- A closed `<Dialog>`'s host wrapper carried flex growth and silently consumed
  **half** of the remaining free height below the footer (`231.5 pt` = `463 / 2`)
  when dialogs sat inside the same column after the footer. Moving dialogs
  outside `shell-main-column` and giving that column explicit `height: "100%"`
  with `flexShrink: 0` eliminated the competition.
- Rendering the `flex-1` stage wrapper **directly in `AppShell`'s JSX** (rather
  than as `PlaybackCanvas`'s own root `flex-1` under a component wrapper) made
  the stage absorb all remaining window height cleanly. `h-full` on `App.tsx`'s
  window content wrapper keeps the chain explicit.

Measured on native `1440×900` (`contentBounds` height `891 pt`): `shell-card`
`y=20 h≈178`, 2×2 four-cell stage occupying the central body (~470 pt tall),
compact cards ~110 pt below it without clipping `shell-active-cell` or
`playback-engine-status`, and `shell-footer-status` pinned near the bottom with
only normal root bottom padding below it. All fourteen existing toolbar buttons
stay visible; `shell-open-playlist` is the fifteenth (wrapping inside two rows).

## 9. Verification

- `ext/player-core/tests/render_transport.rs` — eight real-libmpv tests
  (`ao=null`, generated clip, self-skip without libmpv/ffmpeg, serialized with a
  mutex because `SourceRegistry` is process-wide).
- `render/source_control.rs` unit tests — options, allowlists, `decide_loop`.
- `src/features/playback/playbackController.test.ts` — eleven tests over the real
  `GridEngine` and the in-memory bridge, including the saved-grid-state adoption
  on a fresh first open (`auto_cols`, which fails without the fix), the
  end-action/`loop-file` pair (live and before-open), the volume cap mirror, and
  the real property names rotation/aspect/zoom are sent as.
- `src/features/shell/AppShell.test.tsx` — four additive tests over the preview
  host (canvas cell, folder plan, toolbar/canvas buttons, clean remount).
- `src/features/shell/RootPlaybackVisual.native.test.tsx` — the two native visual
  cases (four clips, a `.gpls` with a skipped remote entry).
- `tests/scenarios/playback-canvas.md` — the behaviour/test citation checklist and
  the evidence PNG checks.

## 10. Review and native visual-acceptance record

- **Independent code review (`zhipu/glm-5.3-flash`)**:
  - r1 (`/tmp/np-review-reports/issue-79-review-r1.md`) `VERDICT: CHANGES_REQUIRED` on 1 High (fresh first-open `.gpls` `gridState` dropped before layout handle existed) and 4 Medium (rotation allowlist name, end-action `loop-file` no-op/untruthful state, `volumeMaxPercent` state mirror, GPU-resident `hwdec` in Rust allowlist) plus 4 Low.
  - All fixed in `b4ca9ed` with red-probe proof on H1 (`auto_cols` adoption test fails `expected "auto_rows" to be "auto_cols"` without the fix); r2 (`/tmp/np-review-reports/issue-79-review-r2.md`) **`VERDICT: CLEAN`** (8/8 closed, 25/25 files reviewed, 0 Critical/High/Medium).
- **Orchestrator native visual-acceptance round (`AGENTS.md` §4 visual-acceptance carve-out)**:
  - Prebuilt `nsh-app-player-core-macos-host` and `-describe` externally (rc 0, 220.2 s) so NSH's internal build cap was never touched; ran `python3 scripts/make_playback_visual_fixture.py` to write `/tmp/np-playback-visual/fixture-playlist.gpls` (3 local `testdata/clip-1..3.mp4` + 1 `https://` entry).
  - Ran `nsh test --target macos src/features/shell/RootPlaybackVisual.native.test.tsx` **without `--headless` and without `--foreground`** (`ao=null` silent via `playbackSilent: true`, unique `/tmp` `dataDir`, all eight safe `ShellLaunchOverrides`).
  - Two rounds of findings fixed directly by the orchestrator and re-reviewed: (1) default NSH per-test 30 s budget was shorter than real four-clip open + pause/resume + close flow (test body ran 32.5 s — added explicit 120 s `test` budget), and playlist status notice assertion was message-order fragile (replaced with deterministic `3 videos playing` summary + `shell-footer-status` visibility); (2) replaced `CellOverlay` with direct `src/ui` control bars after click-through probe, and fixed the main-column layout containment described in §8. Existing shell tests still pass unchanged.
  - Final non-headless run (`/tmp/np-i79-native-playback-visual-r4.log`): **`2 tests: 2 passed, 0 failed` in `46.4 s`** (case 1 `32.5 s`, case 2 `13.9 s`), **0** warning lines. Post-run OS checks: **0** leftover `macos-host` processes, **0** leftover test windows (`CGWindowList`), user `~/Library/Application Support` unchanged.
- **Real curated screenshots** in `docs/screenshots/playback-canvas/` (originals `2880×1782` 2x Retina, visually inspected and pixel-verified, resized with `sips -Z 1200`):
  - `root-4-videos-light.png` (1200×742): 2×2 real four-video grid with blue Active Cell border on `c1`, top bars (`clip-N.mp4`, `Mute`, `Close`), bottom bars (`Pause`, seek slider, live time, `Single`), summary pill `4 videos playing` + `Close All`, compact cards and clean `ready` footer. Four quadrant saturated-colour pixel fractions: **67.2 %, 64.5 %, 73.0 %, 67.1 %** (mean luma `164.82`).
  - `root-4-videos-dark.png` (1200×742): dark appearance with the same 2×2 grid and live bars; times advanced independently across cells. Four quadrant saturated-colour fractions: **67.3 %, 64.6 %, 73.2 %, 67.2 %** (mean luma `54.42`).
  - `playlist-3-videos-light.png` (1200×742): the playlist's 3 local videos playing (`sources=3 loaded=3 frames=yes`), remote entry skipped and footer notice `"info: 1 network/streaming entries were skipped — local playback only."`. Three sampled-region colour fractions: **59.3 %, 59.5 %, 58.8 %**.
- **Fresh unmodified `./scripts/ci-verify.sh`** run **after** all non-`.md` edits and curated PNGs (`/tmp/np-i79-final-ci-verify.log`, explicit scan `/tmp/np-i79-final-ci-verify-scan.log` with `SCAN EXIT:0`): exit `0`, `OK: no warnings, all checks and tests passed`, **0** warning lines, TS **2873 tests: 2873 passed, 0 failed**, Cargo **1856 passed / 0 failed / 0 ignored across 77 suites** (0 local skips, 0 mpv-leak `nativeplayer:` lines). Minimum non-`.md` mtime margin before the `ci-verify` log is **+217.9 s**; only `.md` files were written after it.
