// The pure rules grid templates and merges follow (P3.2, issue #26).
//
// No app, no module: these are the window-level rules — which span a merge
// asks for, what a template's name may be, what a rename does — and every case
// is a row in a table, so a reviewer can read the rule.
import { expect, test } from "nsh/test";

import {
  cellsOf,
  gridSize,
  isPresetShape,
  isSplittable,
  MAX_TEMPLATE_NAME_LEN,
  mergeSpan,
  placedVideos,
  renameTemplate,
  stepSpans,
  templatePlaces,
  templateSummary,
  validateTemplateName,
  videoAt,
} from "./gridStructure";
import type { GridStateJson, GridTemplateShape, OwnTemplate } from "./types";

/** A 3x3 grid with a 2x2 at the top left, a 2x1 beside it, and three singles. */
function mergedGrid(): GridStateJson {
  return {
    mode: "fixed",
    rows: 3,
    cols: 3,
    preallocate: false,
    cells: [
      { video_id: "v1", row: 0, col: 0, rowspan: 2, colspan: 2 },
      { video_id: "v2", row: 0, col: 2, rowspan: 2, colspan: 1 },
      { video_id: "v3", row: 2, col: 0, rowspan: 1, colspan: 1 },
      { video_id: "v4", row: 2, col: 1, rowspan: 1, colspan: 1 },
      { video_id: "v5", row: 2, col: 2, rowspan: 1, colspan: 1 },
    ],
    video_order: ["v1", "v2", "v3", "v4", "v5"],
  };
}

test("a merge right is the union of two cells of the same height", () => {
  const grid = mergedGrid();

  // v1 (2x2) and v2 (2x1) make a 2x3.
  expect(mergeSpan(grid, "v1", "right")).toEqual([2, 3]);
  // v2 has nothing to its right (the grid ends at column 3).
  expect(mergeSpan(grid, "v2", "right")).toBeNull();
  // v3 (1x1) beside v4 (1x1) makes a 1x2, and so do v4 and v5.
  expect(mergeSpan(grid, "v3", "right")).toEqual([1, 2]);
  expect(mergeSpan(grid, "v4", "right")).toEqual([1, 2]);
  // The last column has nothing to its right.
  expect(mergeSpan(grid, "v5", "right")).toBeNull();
  // And an unknown video has nothing at all.
  expect(mergeSpan(grid, "nobody", "right")).toBeNull();
});

test("a merge down is the union of two cells of the same width", () => {
  const grid: GridStateJson = {
    rows: 3,
    cols: 3,
    cells: [
      { video_id: "a", row: 0, col: 0, rowspan: 1, colspan: 2 },
      { video_id: "b", row: 1, col: 0, rowspan: 2, colspan: 2 },
    ],
  };

  expect(mergeSpan(grid, "a", "down")).toEqual([3, 2]);
  expect(mergeSpan(grid, "b", "down")).toBeNull();
});

test("a merge refuses a neighbour that would not make a rectangle", () => {
  const uneven: GridStateJson = {
    rows: 3,
    cols: 3,
    cells: [
      { video_id: "a", row: 0, col: 0, rowspan: 2, colspan: 1 },
      // Only one row tall: a 2x1 merged with a 1x1 would be an L.
      { video_id: "b", row: 0, col: 1, rowspan: 1, colspan: 1 },
    ],
  };
  expect(mergeSpan(uneven, "a", "right")).toBeNull();

  const started: GridStateJson = {
    rows: 3,
    cols: 3,
    cells: [
      { video_id: "a", row: 0, col: 0, rowspan: 1, colspan: 1 },
      // Not beside it: there is a hole at (0, 1).
      { video_id: "b", row: 0, col: 2, rowspan: 1, colspan: 1 },
    ],
  };
  expect(mergeSpan(started, "a", "right")).toBeNull();
});

test("a merge past the grid's edge is refused", () => {
  const grid: GridStateJson = {
    rows: 2,
    cols: 2,
    cells: [
      { video_id: "a", row: 0, col: 0, rowspan: 1, colspan: 3 },
      { video_id: "b", row: 1, col: 0, rowspan: 1, colspan: 1 },
    ],
  };
  // The cell already runs past the columns it says it has; nothing to merge.
  expect(mergeSpan(grid, "a", "down")).toBeNull();
});

test("a cell is splittable only when it covers more than one place", () => {
  const grid = mergedGrid();
  expect(isSplittable(grid, "v1")).toBe(true);
  expect(isSplittable(grid, "v3")).toBe(false);
  expect(isSplittable(grid, "nobody")).toBe(false);
});

test("a step's spans are the grid's, in the order it tries them", () => {
  const grid = mergedGrid();

  // A 2x2 made bigger in a 3x3: 3x3 first, then the two one-way steps it would
  // otherwise try after it (upstream keeps a cell near square).
  expect(stepSpans(grid, "v1", "bigger")).toEqual([
    [3, 3],
    [2, 3],
    [3, 2],
  ]);
  // A 1x1 made bigger in a 3x3 tries 2x2, then the way with fewer cells first
  // (a column, since the cell is square), then a row.
  expect(stepSpans(grid, "v3", "bigger")).toEqual([
    [2, 2],
    [1, 2],
    [2, 1],
  ]);
  // Smaller than one place is one place, which is already there: no step.
  expect(stepSpans(grid, "v3", "smaller")).toEqual([]);
  // Wider only touches the columns.
  expect(stepSpans(grid, "v3", "wider")).toEqual([[1, 2]]);
  // A candidate span is not a promise: the last column's cell is offered a
  // 1x2, and the grid is what says whether one fits there (upstream's
  // `step_span` asks `set_span` on a copy; `stepped` clamps the span, not the
  // place, so the cell can move left to fit).
  expect(stepSpans(grid, "v5", "wider")).toEqual([[1, 2]]);
  // An unknown video has no span at all.
  expect(stepSpans(grid, "nobody", "bigger")).toEqual([]);
  // A null video (the active one, which this function cannot know) has none.
  expect(stepSpans(grid, null, "bigger")).toEqual([]);
});

test("a template holds one video per place, big cells counting once", () => {
  const onePlusFive: GridTemplateShape = { cols: 3, rows: 3, big: [[0, 0, 2, 2]] };
  const twoPlusEight: GridTemplateShape = {
    cols: 4,
    rows: 4,
    big: [
      [0, 0, 2, 2],
      [0, 2, 2, 2],
    ],
  };
  const four: GridTemplateShape = { cols: 2, rows: 2, big: [] };

  expect(templatePlaces(onePlusFive)).toBe(6);
  expect(templatePlaces(twoPlusEight)).toBe(10);
  expect(templatePlaces(four)).toBe(4);

  expect(templateSummary(onePlusFive)).toBe("3×3, 1 big (9 videos)");
  expect(templateSummary(four)).toBe("2×2");
});

test("a grid is a preset only when its size and its big cells match", () => {
  const preset = { cols: 3, rows: 2, big: [[0, 0, 2, 2]] as [number, number, number, number][] };
  expect(isPresetShape({ cols: 3, rows: 2, big: [[0, 0, 2, 2]] }, preset)).toBe(true);
  expect(isPresetShape({ cols: 3, rows: 3, big: [[0, 0, 2, 2]] }, preset)).toBe(false);
  expect(isPresetShape({ cols: 3, rows: 2, big: [] }, preset)).toBe(false);
  expect(isPresetShape(null, preset)).toBe(false);
});

test("a name the field accepts, and the reasons it refuses", () => {
  expect(validateTemplateName("  Mine  ", [])).toEqual({ ok: true, name: "Mine" });
  expect(validateTemplateName("   ", [])).toEqual({ ok: false, error: "Give the template a name." });
  expect(validateTemplateName("", [])).toEqual({ ok: false, error: "Give the template a name." });
  expect(validateTemplateName("a".repeat(MAX_TEMPLATE_NAME_LEN), [])).toEqual({
    ok: true,
    name: "a".repeat(MAX_TEMPLATE_NAME_LEN),
  });
  expect(validateTemplateName("a".repeat(MAX_TEMPLATE_NAME_LEN + 1), [])).toEqual({
    ok: false,
    error: `A name is at most ${MAX_TEMPLATE_NAME_LEN} characters.`,
  });
  expect(validateTemplateName("Mine", ["Mine"])).toEqual({
    ok: false,
    error: "There is a template “Mine” already.",
  });
  // A save may replace, so the controller asks instead of refusing.
  expect(validateTemplateName("Mine", ["Mine"], { allowTaken: true })).toEqual({
    ok: true,
    name: "Mine",
  });
});

test("a rename keeps the index and refuses a name another one has", () => {
  const templates: OwnTemplate[] = [
    { name: "A", cols: 2, rows: 2, big: [] },
    { name: "B", cols: 3, rows: 3, big: [[0, 0, 2, 2]] },
  ];

  const renamed = renameTemplate(templates, 1, "  Wide  ");
  expect(renamed.ok).toBe(true);
  if (!renamed.ok) return;
  expect(renamed.templates[1].name).toBe("Wide");
  expect(renamed.templates[1].cols).toBe(3);
  expect(renamed.templates[1].big).toEqual([[0, 0, 2, 2]]);
  expect(renamed.templates[0]).toEqual(templates[0]);

  expect(renameTemplate(templates, 1, "A")).toEqual({
    ok: false,
    error: "There is a template “A” already.",
  });
  expect(renameTemplate(templates, 1, " ")).toEqual({
    ok: false,
    error: "Give the template a name.",
  });
  expect(renameTemplate(templates, 5, "C")).toEqual({
    ok: false,
    error: "There is no such template.",
  });
  // Renaming to the name it already has is not a clash.
  const same = renameTemplate(templates, 0, "A");
  expect(same.ok).toBe(true);
});

test("the grid state is read the way the file writes it", () => {
  const grid = mergedGrid();

  expect(cellsOf(grid).length).toBe(5);
  expect(placedVideos(grid)).toEqual(["v1", "v2", "v3", "v4", "v5"]);
  expect(videoAt(grid, 0, 0)?.video_id).toBe("v1");
  expect(videoAt(grid, 1, 1)?.video_id).toBe("v1");
  expect(videoAt(grid, 0, 2)?.video_id).toBe("v2");
  expect(videoAt(grid, 1, 2)?.video_id).toBe("v2");
  expect(videoAt(grid, 2, 2)?.video_id).toBe("v5");

  // An empty cell is not a video.
  const withHole: GridStateJson = {
    rows: 2,
    cols: 2,
    cells: [
      { video_id: "", row: 0, col: 1, rowspan: 1, colspan: 1 },
      { video_id: "a", row: 1, col: 0, rowspan: 1, colspan: 1 },
    ],
  };
  expect(placedVideos(withHole)).toEqual(["a"]);
  expect(videoAt(withHole, 0, 0)).toBeNull();

  expect(gridSize({ ...previewLike(), grid_state: { rows: 0, cols: -2 } })).toEqual({
    rows: 1,
    cols: 1,
  });
});

/** A session-shaped stub, for `gridSize`. */
function previewLike() {
  return {
    grid_state: {},
    is_fixed: true,
    mode: "fixed",
    video_ids: [],
    flow_order: [],
    active_id: null,
    templates: [],
  };
}
