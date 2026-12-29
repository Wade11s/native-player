# ADR 0035: A top hover-reveal global control bar, and the dropped file's first frame

Status: accepted (issue #89, on the player-only window of ADR 0032, the playback
canvas of ADR 0030 and the space/mute work of ADR 0034).

Related: ADR 0028 (shell composition and launch overrides), ADR 0030 (playback
canvas and its private grid layout), ADR 0032 (player-only window and Settings
Hub), ADR 0033 (canvas file drop), ADR 0034 (global Space, default mute, modern
Settings), SPEC §7 (playback), SPEC §10.5 (local-only media), upstream GridPlayer
`player/video_blocks.py::cmd_all_play_pause`.

## 1. Two defects the owner reported

1. **「全局控制栏应该在顶部，鼠标靠近时才出现」** — the global control capsule
   (`playback-summary-pill`: the two group toggles, the summary sentence and
   Close All) was pinned at `top-12 left-2` — a permanent OSD in the canvas's
   **top-LEFT** corner, always on screen over the videos.
2. **「拖入视频时左上角先出现一个小方框」** — a dropped video briefly appeared as
   a small box in the canvas's top-left corner before snapping to full size.

## 2. Root cause of the small box (measured, not guessed)

A native probe (production `App.tsx`, one `testdata/clip-1.mp4` dropped on the
canvas, sampled layout of `playback-canvas` / `canvas-cell-c1`):

```text
t =  274 ms   playback-canvas  = (0,   0, 1440, 891)
              canvas-cell-c1   = (0,   0,  320, 180)   ← the small top-left box
t = 2730 ms   canvas-cell-c1   = (0,   0, 1440, 891)   ← full size, ~2.45 s later
              canvas-video-c1  = (2,   2, 1436, 887)
```

A pure-headless probe of `createPlaybackController` right after
`setContainerSize(1440, 891)` + `openLocalPaths([clip])` proved the same state in
one frame, with no rendering involved:

```json
{"cells":1,"gridNull":true,"gridCells":null}
```

The chain, all in `src/features/playback/PlaybackController.ts`:

1. `layoutHandle` and `gridSnapshot` start `null` (the idle-mount rule: no Rust
   layout is created before the first cell).
2. `addCells(...)` → `syncVideos()`, which was:

   ```ts
   function syncVideos(): void {
     if (layoutHandle === null) return;   // ← the bug
     applyGrid({ type: "setVideos", videoIds: [...order] });
   }
   ```

   On the **first** cell the handle is `null`, so it returned **before**
   `applyGrid` (the only caller that creates the layout through
   `createLayout`). `publish()` therefore emitted `{ cells: [c1], grid: null }`.
3. `setContainerSize` had the mirror-image early return
   (`if (layoutHandle === null) return;`), so the canvas's own `onLayout` could
   not create it either — even though the size was already known.
4. `cellRect` in `PlaybackCanvas.tsx` found no matching `view.grid.cells` entry
   and fell back to `view.grid?.width ?? columns * 320` /
   `rows * 180` → exactly the measured **320 × 180** at `(0, 0)`.
5. Nothing created the layout until `pollStatuses` received a non-zero
   `sourceWidth`/`sourceHeight` from mpv (~2.4 s later) and called
   `applyGrid({ type: "setShape", … })`; only then did `createLayout` run,
   `gridSnapshot` became `(1440, 891)` and the cell snapped to full size.

A second, quieter defect sat right next to it: `publish()`'s dedup signature
ended with `|${gridSnapshot?.cells.length ?? 0}` — the **cell count** only. A
geometry-only change (a container resize, a weight change, Single Mode's strip)
kept the signature identical, `state.set` never ran, and every `cellStyle`
binding kept the previous rectangle. Fixing (2) without fixing this would have
left the same visible bug for the first resize after mount.

## 3. Decision — lay the cell out before publishing it

- `syncVideos()` only returns early when there is **nothing to lay out**:
  `if (layoutHandle === null && order.length === 0) return;`. With a cell in the
  order, `applyGrid` runs, `applyGrid`'s `layoutHandle ?? createLayout(null)` is
  the layout's creation point, and `createLayout` applies the known container
  size (`setContainerSize`) **before** `setVideos` and reads
  `layout.snapshot(handle)`. So the first published snapshot already holds the
  full-canvas rectangle.
- `setContainerSize` uses the same rule: with a cell present it creates/updates
  the layout at this size and publishes; with no cell it just records the size
  (`publish()`), so an idle shell still touches no Rust layout.
- `publish()`'s signature now includes the container size (`WxH`) and the whole
  grid geometry — `slotKey`, `videoId`, `rect.{x,y,w,h}` and `zIndex` per cell —
  so a rectangle change always reaches subscribers.
- `PlaybackViewState` exposes `containerWidth`/`containerHeight` (the size the
  layout was last given), and `cellRect`'s fallback divides **that** instead of
  `320 × 180`. The fallback is now unreachable in normal operation (the grid is
  non-null from the first cell), but it can never paint a tiny corner box on a
  measured canvas again.

Consequence, asserted as a regression test: right after `openLocalPaths`,
`applyIntakePlan` or `loadPlaylist` creates cells — synchronously, before any
mpv status or shape arrives — `controller.view().grid` is non-null and one cell
at `1440 × 891` has rect `(0, 0, 1440, 891)`. `canvas-cell-c1`'s first mounted
frame is the full canvas; no later frame moves or expands it.

## 4. Decision — the global bar lives at the top and is revealed by hover

Layout:

- **Outer wrapper**: `position: "absolute"`, `top: 10`, `left: 0`, `right: 0`,
  `alignItems: "center"`, `zIndex: 60`, `pointerEvents: "none"` — the same
  full-width centring wrapper the status pill already used, so the capsule is
  centered on the canvas rather than pinned to a corner.
- **Capsule** (`testID="playback-summary-pill"`, unchanged id): `bg-overlay-surface`,
  `rounded-(--radius)`, `flex-row items-center gap-2 px-2 py-1`,
  `pointerEvents: "auto"`, `zIndex: 60`, holding the **exact same** controls:
  `canvas-toggle-all-playback` (`icon-canvas-toggle-all-playback`),
  `canvas-toggle-all-mute` (`icon-canvas-toggle-all-mute`),
  `playback-canvas-summary` and `shell-close-all` (`icon-shell-close-all`) with
  their existing labels, tooltips and handlers.
- **Hover anchor**: `testID="canvas-top-hover-zone"`, `absolute top-0 left-0
  right-0`, `height: 72`, `pointerEvents: "none"`, `zIndex: 1`. It is pure
  geometry: `app.hover("id:canvas-top-hover-zone")` puts the pointer at the
  canvas's horizontal centre 36 pt down (inside the reveal band), and
  `pointerEvents: "none"` means it never takes a press from a cell's own top bar.

Reveal rule (owned by `PlaybackCanvasStage`, the `absolute inset-0` view that
covers the canvas, so it receives the pointer wherever the pointer is over the
stage or any cell inside it — NSH 0.10.1 `measure.rs::pass_hovers` delivers
`onMouseMove` to **every** hovered ancestor that listens for `MouseMove`):

- Reveal band: `0 <= event.position.y <= 80` pt → `topControlsVisible(true)` and
  the pending hide timer is cancelled.
- Below the band, with `4` pt of hysteresis (`y > 84`) → a `250` ms hide grace;
  `onMouseLeave` on the stage schedules the same grace. The grace is why moving
  from the top edge to a button never blinks the bar, and why a pointer leaving
  the canvas does not vanish it mid-travel.
- The capsule sits at `top: 10` and is ~36–40 pt tall (`y ≈ 10..50`), so the
  pointer over it or over any of its buttons is always inside the 80 pt band:
  pressing a control can never hide the bar under the pointer.
- **Hidden means unmounted**: the capsule is rendered only inside
  `<If when={cells().length > 0 && topControlsVisible()}>`. At rest no capsule,
  no invisible layer over the videos, no tooltip target and no summary sentence
  exist in the tree (`app.shows("id:playback-summary-pill") === false`).
- The reveal state is a `linkedSignal` over the cell **count**, so any change to
  the set of videos (a drop, a close, Close All) starts hidden again; between
  those changes the pointer's `set`s hold. A `cleanup` drops a pending grace on
  unmount.
- **Instant show/hide, no opacity transition** — consistent with the app's other
  OSD behaviour and with `reduceMotion` (`DESIGN.md` records the rows).

## 5. Why `pointerEvents: "none"` on the anchor and the wrapper

The anchor and the wrapper must never intercept anything: a cell's own top bar
(at `top-1`) sits inside the top 72 pt, and a press, a context menu or a file
drop must reach the cell, not a measurement probe. NSH's hit test skips
`PointerEvents::None` nodes entirely (`measure.rs::pointer_hit`), and the hover
path is the chain of **hit** ancestors — so the anchor is transparent to input
while `app.hover(...)` still resolves its geometry.

## 6. What this changed in tests

- The bar is hidden at rest, so every reader of the summary sentence or presser
  of its buttons reveals it first (`app.hover("id:canvas-top-hover-zone")`).
  This applies to `App.test.tsx`, `AppShell.test.tsx`,
  `CanvasDropPreview.test.tsx` and the five native visual files.
- Assertions that must hold **while hidden** use signals that stay mounted: a
  cell's own `overlay-play-pause-<id>` label (`"Pause"` playing / `"Play"`
  paused) and `canvas-cell-<id>`, never the summary sentence.
- `PlayerPolishVisual.native.test.tsx` now proves the new contract on real
  AppKit: hidden at rest → revealed by the top band, centered on the canvas and
  at its top edge → the group buttons work while revealed → leaving the band
  unmounts it with the videos untouched → the same pause by `Space` with the bar
  hidden.

## 7. Risks and non-changes

- The revealed capsule overlaps the **revealed-time** top bars of the upper
  cells' middle columns (`zIndex` 60 over the cells' 50). It is only up while the
  pointer is in the top 80 pt and it is exactly what the owner asked for; it
  never covers a cell's bottom bar or seek bar.
- No Rust change: the fix is TS/TSX only (`ext/**` is `0` diff). The grid engine
  already answered the whole-container rectangle for one video; the app simply
  never asked it in time.
- No intake, icon, `ui` component, menu, launch-config or Settings change.
  `src/ui/Button`'s wash and press scale are inherited unchanged; no new icon.
- Native (non-headless) visual acceptance of the new bar is run by the
  orchestrator under the AGENTS.md §4 visual-acceptance carve-out; this branch's
  own verification is pure headless (`nsh check`, `nsh build`, `nsh test`) plus
  the read-only scenario verifier.
