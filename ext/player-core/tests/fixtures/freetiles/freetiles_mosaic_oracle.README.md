# Upstream Free Tiles, Mosaic & Fit Shapes Golden Oracle v2 (Issue #25)

- Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83`.
- SHA-256 of `oracle.json`: `2226126bd671c714faa1228c771d65cc37b1829091ecca30f4f62beae7bfef06` (1,478,566 bytes, deterministic compact sorted-key JSON).
- Reproducible self-contained generator: `generate.py` in this directory (writes `oracle.json` beside itself — run twice verified byte-identical).
- Pure Python stdlib execution of real upstream modules loaded via `__path__` package stubs (`free_tiles.py`, `arrange.py`, `justified.py`, `boxes.py`, `params/static.py` — zero PyQt/Qt GUI imports, zero app objects, zero network).

## Why v2 (non-vacuity fix over v1 `np-freetiles-oracle`)
- In v1, `basic_cases` called `FreeTiles.add(ids)` on an **empty** `FreeTiles` 28 times. Upstream `_room_for` returns `None` on an empty page (`if not rects: return None`), so `add` returned all ids as `leftover` and `rects`/`order` were empty in all 28 rows. v2 replaces those with 28 non-empty `basic_placement_cases` (constructed with initial `tiles=` boxes — hard-asserted `len(rects) == n`) and records the 2 empty-page behaviors explicitly in `empty_add_leftover_cases` (both `TileResize` modes `fit`/`keep`, each with `leftover == requested` and empty `tiles` asserted).
- v2 also adds non-trivial `add_into_existing_cases` (`n_with_added > 0` and `n_with_leftover > 0` both hard-asserted — real placement and real leftover both exercised), **144 real multi-step `FreeTiles` operation sequences** (`1,000+` steps total, exact count below) for Issue #25's ≥100-operation-sequence acceptance criterion, `arrange_giving_cases`, upstream-formula `mosaic_drag_cases`, and `justified` Fit Shapes cases.

## Exact bucket counts (assert each in `cargo test` — never slice or skip)

- `add_into_existing_cases`: **48**
- `arrange_around_cases`: **48**
- `arrange_giving_cases`: **64**
- `basic_placement_cases`: **28**
- `empty_add_leftover_cases`: **2**
- `fit_shapes_cases`: **118**
- `given_rect_cases`: **3**
- `lock_stack_cases`: **2**
- `mosaic_drag_cases`: **96**
- `op_sequence_cases`: **144**
- `op_sequence_step_count`: **1656**
- `open_pieces_cases`: **8**
- `resize_and_fill_cases`: **2**
- `tile_drag_cases`: **312**

Total step snapshots across the `144` `op_sequence_cases` sequences: **1656** steps (each sequence has `init` containing `tiles_boxes`, `page_shape`, `page_height`, `resize` and `initial_area` `[W,H]`; each `steps[i]` has `op`, `args`, `ret` and `state` snapshot with `tiles_z_order`, `tiles_boxes`, `read_order_ids`, `locked_ids`, `homes`, `page_shape`, `page_height`, `is_as_placed`, `displayed_size`, `rects_at_area`).

## Op vocabulary in `op_sequence_cases` and `args` keys (map directly to `FreeTiles` methods)
- `set_rect`: `id`, `rect` `[l,t,r,b]` page pixels, `pw`, `ph` → `ft.set_rect(id, Rect(*rect), pw, ph)` (note pass `pw`/`ph` from args — equals tracked area).
- `set_locked`: `id`, `is_locked` → `ft.set_locked(id, is_locked)`.
- `unlock_all`: `{}` → `ft.unlock_all()`.
- `set_home_here`: `id` → `ft.set_home_here(id)`.
- `stack`: `id`, `is_front` → `ft.stack(id, is_front)`.
- `resized_to`: `width`, `height` → `ft.resized_to(width, height)` (tracked area updated to these `width`/`height` for `rects_at_area`).
- `fill`: `width`, `height` → `ft.fill(width, height)` (tracked area updated).
- `set_resize`: `resize` (`"fit"`/`"keep"` → `TileResize`), `width`, `height` → `ft.set_resize(resize_enum, width, height)`.
- `fit_to_page`: `{}` → `ft.fit_to_page()`.
- `fit_shape`: `id`, `shape` → `ft.fit_shape(id, shape)`.
- `make_room`: `id` → `ft.make_room(id)`.
- `add`: `ids` list → `ft.add(ids)` (returns leftover ids).
- `remove`: `id` → `ft.remove(id)`.
- `arrange`: `boxes` list of `[id, [l,t,r,b]]` → `ft.arrange([(id, Box(*b)) for id, b in boxes])`.
- `replace_id`: `old_id`, `new_id` → `ft.replace_id(old_id, new_id)`.
- `room_around`: `id` → `ft.room_around(id)` (pure query returns `Rect` or `None` serialized in `ret`).

## Commit target
Copy `oracle.json` byte-identical to `ext/player-core/tests/fixtures/freetiles/freetiles_mosaic_oracle.json` and README as `freetiles_mosaic_oracle.README.md` (never overwrite an existing README in another directory). Assert sha256 `2226126bd671c714faa1228c771d65cc37b1829091ecca30f4f62beae7bfef06` in tests.
