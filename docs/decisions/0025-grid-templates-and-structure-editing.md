# 0025 — Grid templates and grid structure editing

- **Status**: accepted
- **Date**: 2026-12-26
- **Issue**: [#26](https://github.com/Wade11s/native-player/issues/26) `[P3.2]` Grid templates and grid structure editing (merge/split cells)
- **Depends on**: `0010` (grid layout & drag, issue #10 — `layout::grid::GridLayout`), `0022` (Free Tiles, issue #25 — the `.gpls` `GridState`)
- **Upstream**: `vzhd1701/gridplayer` `0d395209d6a59a98c64019ab0fbe92d147602f83`

## The problem

Upstream GridPlayer's Fixed grid can be given **templates** — a size and a few
"big" cells the videos go into — and its cells can be merged, split, moved and
resized. Issue #10 ported the geometry (`GridLayout`: `set_span`, `place`,
`resize`, `step_span`, `steps`, `compact_edges`, `big_cells`, `order`) and
recorded in its own header that templates are this issue's. What was missing was
the **command layer**: which template a grid is, applying one (asking before
videos are closed), the user's own saved templates in the global settings, and
the cell-size and resize rules with their exact prompts and undo boundaries.

## What we did

### 1. The geometry stays issue #10's; two methods are added beside it

`ext/player-core/src/grid_templates/layout_ext.rs` adds
`apply_template`/`is_template`/`video_big_cells` to `GridLayout` as an
**extension trait**. `ext/player-core/src/layout/` is **0 diff**: the same grid
object, two more methods, no copy of any geometry. `apply_template` builds the
cells `GridTemplate::places()` names and hands them to the grid's own stable
top-left sort and `compact_edges`; `is_template` compares the size and the
big-cell set with the grid's own `big_cells`.

### 2. A signed boundary, in one place

Upstream is Python: every span, size and place is a signed `int`, and a caller
may pass `-1`, `0` or `101`. `GridLayout` is `usize`-based. The public commands
therefore take **`i64`** and `controller.rs` is the only place that guards the
boundary — `rowspan < 1`, `row < 0`, `rows < 1` are answered before any cast, so
`-1` can never become a 2⁶³-place grid. The oracle pins the consequences: a
failed `set_span` still logs `undo_begin, undo_end, warning` (the warning comes
**after** the undo block closes), and a failed `place` still logs its
`undo_begin`/`undo_end` because upstream's `_undoable` brackets the body
regardless.

`cmd_apply_grid_template` additionally refuses a template that is not a grid
(`fits()` false). Upstream never reaches one (its manager guards the user's own
templates, and the built-ins fit); the bridge can, and a negative `rows` has no
`usize` to be cast into. That is a **documented, deliberate divergence**, and it
is invisible to every other rule.

A template is also **store and request data**, so its numbers cannot be trusted
either: a hand-edited `player/grid_templates` entry or a foreign bridge body can
carry `i64::MAX` where a place or a span goes. Nothing in `template.rs` adds a
span without `saturating_add`, and no walk is proportional to a span:

- `fits()` compares `row.saturating_add(rowspan)` and
  `col.saturating_add(colspan)` with the size. After the non-negative check both
  addends are positive, so the only sum `saturating_add` changes is one past
  `i64::MAX` — and that is past every size `fits()` allows, which is the same
  `false` upstream's unbounded Python sum gives. Every span that passes the
  check is inside a grid of at most `MAX_FIXED_SIZE`, so the overlap test still
  sees the full rectangle and the oracle's 200 geometry cases are unchanged.
- `covered()` walks `[max(row, 0), min(row + rowspan, COVERED_LIMIT))` on both
  axes instead of `0..rowspan` / `0..colspan`, with
  `COVERED_LIMIT = MAX_FIXED_SIZE + 2 = 102`. `places()` walks at most
  `0..101` on each axis, so `100` is the largest coordinate it can ask about and
  the clamped set holds **exactly** upstream's membership for every queried
  place: `(r, c)` is in it iff `row <= r < row + rowspan` and
  `col <= c < col + colspan`. A span of `i64::MAX` therefore costs at most
  `102 × 102` cells, and a place of `i64::MAX` costs none (the half-open range
  is empty because its start is already past the limit).
- `template_label` no longer computes the discarded `cell[2] * cell[3]` product,
  so a hostile span has no multiplication to overflow; the label text is
  byte-identical (`3x3 grid, 1 big cell, 3 small cells` for
  `[0, 0, i64::MAX, 2]`).
- `OwnGridTemplates::removed` computes its two Python slice indices in `i128`,
  so `index + 1` at `i64::MAX` and `len + index` at `i64::MIN` cannot overflow
  before the clamp to `0..=len`; the `-1` duplication Python's raw slice gives
  is kept exactly.

`ext/player-core/tests/grid_templates_robustness.rs` drives the real
`GridTemplates` bridge methods with those inputs, so the guarantee is a test
rather than a comment.

### 3. Where the templates live: the global settings, never a `.gpls`

Upstream's `Playlist` model has no template field (`grep -n grid_templates
gridplayer/models/playlist.py` finds nothing). The user's templates are one
global setting, **`player/grid_templates`**, a JSON array of
`{"name", "cols", "rows", "big"}` — exactly `OwnGridTemplates.model_dump(mode="json")`
— empty by default. `settings/schema.rs` gains **two lines**: the default and
`Kind::Array`. A template saved from one playlist is offered in every other one.

`OwnGridTemplates` keeps upstream's three less-obvious behaviours, all pinned by
the oracle's 45 model cases: `added` **replaces in place** when the name exists,
`removed` is Python's raw slice (`-1` on two entries duplicates the first — the
manager never reaches it, `cmd_delete` guards the index first), and
`from_json` is `model_validate` (a wrapped `{"root": …}` refused, a `big` entry
that is not four numbers refused, a missing `name` refused, unknown keys
ignored).

### 4. The six built-ins are big-cell presets, not sizes

Upstream's `GRID_TEMPLATES` is six **named big-cell presets**:
`1 + 2` (3×2), `1 + 3` (4×3), `1 + 5` (3×3), `1 + 7` (4×4), `1 + 12` (4×4,
centred), `2 + 8` (4×4) — named by their big cells and their small ones. A plain
**2×2 or 3×3 is not one of them**: it is a size, made with *Choose Size…*, and
saved as `3x3` when the user wants it back. The manager therefore shows the six
presets **and** the size commands, and the acceptance tests cover both (a plain
2×2 with four videos, and a preset with eight).

### 5. Overflow: ask, then close exactly the extras — or change nothing

Applying a template wider-focused than the videos it holds asks first, with
upstream's own words: title `Set grid size`, message `Close N videos?`,
`Close Videos`, info `This grid holds N videos.`, destructive, warning icon. A
**Cancel changes nothing at all**: no cells, no playlist settings, no closing,
no undo events (the oracle's cases assert the empty event log). A Confirm places
the first `capacity` videos in the template's order and closes exactly the rest.

Removing a row or a column is the same question by a different door, and this is
where upstream has **two** rules:

- `cmd_resize_fixed_grid` (the public one) refuses when a video would have
  nowhere to go — no prompt, no change. Upstream's menu item is disabled in that
  situation (`can_resize_fixed_grid`).
- `_resize_fixed` (the size dialog's path) asks `Close N videos?` and restores
  the grid **exactly** on Cancel.

The controller does both, explicitly: `canResize(rows, cols)` answers
upstream's enablement (the menu builders use it), and `removeRow()`/
`removeColumn()` run the asking path, so a button that says "− Row" can say *why*
it closed a video instead of doing nothing silently.

### 6. The bridge is stateless, and the shell owns the side effects

`GridTemplates` is JSON in, JSON out: one request object (the session, and that
command's own fields), one result object. No handle, no global, no shared state
with `GridEngine`. That is what lets a headless test drive the **real compiled
module**, and it separates "what would happen" from "make it happen":

- `pending` — the prompt nobody has answered. **Nothing is applied**; the caller
  asks and calls the same method again with `confirm: true|false`.
- `closed` — videos whose cells the shell must close (their `PlayerEngine`
  sessions and views). The grid has already dropped them.
- `settings` — the playlist's own values to save (`playlist/grid_mode`,
  `grid_rows`, `grid_cols`).
- `session.templates` — the templates to store under `player/grid_templates`.

A production port into the shell therefore needs five lines, not a second copy
of any rule:

```tsx
const settings = rustSettingsPort(...);      // issue #15's store, temp dir in tests
const controller = createGridTemplatesController({
  session: GridSession.fromLayout(layoutState, engine.roster(), activeId, ownTemplates),
  onTemplates: (templates) => settings.set("player/grid_templates", templates),
  onPlaylistSettings: (values) => values.forEach(({ key, value }) => playlistSettings.set(key, value)),
  onCloseVideos: (ids) => ids.forEach((id) => closeCell(id)),   // the engine's own close
});
```

`onCloseVideos` **must** be the grid's real close path (`GridEngine` apply
`removeVideo` + the session's own shutdown), never a bare state edit: a closed
cell whose libmpv session is still alive is exactly the leak issue #10's close
order forbids.

### 7. `LayoutState` is reached through its JSON, not its fields

`src/layout/` is issue #10's file and stays **0 diff**. `GridSession` therefore
converts through the two public JSON methods `LayoutState` already has
(`to_grid_state_json`/`from_grid_state_json`), which keeps every key the state
holds — including the ones this build does not model — and re-resolves the mode
from the string it is given.

Two bounds are worth stating plainly:

- `LayoutState` clamps a Fixed grid to `MAX_GRID_DIMENSION` (**64**) places each
  way; a bare `GridTemplate` allows upstream's `MAX_FIXED_SIZE` (**100**). A
  100-wide template is a legal template and a legal `.gpls` cell list; it is not
  a grid this shell will draw, and the state says so by clamping. The command
  layer does not silently shrink a template either — it hands the template to
  the grid and lets the layout bound apply at the state boundary.
- `GridTemplate::places()` walks a size past `MAX_FIXED_SIZE` only as far as
  101 (the oracle's own out-of-bounds case), so a hand-edited template cannot
  ask for a `2^63`-place walk; its big cells' coverage is clamped the same way
  (§2), so a `rowspan` of `i64::MAX` costs the same 101 places, not `2^63`.

The shell installs the answered grid state through the layout engine's own
`create` (or its next `state_json` read), because `GridEngine` has no "set the
cells" action and this issue does not add one to `src/layout/`. Re-creating the
handle from the merged JSON keeps the container size and the weights, which the
adapter copies across explicitly in Rust (`GridSession::install`).

### 8. A name field where upstream has none, and a rename upstream lacks

Upstream's manager takes the name it is handed, an empty string included — its
own oracle case records `settings_set` with `"name": ""`. That is *not* a UI
rule; it is a command with no validation. Our `<Dialog>`'s field is where a name
is refused: blank (after trimming), over `MAX_TEMPLATE_NAME_LEN` (**80**), or —
for a rename — already another template's. Saving over an existing name is not
refused: it is a **replacement**, and the module asks first
(`There is a template “NAME” already.` / `Replace` / `Replace it with this
grid?`), so a Cancel keeps the original exactly.

Upstream's menu has **no rename**: one saves the grid again under a new name,
which appends a second template. Renaming in place keeps the store index and
everything else about the template (`renameTemplate`), refuses a name another
one has, and is a pure function of the list — so it is tested without the module
and cannot invent a second template.

### 9. Keys: two, and neither invented

Upstream gives the grid exactly two default keys, both its own undo history:
**Undo Grid Change** (`Ctrl+Z` → `mod+z`) and **Redo Grid Change** (`Ctrl+Y`,
`Ctrl+Shift+Z` → `mod+y`, `mod+shift+z`). Every cell step (`Bigger`, `Smaller`,
`Wider`, `Narrower`, `Taller`, `Shorter`), every preset, `Reset Sizes`,
`Reset Cell Size`, `Show All Cells`, `Edit Grid`, `Save as Template…`,
`Snap Lines`, `Show grid lines on hover`, the size dialogs and the delete menu
carry **no** key upstream, so `gridTemplateActions.ts` declares none —
`gridTemplateActions.test.ts` fails if one appears. `Ctrl` → `mod` is the same
translation every other action in this build uses.

Undo and Redo **execute nothing here**: the grid's undo stack is the engine's
(`is_grid_undoable`/`is_grid_redoable`, issue #10's scope), and this feature only
declares the descriptors with those enable predicates. The shell passes
`undoable`/`redoable` from the engine it owns.

The seam has one condition worth writing down, because it is easy to get wrong
when the stack lands: **the shell must wire the engine's real undo/redo stack
(`UNDO_LIMIT = 50`, `forget_grid_changes` when a video is closed) and register
`mod+z` / `mod+y` / `mod+shift+z` in the same change that supplies
`undoable`/`redoable`** — until then `mod+z` stays **unbound** in the shell, so
it can never swallow the platform's own text undo in the name of a command that
does nothing. Registering the keys without the stack, or the stack without the
enable predicates, would each leave a key bound to a disabled command.

One upstream ordering detail is recorded for the same future port:
`remember_closed` takes the ids of `blocks_for_ids(leftover)`. The oracle's fake
returns them in the **open list's** order, and the port follows the oracle,
while the real `VideoBlocks.blocks_for_ids` returns them in the **given ids'**
order — the id **set** is identical, only the order differs when `leftover` is
not in open order. A shell pass that feeds the real `VideoBlocks` should pass
the ids in the expected order rather than rely on that coincidence.

## Alternatives considered

- **A second `GridLayout` inside `grid_templates`.** Rejected outright: issue
  #10's grid is ported and oracle-proven, and a parallel copy of `set_span`'s
  reflow would drift. The extension trait is the seam.
- **Rules in TypeScript.** Rejected: merge, split, step, resize and the
  overflow/replace questions are upstream's, and they are judged by the
  committed oracle in `cargo test`. TS keeps only the window-level affordances
  (which span a "Merge Right" asks for, what a name may be).
- **A stateful bridge handle** (like `GridEngine`/`Bookmarks`). Rejected: a
  handle would have to be kept in step with the layout engine and the settings
  store, and a headless test would then have to create and destroy it around
  every assertion. JSON in/out makes every command a pure function of its
  input.
- **`showAlert` inside the dialog.** Rejected: the confirmation belongs to the
  controller, which knows whether a command will ask at all; the dialog only
  reports intent. It also keeps the "ask, then run again" rule in one place.

## Consequences

- The controller's `events` trace is the app's only record of undo boundaries,
  which is what makes the oracle's exact event order a test rather than a claim.
  A real undo stack is deliberately **not** built here (see §9).
- A template applied to a grid the user has not saved is not remembered: the
  built-ins are always offered, and the user's own only exist once saved.
- `grid_templates` is one global setting shared by every playlist, exactly as
  upstream.
- Clamping at 64 places happens in `LayoutState`, one layer above the command
  layer, so a template that is legal upstream may be drawn narrower here; the
  state's own bound is the single source of that truth.

## Verification

- `ext/player-core/tests/grid_templates_oracle.rs`: upstream's golden oracle
  (SHA-256 pinned) replayed against the production controller — 6 static
  templates, 200 geometry cases (27 fit / 173 do not), 45 own-template model
  cases, 51 manager cases (48 + 3 `multi_save` chains, 10 chain steps), 685
  structure cases (all 8 action kinds) and 200 sequences / 1,200 steps, with the
  non-vacuity counters (95 overflow prompts, 53 `remove_video_blocks`, 128
  warnings, 1,035 `layout_changed`) recomputed from what the port did.
- `ext/player-core/tests/grid_templates_integration.rs`: the settings key, a real
  `SettingsStore` restart, a real `LayoutState` (three and eight videos, both
  two-by-two and `1 + 5`), merge/split invariants over 100 deterministic steps,
  and the `.gpls` codec round trip of the three committed fixtures.
- `ext/player-core/tests/grid_templates_robustness.rs`: the five hostile-request
  vectors from §2 against the real `GridTemplates` bridge methods (a place of
  `i64::MAX`, a span of `i64::MAX`, the label product, a session whose
  `templates` carries hostile entries, and a hostile `apply_template` body), each
  a clean bounded answer inside a generous 1 s bound.
- `scripts/parity/validate_grid_templates_gpls.py`: real upstream
  `Playlist.parse` (`QCoreApplication` only) loads all three fixtures with every
  video, every cell and every span, dumps and re-parses them, and logs zero
  `Failed to add video`.
- `src/features/gridTemplates/*.test.ts{,x}`: the pure rules, the real module
  through the bridge and the controller, the action/menu parity table, and the
  dialogs on the headless host, including both branches of the system alert
  through `app.onDialog`.
- Native light/dark screenshots and the windowed merge animation are **deferred
  to native-cloud** (§ the owner's headless-only rule): to be captured on a
  cloud macOS VM, not fabricated here.
