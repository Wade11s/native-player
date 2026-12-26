// The production port, over the real `player-core` `GridTemplates` module (P3.2,
// issue #26).
//
// Pure headless `nsh test` calls the nshm module directly; it belongs to the
// host process under `--target`, so those calls skip themselves there (the same
// guard `freeTilesBridge.test.ts` uses).
//
// What each test proves:
//
// - the six presets come from the module, with their places, and no plain size
//   is one of them;
// - a template applied to more videos than it holds **asks first**: the answer
//   with no decision changes nothing at all (no cells, no playlist settings, no
//   closed videos), Cancel keeps every video, and Confirm closes exactly the
//   extra ones and places the rest in order — the issue's own acceptance case,
//   on three videos (fits) and eight (two over);
// - a merge and a split are one cell going both ways, and the grid state the
//   bridge hands back is what the layout reads;
// - a refused value is an `Error` with the module's own words, never a silent
//   empty state.
import { expect, test } from "nsh/test";
import { GridTemplates } from "player-core";

import { createRustGridTemplatePort, refusalText, type GridTemplatePort } from "./gridTemplateBridge";
import type { GridSession } from "./types";

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/** Whether the native module is callable here (pure headless only). */
function moduleReachable(): boolean {
  try {
    GridTemplates.builtInTemplates();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

/** A 3x3 Fixed grid with `videos` videos in its first places, row by row. */
function session(videos: number): GridSession {
  const cells = Array.from({ length: videos }, (_, index) => ({
    video_id: `v${index + 1}`,
    row: Math.floor(index / 3),
    col: index % 3,
    rowspan: 1,
    colspan: 1,
  }));
  const ids = cells.map((cell) => cell.video_id);

  return {
    grid_state: {
      mode: "fixed",
      is_fit: true,
      rows: 3,
      cols: 3,
      preallocate: false,
      cells,
      video_order: ids,
      // A key this build does not model: it must survive every round trip.
      sizes: { v1: 1 },
    },
    is_fixed: true,
    mode: "fixed",
    video_ids: ids,
    flow_order: ids,
    active_id: ids[0] ?? null,
    templates: [],
  };
}

function port(): GridTemplatePort {
  return createRustGridTemplatePort();
}

test("the six presets come from the module, places and all", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const presets = rules.builtIns();

  expect(presets.map((preset) => preset.name)).toEqual([
    "1 + 2",
    "1 + 3",
    "1 + 5",
    "1 + 7",
    "1 + 12",
    "2 + 8",
  ]);
  expect(presets.every((preset) => preset.fits)).toBe(true);
  expect(presets.map((preset) => preset.places.length)).toEqual([3, 4, 6, 8, 13, 10]);
  // A plain size is not one of them.
  expect(presets.some((preset) => preset.name === "2x2")).toBe(false);
  // 1 + 12's big cell is the middle of a 4x4.
  expect(presets[4].big).toEqual([[1, 1, 2, 2]]);
});

test("a template that holds every video applies with no question", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(3);

  const answer = rules.applyTemplate({ session: before, name: "1 + 5", confirm: null });

  expect(answer.ok).toBe(true);
  expect(answer.pending ?? null).toBeNull();
  expect(answer.closed).toEqual([]);
  expect(answer.changed).toBe(true);
  // The first video in the big cell, the next two after it.
  expect(answer.session?.grid_state.cells).toEqual([
    { video_id: "v1", row: 0, col: 0, rowspan: 2, colspan: 2 },
    { video_id: "v2", row: 0, col: 2, rowspan: 1, colspan: 1 },
    { video_id: "v3", row: 1, col: 2, rowspan: 1, colspan: 1 },
  ]);
  expect(answer.session?.video_ids).toEqual(["v1", "v2", "v3"]);
  // The playlist's own values, in upstream's order.
  expect(answer.settings).toEqual([
    { key: "playlist/grid_mode", value: "fixed" },
    { key: "playlist/grid_rows", value: 3 },
    { key: "playlist/grid_cols", value: 3 },
  ]);
  // A key the grid state did not use is still there.
  expect(answer.session?.grid_state.sizes).toEqual({ v1: 1 });
});

test("eight videos in six places asks, and a cancel keeps all eight", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(8);

  const asked = rules.applyTemplate({ session: before, name: "1 + 5", confirm: null });
  expect(asked.changed).toBe(false);
  expect(asked.pending).toEqual({
    title: "Set grid size",
    message: "Close 2 videos?",
    confirm_label: "Close Videos",
    info: "This grid holds 6 videos.",
    is_destructive: true,
    icon_warning: true,
  });
  expect(asked.closed).toEqual([]);
  expect(asked.settings).toEqual([]);
  expect(asked.session?.grid_state.cells).toHaveLength(8);

  const cancelled = rules.applyTemplate({ session: before, name: "1 + 5", confirm: false });
  expect(cancelled.changed).toBe(false);
  expect(cancelled.session?.video_ids).toHaveLength(8);
  expect(cancelled.session?.grid_state.cells).toHaveLength(8);

  const confirmed = rules.applyTemplate({ session: before, name: "1 + 5", confirm: true });
  expect(confirmed.changed).toBe(true);
  expect(confirmed.closed).toEqual(["v7", "v8"]);
  expect(confirmed.session?.video_ids).toEqual(["v1", "v2", "v3", "v4", "v5", "v6"]);
  expect(confirmed.session?.grid_state.cells).toHaveLength(6);
  expect(confirmed.session?.grid_state.cells?.[0]).toEqual({
    video_id: "v1",
    row: 0,
    col: 0,
    rowspan: 2,
    colspan: 2,
  });
});

test("a plain 2x2 is a size: four places, three videos, one left empty", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const answer = rules.applyTemplate({
    session: session(3),
    template: { cols: 2, rows: 2, big: [] },
    confirm: null,
  });

  expect(answer.changed).toBe(true);
  expect(answer.session?.grid_state.rows).toBe(2);
  expect(answer.session?.grid_state.cols).toBe(2);
  expect(answer.session?.grid_state.cells).toEqual([
    { video_id: "v1", row: 0, col: 0, rowspan: 1, colspan: 1 },
    { video_id: "v2", row: 0, col: 1, rowspan: 1, colspan: 1 },
    { video_id: "v3", row: 1, col: 0, rowspan: 1, colspan: 1 },
  ]);

  // Eight videos in four places: the question is four closed videos.
  const asked = rules.applyTemplate({
    session: session(8),
    template: { cols: 2, rows: 2, big: [] },
    confirm: null,
  });
  expect(asked.pending?.message).toBe("Close 4 videos?");
});

test("a merge and a split are the same cell going both ways", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(4);

  expect(rules.canSetSpan(before, "v1", 2, 2)).toEqual({
    can: true,
    span: [1, 1],
    room: { rows: 3, cols: 3 },
  });

  const merged = rules.setSpan({ session: before, video_id: "v1", rowspan: 2, colspan: 2 });
  expect(merged.changed).toBe(true);
  expect(merged.session?.grid_state.cells?.[0]).toEqual({
    video_id: "v1",
    row: 0,
    col: 0,
    rowspan: 2,
    colspan: 2,
  });
  // Every video is still there: a merge moves them, it never loses one.
  expect(merged.session?.grid_state.cells).toHaveLength(4);
  expect(merged.state?.isGridSized).toBe(true);

  const split = rules.setSpan({
    session: merged.session ?? before,
    video_id: "v1",
    rowspan: 1,
    colspan: 1,
  });
  expect(split.changed).toBe(true);
  expect(split.session?.grid_state.cells?.[0]).toEqual({
    video_id: "v1",
    row: 0,
    col: 0,
    rowspan: 1,
    colspan: 1,
  });
  expect(split.state?.isGridSized).toBe(false);
});

test("a merge with no room warns and changes nothing", () => {
  if (!moduleReachable()) return;
  const rules = port();
  // Eight videos fill a 3x3 but for one place: a 3x3 cell has nowhere to put
  // the two it would cover.
  const answer = rules.setSpan({ session: session(8), video_id: "v1", rowspan: 3, colspan: 3 });

  expect(answer.changed).toBe(false);
  expect(answer.notice).toBe("No room in the grid to make the cell bigger.");
  expect(answer.session?.grid_state.cells?.[0]).toEqual({
    video_id: "v1",
    row: 0,
    col: 0,
    rowspan: 1,
    colspan: 1,
  });
});

test("the public resize refuses to close a video, and says nothing", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(4);

  expect(rules.canResizeFixed(before, 4, 3)).toBe(true);
  expect(rules.canResizeFixed(before, 1, 1)).toBe(false);

  const grown = rules.resizeFixed({ session: before, rows: 4, cols: 3, confirm: null });
  expect(grown.changed).toBe(true);
  expect(grown.session?.grid_state.rows).toBe(4);
  expect(grown.settings).toEqual([
    { key: "playlist/grid_rows", value: 4 },
    { key: "playlist/grid_cols", value: 3 },
  ]);

  const refused = rules.resizeFixed({ session: before, rows: 1, cols: 1, confirm: null });
  expect(refused.changed).toBe(false);
  expect(refused.pending ?? null).toBeNull();
});

test("the size dialog's path asks before a video is closed, and a cancel restores the grid", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(4);

  const asked = rules.resizeFixedInternal({
    session: before,
    rows: 1,
    cols: 1,
    preallocate: false,
    confirm: null,
  });
  expect(asked.changed).toBe(false);
  expect(asked.pending?.message).toBe("Close 3 videos?");
  expect(asked.session?.grid_state.rows).toBe(3);
  expect(asked.session?.grid_state.cells).toHaveLength(4);

  const confirmed = rules.resizeFixedInternal({
    session: before,
    rows: 1,
    cols: 1,
    preallocate: false,
    confirm: true,
  });
  expect(confirmed.changed).toBe(true);
  expect(confirmed.closed).toEqual(["v2", "v3", "v4"]);
  expect(confirmed.session?.grid_state.rows).toBe(1);
  expect(confirmed.session?.grid_state.cells).toHaveLength(1);
});

test("saving, applying, and deleting the user's own templates", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(4);

  const saved = rules.saveTemplate({ session: before, name: "Mine", confirm: null });
  expect(saved.ok).toBe(true);
  expect(saved.changed).toBe(true);
  expect(saved.session?.templates.map((template) => template.name)).toEqual(["Mine"]);
  expect(saved.state?.canSave).toBe(false);

  const withTemplate = saved.session ?? before;
  expect(rules.state(withTemplate).own.map((own) => own.name)).toEqual(["Mine"]);
  expect(rules.state(withTemplate).ownMenu.map((item) => item.title)).toEqual(["Mine"]);

  // The template applies to another grid.
  const other = { ...before, templates: withTemplate.templates };
  const applied = rules.applyTemplate({ session: other, index: 0, confirm: null });
  expect(applied.changed).toBe(true);

  // Deleting the last one asks, then clears the key.
  const asked = rules.deleteTemplate({ session: withTemplate, index: 0, confirm: null });
  expect(asked.pending).toEqual({
    title: "Delete Template",
    message: "Delete the template “Mine”?",
    confirm_label: "Delete",
    info: null,
    is_destructive: true,
    icon_warning: false,
  });
  const deleted = rules.deleteTemplate({ session: withTemplate, index: 0, confirm: true });
  expect(deleted.session?.templates).toEqual([]);
  expect(deleted.events?.map((event) => event.event)).toEqual(["settings_reset"]);
});

test("saving over a name asks before it replaces", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(4);
  const saved = rules.saveTemplate({ session: before, name: "Mine", confirm: null });
  const withTemplate = saved.session ?? before;

  const asked = rules.saveTemplate({ session: withTemplate, name: "Mine", confirm: null });
  expect(asked.pending).toEqual({
    title: "Save as Template",
    message: "There is a template “Mine” already.",
    confirm_label: "Replace",
    info: "Replace it with this grid?",
    is_destructive: false,
    icon_warning: false,
  });
  expect(asked.changed).toBe(false);
  expect(asked.session?.templates).toHaveLength(1);

  const kept = rules.saveTemplate({ session: withTemplate, name: "Mine", confirm: false });
  expect(kept.session?.templates).toHaveLength(1);

  const replaced = rules.saveTemplate({ session: withTemplate, name: "Mine", confirm: true });
  expect(replaced.session?.templates).toHaveLength(1);
  expect(replaced.changed).toBe(true);
});

test("a stored value the module cannot read is an error, not an empty list", () => {
  if (!moduleReachable()) return;
  const rules = port();

  expect(rules.validateTemplates([{ name: "T", cols: 3, rows: 2 }])).toEqual([
    { name: "T", cols: 3, rows: 2, big: [] },
  ]);

  let refused = "";
  try {
    rules.validateTemplates({ root: [] });
  } catch (error) {
    refused = refusalText(error);
  }
  expect(refused).toContain("GridTemplates.validateTemplates");
});

test("a step is offered only where there is room, and the active cell is the default", () => {
  if (!moduleReachable()) return;
  const rules = port();
  const before = session(4);

  // The port answers spans, so the controller's own `canStep` is what asks.
  expect(rules.canSetSpan(before, "v1", 2, 2).can).toBe(true);
  expect(rules.canSetSpan(before, "v1", 3, 3).can).toBe(false);

  const bigger = rules.stepCell({ session: before, step: "bigger", video_id: "v1", confirm: null });
  expect(bigger.changed).toBe(true);
  expect(bigger.session?.grid_state.cells?.[0]).toEqual({
    video_id: "v1",
    row: 0,
    col: 0,
    rowspan: 2,
    colspan: 2,
  });

  // No `video_id`: the active cell's (v1 here).
  const reset = rules.resetSizes(bigger.session ?? before);
  expect(reset.changed).toBe(true);
  expect(reset.session?.grid_state.cells?.[0]).toEqual({
    video_id: "v1",
    row: 0,
    col: 0,
    rowspan: 1,
    colspan: 1,
  });
});

test("the suggested name is upstream's, and the label says what it holds", () => {
  if (!moduleReachable()) return;
  const rules = port();

  expect(rules.newTemplateName(session(4))).toEqual({ name: "3x3", canSave: true });
  expect(rules.label({ cols: 3, rows: 2, big: [[0, 0, 2, 2]] })).toBe(
    "3x2 grid, 1 big cell, 2 small cells",
  );
});
