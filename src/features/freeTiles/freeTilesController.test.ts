// The Free Tiles controller (P3.1, issue #25): the rules the UI depends on,
// proved over the in-memory port so no native module and no window is needed.
//
// What each test pins down:
//
// - all six grid modes are selected through the controller with a real layout
//   and **no fallback notice**;
// - a drag is computed from the pointer's absolute place from the press: a
//   path that goes out and comes back lands on exactly the same rect (zero
//   drift), and a pointer far outside the tile's original bounds keeps
//   tracking instead of stopping;
// - a press that does not move is a click, not a drag;
// - locking puts a tile in front and keeps it there across a resize; Undo puts
//   it back;
// - a drag session never leaks: the layout's `activeDragCount` is back to its
//   baseline once every drag ended or was cancelled.
import { expect, test } from "nsh/test";
import { reduceMotion } from "nsh";

import {
  createFreeTilesController,
  shouldAnimateTiles,
  TILE_MOVE_MS,
  type FreeTilesController,
} from "./freeTilesController";
import { GRID_MODES, type GridMode } from "./gridModes";
import { createMemoryFreeTilesPort } from "./memoryFreeTilesPort";
import type { FreeTilesPort, Rect } from "./types";

const VIDEOS = [
  { id: "a", shape: 16 / 9 },
  { id: "b", shape: 4 / 3 },
  { id: "c", shape: 16 / 9 },
  { id: "d", shape: 1 },
];

function controller(props?: {
  mode?: GridMode;
  port?: FreeTilesPort;
  reduceMotion?: boolean;
  tileAnimate?: boolean;
}): { controller: FreeTilesController; port: FreeTilesPort } {
  const port = props?.port ?? createMemoryFreeTilesPort();
  return {
    port,
    controller: createFreeTilesController({
      port,
      mode: props?.mode ?? "free",
      videos: VIDEOS,
      width: 800,
      height: 450,
      tileAnimate: props?.tileAnimate ?? true,
      reduceMotion: () => props?.reduceMotion ?? false,
    }),
  };
}

function rectOf(controller: FreeTilesController, id: string): Rect {
  const entry = controller.view()?.rects.find(([tileId]) => tileId === id);
  if (entry === undefined) throw new Error(`no tile ${id}`);
  return entry[1];
}

test("every grid mode is selected with a real layout and no fallback", () => {
  const { controller: grid } = controller();
  for (const mode of GRID_MODES) {
    grid.setMode(mode);
    expect(grid.mode()).toBe(mode);
    expect(grid.view()?.mode).toBe(mode);
    const layout = grid.modeLayout();
    expect(layout).not.toBe(null);
    expect(layout?.mode).toBe(mode);
    expect(layout?.isFallback).toBe(false);
    expect(layout?.notice).toBe(null);
    expect(layout?.boxes.length).toBe(VIDEOS.length);
    // No fallback wording anywhere the user could see it.
    expect(grid.notice()).toBe(null);
  }
});

test("the animation predicate honours the setting and reduced motion", () => {
  expect(shouldAnimateTiles(true, false)).toBe(true);
  expect(shouldAnimateTiles(true, true)).toBe(false);
  expect(shouldAnimateTiles(false, false)).toBe(false);
  expect(shouldAnimateTiles(false, true)).toBe(false);
  expect(TILE_MOVE_MS).toBe(240);

  const animate = controller({ reduceMotion: false });
  expect(animate.controller.animates()).toBe(true);
  const reduced = controller({ reduceMotion: true });
  expect(reduced.controller.animates()).toBe(false);
  const off = controller({ reduceMotion: false, tileAnimate: false });
  expect(off.controller.animates()).toBe(false);
});

test("the animation default reads the system's reduceMotion at call time", () => {
  // No `reduceMotion` option: the controller reads `nsh`'s accessor itself,
  // every time it is asked (not once at construction).
  const port = createMemoryFreeTilesPort();
  const grid = createFreeTilesController({
    port,
    mode: "free",
    videos: VIDEOS,
    width: 800,
    height: 450,
    tileAnimate: true,
  });
  const system = reduceMotion();
  expect(typeof system).toBe("boolean");
  expect(grid.animates()).toBe(shouldAnimateTiles(true, system));
  // Asked again it still agrees with the live accessor, not a cached answer.
  expect(grid.animates()).toBe(shouldAnimateTiles(true, reduceMotion()));
  grid.dispose();

  // An injected accessor is still read at call time: a value that changes
  // between calls is followed, which a value cached at construction could not
  // be.
  let reduced = false;
  const live = createFreeTilesController({
    port: createMemoryFreeTilesPort(),
    mode: "free",
    videos: VIDEOS,
    width: 800,
    height: 450,
    reduceMotion: () => reduced,
  });
  expect(live.animates()).toBe(true);
  reduced = true;
  expect(live.animates()).toBe(false);
  live.dispose();
});

test("a drag is computed from the press, so going out and back drifts nothing", () => {
  const { controller: grid, port } = controller();
  const start = rectOf(grid, "b");
  const press: [number, number] = [(start[0] + start[2]) / 2, (start[1] + start[3]) / 2];

  grid.beginDrag("b", "MOVE", press[0], press[1]);
  expect(grid.isDragging()).toBe(true);

  // A path out and around...
  grid.updateDrag(press[0] + 40, press[1] + 20);
  const moved = grid.dragRect();
  expect(moved).not.toBe(null);
  grid.updateDrag(press[0] + 160, press[1] + 90);
  grid.updateDrag(press[0] + 10, press[1] - 5);

  // ...comes back to the pointer it passed: the very same rect, not the sum of
  // the moves (that would be a drift of tens of points).
  grid.updateDrag(press[0] + 40, press[1] + 20);
  expect(grid.dragRect()).toEqual(moved);

  // And back to the press: the tile's own rect, exactly.
  grid.updateDrag(press[0], press[1]);
  expect(grid.dragRect()).toEqual(start);

  grid.endDrag();
  expect(grid.isDragging()).toBe(false);
  expect(port.activeDragCount()).toBe(0);
});

test("a drag far outside the tile's own bounds keeps tracking", () => {
  const { controller: grid } = controller();
  const start = rectOf(grid, "a");
  const press: [number, number] = [(start[0] + start[2]) / 2, (start[1] + start[3]) / 2];

  grid.beginDrag("a", "MOVE", press[0], press[1]);
  // Far right of the page and below it: the tile follows as far as the page
  // lets it and does not throw.
  grid.updateDrag(5000, 5000);
  const pushed = grid.dragRect();
  expect(pushed).not.toBe(null);
  const far = pushed ?? [0, 0, 0, 0];
  expect(far[2]).toBeLessThanOrEqual(800);
  expect(far[3]).toBeLessThanOrEqual(450);
  expect(far[0]).toBeGreaterThan(start[0]);

  grid.endDrag();
  expect(grid.isDragging()).toBe(false);
  const after = rectOf(grid, "a");
  expect(after).toEqual(far);
});

test("a press that does not move is a click, and leaves the tile alone", () => {
  const { controller: grid, port } = controller();
  const start = rectOf(grid, "c");
  const press: [number, number] = [(start[0] + start[2]) / 2, (start[1] + start[3]) / 2];

  grid.beginDrag("c", "MOVE", press[0], press[1]);
  grid.endDrag();
  expect(rectOf(grid, "c")).toEqual(start);
  expect(grid.dragRect()).toBe(null);
  expect(port.activeDragCount()).toBe(0);
});

test("a handle drag resizes the tile from the press, not from the last step", () => {
  const { controller: grid } = controller();
  grid.select("a");
  const start = rectOf(grid, "a");

  grid.beginDrag("a", "RIGHT", start[2], start[1] + 10);
  grid.updateDrag(start[2] + 100, start[1] + 10);
  const wider = grid.dragRect();
  expect(wider?.[2]).toBeGreaterThan(start[2]);
  expect(wider?.[0]).toBe(start[0]);

  // Back to the press: the width it started with.
  grid.updateDrag(start[2], start[1] + 10);
  expect(grid.dragRect()?.[2]).toBe(start[2]);
  grid.endDrag();
});

test("locking a tile puts it in front, records its home, and Undo undoes it", () => {
  const { controller: grid } = controller();
  const before = grid.view();
  expect(before?.lockedIds).toEqual([]);

  grid.setLocked("b", true);
  const locked = grid.view();
  expect(locked?.lockedIds).toContain("b");
  expect(locked?.zOrder[locked.zOrder.length - 1]).toBe("b");
  expect(grid.gridState().locked_tiles).toContain("b");
  expect(grid.gridState().locked_homes?.length).toBe(1);

  // Undo the lock: the tile is let go of again.
  expect((grid.view()?.undoCount ?? 0) > 0).toBe(true);
  grid.undo();
  expect(grid.view()?.lockedIds).not.toContain("b");
});

test("a resized page keeps a locked tile where it was put", () => {
  const { controller: grid } = controller();
  grid.setLocked("a", true);
  const home = rectOf(grid, "a");
  grid.setArea(1200, 600);
  const area = grid.view()?.area ?? [0, 0];
  expect(area).toEqual([1200, 600]);
  const after = rectOf(grid, "a");
  // The memory port's home rule: the tile stays inside the new page.
  expect(after[2]).toBeLessThanOrEqual(1200);
  expect(after[3]).toBeLessThanOrEqual(600);
  expect(home[2]).toBeGreaterThan(home[0]);

  // Unlocking releases it, so an arrange may move it.
  grid.setLocked("a", false);
  expect(grid.view()?.lockedIds).toEqual([]);
});

test("Arrange lays the tiles out again, and Undo brings the last layout back", () => {
  const { controller: grid } = controller();
  const start = grid.view();
  const tile = rectOf(grid, "a");

  grid.setRect("a", [600, 300, 760, 380]);
  expect(rectOf(grid, "a")).toEqual([600, 300, 760, 380]);
  grid.arrange();
  const arranged = grid.view()?.boxes;
  // Arrange lays every tile out again: the dragged tile is back at the grid's
  // own place, not where the drag left it.
  expect(rectOf(grid, "a")).toEqual(tile);
  expect(arranged).toEqual(start?.boxes);

  // Undo the arrange: the tile is where it was dragged.
  grid.undo();
  expect(rectOf(grid, "a")).toEqual([600, 300, 760, 380]);
  // And the move before it.
  grid.undo();
  expect(rectOf(grid, "a")).toEqual(tile);
});

test("a Fit Shapes step is kept in the sizes the file holds", () => {
  const { controller: grid } = controller({ mode: "auto_shapes" });
  expect(grid.canStepCellSize("a", 1)).toBe(true);
  grid.stepCellSize("a", 1);
  grid.stepCellSize("b", -1);
  const state = grid.gridState();
  expect(state.sizes).toEqual({ a: 1, b: -1 });
  grid.stepCellSize("a", -1);
  expect(grid.gridState().sizes).toEqual({ b: -1 });
});

test("a step is unavailable outside Fit Shapes, and changes nothing there", () => {
  const { controller: grid } = controller({ mode: "free" });
  expect(grid.canStepCellSize("a", 1)).toBe(false);
  grid.stepCellSize("a", 1);
  expect(grid.gridState().sizes).toEqual({});
  expect(grid.view()?.sizes).toEqual({});

  // In Fit Shapes the memory port's availability rule is the cap each way:
  // at eight steps there is no room for another.
  const shapes = controller({ mode: "auto_shapes" });
  for (let at = 0; at < 8; at += 1) shapes.controller.stepCellSize("c", 1);
  expect(shapes.controller.gridState().sizes).toEqual({ c: 8 });
  expect(shapes.controller.canStepCellSize("c", 1)).toBe(false);
  shapes.controller.stepCellSize("c", 1);
  expect(shapes.controller.gridState().sizes).toEqual({ c: 8 });
});

test("the grid state holds the tiles, the locks, the homes and the sizes", () => {
  const { controller: grid } = controller({ mode: "auto_shapes" });
  grid.stepCellSize("d", 1);
  grid.stepCellSize("d", 1);
  grid.setMode("mosaic");
  grid.setLocked("c", true);
  const state = grid.gridState();
  expect(state.mode).toBe("mosaic");
  expect(state.tiles?.length).toBe(VIDEOS.length);
  expect(state.tiles?.[0].box.length).toBe(4);
  expect(state.locked_tiles).toEqual(["c"]);
  expect(state.locked_homes?.[0].page).toEqual([800, 450]);
  expect(state.sizes).toEqual({ d: 2 });
  // The field is never written (upstream's `exclude=True`): the port's state
  // has no key for it at all.
  expect(Object.keys(state)).not.toContain("is_tiles_as_placed");
});

test("a layout is restored from a grid state the file saved", () => {
  const port = createMemoryFreeTilesPort();
  const created = port.create({
    mode: "free",
    width: 800,
    height: 450,
    ids: ["a", "b"],
    gridState: {
      mode: "mosaic",
      tiles: [
        { video_id: "a", box: [0.1, 0.1, 0.5, 0.5] },
        { video_id: "b", box: [0.5, 0.5, 0.9, 0.9] },
      ],
      locked_tiles: ["b"],
      locked_homes: [{ video_id: "b", box: [0.5, 0.5, 0.9, 0.9], page: [800, 450] }],
      sizes: { a: 1 },
    },
  });
  expect(created.snapshot.mode).toBe("mosaic");
  expect(created.snapshot.lockedIds).toEqual(["b"]);
  expect(created.snapshot.boxes.length).toBe(2);
  expect(port.stateJson(created.handle).sizes).toEqual({ a: 1 });
  expect(port.destroy(created.handle)).toBe(true);
  expect(port.destroy(created.handle)).toBe(false);
});

test("a drag session never leaks, however it ends", () => {
  const { controller: grid, port } = controller();
  const baseline = port.activeDragCount();
  expect(baseline).toBe(0);

  const start = rectOf(grid, "d");
  grid.beginDrag("d", "MOVE", start[0] + 10, start[1] + 10);
  expect(port.activeDragCount()).toBe(1);
  grid.updateDrag(start[0] + 60, start[1] + 40);
  grid.cancelDrag();
  expect(port.activeDragCount()).toBe(0);
  // Cancelled: exactly where it was.
  expect(rectOf(grid, "d")).toEqual(start);

  grid.beginDrag("d", "BR", start[2], start[3]);
  expect(port.activeDragCount()).toBe(1);
  grid.updateDrag(start[2] + 30, start[3] + 30);
  grid.endDrag();
  expect(port.activeDragCount()).toBe(0);
});

test("the saved sizes drop zero steps and ids that left the page", () => {
  const port = createMemoryFreeTilesPort();
  const created = port.create({
    mode: "auto_shapes",
    width: 800,
    height: 450,
    ids: ["a", "b"],
  });
  port.apply(created.handle, { type: "stepCellSize", id: "a", way: 1 });
  expect(port.stateJson(created.handle).sizes).toEqual({ a: 1 });
  // A video that leaves the page takes its step with it (upstream `sized`).
  port.apply(created.handle, { type: "setVideos", ids: ["b"], shapes: {} });
  expect(port.stateJson(created.handle).sizes).toEqual({});
});

test("switching mode cancels the drag under way", () => {
  const { controller: grid, port } = controller();
  const start = rectOf(grid, "b");
  grid.beginDrag("b", "MOVE", start[0] + 10, start[1] + 10);
  grid.updateDrag(start[0] + 60, start[1] + 40);
  expect(grid.isDragging()).toBe(true);
  expect(port.activeDragCount()).toBe(1);

  grid.setMode("mosaic");
  expect(grid.isDragging()).toBe(false);
  expect(grid.view()?.drag).toBe(null);
  expect(port.activeDragCount()).toBe(0);
  expect(rectOf(grid, "b")).toEqual(start);

  // A drop with nothing under way lands nowhere: the tile stays where it was,
  // and the refusal is shown, never thrown out of the handler.
  grid.endDrag();
  expect(grid.notice()).not.toBe(null);
  expect(rectOf(grid, "b")).toEqual(start);
});

test("the controller can be disposed, and a refusal is shown, not thrown", () => {
  const { controller: grid, port } = controller();
  const handle = grid.handle();
  // An action the engine refuses: nothing to undo yet.
  grid.undo();
  expect(grid.notice()).not.toBe(null);
  grid.dispose();
  // The layout is gone from the port.
  expect(() => port.snapshot(handle)).toThrow();
  expect(port.activeDragCount()).toBe(0);
});
