# `gpuView` identity across a grid layout swap (P1.4, issue #10)

- **Test:** `src/features/grid/GridGpuView.test.tsx` with
  `src/features/grid/GridGpuViewApp.tsx`
- **Run:** `nsh test src/features/grid/GridGpuView.test.tsx --target macos
  --headless` (off screen; nothing shows on the machine's screen and nothing
  keeps running)
- **Machinery:** real libmpv 0.42 sources (`VideoGrid`, `ao=null`,
  `loop-file=inf`), the real `nativeplayer/video` renderer (one `gpuView` per
  cell), the real `GridSurface` over the real Rust `GridEngine`, and one paused
  `PlayerEngine` session for the volume/mute check
- **Screenshot evidence:** `docs/screenshots/p1.4/grid-gpu-swap.png` (three
  real decoded pictures after the swap, the report line included)

## What the test does

1. Opens three generated clips (`./scripts/make_test_media.sh`), silent.
2. Opens one paused engine session, sets its volume to 37 % and mutes it.
3. Waits for real frames, reports (baseline), and records each cell's
   `gpuView` rectangle and its video → source id mapping.
4. Swaps the two left cells' positions **through the layout engine**
   (`dropTile` centre → `FlowLayout::_drop_internal` swap); the views are not
   touched, only their rectangles change.
5. Reports again, and asserts.

## Result (this Mac, M-series, macOS 26, off screen)

- **Source identity:** the same three source ids (`source-1..3`) stayed open
  across the swap; no source was closed, re-opened or replaced, and
  `sourcesById` is identical before and after. Nothing minted a new id.
- **View identity:** both `gpuView`s (`id:gpu-A`, `id:gpu-B`) stayed mounted and
  swapped rectangles: A now sits exactly where B was, and B where A was, while
  each keeps the same `sourceId` prop.
- **Playback continuity:** `framesRendered` kept growing for all three sources
  (416/415/… and rising) and `time-pos` kept moving; no source reported an
  error, all stayed `visible`.
- **Volume/mute:** the engine session's `volumePercent` stayed 37 and `muted`
  stayed true — the layout never talks to the engine, so there is nothing to
  restart.

## Findings worth knowing

1. **NSH 0.10.1 delivers no mouse-move events while a button is held.** A probe
   on the native host (a `onMouseMove` listener on the surface *and* on each
   cell) recorded nothing between a press and its release, so a hand-written
   pointer state machine sees only the press and the release. The app therefore
   uses NSH's `dragValue`/`onDragOver`/`onDrop` drag (SPEC §9.3 asks for it) for
   tiles and dividers; upstream's 10 pt start distance becomes the platform's
   4 pt, and Escape is the platform's drag cancel (`onDragLeave`, where a
   divider's weights are restored). Recorded in
   [ADR 0007](../decisions/0007-grid-layout-and-drag.md).
2. **The software renderer runs ahead of wall time here.** With `ao=null` and
   `vo=libmpv`, `time-pos` advances several times faster than the wall clock
   (≈4-8 s of video per second of wall time in short bursts), so
   `loop-file=inf` wraps the 12 s clips every few seconds. The GPU test
   therefore does **not** claim monotonic `time-pos`: it asserts that the same
   sources stay open, frames keep being produced, all streams stay healthy and
   visible, and the position keeps moving. (This is the same behaviour the P0.3
   soak notes; it is why that test only requires `time_pos < clip length`.)
3. **`app.nativeProps()` is headless-only.** The native target rejects it
   ("runs headless only for now"), so the target run cannot read the platform's
   view props. It proves the binding through the app's own reported mapping and
   the unchanged element tree (`app.shows("id:gpu-A")`), plus the source-id
   continuity above.
4. **Pure headless cannot be the proof.** `nsh test` (the CI run) must never
   decode video (§4.5); the test returns at once there and the real decode
   proof is the off-screen native run.

## Limitation and follow-up (outside this issue's files)

The test proves that the *sources* never restart and that the *elements* keep
their bindings and move. It cannot prove that the platform kept the same native
view instance (and so the same renderer/IOSurface) instead of remounting it,
because neither `nativeProps` nor the `VideoGrid` metrics expose a per-view
mount counter. A one-line follow-up in `ext/player-core/src/render/` would make
that observable — a `mounts`/`unmounts` pair on `VideoGpuRenderer` surfaced in
`EngineInfo` or `SourceMetrics` — but `src/render/` is owned by P0.3's files,
not by issue #10, so the proof here stops at the ownership argument (playback
and frames live in `SourceRegistry`, not in the view, so a remount cannot
restart an mpv core) plus the observed continuity.
