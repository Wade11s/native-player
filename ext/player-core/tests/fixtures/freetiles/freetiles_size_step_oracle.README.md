# Prebuilt Fit Shapes `sizes` geometry and `size_step` golden oracle (Issue #25 M2/L3 fix)

- Source: `vzhd1701/gridplayer` commit `0d395209d6a59a98c64019ab0fbe92d147602f83` — runs **real upstream `FlowLayout`** (`gridplayer/utils/layout/flow_layout.py`) imported directly (`fit_to`, `size_step`, `sized`, `boxes`, `lines` all unmodified). `SHAPES_STEPS` literal `{"bigger": 1, "smaller": -1}` AST-extracted from `grid.py` (`gridplayer.player` package `__init__` never imported — avoids pyobjc `Foundation`).
- Pinned `oracle.json` SHA-256: **`8dd1c85045c3231f45209f12d059651cef32d44d9fed652b46ba4670afb51c37`** (verify with `shasum -a 256`).
- Generator: run with `QT_QPA_PLATFORM=offscreen /tmp/np-pyenv/bin/python3 generate.py` — **`QCoreApplication` ONLY** (`assert type(app) is QCoreApplication`; script never imports `QtWidgets` classes, creates no widgets, never calls `exec()`). Two consecutive runs verified byte-identical (`cmp` clean). Generator hard-asserts every produced layout's boxes are pairwise non-overlapping (area overlap `<= 1e-6`) and inside `[0, 1]` shares.

## Critical architecture insight for fixing M2 (and why naive FlowLayout.sizes fails)

`#10`'s `ext/player-core/src/layout/flow.rs` has private `fn worth(&self, ids: &[String]) -> Option<Vec<f64>>` **hardcoded to return `None`** (comment `"P2.3 gives each video a size"` — never implemented in `flow.rs`!), while `fit_lines` passes `worth.as_deref()` (`None`) to `best_splits` and `split_scorer`. Because upstream `justified_boxes` itself does **not** take `worth` — `worth` changes the chosen **line splits and column/row order** in `_fit_lines` — `worth == None` means `sizes` never changes `FlowLayout` lines or boxes at all!

Therefore, in **your own `src/freetiles/fit_shapes.rs`** (keep `ext/player-core/src/layout/` **0 diff** — do NOT edit `flow.rs` in this PR), implement an upstream-faithful SHAPES layout function (`fit_shapes_boxes(...)` and pure candidate-area helper used by `size_step`) using real `worth` and `#10`'s already-correct public justified helpers (all confirmed `pub` in `src/layout/justified.rs`):
- Constants: `SIZE_WORTH = 1.5`, `MAX_SIZE_STEPS = 8`, `SIZE_STEP_GAIN = 1.02` (`provenance.constants`), `DEFAULT_SHAPE = 16/9 = 1.7777777777777777` (`provenance.constants.DEFAULT_SHAPE`).
- `_worth(ids)` (`flow_layout.py:262-269`): `steps = [sizes.get(id, 0) for id in ids]`; if `not any(steps)` → `None` (`Option<Vec<f64>>` = `None`); else `Some(steps.map(|s| SIZE_WORTH.powi(s as i32) or SIZE_WORTH.powf(s as f64)))` (for integer steps `powf(s as f64)` matches Python `1.5**step` to last bits within `1e-12` — boxes tolerance `1e-4` ample).
- `shapes` for a video id: `shapes.get(id) or DEFAULT_SHAPE` in Python truthiness — if `shapes.get(id)` missing or `0.0` (or non-finite) → `DEFAULT_SHAPE` (`1.7777777777777777`).
- `_line_weights(shapes, is_columns)` (`flow_layout.py:637+`): formula read directly from upstream source (reimplement tiny pure function in `fit_shapes.rs` — check lines 637–645: for rows weights are `shapes`, for columns weights are `1/shape` — verify exact upstream lines!). `#10` `flow.rs` has private `line_weights_for` — since it's private to `flow` module you cannot call it from `freetiles`; reimplement tiny pure helper in `freetiles/fit_shapes.rs` matching upstream `_line_weights` (unit-test it!).
- Reorder candidates: upstream `_fit_lines` `orders_of(ids) = reorder_candidates(ids, shape_of) if self.is_reordered else [ids]` — in `src/layout/` grep `reorder_candidates` location: if `pub` in `layout::flow`/`layout::justified` call it, otherwise port tiny pure reorder-candidates function in `fit_shapes.rs` matching upstream `flow_layout.py` `reorder_candidates` (read its exact upstream definition — grep `def reorder_candidates` in `gridplayer/utils/layout/` — and unit-test against oracle cases with `is_reordered: true` which are included in `shapes_boxes_cases` and `size_step_cases`!).
- `_fit_lines(width, height, shapes)` (`flow_layout.py:192-256`, see full source lines 192–256):
  - If `width <= 0 || height <= 0` return unchanged (preserves previous `_area` and `_fitted_lines` — on fresh instance `_area` defaults to `(16, 9)` and `_fitted_lines = None`).
  - Set `_area = (width, height)`, `_shapes = shapes` copy. If `ids` empty return.
  - `key = _fit_key()` = `(ids tuple, column_ids tuple or None, is_reordered, sizes tuple in self.ids order with default 0)` — note `column_ids` is `None` in our cases (only support `column_ids: None` or implement both — cases have `column_ids=None`).
  - Loop `for (row_order, column_order) in zip(row_orders, column_orders)` (Python `strict=True` — same lengths), inner `for is_columns in [false, true]`: `order = if is_columns { column_order } else { row_order }`, `video_shapes` in `order`, `worth = _worth(order)`, `weights = _line_weights(video_shapes, is_columns)`, `scorer = split_scorer(&weights, area_w_u32, area_h_u32, crop_share, worth.as_deref())` where `(area_w, area_h) = if is_columns { (height, width) } else { (width, height) }` — **read upstream `scorer` lines 225–227 carefully**: `area = (height, width) if is_columns else (width, height); return split_scorer(weights, *area, self._crop_share(), worth)` — so pass `(height, width)` when `is_columns` else `(width, height)`! And `for split in best_splits(&weights, worth.as_deref())` — strict `candidate_score > best_score` (first strictly better wins — ties keep earlier!).
  - Keep-previous rule (`flow_layout.py:245-255` — read exact lines 245–256 to port `is_much_better` hysteresis `score > kept + count * ln(SWITCH_GAIN)` where `SWITCH_GAIN = 1.08` and `count = len(self.ids)` — match `is_much_better` from upstream lines 34–38!) — read lines 245–256 directly from `flow_layout.py` and port faithfully (`kept.key == key` condition!).
  - Store `fitted = Some(Fitted { key, ids: chosen_ids, shapes: chosen_shapes, lines: { lengths, is_columns } })`.
- `boxes()` (`flow_layout.py:397-406`): in SHAPES mode `fitted = self._fitted_shapes()` (`fitted.key == self._fit_key()`); if `None`: `ids = self.ids`, `shapes = vec![DEFAULT_SHAPE; ids.len()]`; else `ids = fitted.ids`, `shapes = fitted.shapes`; call `#10` `layout::justified::justified_boxes(&shapes, &lengths_usize, is_columns, self._area.0 as u32, self._area.1 as u32, self._crop_share())` (`self.lines()` when `fitted` present is `fitted.lines`; when `None` compute fallback lines via square `line_size = ceil(sqrt(count))` for `count > 1` else `1`, `lengths` as in `lines()` lines 364–375 — port exact!). Return `(ids, boxes)` pairs.
- `crop_share()`: `min(max(crop, 0), 50) as f64 / 100.0`.
- `size_step(video_id, way)` (`flow_layout.py:271-291`) and `_find_size_step` (`293-330`):
  - Preconditions: `mode == SHAPES` (always in our pure helper) and `video_id ∈ ids` else `None`. Note `size_step` caches by `(video_id, way)` keyed by layout key — **in your pure stateless helper you may omit the memo cache and just compute `_find_size_step` directly every time (pure result is identical because cache is keyed on full layout `key` — oracle tests pure result values, cache omission is semantically transparent and avoids stale-cache bugs!)** — document this safe simplification (no cache, no `self` mutation).
  - `_find_size_step` exact algorithm (pure stateless version — instead of mutating `self.sizes` and restoring in `finally`, compute a pure helper `area_at(size)` that clones the layout state, sets candidate `size` on a working `sizes` map (`working_sizes[video_id] = size` — note upstream sets `self.sizes[video_id] = size` directly on dict, then calls `_fit_lines(*self._area, self._shapes, best_splits.__wrapped__)` uncached!), fits lines fresh with `best_splits` (uncached — `best_splits` in Rust is already a pure uncached function!), and measures `_tile_area(video_id)` from `boxes()` (`(b.right - b.left) * (b.bottom - b.top)`):
    - `area = _tile_area(video_id)` on current fitted layout; if `area == 0.0` (or `!area` in Python — `<= 0.0` / `0.0`) → `None`.
    - `step = sizes.get(video_id, 0)` (current step for video).
    - Candidate `sizes` range (`range(step + way, way * MAX_SIZE_STEPS + way, way)` in Python — integer sequence starting at `step + way`, stepping by `way`, stopping BEFORE exclusive end `way * 8 + way` = for `way = 1` end `9` → sizes `step+1 ..= 8` (when `step < 8`; if `step >= 8` `range` is empty!); for `way = -1` end `-9` → sizes `step-1 >= -8` down to `-8` (if `step <= -8` empty!) — implement exact integer iterator matching Python `range(start, stop, step)` with negative step!). If `sizes` empty → binary search skipped (`len == 0`, `low=0`, `low == len` → `None`!).
    - Binary search: `low = 0`, `high = sizes.len()`; `areas` map from candidate index `usize` → measured area `f64`; while `low < high`: `middle = (low + high) / 2` (`usize` floor); `areas[middle] = area_at(sizes[middle])`; if `(areas[middle] / area).powf(way as f64) < SIZE_STEP_GAIN` → `low = middle + 1` else `high = middle`. (Upstream `(areas[middle] / area) ** way < SIZE_STEP_GAIN` — for `way = ±1` `powi(way as i32)` or division `1.0/x` exact — `powi` fine). If `low == sizes.len()` → `None`.
    - Walk back toward nought: `let mut size = sizes[low]; let found = areas[&low];` — while `(size * way) < 0 && ((area_at(size + way) / found) - 1.0).abs() < 1e-6`: `size += way`. Return `Some(size)`.
    - Note `area_at` must fit lines with uncached `best_splits` and candidate sizes while base area/shapes `(self._area, self._shapes)` stay fixed (upstream passes `*self._area, self._shapes` — same area and shapes!). Also `area_at` starts from a fresh clone of fitted layout (upstream `self` had `_fitted_lines` state from `saved` — `_fit_lines` `kept` hysteresis uses `self._fitted_lines` — upstream `area_at` calls `_fit_lines` on `self` where `_fitted_lines` is still `saved._fitted_lines` **or previous iteration's? Look at lines 299–330**: `saved = dict(self.sizes), self._fitted_lines` saved once before loop; each `area_at` sets `self.sizes[video_id] = size` then `_fit_lines` which checks `kept.key == key` — since `key` contains sizes and candidate `size` changes each time, `kept.key != key` for differing sizes so `kept` ignored EXCEPT if `size` candidate equals base size (never: candidates start at `step + way` away from `step` — all candidates `!= step` so `key` always differs from `saved.key` → hysteresis never triggers inside `_find_size_step`! Clean stateless fresh fit with `fitted_lines = None` initial is identical because `kept.key == key` never holds!). Mention this exact reasoning — pure fresh fit inside `area_at` is mathematically identical to upstream here!
- Applying a step to `sizes` map (`grid.py` `_set_shapes_size` lines 1322–1328 + `sized()`):
  - When `size_step` returns `Some(new_size)` (`is not None`, including `Some(0)` which is a valid non-null result walking back toward nought to `0`!): compute next `sizes` as upstream: start from `sized()` filter of current `sizes` (`size != 0` and `id ∈ ids`), `remove(video_id)`, if `new_size != 0` insert `(video_id, new_size)`; assign map. (`Some(0)` removes entry!). When `None` → no change to `sizes`, no refit/change to layout!
  - `step_cell_size` in `engine.rs` should be replaced/reworked to accept `step` direction (`way` or step name `"bigger"`/`"smaller"` matching `SHAPES_STEPS`) and return availability/result cleanly for bridge/UI (`shapesSizeSteppable(videoId, step)` or return `Option<i64>`) — update bridge method `step_cell` (`bridge.rs:634` calls `session.step_cell_size(id, delta)`) and TS bridge/controller signatures consistently (update all callers and tests — search `step_cell_size`/`stepCell` in Rust and `src/features/freeTiles/` and `tests/` and update cleanly so `cargo test` and `nsh test` all pass; if TS UI uses `delta: -1 | 1` map `delta > 0` → `way = 1` and `delta < 0` → `way = -1` or explicit `"bigger"`/`"smaller"` step names — keep TS bridge clean and document!). Also expose steppable availability for UI button enabled state (Issue `grid.py:1285-1296` `is_grid_cell_steppable` in `AUTO_SHAPES` is `size_step(...) is not None` — add method `can_step_cell_size(video_id, way) -> bool` on engine/session and bridge so UI can disable unavailable step buttons if present!).

## Buckets & replay rules (oracle SHA `8dd1c85045c3231f45209f12d059651cef32d44d9fed652b46ba4670afb51c37`)

1. `shapes_boxes_cases` (**100**): fields `ids`, `shapes` (`Map<id, f64>` — may omit an id to test DEFAULT_SHAPE fallback!), `area` `[w, h]` ints, `crop`, `is_reordered` bool, `sizes_input` (map of size steps, may include `0` values or stale ids not in `ids` — feed as `flow.sizes` input directly into fit! Note `sizes_input` from `sized_json(sizes)` was built from raw `sizes` dict passed to `flow.sizes` so `sizes_input` includes any `0`/stale entries intentionally — yes `sized_json` just sorts `d` without filtering! Confirm: `sized_json(sizes)` sorts all entries of `sizes` including `0` and `stale_id` — so `sizes_input` is the exact `flow.sizes` input map). Run production SHAPES fit at `area` with `sizes = sizes_input` and assert:
   - `boxes` ordered id list == `expected_boxes` id list (`[[id, [left, top, right, bottom]]]`), and each coordinate per edge `abs(actual - expected) <= 1e-4`.
   - `lines_lengths` (`Vec<usize>`) == `expected_lines_lengths` and `is_columns` == `expected_is_columns`.
   - `sized()` filtered map == `expected_sized` (exact map equality — tests L3 stale/0 filter!).
   - Non-vacuity: for cases where `sizes_input` has non-zero entries on present ids and `non_vacuity` says `boxes_differ_from_baseline_nonempty_sizes` count (62), your production `boxes` on those non-baseline cases must differ from `baseline_boxes_empty_sizes` (assert at least `non_vacuity.boxes_differ_from_baseline_nonempty_sizes` cases differ from baseline boxes by `> 1e-4` or id order difference — proves `sizes` really affects boxes, catching `flow.rs` `worth = None` stub!).
2. `size_step_cases` (**750**): fields `ids`, `shapes`, `area`, `crop`, `is_reordered`, `sizes_input`, `video_id`, `way` (`1` or `-1`).
   - Fit production SHAPES layout at `area` with `sizes = sizes_input`. Compute `steppable` / `size_step(video_id, way)` (pure non-mutating query — assert querying `size_step` does **not** mutate current `sizes` or current layout `boxes` — check `sizes` and `boxes` before and after call equal `expected_sized_before_after_query` and `baseline`!). Compare `expected_size` (`Option<i64>` exact) and `expected_steppable` bool.
   - Also compare `expected_sized_after` and `expected_boxes_after` (apply step per `_set_shapes_size` rule above to a copy of sizes and refit — or for pure production step-apply method run it and compare resulting `sizes`/`sized` and `boxes`!). Compare `expected_boxes_after` id list exact and per-edge `1e-4` tolerance!
3. `sequence_size_step_cases` (**80** sequences / **480** steps): start with `sizes = sizes_init` and fitted production SHAPES state on `ids`/`shapes`/`area`/`crop`/`is_reordered`. For each step in `steps`:
   - `way` from step `way` field (equals `SHAPES_STEPS[step]`); compute `new_size` via production `size_step` → assert `steppable` (`new_size.is_some()`) == `expected_steppable` and `new_size` == `expected_new_size`.
   - If `new_size` is `Some(v)`: apply `_set_shapes_size` rule (`sized` filter, pop `video_id`, insert `v` if `v != 0`) to `sizes` and refit production SHAPES state at same `area`/`shapes`; if `None` leave `sizes` and state unchanged.
   - Assert `raw_sizes_map` == `expected_raw_sizes_map`, `sized()` == `expected_sized`, and `boxes` matches `expected_boxes` (ids exact, per-edge `<= 1e-4`).

## Non-vacuity pinned counts
`non_vacuity` in JSON:
- `shapes_boxes_cases`: **100**, `boxes_differ_from_baseline_nonempty_sizes`: **62**
- `size_step_cases`: **750**, `size_step_non_null_results`: **266**, `size_step_null_results`: **484**, `size_step_nonlinear_vs_naive_linear`: **223**, `size_step_at_max_step_cap`: **17**
- `sequence_size_step_cases`: **80**, `sequence_steps_total`: **480**
Recompute all `non_vacuity` metrics in the Rust replay test from fixture JSON + actual replay outcomes and assert equal! Catch-all `panic!` on unexpected `step` name (`"bigger"` / `"smaller"` only) or `way` not `±1`!

## Exact helper source snippets (both `flow.rs` functions are private `fn` — copy/adapt into `src/freetiles/fit_shapes.rs` so `src/layout/` stays 0 diff)

`layout/flow.rs:789` `reorder_candidates` (already `#10`-proven against upstream `flow_layout.py:625`):
```rust
```
// Upstream flow_layout.py lines 625-635 verbatim source:
624: 
625: def reorder_candidates(ids, shape_of) -> list[list[str]]:
626:     """Reorder to Fit's orders of the videos to try: their own, by shape,
627:     and the widest in the middle, the narrowest out to the ends."""
628: 
629:     ids = list(ids)
630:     if len(ids) <= 2:
631:         return [ids]
632: 
633:     by_shape = sorted(ids, key=shape_of)
634:     return [ids, by_shape, by_shape[::2] + by_shape[1::2][::-1]]
635: 

`layout/flow.rs:813` `line_weights_for` (matches upstream `_line_weights` 637-641):
`is_columns` -> `shapes.iter().map(|shape| 1.0 / shape).collect()`, else `shapes.to_vec()`.

Upstream `_fit_lines` keep-previous block (`flow_layout.py:244-256` exact lines):
244: 
245:         kept = self._fitted_lines
246:         if kept is not None and kept.key == key:
247:             kept_shapes = tuple(shape_of(i) for i in kept.ids)
248:             kept_worth = self._worth(kept.ids)
249:             weights = _line_weights(kept_shapes, kept.lines.is_columns)
250:             kept_split = measure_split(weights, kept.lines.lengths, kept_worth)
251:             kept_score = scorer(weights, kept_worth, kept.lines.is_columns)(kept_split)
252:             if not is_much_better(best_score, kept_score, len(self.ids)):
253:                 best = kept._replace(shapes=kept_shapes)
254: 
255:         self._fitted_lines = best
256: 

Notes:
- `is_much_better(score, kept, count)` upstream (`flow_layout.py:34-38`): `score > kept + count * math.log(1.08)` (`SWITCH_GAIN = 1.08`).
- Use `1.5f64.powf(step as f64)` (closest to C `pow(1.5, step)` for integer `step`; `1e-4` box tolerance dwarfs any last-ULP difference).
- `split_scorer` in `src/layout/justified.rs` signature: `split_scorer(weights: &[f64], width: u32, height: u32, crop: f64, worth: Option<&[f64]>) -> impl Fn(&Split) -> f64` — note `width`/`height` are `u32` (cast `(width_i32, height_i32)` positive to `u32` after checking `> 0`). `best_splits(weights: &[f64], worth: Option<&[f64]>) -> Vec<Split>` (`Split.lengths: Vec<usize>`). `justified_boxes(shapes: &[f64], lines: &[usize], is_columns: bool, width: u32, height: u32, crop: f64) -> Vec<Box>` (`Box` fields `left, top, right, bottom: f64`).
