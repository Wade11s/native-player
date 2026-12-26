# Free Tiles, Mosaic and Fit Shapes — scenario checklist (P3.1, issue #25)

Upstream GridPlayer's real-app scenarios for the modes this issue adds, each
mapped to what proves it **here**. The rule the map follows: a row is either a
concrete test in this repository whose name exists (run by `cargo test` or by
pure-headless `nsh test`), or an explicit **cloud** row — a windowed check that
needs the real window, a real pointer and a real screen, which this branch
never runs on the owner's machine (AGENTS §4, the local headless-only override).
Nothing in the cloud rows is claimed as done: they are deferred to the
`native-cloud` `workflow_dispatch` run, and the PR says so.

Upstream sources (pinned checkout, commit `0d39520`):
`tests/real_app/scenarios/{free_tiles, free_tiles_arrange, free_tiles_edit,
free_tiles_fill, free_tiles_gaps, free_tiles_lock, free_tiles_over,
free_tiles_push, mosaic, grid_fit_sizes, list_shape}.py`.

| upstream scenario | upstream behaviour | proof here |
|---|---|---|
| `free_tiles.py` — the grid made tiles where its cells are, moved and sized by hand | switching from a flow mode to Free Tiles keeps every video on the page, where its cell was; a drag moves, an edge drags sizes | `cargo test --test freetiles_oracle` (`tile_drag_cases` 312, `basic_placement_cases` 28); `nsh test src/features/freeTiles/FreeTilesLayer.test.tsx` ("the toolbar renders the surface, its tiles and the mode select", "all six modes are chosen from the select, none falling back") |
| `free_tiles.py` — a tile resized past its own bounds keeps tracking, the pointer never runs out | the drag continues to the page's edge; coming back gives the same rect | `freeTilesController.test.ts` ("a drag is computed from the press, so going out and back drifts nothing", "a drag far outside the tile's own bounds keeps tracking") |
| `free_tiles_arrange.py` — Arrange around a locked tile in the middle | the unlocked tiles are laid out around the locked one, each picture cut by up to the crop limit | `cargo test --test freetiles_oracle` (`arrange_around_cases` 48, `arrange_giving_cases` 64, `open_pieces_cases` 8); `FreeTilesLayer.test.tsx` ("a dragged tile moves, the drag ends, and Arrange puts it back") |
| `free_tiles_edit.py` — Edit Grid, each tile outlined with its size | the tile outlines and the handles while a tile is selected | `FreeTilesLayer.test.tsx` (the selected tile shows its handles: `free-tile-handle-a-*`); cloud: the native outline rendering |
| `free_tiles_fill.py` — Fill Space, Fit Tile to Video, Lock Tile | Fill Space scales the tiles to the page, Fit Tile to Video makes one its picture's shape, Lock Tile locks it | `cargo test --test freetiles_oracle` (`resize_and_fill_cases` 2); `cargo test --lib freetiles::` (`a_fill_keeps_the_tiles_where_they_are_shown`); `FreeTilesLayer.test.tsx` ("a press is a click and selects the tile, and locking shows its badge") |
| `free_tiles_gaps.py` — equal gaps | a tile dragged beside two others shows the gap guides | `cargo test --test freetiles_oracle` (`tile_drag_cases` guides, `fit_shapes_cases`); cloud: the guide lines' native drawing |
| `free_tiles_lock.py` — Lock Tile | a locked tile is neither moved nor sized by hand, nor gone over; it keeps its home across a resize | `freetiles_oracle` (`lock_stack_cases` 2, `tile_drag_cases` with locked walls); `cargo test --test freetiles_gpls` (`a_session_writes_and_reads_a_grid_state_back`, `locked_tiles_are_written_in_stacking_order`); `freeTilesController.test.ts` ("a resized page keeps a locked tile where it was put") |
| `free_tiles_over.py` — Tile Overlap: On | a tile dragged over another goes over it | `cargo test --test freetiles_oracle` (`tile_drag_cases` with `is_over`); cloud: the live overlap with a real pointer |
| `free_tiles_push.py` — Tile Overlap: Push Aside | each tile it goes over is set aside, made smaller, or put where there is room | `cargo test --test freetiles_oracle` (`tile_drag_cases` with `is_pushing`); `cargo test --lib freetiles::` (`Room`/`_pushed_aside` unit tests) |
| `mosaic.py` — chosen, the tiles are arranged; a tile dragged or resized, the others arrange around it | the hero goes over the others, which make room; the locked tiles keep their homes and may give a little | `cargo test --test freetiles_oracle` (`mosaic_drag_cases` 96 with the upstream filter checked, `arrange_giving_cases` 64); `FreeTilesLayer.test.tsx` ("all six modes are chosen from the select, none falling back"); cloud: the live arrange smoothness |
| `grid_fit_sizes.py` — Fit Shapes with videos made bigger and reordered to fit | a cell's size step changes its tile (or is unavailable where it would not), the sizes are kept in the file, and a saved sizes map is trimmed to the videos present | `cargo test --test freetiles_size_step` (100 boxes cases — 62 where the sizes really move them — 750 size steps, 80 sequences / 480 steps); `cargo test --test freetiles_oracle` (`fit_shapes_cases` 118); `cargo test --lib freetiles::` (`a_size_step_is_searched_and_undo_brings_the_sizes_back`, `a_step_is_unavailable_outside_fit_shapes_and_changes_nothing`, `the_saved_sizes_are_the_nonzero_steps_of_videos_on_the_page`); `freetiles_gpls` (`the_committed_fit_shapes_fixture_holds_its_sizes`); `freeTilesBridge.test.ts` ("a Fit Shapes step is the engine's search, and an unavailable one changes nothing"); `freeTilesController.test.ts` ("a Fit Shapes step is kept in the sizes the file holds"); cloud: the picture sizes drawn |
| `grid_fit_sizes.py` — the step commands disabled where they change nothing | a bigger/smaller command the search refuses is unavailable and leaves the layout alone | `freeTilesBridge.test.ts` (both step tests); `freeTilesController.test.ts` ("a step is unavailable outside Fit Shapes, and changes nothing there"); `cargo test --lib freetiles::` (`a_step_is_unavailable_where_it_is_off_the_page_or_at_the_cap`) |
| a mode chosen while a tile is being dragged (no upstream scenario: upstream rebuilds the page on a mode command) | the drag is cancelled, the tiles go back, and the drop lands nowhere | `cargo test --lib freetiles::` (`switching_mode_cancels_the_drag_under_way`); `freeTilesController.test.ts` ("switching mode cancels the drag under way"); `freeTilesBridge.test.ts` ("switching mode during a drag cancels it, and a late drop lands nowhere") |
| `list_shape.py` — the shape a channel list says | the picture's shape comes from the list, which the renderer uses | out of scope here: the shape *source* is P1.5/P1.6's; this issue consumes the shapes (`ModesLayoutRequest.shapes`) and the pure tests pass shapes through |

## Cloud-only rows (`native-cloud`)

These need a real window on a real screen and are **not** run on the owner's
machine (a native run steals the pointer, AGENTS §4). They are the honest
deferrals, and the PR lists them too:

1. A real pointer drag of a tile's body off the window's edge and back, with
   the window capturing the pointer the whole way.
2. The tile transition's visual smoothness with `tile_animate` on, and its
   stop when the system's Reduce Motion is on.
3. Light and dark screenshots of the Free Tiles surface (handles, guides, lock
   badges) and of the Grid Mode menu with Mosaic chosen.
4. Mosaic's arrange while the window is dragged to another size.

## Not run here, and why

- `nsh test --target macos --headless` (any native host): forbidden on the
  owner's Mac by the local headless-only override.
- `e2e` app launches: forbidden for the same reason, and they would need a
  trustworthy TCC grant on the runner.
