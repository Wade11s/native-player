// Unit tests for the canvas's native file-drop controller (issue #85, ADR 0033).
//
// Pure logic only — no `open`, no native module, no libmpv: the payload
// decoding, the cell hit-test, the overlay's state machine and the human
// outcome sentence are plain functions plus one signal.

import { expect, test } from "nsh/test";

import { toLocalPath } from "./PlaybackBridge";
import {
  DROP_LEAVE_GRACE_MS,
  cellIdAtCanvasPoint,
  createCanvasDropController,
  extractLocalPaths,
  fallbackDropPlan,
  findDroppedPlaylistPath,
  flipDropAction,
  isDropSwitchModifierHeld,
  resolveDropAction,
  summarizeDropPlan,
  type CanvasDropDeps,
} from "./canvasDrop";

const STREAMING_NOTICE =
  "Streaming URLs are not supported in this version — local video files only.";

/** A `controller.view().grid` shaped object: two cells side by side. */
function twoCellGrid() {
  return {
    width: 800,
    height: 450,
    cells: [
      { videoId: "c1", rect: { x: 0, y: 0, w: 400, h: 450 }, zIndex: 0 },
      { videoId: "c2", rect: { x: 400, y: 0, w: 400, h: 450 }, zIndex: 0 },
    ],
  };
}

interface Recorded {
  intents: string[];
  notices: string[];
  playlistOpens: string[];
  drops: { paths: string[]; targetCellId: string | null; dropAction: "insert" | "replace" }[];
  plans: unknown[];
}

/** The controller's dependencies with every call recorded. */
function makeDeps(overrides: Partial<CanvasDropDeps> = {}): {
  deps: CanvasDropDeps;
  calls: Recorded;
} {
  const calls: Recorded = { intents: [], notices: [], playlistOpens: [], drops: [], plans: [] };
  const deps: CanvasDropDeps = {
    getDropAction: () => "insert",
    getActiveCellId: () => null,
    getGrid: () => twoCellGrid(),
    getCanvasOrigin: () => ({ x: 0, y: 0 }),
    hasCell: (cellId) => cellId === "c1" || cellId === "c2",
    dropPaths: async (paths, options) => {
      calls.drops.push({ paths, ...options });
      return { placements: paths.map((uri) => ({ uri })), notices: [], skipped: [] };
    },
    applyPlan: (plan) => {
      calls.plans.push(plan);
    },
    openPlaylist: (path) => {
      calls.playlistOpens.push(path);
    },
    notify: (text) => {
      calls.notices.push(text);
    },
    onIntent: (intent) => {
      calls.intents.push(intent);
    },
    ...overrides,
  };
  return { deps, calls };
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test("resolveDropAction reads the stored setting, defaulting to insert", () => {
  expect(resolveDropAction("replace")).toBe("replace");
  expect(resolveDropAction("insert")).toBe("insert");
  expect(resolveDropAction(undefined)).toBe("insert");
  expect(resolveDropAction(null)).toBe("insert");
  expect(resolveDropAction("Replace")).toBe("insert");
  expect(resolveDropAction(42)).toBe("insert");
});

test("extractLocalPaths decodes file: URLs and drops web links", () => {
  // The canvas's own URI rule: what a `.gpls` entry or an intake placement sees.
  expect(toLocalPath("file:///tmp/a%20b.mp4")).toBe("/tmp/a b.mp4");
  expect(toLocalPath("/tmp/c.mp4")).toBe("/tmp/c.mp4");
  expect(toLocalPath("https://example.com/a.mp4")).toBeNull();

  expect(
    extractLocalPaths([
      "file:///tmp/a%20b.mp4",
      "/tmp/c.mp4",
      "file:///tmp/hash%23tag.mkv",
      "https://example.com/stream.m3u8",
      "http://example.com/x.mp4",
    ]),
  ).toEqual(["/tmp/a b.mp4", "/tmp/c.mp4", "/tmp/hash#tag.mkv"]);

  // Recorded leniency: a `file://host/...` URL and a bare `file:` are not
  // rejected here — they decode to paths the Rust planner then stats (and
  // skips when they are not there), which is the same rule the canvas applies
  // to every other URI. Never a web link, though.
  expect(toLocalPath("file://nas/share/clip.mp4")).toBe("/nas/share/clip.mp4");
  expect(extractLocalPaths(["file://nas/share/clip.mp4", "file:///tmp/ok.mp4"])).toEqual([
    "/nas/share/clip.mp4",
    "/tmp/ok.mp4",
  ]);
  expect(extractLocalPaths([])).toEqual([]);
});

test("findDroppedPlaylistPath takes the first .gpls path, whatever its case", () => {
  expect(findDroppedPlaylistPath(["/tmp/a.mp4", "/tmp/list.gpls"])).toBe("/tmp/list.gpls");
  expect(findDroppedPlaylistPath(["/tmp/LIST.GPLS", "/tmp/other.gpls"])).toBe("/tmp/LIST.GPLS");
  expect(findDroppedPlaylistPath(["/tmp/a.mp4", "/tmp/a.gpls.bak"])).toBeNull();
  expect(findDroppedPlaylistPath([])).toBeNull();
});

test("cellIdAtCanvasPoint answers the canvas cell under a point", () => {
  const grid = twoCellGrid();
  // Inside each cell: the ids are the canvas's own (`c1`, `c2`), the same the
  // stage matches against `cellId` (so a replace drop names a real cell).
  expect(cellIdAtCanvasPoint(grid, 10, 10)).toBe("c1");
  expect(cellIdAtCanvasPoint(grid, 399, 449)).toBe("c1");
  expect(cellIdAtCanvasPoint(grid, 400, 10)).toBe("c2");
  expect(cellIdAtCanvasPoint(grid, 799, 449)).toBe("c2");
  // Half-open bounds: the shared edge belongs to the right cell only.
  expect(cellIdAtCanvasPoint(grid, 399.99, 10)).toBe("c1");
  // Outside the grid, empty and malformed grids, an empty slot.
  expect(cellIdAtCanvasPoint(grid, 800, 10)).toBeNull();
  expect(cellIdAtCanvasPoint(grid, 10, 450)).toBeNull();
  expect(cellIdAtCanvasPoint(grid, -1, 10)).toBeNull();
  expect(cellIdAtCanvasPoint(null, 10, 10)).toBeNull();
  expect(cellIdAtCanvasPoint({ cells: [] }, 10, 10)).toBeNull();
  expect(cellIdAtCanvasPoint({ cells: "nope" }, 10, 10)).toBeNull();
  expect(cellIdAtCanvasPoint({ cells: [{ videoId: null, rect: { x: 0, y: 0, w: 10, h: 10 } }] }, 5, 5))
    .toBeNull();
  expect(cellIdAtCanvasPoint({ cells: [{ videoId: "c9", rect: { x: 0, y: 0 } }] }, 5, 5)).toBeNull();

  // Overlapping cells (Single Mode's big video over the strip): topmost wins.
  const overlapping = {
    cells: [
      { videoId: "strip", rect: { x: 0, y: 0, w: 400, h: 450 }, zIndex: 0 },
      { videoId: "big", rect: { x: 0, y: 0, w: 400, h: 450 }, zIndex: 10 },
    ],
  };
  expect(cellIdAtCanvasPoint(overlapping, 10, 10)).toBe("big");
});

test("summarizeDropPlan writes one deterministic human sentence", () => {
  expect(summarizeDropPlan(null)).toBe("Drop: cancelled");
  expect(summarizeDropPlan(undefined)).toBe("Drop: cancelled");
  expect(summarizeDropPlan({ placements: [] })).toBe("Drop: nothing to add");
  expect(summarizeDropPlan({ placements: [{ uri: "/tmp/a.mp4" }] })).toBe("Drop: added 1 item");
  expect(
    summarizeDropPlan({ placements: [{ uri: "/a.mp4" }, { uri: "/b.mp4" }], notices: [] }),
  ).toBe("Drop: added 2 items");
  // A streaming link beside real files still places the files, and says why.
  expect(
    summarizeDropPlan({
      placements: [{ uri: "/a.mp4" }],
      notices: [{ severity: "warning", code: "streaming-unsupported", message: STREAMING_NOTICE }],
    }),
  ).toBe(`Drop: added 1 item (${STREAMING_NOTICE})`);
  // Nothing local: the Rust streaming sentence is the whole answer.
  expect(
    summarizeDropPlan({
      placements: [],
      notices: [{ severity: "warning", code: "streaming-unsupported", message: STREAMING_NOTICE }],
    }),
  ).toBe(`Drop: nothing added — ${STREAMING_NOTICE}`);
});

test("fallbackDropPlan places local paths and refuses a named cell for insert", () => {
  const inserted = fallbackDropPlan(["/tmp/a.mp4", "/tmp/b.mp4", "https://example.com/x.mp4"], {
    targetCellId: null,
    dropAction: "insert",
  }) as { placements: { uri: string; cell_id: string | null; title: string }[] };
  expect(inserted.placements.map((item) => item.uri)).toEqual(["/tmp/a.mp4", "/tmp/b.mp4"]);
  expect(inserted.placements[0].cell_id).toBeNull();
  expect(inserted.placements[0].title).toBe("a.mp4");

  const replaced = fallbackDropPlan(["/tmp/a.mp4"], {
    targetCellId: "c2",
    dropAction: "replace",
  }) as { placements: { cell_id: string | null; replaces_target: boolean }[] };
  expect(replaced.placements[0].cell_id).toBe("c2");
  expect(replaced.placements[0].replaces_target).toBe(true);
});

test("a drag over the canvas lights the overlay, and its leave clears it after the grace", async () => {
  const { deps } = makeDeps({ getDropAction: () => "replace" });
  const drop = createCanvasDropController(deps);

  // Idle at first.
  expect(drop.view().active).toBe(false);

  drop.handleDragEnter({
    uris: ["file:///tmp/a.mp4", "file:///tmp/b.mp4"],
    links: ["https://example.com/live.m3u8"],
  });
  expect(drop.view()).toEqual({ active: true, count: 3, dropAction: "replace", kind: "add" });

  // A dragged playlist announces the playlist, not "add".
  drop.handleDragEnter({ uris: ["file:///tmp/LIST.gpls"], links: [] });
  expect(drop.view()).toEqual({ active: true, count: 1, dropAction: "replace", kind: "playlist" });

  // A drag offering nothing usable shows no overlay at all (`ftp://` is a
  // scheme `toLocalPath` refuses; a scheme without `//`, like `mailto:`, is a
  // path by that rule and is left to the planner to skip as not found).
  drop.handleDragEnter({ uris: ["ftp://example.com/a.mp4"], links: [] });
  expect(drop.view().active).toBe(false);

  // Leave → still visible inside the grace, gone after it.
  drop.handleDragEnter({ uris: ["file:///tmp/a.mp4"], links: [] });
  drop.handleDragLeave();
  expect(drop.view().active).toBe(true);
  // Enter right after Leave: no flicker, the timer is dropped.
  drop.handleDragEnter({ uris: ["file:///tmp/a.mp4"], links: [] });
  await localPause(DROP_LEAVE_GRACE_MS + 60);
  expect(drop.view().active).toBe(true);

  // A leave that really stands clears the overlay.
  drop.handleDragLeave();
  await localPause(DROP_LEAVE_GRACE_MS + 60);
  expect(drop.view()).toEqual({ active: false, count: 0, dropAction: "insert", kind: "add" });
  drop.dispose();
});

test("a drop hides the overlay synchronously, then applies the plan it was given", async () => {
  let release: (plan: unknown) => void = () => {};
  const pending = new Promise<unknown>((resolve) => {
    release = resolve;
  });
  const { deps, calls } = makeDeps({
    dropPaths: (paths, options) => {
      calls.drops.push({ paths, ...options });
      return pending;
    },
  });
  const drop = createCanvasDropController(deps);

  drop.handleDragEnter({ uris: ["file:///tmp/a.mp4"], links: [] });
  expect(drop.view().active).toBe(true);

  const done = drop.handleDrop({ uris: ["file:///tmp/a.mp4"], links: [] });
  // Before the plan resolves: no overlay, and the trailing FileDragLeave a
  // platform sends after a drop changes nothing.
  expect(drop.view().active).toBe(false);
  drop.handleDragLeave();
  expect(drop.view().active).toBe(false);

  release({ placements: [{ uri: "/tmp/a.mp4" }], notices: [], skipped: [] });
  expect(await done).toBe("Drop: added 1 item");
  expect(calls.drops).toEqual([
    { paths: ["/tmp/a.mp4"], targetCellId: null, dropAction: "insert" },
  ]);
  expect(calls.plans).toHaveLength(1);
  expect(calls.notices).toEqual(["Drop: added 1 item"]);
  expect(calls.intents).toEqual(["canvas:drop"]);
  drop.dispose();
});

test("a dropped playlist opens as a playlist and is not also added to cells", async () => {
  const { deps, calls } = makeDeps();
  const drop = createCanvasDropController(deps);

  const summary = await drop.handleDrop({
    uris: ["file:///tmp/a.mp4", "file:///tmp/List.gpls"],
    links: [],
  });
  expect(summary).toBe("playlist:/tmp/List.gpls");
  expect(calls.playlistOpens).toEqual(["/tmp/List.gpls"]);
  // Upstream `_drop_files` returns after opening the playlist.
  expect(calls.drops).toEqual([]);
  expect(calls.plans).toEqual([]);
  drop.dispose();
});

test("a drop with files and a web link plans both; the intake refuses the link", async () => {
  // The fake planner answers the way the Rust one does: the link is refused
  // with the `streaming-unsupported` notice, the two local files are placed.
  const { deps, calls } = makeDeps({
    dropPaths: async (paths, options) => {
      calls.drops.push({ paths, ...options });
      const local = paths.filter((path) => !path.startsWith("https://"));
      return {
        placements: local.map((uri) => ({ uri })),
        notices: paths.length === local.length
          ? []
          : [{ severity: "warning", code: "streaming-unsupported", message: STREAMING_NOTICE }],
        skipped: [],
      };
    },
  });
  const drop = createCanvasDropController(deps);

  const summary = await drop.handleDrop({
    uris: ["file:///tmp/one.mp4", "file:///tmp/two.mp4"],
    links: ["https://example.com/video.mp4"],
  });
  expect(summary).toBe(`Drop: added 2 items (${STREAMING_NOTICE})`);
  expect(calls.plans).toHaveLength(1);
  expect(calls.drops).toEqual([
    {
      paths: ["/tmp/one.mp4", "/tmp/two.mp4", "https://example.com/video.mp4"],
      targetCellId: null,
      dropAction: "insert",
    },
  ]);
  drop.dispose();
});

test("a drop with no inputs says so instead of planning nothing", async () => {
  const { deps, calls } = makeDeps();
  const drop = createCanvasDropController(deps);

  expect(await drop.handleDrop({ uris: [], links: [] })).toBe("empty");
  expect(calls.notices).toEqual(["Drop: no local files or folders to add"]);
  expect(calls.drops).toEqual([]);
  drop.dispose();
});

test("an insert drop never names a cell; a replace drop names the one under the point", async () => {
  const inserted = makeDeps();
  const insertDrop = createCanvasDropController(inserted.deps);
  await insertDrop.handleDrop({
    uris: ["file:///tmp/a.mp4"],
    links: [],
    pagePosition: { x: 410, y: 20 },
  });
  // Insert adds cells: the planner keeps a single placement's target cell, and
  // the canvas replaces any named cell in place, so naming one would overwrite.
  expect(inserted.calls.drops[0].targetCellId).toBeNull();
  insertDrop.dispose();

  const replaced = makeDeps({ getDropAction: () => "replace" });
  const replaceDrop = createCanvasDropController(replaced.deps);
  await replaceDrop.handleDrop({
    uris: ["file:///tmp/a.mp4"],
    links: [],
    pagePosition: { x: 410, y: 20 },
  });
  // The point lands in `c2`; the wrapper's origin is subtracted first.
  expect(replaced.calls.drops[0].targetCellId).toBe("c2");
  expect(replaced.calls.drops[0].dropAction).toBe("replace");
  replaceDrop.dispose();

  // A point below every cell (the canvas is empty there): the active cell is
  // the target, so a replace on empty canvas still replaces something.
  const empty2 = makeDeps({ getDropAction: () => "replace", getActiveCellId: () => "c1" });
  const emptyDrop = createCanvasDropController(empty2.deps);
  await emptyDrop.handleDrop({ uris: ["file:///tmp/a.mp4"], links: [], pagePosition: { x: 795, y: 500 } });
  expect(empty2.calls.drops[0].targetCellId).toBe("c1");
  emptyDrop.dispose();

  const offset = makeDeps({
    getDropAction: () => "replace",
    getActiveCellId: () => null,
    getCanvasOrigin: () => ({ x: 100, y: 0 }),
  });
  const offsetDrop = createCanvasDropController(offset.deps);
  // 410 in the window, 100 of wrapper origin: 310 inside `c1`. Without the
  // subtraction the same point would have named `c2`.
  await offsetDrop.handleDrop({ uris: ["file:///tmp/a.mp4"], links: [], pagePosition: { x: 410, y: 20 } });
  expect(offset.calls.drops[0].targetCellId).toBe("c1");
  offsetDrop.dispose();
});

test("a failing intake is caught and reported, leaving the overlay idle", async () => {
  const { deps, calls } = makeDeps({
    dropPaths: () => Promise.reject(new Error("planner exploded")),
  });
  const drop = createCanvasDropController(deps);

  drop.handleDragEnter({ uris: ["file:///tmp/a.mp4"], links: [] });
  const summary = await drop.handleDrop({ uris: ["file:///tmp/a.mp4"], links: [] });
  expect(summary).toBe("Drop failed: Error: planner exploded");
  expect(calls.notices).toEqual(["Drop failed: Error: planner exploded"]);
  expect(calls.plans).toEqual([]);
  expect(drop.view().active).toBe(false);
  drop.dispose();
});

test("after dispose nothing changes state and no timer survives", async () => {
  const { deps, calls } = makeDeps();
  const drop = createCanvasDropController(deps);

  drop.handleDragEnter({ uris: ["file:///tmp/a.mp4"], links: [] });
  drop.handleDragLeave();
  drop.dispose();
  expect(drop.view().active).toBe(false);

  // A late enter does nothing, and the pending leave timer cannot revive or
  // clear anything after the grace period.
  drop.handleDragEnter({ uris: ["file:///tmp/b.mp4"], links: [] });
  expect(drop.view().active).toBe(false);
  await localPause(DROP_LEAVE_GRACE_MS + 60);
  expect(drop.view().active).toBe(false);

  expect(await drop.handleDrop({ uris: ["file:///tmp/a.mp4"], links: [] })).toBe("disposed");
  expect(calls.drops).toEqual([]);
  expect(calls.notices).toEqual([]);
});

test("flipDropAction and isDropSwitchModifierHeld match configured hold keys", () => {
  expect(flipDropAction("insert")).toBe("replace");
  expect(flipDropAction("replace")).toBe("insert");

  expect(isDropSwitchModifierHeld(["Hold Shift"], { shift: true })).toBe(true);
  expect(isDropSwitchModifierHeld(["Hold Shift"], { alt: true })).toBe(false);
  expect(isDropSwitchModifierHeld(["Hold Alt"], { alt: true })).toBe(true);
  expect(isDropSwitchModifierHeld(["Hold Ctrl"], { platform: true })).toBe(true);
  expect(isDropSwitchModifierHeld(["Hold Ctrl"], { control: true })).toBe(false);
  expect(isDropSwitchModifierHeld(["Hold Ctrl"], { shift: true })).toBe(false);
  expect(isDropSwitchModifierHeld([], { shift: true })).toBe(false);
  expect(isDropSwitchModifierHeld(["Hold Shift"], undefined)).toBe(false);
});

test("handleDragOver and handleDrop flip dropAction when the switch modifier is held", async () => {
  const { deps, calls } = makeDeps({
    getDropAction: () => "insert",
    isDropSwitchHeld: (modifiers) => isDropSwitchModifierHeld(["Hold Shift"], modifiers),
  });
  const drop = createCanvasDropController(deps);

  // Ignored while inactive.
  drop.handleDragOver({ modifiers: { shift: true } });
  expect(drop.view().active).toBe(false);

  drop.handleDragEnter({ uris: ["file:///tmp/a.mp4"], links: [] });
  expect(drop.view().dropAction).toBe("insert");

  // Pending leave timer is cancelled by drag-over, and modifier flips preview.
  drop.handleDragLeave();
  drop.handleDragOver({ modifiers: { shift: true } });
  expect(drop.view().dropAction).toBe("replace");
  await localPause(DROP_LEAVE_GRACE_MS + 30);
  expect(drop.view().active).toBe(true);

  drop.handleDragOver({ modifiers: { shift: false } });
  expect(drop.view().dropAction).toBe("insert");

  // Dropping with Shift held flips insert -> replace and targets the hit cell.
  await drop.handleDrop({
    uris: ["file:///tmp/a.mp4"],
    links: [],
    pagePosition: { x: 450, y: 20 },
    modifiers: { shift: true },
  });
  expect(calls.drops[0]).toEqual({
    paths: ["/tmp/a.mp4"],
    targetCellId: "c2",
    dropAction: "replace",
  });
  drop.dispose();

  // Base action "replace" flipped to "insert" drops targetCellId.
  const replaceBase = makeDeps({
    getDropAction: () => "replace",
    isDropSwitchHeld: (modifiers) => isDropSwitchModifierHeld(["Hold Alt"], modifiers),
  });
  const drop2 = createCanvasDropController(replaceBase.deps);
  await drop2.handleDrop({
    uris: ["file:///tmp/b.mp4"],
    links: [],
    pagePosition: { x: 100, y: 20 },
    modifiers: { alt: true },
  });
  expect(replaceBase.calls.drops[0]).toEqual({
    paths: ["/tmp/b.mp4"],
    targetCellId: null,
    dropAction: "insert",
  });
  drop2.dispose();
});
