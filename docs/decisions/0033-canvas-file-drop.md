# ADR 0033: Native file drag-and-drop onto the player canvas

Status: accepted (issue #85, on the canvas of ADR 0030 and the player-only
window of ADR 0032).

Related: ADR 0011 (intake), ADR 0028 (root shell integration), ADR 0030
(playback canvas), ADR 0032 (player-only window and Settings Hub), SPEC §10.5
(local-only playback), upstream GridPlayer
`player/managers/drag_n_drop.py::_drop_files` and
`utils/files.py::get_playlist_path`.

## 1. The owner's request

「实现拖动视频文件到画布的添加视频方式」 — dragging local video files from
Finder onto the player window must add them and play them, the way GridPlayer
does, with visible drop feedback.

Before this decision the canvas could only be filled from the transport strip
(*Add Files…*, *Add Folder…*, *Open Playlist…*) and from the empty state's own
buttons. All of them go through an OS panel; none of them could receive a drag.

## 2. What NSH `0.10.1` actually offers (verified, not assumed)

- `ViewProps` carries `onFileDragEnter({uris, mimeTypes, links})`,
  `onFileDragLeave()` and
  `onFileDrop({uris, mimeTypes, pagePosition?, files, links})`.
  `uris` are local `file:` URLs; `links` holds the dropped `http:`/`https:`
  links and never mixes them into `uris`; `pagePosition` is in **window**
  coordinates on macOS. Listening to `onFileDrop` is what makes a view a drop
  destination.
- `nsh-platform-macos`'s `file_drop_target` picks the innermost view under the
  pointer and walks **up** its parents until it finds a view with
  `EventKind::FileDrop`, stopping at a `ViewKind::Modal` or the root and
  answering `None` there. Two consequences this decision depends on:
  1. children without `onFileDrop` (`canvas-hit-c1`, buttons, the `gpuView`) do
     **not** block the walk — the stage's cells are all inside the canvas;
  2. while any modal (Settings Hub, Keymap Editor, Checkup…) is open, a drop outside
     it hits nothing, which is upstream's `is_modal_open()` rule for free.
- `set_target` emits `FileDragEnter` on target **enter** and `FileDragLeave` on
  target change or clear, and only the single target node is consulted. Splitting
  the three handlers across nested parents would therefore break the pair.
- `app.dropFiles(selector, uris)` (`.nsh/types/nsh/test.d.ts`) drops the middle
  of a selector, resolves to the nearest listening view, and fires
  `FileDragEnter` → `onFileDrop` → `FileDragLeave` in that order on macOS. It
  accepts `file:` and `http(s):` URLs only.

## 3. Decision

### 3.1 One listener set on the `playback-canvas` wrapper

`AppShell`'s existing `playback-canvas` `View` gains the three handlers
together; `PlaybackCanvas.tsx` and `PlaybackController.ts` are untouched (`0`
diff). The wrapper is the whole stage area, it already owns the `onLayout` used
for the canvas's size, and it survives every cell opening and closing — so a
drag keeps its target while cells appear underneath it.

`onLayout` now also records the wrapper's origin (`event.bounds.origin`), which
the drop handler subtracts from `pagePosition` before hit-testing cells.
`PlaybackController.view().grid.cells[].rect` is in canvas coordinates, so that
subtraction is what turns a window point into a cell.

### 3.2 Placement rules (upstream parity)

- **A dropped `.gpls` opens as a playlist and nothing else in the drop is
  added.** `findDroppedPlaylistPath` takes the first `.gpls` path
  (case-insensitive; upstream `get_playlist_path`), and the controller returns
  after `playlistSession.openPath(path)` — exactly upstream `_drop_files`'s
  early return. The session's own notice (`Playlist opened: …`, or its error)
  is the one message; the drop controller does not add a second.
- **Everything else goes to the Rust intake planner**
  (`deps.intake.openDroppedPaths` → `intakeDrop` → `Library.intakePaths`), which
  stats files, scans folders recursively on blocking threads and natural-sorts
  their lists. `https://…`/`http://…` links are handed over raw so the Rust
  side refuses them with its `streaming-unsupported` notice; **no URL ever
  reaches mpv**.
- **`insert` passes no target cell; `replace` passes the cell under the
  pointer.** This is the one non-obvious rule, and it comes from reading the
  Rust planner rather than from its name:

  `ext/player-core/src/library/intake.rs::plan_groups` sets
  `keeps_target = target_cell_id.is_some() && (single || (position == 0 &&
  drop_action == replace))`, so a **single** placement keeps the target cell
  even for `insert` (and `replaces_target` is merely a flag);
  `PlaybackController.applyIntakePlan` → `intakeEntries` names that cell
  `replaceTarget` whenever the `cell_id` names a live cell, "whatever
  `replaces_target` says — a target is a target". Passing the hit cell with
  `insert` would therefore overwrite the video the user dropped onto, which is
  the opposite of adding videos. So the drop controller resolves a target cell
  only for `replace` (the hit cell, else the active cell), and `insert` plans
  new cells — the behaviour an insert drop has upstream, where the grid's own
  insertion logic adds cells.
- The stored `playlist/drop_action_external` setting decides which it is, read
  **at drop time** (a change made while the drag was up still counts).

### 3.3 The intake port is panel-free, so it exists in both launches

`IntakeActionsPort.openDroppedPaths` is a new **optional** member (an external
`ShellDeps` literal keeps compiling). Production wires it in both
`launch.nativeIntake` branches, because unlike `openFiles`/`openFolder` it never
calls `Panel.*`: it is pure filesystem planning on Rust blocking threads. That
makes the drop the one intake path an embedded/test host can exercise with real
files and zero OS panels — `App.test.tsx` uses it (`nativeIntake: false`,
`nativePlayback: false`) to prove the real planner against real paths.

A `ShellDeps` without the member still works: `AppShell` falls back to
`fallbackDropPlan` (`canvasDrop.ts`), which builds the same placement shape from
the local paths and applies it through `applyIntakePlan` — no native module, no
panel, no stream.

### 3.4 Overlay and its state machine

`canvasDrop.ts` owns one `signal<CanvasDropVisual>` (`active`, `count`,
`dropAction`, `kind`) and mounts nothing. `CanvasDropOverlay.tsx` is purely
presentational: a dashed `border-primary` frame inset 8 pt plus one centred
`bg-overlay-surface` pill (`Icon` + label + count) at `zIndex` 80, above the
per-cell bars' 50, **sized to the canvas and `pointerEvents: "none"`** so it can
never take a press, a context menu or the next `FileDragEnter`/`onFileDrop`.

Labels are deterministic: `Drop to add videos` (insert), `Drop to replace`
(replace), `Open dropped playlist` (a `.gpls` drag), with `N item(s)` beside it.

Two rules keep the state honest:

- **A leave waits `DROP_LEAVE_GRACE_MS` (60 ms) before clearing.** A platform
  that emits `DragLeave` before the next target's `DragEnter`, or a drag that
  crosses a child view, would otherwise flicker the frame. An `Enter` inside
  the grace cancels the timer.
- **A drop clears the state synchronously**, before the (async) plan resolves,
  so the trailing `FileDragLeave` a host sends after every drop is a no-op and
  the overlay is never left on screen. `dispose()` clears both the timer and the
  state, is idempotent, and is registered with the shell's `cleanup`.

### 3.5 Outcome sentence

One human sentence replaces the previous "nothing happened" silence:
`Drop: added N item(s)`, `Drop: added N item(s) (<first notice>)`,
`Drop: nothing added — <first notice>` (the Rust streaming sentence), `Drop:
nothing to add`, or `Drop: cancelled`. It lands in the transport strip's status
line through the shell's existing `note()`, exactly like *Open files: …*.

## 4. Tests

- `src/features/playback/canvasDrop.test.ts` — pure unit tests: `resolveDropAction`,
  `extractLocalPaths` (verified against `toLocalPath`), `findDroppedPlaylistPath`,
  `cellIdAtCanvasPoint` (half-open bounds, z-order, malformed grids),
  `summarizeDropPlan`, `fallbackDropPlan`, and the controller's whole state
  machine (enter/leave grace, synchronous clear on drop, playlist branch,
  failing intake, target-cell resolution for insert vs replace, dispose).
- `src/features/playback/CanvasDropPreview.test.tsx` — pure headless UI:
  `CanvasDropPreview.tsx` renders every overlay variant and proves a
  full-canvas `pointerEvents: "none"` overlay never blocks a press; the
  integrated `AppShellPreview.tsx` receives `app.dropFiles`, records
  `intake:drop:1:none:insert`, shows cells and `notice=Drop: added 1 item`, and
  a `.gpls` drop opens the playlist port without planning any cell.
- `App.test.tsx` — production deps, pure headless: a Finder drop of two real
  checkout files becomes two cells through the **real** Rust planner; a fourth
  drop on `canvas-hit-c1` adds a cell instead of replacing `c1` (the §3.2 rule);
  a dropped `https://` link is refused with the Rust sentence and leaves zero
  cells and no opened URL.
- `src/features/shell/CanvasFileDropVisual.native.test.tsx` — native acceptance
  on the production `App.tsx` with real `libmpv` clips (silent): empty canvas →
  three dropped `file:` URLs → `3 videos playing` → fourth dropped on `c1` →
  `4 videos playing` → the same four cells in dark mode. Returns before opening
  the app on pure headless.

## 5. Verification

Pure headless (CI gate): `nsh check`, `nsh build`, every tracked TS test file,
`./scripts/ci-verify.sh`, and `tests/scenarios/canvas-file-drop.md`'s verifier.
The native visual file is run by the orchestrator under the AGENTS.md §4
visual-acceptance carve-out (scoped `nsh test --target macos <this file>`,
without `--headless`/`--foreground`, all sources silent) and its PNGs are
inspected, pixel-checked and curated under `docs/screenshots/canvas-file-drop/`.

## 6. Rejected alternatives

- **Handlers on each cell.** `file_drop_target` consults only the single target
  node's `onFileDrop`; per-cell listeners would need a second listener set for
  the gaps between cells, and would break the enter/leave pair.
- **Handlers inside `PlaybackCanvasStage`.** The stage re-renders as cells come
  and go; the wrapper is stable, and keeping the stage untouched keeps that
  module's `0` diff.
- **Passing the hit cell for `insert`.** See §3.2 — it replaces the video under
  the pointer instead of adding cells.
- **A drop-only intake path that requires `nativeIntake`.** A drop never needs a
  panel, and gating it on the panel flag would have made the behaviour untestable
  with real files in headless CI.
- **Fading the overlay in.** A drag has no entrance to animate: the overlay must
  be readable in the first frame after `FileDragEnter`, and a fade would flicker
  on leave/enter transitions. Instant show, instant hide (see `DESIGN.md`).
