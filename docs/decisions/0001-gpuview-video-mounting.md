# 0001 — One `gpuView` per cell for the video grid

- **Status:** accepted (P0.3, issue #4)
- **Date:** 2026-12-25
- **Context:** NSH 0.10.1 `gpuView` + `nsh-gpu` 0.10.1, libmpv 0.42 software
  renderer, macOS AppKit host
- **Evidence:** [`docs/spike/p0.3-render-benchmark.md`](../spike/p0.3-render-benchmark.md)

## Decision

The video grid uses **one `gpuView("nativeplayer/video")` per cell**, each bound
to its own source through the `sourceId` prop. A single `gpuView` for the whole
grid, drawing every cell as a sub-rectangle through the `cells` prop, stays
implemented on the same renderer for comparison and for later re-measurement,
but is **not** the default.

## Why

- **Measured: no meaningful difference.** With 1/4/9/16 simultaneous 1080p30
  streams on an M2, per-cell uses from 0.2 % (1 cell) to 2.7 % (4 cells) less
  CPU than shared, and shared uses 3.5 % less at 16 cells — all inside the
  ±5 % run-to-run spread of one configuration. RSS is identical. Both sustain
  30 fps per stream and real-time `time-pos` at every cell count.
- **NSH's architecture removes upstream's reason for a shared surface.**
  GridPlayer (Qt) measured 14.5 % GUI-thread CPU for one shared surface against
  51 % for per-cell surfaces at 36 cells, because Qt paints each cell on the GUI
  thread. In NSH each `gpuView`'s renderer runs on the surface's render thread
  and the platform composites its `IOSurface` as a sublayer under the view's
  children, so a cell costs GPU compositing, not main-thread painting.
- **Per-cell is the simpler and more honest model.** Visibility
  (`skip_rendering`, SPEC §8.5), the 150 ms resize debounce, the picture's
  aspect fit, closing a cell and unmounting a view all belong to one view with
  one source. The shared renderer needs a uniform buffer, bind group and uniform
  write per cell per frame plus a shared hit-testing model, and buys nothing
  measurable at the sizes measured.
- The dominant cost is libmpv's software scaler output size, not the number of
  views: 58.6 % of a core for one full-window Retina cell (2556 × 1332) versus
  16 % per stream at 16 cells (638 × 332). That is a rendering-policy issue
  (cap the SW target at the video's native size when only upscaling, P1.1), not
  a mounting issue.

## Consequences

- P1.1's session engine binds each cell's view to its session by id; a mount
  attaches a `GpuWaker`, an unmount detaches it, and playback stays owned by the
  module (`SourceRegistry`), so hot reload and layout changes never touch
  libmpv.
- The shared-grid renderer keeps the same `VideoRenderer` and `cells` prop, so
  the benchmark can be repeated at 36 cells and on the P2.8 hardware
  (zero-copy) path without reimplementation.
- Revisit this decision at 36 cells and on the P2.8 hardware path: with
  hardware decode the per-cell cost shifts from the render worker to GPU
  compositing, where a single larger surface could start to win.
