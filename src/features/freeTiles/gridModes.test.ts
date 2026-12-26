// The six grid modes (P3.1, issue #25): their labels, their order, the Grid
// Mode menu's items, and the proof that every mode computes a real layout with
// no fallback.
//
// The labels and the order are upstream's (`grid_modes()` in
// `gridplayer/params/settings_fields/choices.py`); the layouts come from
// `player-core`'s `FreeTilesEngine.modesLayout`, which behind pure headless
// `nsh test` is callable from the test file (under `--target` it belongs to the
// host process, so those few calls skip themselves there).
import { expect, test } from "nsh/test";
import { FreeTilesEngine } from "player-core";

import {
  buildGridModeMenuItems,
  GRID_MODE_LABELS,
  GRID_MODES,
  gridModeItems,
  gridModeLabel,
  isGridMode,
  isTiledMode,
  TILE_OVERLAP_LABELS,
  TILE_SNAP_LABELS,
  TILE_SNAPS,
  type GridMode,
} from "./gridModes";

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/** Whether the native module is callable here (pure headless only). */
function moduleReachable(): boolean {
  try {
    FreeTilesEngine.count();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

test("the six modes are upstream's, in upstream's order and with its labels", () => {
  expect(GRID_MODES).toEqual([
    "auto_rows",
    "auto_cols",
    "auto_shapes",
    "fixed",
    "free",
    "mosaic",
  ]);
  expect(GRID_MODES.length).toBe(6);
  expect(GRID_MODE_LABELS).toEqual({
    auto_rows: "Auto (Rows First)",
    auto_cols: "Auto (Columns First)",
    auto_shapes: "Auto (Fit Shapes)",
    fixed: "Fixed Grid",
    free: "Free Tiles",
    mosaic: "Mosaic",
  });
  expect(gridModeLabel("mosaic")).toBe("Mosaic");
  expect(isTiledMode("free")).toBe(true);
  expect(isTiledMode("mosaic")).toBe(true);
  expect(isTiledMode("auto_shapes")).toBe(false);
  expect(isTiledMode("fixed")).toBe(false);
});

test("the Snap To and Tile Overlap lists use upstream's labels", () => {
  expect(TILE_SNAPS.length).toBe(7);
  expect(TILE_SNAP_LABELS).toEqual({
    tile_edges: "Tile edges",
    tile_middles: "Tile middles",
    window_edges: "Window edges",
    window_middle: "Window middle",
    old_place: "Old place",
    video_shape: "Video shape",
    equal_gaps: "Equal gaps",
  });
  expect(TILE_OVERLAP_LABELS).toEqual({ off: "Off", on: "On", push: "Push Aside" });
});

test("the Grid Mode menu carries all six, with the active one ticked", () => {
  const chosen: GridMode[] = [];
  const items = buildGridModeMenuItems("mosaic", (mode) => chosen.push(mode));

  expect(items.length).toBe(6);
  const labels = items.map((item) => ("label" in item ? item.label : null));
  expect(labels).toEqual([
    "Auto (Rows First)",
    "Auto (Columns First)",
    "Auto (Fit Shapes)",
    "Fixed Grid",
    "Free Tiles",
    "Mosaic",
  ]);
  const checked = items
    .filter((item) => "checked" in item && item.checked === true)
    .map((item) => ("label" in item ? item.label : null));
  expect(checked).toEqual(["Mosaic"]);

  // Choosing each item calls back with that mode: the menu drives the grid.
  for (const item of items) {
    if ("onSelect" in item && item.onSelect !== undefined) item.onSelect();
  }
  expect(chosen).toEqual([
    "auto_rows",
    "auto_cols",
    "auto_shapes",
    "fixed",
    "free",
    "mosaic",
  ]);
});

test("the select's items are the same six, with the same labels", () => {
  const items = gridModeItems();
  expect(items.length).toBe(6);
  expect(items.map((item) => item.value)).toEqual([...GRID_MODES]);
  expect(items.map((item) => item.title)).toEqual(GRID_MODES.map(gridModeLabel));
});

test("the mode guard accepts exactly the six modes", () => {
  for (const mode of GRID_MODES) expect(isGridMode(mode)).toBe(true);
  expect(isGridMode("bogus")).toBe(false);
  expect(isGridMode("Auto (Rows First)")).toBe(false);
  expect(isGridMode(null)).toBe(false);
  expect(isGridMode(undefined)).toBe(false);
  expect(isGridMode(123)).toBe(false);
  expect(isGridMode({ mode: "free" })).toBe(false);
});

test("every mode computes a real layout: no fallback, no notice", () => {
  if (!moduleReachable()) return;

  const ids = ["a", "b", "c", "d"];
  const shapes = { a: 16 / 9, b: 4 / 3, c: 16 / 9, d: 1 };
  for (const mode of GRID_MODES) {
    const layout = JSON.parse(
      FreeTilesEngine.modesLayout(
        JSON.stringify({ mode, ids, shapes, width: 1280, height: 720, rows: 3, cols: 3 }),
      ),
    ) as {
      ok: boolean;
      value: { mode: string; boxes: [string, number[]][]; isFallback: boolean; notice: unknown };
    };
    expect(layout.ok).toBe(true);
    expect(layout.value.mode).toBe(mode);
    expect(layout.value.isFallback).toBe(false);
    expect(layout.value.notice).toBe(null);
    expect(layout.value.boxes.length).toBe(ids.length);
    for (const [id, box] of layout.value.boxes) {
      expect(ids).toContain(id);
      expect(box.length).toBe(4);
      expect(box[2]).toBeGreaterThan(box[0]);
      expect(box[3]).toBeGreaterThan(box[1]);
    }
  }
});

test("an unknown mode reads as Free Tiles rather than breaking the grid", () => {
  if (!moduleReachable()) return;
  // A corrupt setting must not take the grid down: the engine reads an
  // unknown mode as Free Tiles (a real layout), never as a fallback notice.
  const answer = JSON.parse(
    FreeTilesEngine.modesLayout(
      JSON.stringify({ mode: "spiral", ids: ["a"], width: 1280, height: 720 }),
    ),
  ) as { ok: boolean; value: { mode: string; isFallback: boolean } };
  expect(answer.ok).toBe(true);
  expect(answer.value.mode).toBe("free");
  expect(answer.value.isFallback).toBe(false);
});
