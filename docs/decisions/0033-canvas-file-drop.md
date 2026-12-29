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
  checkout files becomes two cells through the **real** Rust planner; a second
  drop on an occupied cell (`canvas-hit-c1`, one cell open before it) adds `c2`
  and keeps `c1` instead of replacing it (the §3.2 rule); a dropped `https://`
  link is refused with the Rust sentence and leaves zero cells and no opened
  URL.
- `src/features/shell/CanvasFileDropVisual.native.test.tsx` — native acceptance
  on the production `App.tsx` with real `libmpv` clips (silent): empty canvas →
  three dropped `file:` URLs → `3 videos playing` → a fourth dropped on `c1` →
  `4 videos playing` → the same four cells in dark mode. Returns before opening
  the app on pure headless. It declares a `240_000` ms budget: two real-libmpv
  drop rounds, two Settings Hub round-trips and three captures exceed NSH's
  30 s `test` default (§9).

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

## 7. Individual non-media files follow upstream's parity model

A dropped individual file that is not a media kind is still planned as a cell:
`ext/player-core/src/library/intake.rs::plan_paths` emits `IntakeGroup::File`
for any `path.is_file()` and only `IntakeGroup::Rejected` is excluded from
placements. That is upstream GridPlayer's own behaviour for **individual**
inputs — `gridplayer/utils/media_import.py::_expand_one` appends
`ListItem(uri=path)` for anything that is neither a folder nor a list file, and
only `_expand_folder` filters by the supported media extensions — so the drop
keeps parity rather than diverging. What must never become a cell is refused
before placement: `.webloc` shortcuts and `http(s)://`/`rtsp://`/… links land in
`IntakeGroup::Rejected` (`is_streaming_url`), `PlaybackController.intakeEntries`
drops any URI `toLocalPath` cannot resolve, and `fallbackDropPlan` filters URI
schemes. Registering a non-media file therefore costs one error cell (the same
as opening it from a panel), never a stream and never a crash. Stricter
individual-file filtering (matching `Library.mediaKind` against the supported
extension sets, with its own skipped notice) is a product decision for a later
issue; it is deliberately **not** part of this one.

## 8. Review rounds

Round 1 (independent review of this branch, strictly read-only, delegation
mode): the owner's standing review-model rotation was replaced for this round
by the `magpie` provider's **`auto/kimi-k3.2-flash`** reviewer at `high`
reasoning — the `zhipu` model named in the rotating pool was swapped by owner
instruction, and the substitution is recorded here rather than silently
changing the pool. Verdict: `CHANGES_REQUIRED` — 0 critical, 1 high, 0 medium,
3 low.

- **H1 (high, fixed)**: the native acceptance test declared no `test` timeout,
  so NSH applied its 30 s default while the body's own budgets sum to 135 s+.
  The orchestrator's run proved the behaviour on real libmpv (`4 videos
  playing`, `Drop: added 1 item`, cells `c1`–`c4` intact) but failed at 33.3 s
  with "the test did not end in 30 s", before the dark-appearance capture. Fix:
  an explicit `240_000` ms budget, the same one `GridPlayerUxVisual` and
  `IconButtonsVisual` use (see §9).
- **L1 (low, no code change)**: non-media individual files become cells — the
  upstream parity model documented in §7. Links and `.webloc` are refused
  before placement; no change made.
- **L2 (low, fixed)**: §4 said a "fourth drop" on `canvas-hit-c1`; the test in
  `App.test.tsx` actually drops a **second** file onto an occupied cell (one
  cell open → two). Wording corrected here.
- **L3 (low, fixed)**: `safeLaunch`'s signature in `App.test.tsx` had `return {`
  on the same line as the opening brace, a gratuitous hunk on an unrelated
  helper. Formatting restored, so that helper is byte-identical to
  `origin/main`.
- Confirmed sound in the same round: the single-listener mounting, the
  `insert`/`replace` target rule against `plan_groups`/`intakeEntries`, the
  window-to-canvas coordinate subtraction, the overlay's reactivity and
  `pointerEvents: "none"` pass-through, the modal-root drop isolation, and the
  disposal/cleanup hygiene on both success and failure.

## 9. Native acceptance time budget

`nsh test`'s `test(name, body, timeout?)` defaults to `30_000` ms
(`.nsh/types/nsh/test.d.ts`). The canvas drop acceptance opens the production
`App.tsx` with real `libmpv`, drops three silent clips (waiting for
`3 videos playing`), drops a fourth onto a cell (waiting for `4 videos
playing`), round-trips the Settings Hub twice for the light and dark
appearances, parks the pointer before each capture and writes three PNGs. That
is minutes of real decode and window work, so the file declares `240_000` ms —
the budget every other native visual file in this repository uses — and its
inner `untilLocal` waits stay well inside it. A pure-headless run never opens
the app at all (`isTargetHost()`), so the budget costs CI nothing.
