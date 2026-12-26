// The production port, over the real `player-core` engine (P3.1, issue #25).
//
// Pure headless `nsh test` can call the nshm module directly; under `--target`
// it belongs to the host process, so those calls skip themselves there (the
// same guard `gridModes.test.ts` uses).
//
// What each test proves:
//
// - Fit Shapes' step availability is the engine's real search, not a raw
//   increment: a step upstream refuses changes nothing and is reported
//   unavailable, and an applied step is what the `.gpls` file keeps;
// - switching mode during a drag cancels the drag (the tiles go back, no
//   session leaks, and a late drop lands nowhere) — the real Rust session,
//   not just the in-memory port.
import { expect, test } from "nsh/test";
import { FreeTilesEngine } from "player-core";

import { createBridgeFreeTilesPort } from "./freeTilesBridge";
import type { FreeTilesPort, FreeTilesSnapshot } from "./types";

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

function shapesLayout(port: FreeTilesPort): { handle: string; snapshot: FreeTilesSnapshot } {
  return port.create({
    mode: "auto_shapes",
    width: 1280,
    height: 720,
    ids: ["a", "b", "c"],
  });
}

test("a Fit Shapes step is the engine's search, and an unavailable one changes nothing", () => {
  if (!moduleReachable()) return;
  const port = createBridgeFreeTilesPort();
  const { handle } = shapesLayout(port);
  try {
    expect(port.sizeSteppable(handle, "c", 1)).toBe(true);
    expect(port.sizeSteppable(handle, "a", 1)).toBe(false);

    // A step upstream refuses is unavailable, and leaves the sizes and the
    // boxes exactly as they were.
    const before = port.snapshot(handle);
    port.apply(handle, { type: "stepCellSize", id: "a", way: 1 });
    const after = port.snapshot(handle);
    expect(after.sizes).toEqual(before.sizes);
    expect(after.boxes).toEqual(before.boxes);

    // A step it accepts writes the size the file keeps, and it is a query
    // first: nothing changed until the step was applied.
    port.apply(handle, { type: "stepCellSize", id: "c", way: 1 });
    expect(port.stateJson(handle).sizes).toEqual({ c: 1 });
  } finally {
    port.destroy(handle);
  }
});

test("a step outside Fit Shapes is unavailable in the real engine too", () => {
  if (!moduleReachable()) return;
  const port = createBridgeFreeTilesPort();
  const { handle } = port.create({
    mode: "free",
    width: 1280,
    height: 720,
    ids: ["a", "b"],
  });
  try {
    expect(port.sizeSteppable(handle, "a", 1)).toBe(false);
    port.apply(handle, { type: "stepCellSize", id: "a", way: 1 });
    // The engine writes the field only when it holds something (upstream
    // omits an empty `sizes`), so an empty answer is an absent one.
    expect(port.stateJson(handle).sizes ?? {}).toEqual({});
  } finally {
    port.destroy(handle);
  }
});

test("switching mode during a drag cancels it, and a late drop lands nowhere", () => {
  if (!moduleReachable()) return;
  const port = createBridgeFreeTilesPort();
  const { handle, snapshot } = port.create({
    mode: "free",
    width: 1280,
    height: 720,
    ids: ["a", "b", "c"],
  });
  try {
    const boxes = snapshot.boxes;
    const tile = snapshot.rects.find(([id]) => id === "a");
    if (tile === undefined) throw new Error("no tile a");
    const [left, top, right, bottom] = tile[1];
    const press: [number, number] = [(left + right) / 2, (top + bottom) / 2];

    const dragged = port.apply(handle, {
      type: "beginDrag",
      id: "a",
      handle: "MOVE",
      x: press[0],
      y: press[1],
    });
    expect(dragged.drag?.id).toBe("a");
    expect(port.activeDragCount()).toBe(1);
    port.apply(handle, { type: "updateDrag", x: press[0] + 80, y: press[1] + 40 });

    const switched = port.apply(handle, { type: "setMode", mode: "mosaic" });
    expect(switched.mode).toBe("mosaic");
    expect(switched.drag).toBe(null);
    expect(port.activeDragCount()).toBe(0);
    // The drag was rolled back: every tile is exactly where it started.
    expect(switched.boxes).toEqual(boxes);
    // And a drop with nothing under way is refused, never applied.
    expect(() => port.apply(handle, { type: "endDrag" })).toThrow();
    expect(port.snapshot(handle).boxes).toEqual(boxes);
  } finally {
    port.destroy(handle);
  }
});
