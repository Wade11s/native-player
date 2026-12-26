# Scenario — grid templates and structure editing

A walk through what issue #26 makes possible, in the order a viewer meets it.
Every step names what is verified where, so this file is a map and not a claim.

## 1. Pick a preset

Eight videos play in a 3×3 Fixed grid. The user opens **Templates** and picks
**1 + 5** (`3×3, 1 big (9 videos)`).

- Two videos would not fit a six-place grid and the app asks, in the system's
  own alert: `Set grid size` / `Close 2 videos?` / `Close Videos` / `This grid
  holds 6 videos.`
- **Cancel** leaves all eight playing and the grid exactly as it was — cells,
  size and playlist settings (asserted by `the_structure_commands_…` case
  `apply_builtin_1 + 5_s1_aFalse` and `GridTemplatesPreview.test.tsx`).
- **Close Videos** puts the first six in the template — the first in the 2×2 —
  and closes the last two; playback of the six never restarts, because the
  template only moves cells (`closed` is exactly `["v7", "v8"]`).

With three videos and the same preset there is no question at all.

## 2. Save the grid you made

The user drags a divider, merges a cell, and wants it back later: **Save Current
Grid…**, and the field suggests the module's own name (`3x3`, or `1 + 5 (2)` when
the name is taken by a built-in).

- A blank name, or one over 80 characters, is refused in the field with the
  reason under it; the module is never asked.
- Saving over an existing name is a **replacement**, and the app asks first
  (`There is a template “Mine” already.` / `Replace`); Cancel keeps the original
  at its index.
- The template is stored in `player/grid_templates` — one global setting, so it
  is offered in every playlist — and survives a restart
  (`a_saved_template_survives_a_restart_of_the_store`).

## 3. Edit the cells

From the editing bar, with **v1** active in a 3×3 grid:

- **Merge Right** makes v1 cover v1 and v2 (a 1×2). It is offered only when the
  neighbour lines up into a rectangle **and** the grid's own `set_span` says
  there is room; the grid moves what it covers to the nearest free places and
  never loses a video.
- **Split** puts it back to one place, and the grid reflows the videos that came
  in.
- **Bigger/Smaller/Wider/Narrower/Taller/Shorter** are the grid's own search
  (`step_span`), so a disabled button is "nothing would happen" — never a dead
  press. With no room at all the app says `No room in the grid to make the cell
  bigger.`, exactly upstream's warning.
- **Reset Sizes** puts every video back to one cell in one undoable step.

A merge that would overlap another cell, duplicate a video, or leave the grid,
is impossible by construction; 100 deterministic steps of merges, splits, steps
and resizes assert it (`a_hundred_steps_keep_every_cell_apart`).

## 4. Change the size

**+ Row / + Column** never close anything. **− Row / − Column** would have to
close a video in the two-row case, so they ask (`Close 2 videos?`): Cancel
restores the grid's size and cells exactly, Confirm closes exactly the videos
that had nowhere to go — never an orphaned libmpv session, because the shell's
own close is what runs (`onCloseVideos`).

Upstream has both rules and the app keeps them apart: the public
`cmd_resize_fixed_grid` refuses with no prompt (and the menu item is disabled —
`canResize(rows - 1, cols)`), while the dialog path asks (`_resize_fixed`). ADR `0025` §5.

## 5. The grid's own look

- **Show All Cells** (`playlist/grid_preallocate`), **Snap Lines**
  (`playlist/grid_line_snap`) and **Show grid lines on hover**
  (`playlist/show_grid_lines`) are switches, each with its own accessibility
  label.
- **Allow Cropping** is `playlist/grid_crop` — Fit Shapes' percent of each video
  a tile may cut off (upstream offers 0/5/10/20/30/50; the slider's bound is the
  schema's `0..=100`).
- **Tile Crop** is `playlist/tile_crop` — Mosaic's and Arrange Tiles' percent,
  default 20.

Both sliders report what the shell should save, and the bounds are the schema's,
so a hand-moved value cannot leave `0..=100`.

## 6. Save the playlist

The grid state the commands produced is the `.gpls` `grid_state` itself, so
saving keeps every cell and span — and every key this build does not model.
Three committed fixtures (a `1 + 5`, a `2 + 8`, and a hand-merged grid) are read
by **real upstream GridPlayer** with every video, every cell and every span
intact, and no `Failed to add video` (see
`docs/spike/p3.2-grid-templates-verification.md`).
