# 0007 — Grid layout engine, dividers, tile drag-and-drop and Single Mode

- **Status:** accepted (P1.4, issue #10)
- **Date:** 2026-12-25
- **Context:** upstream GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`,
  NSH 0.10.1, libmpv 0.42, macOS (AppKit) host
- **Evidence:** the golden oracle
  [`ext/player-core/tests/fixtures/layout/upstream_oracle.json`](../../ext/player-core/tests/fixtures/layout/upstream_oracle.json)
  (produced by running upstream's pure-Python layout modules; never hand-edited),
  [`ext/player-core/tests/layout_oracle.rs`](../../ext/player-core/tests/layout_oracle.rs),
  [`docs/spike/grid-gpuview-identity.md`](../spike/grid-gpuview-identity.md),
  and the light/dark off-screen screenshots in
  [`docs/screenshots/p1.4/`](../screenshots/p1.4/).

## Decision

1. **The layout is a pure Rust port, not a reimplementation.** Every rectangle
   the app draws comes from `ext/player-core/src/layout/`, a faithful port of
   upstream's `utils/layout/*.py` and `utils/drop_zone.py` (GPL-3.0-or-later,
   attribution kept in every module header). The oracle fixture is committed
   and `cargo test` asserts all 359 cases with no Python at test time
   (tolerances: `1e-9` on normalized box edges, `1 pt` on pixel rectangles).
2. **All decision state lives in Rust, and TSX only draws it.**
   `LayoutState` (mode, fixed grid cells, weights, order, strip, saved
   Single-Mode snapshot) is owned by the `GridEngine` nshm module; TSX receives
   a JSON `GridLayoutSnapshot` and sends typed actions. Nothing in TSX computes
   geometry, so the drawn layout cannot drift from the tested one.
3. **Cells are drawn in a stable slot order, positioned only by style.**
   Rust sorts the snapshot's cells by slot (never by layout position), and a
   cell's place is its `style.left`/`top`/`width`/`height`. A layout swap moves
   the same views; it never remounts a `gpuView`, which is what keeps a cell's
   renderer (and its IOSurface) alive through a rearrangement.
4. **Cells jump to their new places; they do not glide.** Upstream slides a
   changed cell 170 ms (`utils/layout/cell_layout.py:13` `GLIDE_MS`). P1.4
   applies the new rectangles at once, so a swap is provably a style-only
   change (and the `gpuView` identity test can read the frames either side).
   NSH's `View.animateLayout` can add the glide as motion polish in P2.x; the
   motion inventory belongs in `DESIGN.md`, which issue #10 does not own.
5. **The drag gesture is NSH's own drag system** (`dragValue` on the tile and
   on the divider hit target, `onDragOver`/`onDrop` on the surface), which SPEC
   §9.3 asks for and which owns Escape: a cancelled drag delivers
   `onDragLeave`, where a divider's weights are restored. NSH 0.10.1 does
   **not** deliver `onMouseMove` while a mouse button is held (verified with a
   probe on the native host: the surface hears nothing between a press and its
   release), so a hand-written pointer state machine cannot see a drag. The
   pure state machine in `src/features/grid/dragController.ts` documents
   upstream's rule and is used for the click/double-click path, hover zones and
   the insert/replace decision.
6. **Dividers are focusable adjusters.** Their hit target is 8 pt thick,
   centred on the line (`DIVIDER_HIT_THICKNESS`), the pointer takes a line
   within 4 pt of it (upstream `LINE_REACH`), and a focused divider moves with
   the arrow keys by 8 pt.
7. **Single Mode saves and restores the layout exactly.** Entering snapshots
   the whole grid state (fields, cell spans, order, weights, strip share);
   leaving restores that snapshot verbatim. Upstream re-lays the untouched
   `GridState` out instead; the snapshot makes the guarantee testable (the test
   asserts deep equality of the before/after snapshots).
8. **Unsupported modes round-trip.** `free` and `mosaic` (Phase 3.1) open as
   an `auto_cols` grid with a visible notice, while the original `mode` string
   and every unknown key of the `.gpls` grid state are preserved and written
   back on save.
9. **Fit Shapes is implemented, its tilt controls are not.** `auto_shapes`
   gets upstream's line choice, justified tiles and `fit_to` (all 7 upstream
   reference cases pass), so no fallback notice is needed. The hand-set tile
   sizes (`sizes`) and Reorder to Fit (`is_reordered`) are P2.3's; they stay in
   the round-trip untouched.
10. **A Fixed grid too small for the videos keeps them.** Videos that do not fit
   stay in `video_order` with a `fixed_grid_overflow` notice, instead of being
   closed as upstream does after a confirmation dialog there is no place for
   yet. Going back to an Auto mode shows them again.

## Upstream constants and defaults captured

| What | Upstream | Ported as |
|---|---|---|
| `box_rect` rounding | `boxes.py` `round(x)` (half to even) | `boxes::python_round` (documented, unit-tested on `.5`) |
| `line_edges` degenerate rule | wrong length or `min(weights) <= 0` → `i / count` | `boxes::line_edges` |
| Minimum cell a moved line may leave | `MIN_CELL = 48` px, `lines.py` | `lines::MIN_CELL` |
| Pointer reach for a line | `LINE_REACH = 4` px | `lines::LINE_REACH` |
| Snap reach / hold | `SNAP_REACH = 8`, `SNAP_HOLD = 12` | `lines::SNAP_REACH`, `SNAP_HOLD` |
| Drop-zone thirds / Fixed quarter | `drop_zone.py` `1/3`, `2/3`, `inner = 0.25` | `drop_zone::zone_at` |
| Auto mode → Flow mode | `grid.py:104-111` `_flow_mode` | `state::flow_mode` |
| Line snap setting default | `settings.py:170` `grid_line_snap = True` | `LayoutState::grid_line_snap` |
| Internal drop action default | `settings.py:231` `drop_action_internal = insert` | `LayoutState::drop_action_internal` |
| Strip modes | `settings.py:243` `single_mode_strip = off`, `:244` side `auto`, `:247` crop `20` | `strip_mode`, `strip_side`, `single_mode_crop` |
| Strip share limits, tiles per line | `strip.py` `STRIP_MOST = 0.4`, `STRIP_LEAST = 0.05`, `STRIP_PER_LINE = 4` | `strip::STRIP_MOST`, `STRIP_LEAST`, `STRIP_PER_LINE` |
| Default picture shape | `flow_layout.py` `DEFAULT_SHAPE = 16 / 9` | `flow::DEFAULT_SHAPE` |
| Auto line-size switch margin | `SWITCH_GAIN = 1.08` | `flow::SWITCH_GAIN` |
| Drag start distance | `drag_n_drop.py:197-203` `QApplication.startDragDistance()` (Qt default 10 pt, Manhattan) | `dragController::DRAG_START_DISTANCE` (the platform drag NSH provides starts at 4 pt — see below) |
| Drop switch modifier | `params/gestures.py:44` Hold Shift | `dragController::resolvedReplace` (pointer path); NSH drag events carry no modifiers, so the shipped path uses `drop_action_internal` |
| Grid size step | `grid.py:1100-1117` spinbox `0..1000`, `0` is Auto | `increaseGridSize`/`decreaseGridSize` step by one, from Auto starting at the chosen line size, back to Auto below one |
| Strip geometry | `strip.py` `strip_layout`, `_share`, `_line_count`, `_box` | `strip::strip_layout` (all 60 oracle cases) |
| Fixed drop rules | `grid_layout.py` `drop`, `_drop_internal`, `drop_on_center`, `drop_on_edge`, `_drop_one_edge`, `_shift_line` | `grid::GridLayout` (all 30 drop, 2 swap and 3 slot cases) |

## Drop-action mapping (as ported)

- **Internal tile drop, `drop_action_internal = insert`** (the default): a drop
  on a cell's middle swaps the two videos in the order
  (`FlowLayout::_drop_internal` CENTER); an edge drop inserts beside it; the
  Fixed grid inserts into a hole or pushes cells along.
- **Internal tile drop, `replace`**: the dropped video takes the target's cell
  and the target's video leaves the grid
  (`FlowLayout._drop_internal` is_replace: `ids[dst] = src`; the Fixed grid's
  `occupy`). Upstream's Shift switch is the pointer path's job; NSH's drag
  events carry no modifier keys, so the UI uses the playlist setting (the pure
  controller and the reducer both accept an explicit `isReplace`).
- **An empty preallocated slot** takes a drop at its exact position (the Fixed
  grid's `_drop_one_edge`: an empty cell fills whatever the zone), while a drop
  with no zone fills the first displayed hole (`place_in_empties`) — both
  upstream behaviours, both oracle-tested.
- **External files** use `drop_action_external` (default `insert`, P1.5 wires
  the picker); `add_mode` is P1.5's.
- **A drop outside every cell** (no target under the pointer) commits nothing:
  it is a cancel. Upstream drops to the nearest edge; the surface covers the
  whole content area here, so only a release over the window's chrome can land
  outside, and cancelling there is the safe reading.

## `Weights.lines` (`line_weights`) scope

`Weights.lines` (a row's own share of its videos) is fully implemented in the
pure layer — `FlowLayout::own_lines`, `linked`, `line_weights`, and
`GridLines`' per-row sets — and round-trips through `.gpls`
(`line_weights` in the saved grid state). The P1.4 UI drags the grid's column
and row lines; per-row sub-lines are drawn and dragged by P2.x's cell editor,
so the state JSON can carry them but no P1.4 gesture writes one.

## Consequences

- `cargo test` covers every geometry rule with no Python, no mpv and no GPU;
  CI needs none of them.
- The UI is thin: an oracle regression is a `cargo test` failure, not a
  screenshot difference.
- P2.3 (Fit Shapes' sizes/reorder, Free Tiles, Mosaic) adds actions and UI, not
  a second geometry implementation.
- The strict "same native view instance" proof is limited by what the native
  test runner exposes (see the spike note): the observable guarantees are
  unchanged source ids, uninterrupted frame production, and unchanged
  volume/mute.
