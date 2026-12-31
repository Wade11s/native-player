// The grid layout's tests (P1.4, issue #10): the drag controller's pure state
// machine, and the real `GridSurface` over the real Rust `GridEngine` in the
// grid test app.
//
// Cross-mode by design: the pure controller tests run anywhere, and the UI
// tests open `GridTestApp.tsx` (the **app** calls the native module, never the
// test file), so the same expectations hold under pure headless `nsh test` and
// under `nsh test --target macos --headless`. The few steps NSH supports only
// headless (`dragAndHold`, holding Shift) skip themselves on a target after
// checking the runner's own error, exactly as `App.stubs.test.tsx` does.
import { type App, expect, open, test } from "nsh/test";
import {
  DRAG_START_DISTANCE,
  cancel,
  hoverFor,
  idleDragState,
  move,
  press,
  release,
  resolvedReplace,
  zoneAt,
  type DragHit,
  type DragOptions,
  type DropModifiers,
} from "./dragController";
import { GridEngine } from "player-core";

const OPTIONS: DragOptions = {
  gridMode: "auto_rows",
  dropAction: "insert",
  isSingleMode: false,
};

const NO_KEYS: DropModifiers = {
  control: false,
  alt: false,
  shift: false,
  platform: false,
  altGraph: false,
};

const SHIFT: DropModifiers = { ...NO_KEYS, shift: true };

function hit(slotKey: string, videoId: string | null, x = 50, y = 25): DragHit {
  return {
    slotKey,
    videoId,
    row: 0,
    col: 0,
    local: { x, y },
    rect: { x: 0, y: 0, w: 100, h: 50 },
    width: 100,
    height: 50,
  };
}

// --- the pure drag controller ---------------------------------------------

test("a press becomes a drag only past the upstream threshold", () => {
  let state = press(
    idleDragState(),
    { point: { x: 50, y: 50 }, slotKey: "a", videoId: "a", fromHandle: true },
    OPTIONS,
  );
  expect(state.phase).toBe("pressed");

  // A 9 pt move (Manhattan) is still a press: a click stays a click.
  state = move(state, { x: 54, y: 55 }, hit("b", "b"), OPTIONS, NO_KEYS);
  expect(state.phase).toBe("pressed");
  expect(state.hover).toBe(null);

  // 10 pt is the threshold (Qt's `startDragDistance`, upstream's rule).
  state = move(state, { x: 55, y: 55 }, hit("b", "b"), OPTIONS, NO_KEYS);
  expect(DRAG_START_DISTANCE).toBe(10);
  expect(state.phase).toBe("dragging");
  expect(state.hover?.slotKey).toBe("b");
});

test("a drop on a cell's middle swaps, and Shift inverts the drop action", () => {
  const pressed = press(
    idleDragState(),
    { point: { x: 10, y: 10 }, slotKey: "a", videoId: "a", fromHandle: true },
    OPTIONS,
  );
  const dragging = move(pressed, { x: 60, y: 10 }, hit("b", "b"), OPTIONS, NO_KEYS);
  const dropped = release(dragging, NO_KEYS, OPTIONS);
  expect(dropped.commit).toEqual({
    srcId: "a",
    dstId: "b",
    row: null,
    col: null,
    zone: "center",
    isReplace: false,
  });
  expect(dropped.state.phase).toBe("idle");

  // Shift is the upstream default drop switch: Insert becomes Replace.
  const replaced = release(dragging, SHIFT, OPTIONS);
  expect(replaced.commit?.isReplace).toBe(true);

  // With the playlist's action set to replace, Shift goes back to inserting.
  const replaceOptions: DragOptions = { ...OPTIONS, dropAction: "replace" };
  expect(resolvedReplace("center", NO_KEYS, "replace")).toBe(true);
  expect(resolvedReplace("center", SHIFT, "replace")).toBe(false);
});

test("a drop on an empty preallocated place keeps its exact position", () => {
  const pressed = press(
    idleDragState(),
    { point: { x: 10, y: 10 }, slotKey: "a", videoId: "a", fromHandle: true },
    OPTIONS,
  );
  const empty = hit("slot-1-2", null);
  const dragging = move(pressed, { x: 60, y: 10 }, empty, OPTIONS, NO_KEYS);
  const dropped = release(dragging, NO_KEYS, OPTIONS);
  expect(dropped.commit).toEqual({
    srcId: "a",
    dstId: null,
    row: 0,
    col: 0,
    zone: "center",
    isReplace: false,
  });
});

test("a release that never became a drag commits nothing", () => {
  const pressed = press(
    idleDragState(),
    { point: { x: 10, y: 10 }, slotKey: "a", videoId: "a", fromHandle: true },
    OPTIONS,
  );
  const moved = move(pressed, { x: 14, y: 12 }, hit("b", "b"), OPTIONS, NO_KEYS);
  expect(release(moved, NO_KEYS, OPTIONS).commit).toBe(null);
  expect(cancel().phase).toBe("idle");

  // A drop outside every cell (nothing under the pointer) commits nothing:
  // it is a cancel, never a guess at a nearest edge.
  const wandered = move(pressed, { x: 60, y: 10 }, null, OPTIONS, NO_KEYS);
  expect(wandered.phase).toBe("dragging");
  expect(wandered.hover).toBe(null);
  expect(release(wandered, NO_KEYS, OPTIONS).commit).toBe(null);
});

test("single mode takes no tile drags", () => {
  const single: DragOptions = { ...OPTIONS, isSingleMode: true };
  const state = press(
    idleDragState(),
    { point: { x: 10, y: 10 }, slotKey: "a", videoId: "a", fromHandle: true },
    single,
  );
  expect(state.phase).toBe("idle");
});

test("the zone rule splits Auto modes in thirds and Fixed grids at a quarter", () => {
  expect(zoneAt(10, 25, 300, 100, "auto_rows")).toBe("before");
  expect(zoneAt(150, 50, 300, 100, "auto_rows")).toBe("center");
  expect(zoneAt(290, 50, 300, 100, "auto_rows")).toBe("after");
  // Columns First goes down the height.
  expect(zoneAt(10, 10, 300, 100, "auto_cols")).toBe("before");
  expect(zoneAt(10, 50, 300, 100, "auto_cols")).toBe("center");
  // A Fixed grid has a middle square and four bands.
  expect(zoneAt(50, 50, 100, 100, "fixed")).toBe("center");
  expect(zoneAt(5, 50, 100, 100, "fixed")).toBe("before");
  expect(zoneAt(95, 50, 100, 100, "fixed")).toBe("after");
  expect(zoneAt(50, 5, 100, 100, "fixed")).toBe("above");
  expect(zoneAt(50, 95, 100, 100, "fixed")).toBe("below");
  // A tile dropped on in Free Tiles takes it wherever.
  expect(zoneAt(1, 1, 100, 100, "free")).toBe("center");
  // Rust's `zone_at` has no zone for a block with no size or a point outside
  // it, and neither does this port: the same `"none"` `GridEngine.zoneAt`
  // answers, so `hoverFor` never invents a drop.
  expect(zoneAt(0, 0, 0, 100, "auto_rows")).toBe("none");
  expect(zoneAt(0, 0, 100, 0, "auto_rows")).toBe("none");
  expect(zoneAt(0, 0, -100, -100, "fixed")).toBe("none");
  expect(zoneAt(-1, 10, 300, 100, "auto_rows")).toBe("none");
  expect(zoneAt(10, 101, 300, 100, "auto_rows")).toBe("none");
  expect(hoverFor({ ...hit("b", "b"), width: 0, height: 0 }, "a", OPTIONS, NO_KEYS)).toBe(null);
});

test("the hover indicator names the drop, as the overlay draws it", () => {
  const options: DragOptions = { ...OPTIONS, gridMode: "fixed" };
  expect(hoverFor(hit("b", "b"), "a", options, NO_KEYS)?.indicator).toBe("swap");
  expect(hoverFor(hit("slot-1-1", null), "a", OPTIONS, NO_KEYS)?.indicator).toBe("dot");
  expect(hoverFor(hit("b", "b"), "a", OPTIONS, SHIFT)?.indicator).toBe("replace");
  // Dropping a video on itself is no drop at all.
  expect(hoverFor(hit("a", "a"), "a", OPTIONS, NO_KEYS)?.indicator).toBe("none");
  expect(hoverFor(hit("b", "b"), "a", OPTIONS, NO_KEYS)?.preview).toEqual({
    x: 0,
    y: 0,
    w: 100,
    h: 50,
  });
});

/** Whether native module members are reachable from the test file, i.e.
 * whether this is a pure headless run (the `PlaylistCodec.test.tsx` trick). */
const TARGET_ONLY_ERROR = "is not available in the test file under --target";

function headlessModuleAccess(): boolean {
  try {
    GridEngine.defaults();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

test("the TypeScript zone rule and the Rust one agree", () => {
  if (!headlessModuleAccess()) return;
  const modes = ["auto_rows", "auto_cols", "fixed", "free"];
  // The blocks the table samples: a normal one, and the degenerate sizes and
  // outside points the rule has to answer identically (both say `"none"`).
  const blocks: [number, number, number, number][] = [
    // width, height, first x, first y
    [300, 100, 0, 0],
    [300, 100, -10, -10],
    [0, 100, 0, 0],
    [100, 0, 0, 0],
    [-100, -100, 0, 0],
  ];
  for (const mode of modes) {
    for (const [width, height, startX, startY] of blocks) {
      const endX = startX + Math.max(0, width);
      const endY = startY + Math.max(0, height);
      for (let x = startX; x <= endX + 10; x += 30) {
        for (let y = startY; y <= endY + 10; y += 25) {
          const rust = GridEngine.zoneAt(x, y, width, height, mode);
          expect(`${mode} ${width}x${height} ${x} ${y} ${rust}`).toBe(
            `${mode} ${width}x${height} ${x} ${y} ${zoneAt(x, y, width, height, mode)}`,
          );
        }
      }
    }
  }
});

// --- the real surface over the real engine --------------------------------

/** Opens the grid test app and waits for its first snapshot. */
async function openGrid(): Promise<App> {
  const app = await open("./GridTestApp.tsx", {
    platform: "macos",
    width: 1280,
    height: 800,
  });
  await app.waitFor("id:grid-status");
  return app;
}

function status(app: App): string {
  return app.texts().find((text) => text.startsWith("mode=")) ?? "";
}

function cells(app: App): string {
  return (
    app.texts().find((text) => text.includes("@") && text.includes(",")) ?? ""
  );
}

function savedState(app: App): string {
  return app.texts().find((text) => text.startsWith("state:")) ?? "";
}

test("the grid starts in Auto Rows First with the videos in the snapshot", async () => {
  const app = await openGrid();
  try {
    const line = status(app);
    expect(line).toContain("mode=auto_rows");
    expect(line).toContain("resolved=auto_rows");
    expect(line).toContain("lineSize=2");
    expect(line).toContain("cells=4");
    expect(line).toContain("placeholders=0");
    expect(line).toContain("order=abcd");

    // Every video's cell is drawn at its Rust rectangle, and they tile the
    // surface exactly: two columns, two rows of a 1280 x 720-ish area.
    const a = app.layout("id:cell-a");
    const b = app.layout("id:cell-b");
    const c = app.layout("id:cell-c");
    expect(a).not.toBe(null);
    expect(b).not.toBe(null);
    expect(c).not.toBe(null);
    if (a && b && c) {
      expect(a.y).toBe(b.y);
      expect(b.x > a.x).toBe(true);
      expect(c.y > a.y).toBe(true);
      expect(c.x).toBe(a.x);
    }
  } finally {
    app.dispose();
  }
});

test("the mode buttons switch the layout and keep the cells stable", async () => {
  const app = await openGrid();
  try {
    await app.press("id:mode-cols");
    await app.waitFor("text:/lineSize=2 isColumns=true/");
    expect(status(app)).toContain("resolved=auto_cols");

    await app.press("id:mode-fixed");
    await app.waitFor("text:/mode=fixed/");
    expect(status(app)).toContain("cells=4");

    // A 2x2 grid of four videos fills every place; showing all cells then
    // shows no extra one until the grid grows or a video goes.
    await app.press("id:fixed-2x2");
    await app.press("id:preallocate");
    await app.waitFor("text:/placeholders=0/");

    // Six videos in a 2x2 fixed grid: two do not fit, are kept, and a notice
    // says so instead of losing them (the four places still draw).
    await app.press("id:six");
    await app.waitFor("id:notice-fixed_grid_overflow");
    expect(status(app)).toContain("cells=4");
    expect(app.texts().join("\n")).toContain("2 video(s) do not fit this fixed grid");
  } finally {
    app.dispose();
  }
});

test("an unsupported mode opens as a grid with a visible notice", async () => {
  const app = await openGrid();
  try {
    await app.press("id:mode-mosaic");
    await app.waitFor("id:notice-unsupported_mode");
    expect(app.texts().join("\n")).toContain(
      "Layout mode 'mosaic' opens as grid in this version",
    );
    expect(status(app)).toContain("mode=mosaic");
    expect(status(app)).toContain("resolved=auto_cols");
    expect(status(app)).toContain("cells=4");
  } finally {
    app.dispose();
  }
});

test("the size buttons step the line size and go back to Auto", async () => {
  const app = await openGrid();
  try {
    expect(status(app)).toContain("lineSize=2");
    await app.press("id:size-up");
    await app.waitFor("text:/lineSize=3/");
    await app.press("id:size-up");
    await app.waitFor("text:/lineSize=4/");
    await app.press("id:size-down");
    await app.press("id:size-down");
    await app.waitFor("text:/lineSize=2/");
    await app.press("id:size-down");
    await app.waitFor("text:/lineSize=1/");
    await app.press("id:size-down");
    // At one, another step is Auto again, which picks the square grid.
    await app.waitFor("text:/lineSize=2/");
  } finally {
    app.dispose();
  }
});

test("dragging a divider moves the line and persists the weights", async () => {
  const app = await openGrid();
  try {
    // The two dividers cross at the surface's middle, which is where a drag on
    // either one starts; move the row line away first so the column line's
    // middle is its own.
    await app.press("id:row-weights");
    await app.waitFor("text:/colRight=0.5000/");
    const before = status(app);
    const start = Number(/divider0=(-?\d+)/.exec(before)?.[1] ?? "-1");
    expect(start > 0).toBe(true);

    // The divider's own hit target is 8 pt thick: drag from its middle.
    await app.drag("id:divider-col-divider-0", { x: 60, y: 0 });
    await app.waitFor("text:/drag:idle/");
    const after = status(app);
    const moved = Number(/divider0=(-?\d+)/.exec(after)?.[1] ?? "-1");
    expect(moved > start).toBe(true);

    // The moved weights are in the saved grid state (they round-trip to .gpls).
    const state = savedState(app);
    expect(state).toContain("col_weights");
    expect(state).toContain("mode");
  } finally {
    app.dispose();
  }
});

test("a double click enters single mode and leaving restores the layout", async () => {
  const app = await openGrid();
  try {
    await app.press("id:strip-swap");
    const before = status(app);
    const cellsBefore = cells(app);

    // A double click (two presses within 500 ms) shows the video big.
    await app.press("id:cell-a");
    await app.press("id:cell-a");
    await app.waitFor("text:/single=true/");
    expect(status(app)).toContain("singleVideo=a");
    expect(status(app)).toContain("strip=3");
    expect(app.shows("id:divider-strip-divider")).toBe(true);

    // A double click on one of the strip's videos shows that one big...
    await app.press("id:cell-b");
    await app.press("id:cell-b");
    await app.waitFor("text:/singleVideo=b/");
    expect(status(app)).toContain("single=true");
    expect(status(app)).toContain("strip=3");

    // ...and a double click on the big video leaves Single Mode...
    await app.press("id:cell-b");
    await app.press("id:cell-b");
    await app.waitFor("text:/single=false/");
    // ...and the layout is exactly what it was.
    expect(status(app)).toBe(before);
    expect(cells(app)).toBe(cellsBefore);
  } finally {
    app.dispose();
  }
});

test("Escape cancels a tile drag with the layout unchanged (headless only)", async () => {
  if (!headlessModuleAccess()) {
    // `dragAndHold` is headless (and Linux); the native target has no way to
    // hold a drag, and the overlay's Escape is NSH's own drag cancel there.
    return;
  }
  const app = await openGrid();
  try {
    const before = cells(app);
    await app.dragAndHold("id:cell-a", { x: 80, y: 20 });
    await app.waitFor("text:/drag:dragging/");
    await app.keyboard.press("escape");
    await app.waitFor("text:/drag:idle/");
    await app.drop();
    expect(cells(app)).toBe(before);
    expect(status(app)).toContain("order=abcd");
  } finally {
    app.dispose();
  }
});

test("a divider drag cancelled by Escape keeps its weights (headless only)", async () => {
  if (!headlessModuleAccess()) return;
  const app = await openGrid();
  try {
    // Move the row line off the crossing so the column line's middle is its
    // own, then hold a drag on it and press Escape.
    await app.press("id:row-weights");
    await app.waitFor("text:/colRight=0.5000/");
    const before = status(app);
    await app.dragAndHold("id:divider-col-divider-0", { x: 80, y: 0 });
    // The line followed the pointer: its saved weights are not the start ones.
    await app.waitFor("text:/colRight/");
    expect(status(app)).not.toBe(before);
    await app.keyboard.press("escape");
    await app.drop();
    await app.waitFor("text:/drag:idle/");
    expect(status(app)).toBe(before);
  } finally {
    app.dispose();
  }
});

test("a tile dropped on another swaps, and Replace replaces", async () => {
  const app = await openGrid();
  try {
    // The default internal drop action is Insert, and a drop on a cell's
    // middle swaps (upstream `_drop_internal`, DropZone.CENTER).
    await app.press("id:drop-insert");
    await app.drag("id:cell-a", "id:cell-b");
    await app.waitFor("text:/order=bacd/");

    // With `drop_action_internal` set to Replace, the same drop replaces: the
    // dropped video takes the target's cell and the target's video leaves the
    // grid (upstream's `ids[dst] = src`).
    await app.press("id:drop-replace");
    await app.drag("id:cell-c", "id:cell-b");
    await app.waitFor("text:/cells=3/");
    expect(status(app)).toContain("order=");
  } finally {
    app.dispose();
  }
});

test("the grid renders dark in both appearances from the video-bg token", async () => {
  const app = await openGrid();
  try {
    const surface = app.viewStyle("id:grid-surface");
    expect(surface).not.toBe(null);
    // `video-bg` is near-black in both appearances (DESIGN.md), and the
    // app-scoped theme toggle is what flips the tokens: the macOS appearance
    // is never touched. The button offers the other scheme, so the test waits
    // for whichever word it did not show.
    const before = surface?.backgroundColor ?? "";
    expect(/^#[0-9a-f]{6}/i.test(before)).toBe(true);
    expect(Number.parseInt(before.slice(1, 3), 16) < 90).toBe(true);
    const offered = app.texts().includes("Light") ? "Light" : "Dark";
    const next = offered === "Light" ? "Dark" : "Light";
    expect(app.shows(`text:${offered}`)).toBe(true);
    await app.press("id:grid-theme");
    await app.waitFor(`text:${next}`);
    const after = app.viewStyle("id:grid-surface")?.backgroundColor ?? "";
    expect(Number.parseInt(after.slice(1, 3), 16) < 90).toBe(true);
  } finally {
    app.dispose();
  }
});

test("curated off-screen screenshots (native target only)", async () => {
  if (headlessModuleAccess()) {
    // Headless draws no native window: the screenshots come from the
    // off-screen native host, which is what the PR evidence asks for.
    return;
  }
  const app = await openGrid();
  try {
    await app.waitFor("id:grid-status");

    /** Put the app in `scheme` through its own toggle, never the OS. */
    const useScheme = async (scheme: "light" | "dark") => {
      const offersLight = app.texts().includes("Light");
      if (offersLight !== (scheme === "dark")) {
        await app.press("id:grid-theme");
        await app.waitFor(offersLight ? "text:Dark" : "text:Light");
      }
    };

    // A Fixed grid with a merged cell (a .gpls file can carry spans; P1.4
    // renders them, the span editor is Phase 3.2).
    await useScheme("dark");
    await app.press("id:merged");
    await app.waitFor("text:/mode=fixed/");
    expect(status(app)).toContain("cells=2");
    // `.nsh/` is gitignored: the curated, 1200 px copies are committed under
    // `docs/screenshots/p1.4/` (see `docs/DEVELOPMENT.md`).
    await app.screenshot(".nsh/p1.4-grid-fixed-merged-dark.png");

    // The same grid showing every cell: the empty place is a labelled slot.
    await app.press("id:preallocate");
    await app.waitFor("id:placeholder-slot-1-1");
    await app.screenshot(".nsh/p1.4-grid-placeholders-dark.png");

    // Single Mode with the strip on the right, in light.
    await app.press("id:preallocate");
    await app.press("id:strip-swap");
    await app.press("id:cell-a");
    await app.press("id:cell-a");
    await app.waitFor("text:/single=true/");
    await useScheme("light");
    await app.screenshot(".nsh/p1.4-grid-single-mode-strip-light.png");
  } finally {
    app.dispose();
  }
});
