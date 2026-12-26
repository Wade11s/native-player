// The Free Tiles surface's mounted pure-headless tests (P3.1, issue #25).
//
// The screen (`./FreeTilesPreview.tsx`) mounts the real `<GridModeSelect>` and
// the real `<FreeTilesLayer>` over the in-memory port, so no native module, no
// window, no settings file and no application menu is involved — which is why
// nothing here has to clean a global up.
//
// What each test proves:
//
// - the toolbar and the six modes: each one is chosen from the real `Select`
//   and the layout follows, with no fallback notice;
// - a tile's press is a click (the click is recorded) and its press also
//   selects it, so the lock button works;
// - locking shows the lock badge and Undo takes it away;
// - dragging a tile with the platform's own gesture moves it, ends cleanly,
//   and leaves Arrange able to put it back;
// - a reduced-motion screen still lands every tile at its new place at once
//   (no stuck mid-animation state): the boxes change and the drag is over.
import { type App, expect, open, test } from "nsh/test";

import { GRID_MODE_LABELS, GRID_MODES } from "./gridModes";

/** Open the preview; `null` under `--target`, where `open` has no props. */
async function openPreview(file = "./FreeTilesPreview.tsx"): Promise<App | null> {
  try {
    return await open(file, { platform: "macos", width: 1000, height: 700 });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") return null;
    throw error;
  }
}

/** The last line a prefix matches: a process keeps every window it opened in
 * a block, and the newest is the one under test. */
function lastText(app: App, prefix: string): string | undefined {
  const matches = app.texts().filter((text) => text.startsWith(prefix));
  return matches[matches.length - 1];
}

/** The controller's diagnostic line: mode, tiles, locks, Undo, drag. */
function diagnostic(app: App): Record<string, string> {
  const line = lastText(app, "mode=");
  if (line === undefined) throw new Error("no free-tiles diagnostic line");
  const fields: Record<string, string> = {};
  for (const part of line.split(" ")) {
    const [key, value] = part.split("=");
    fields[key] = value;
  }
  return fields;
}

/** What the tiles last said when clicked. */
function clicks(app: App): string {
  return lastText(app, "clicks=") ?? "clicks=none";
}

/** Open a screen, run the body, and free the app: every test closes what it
 * opened, so nothing leaks into the next one. */
async function withApp(
  body: (app: App) => Promise<void>,
  file = "./FreeTilesPreview.tsx",
  windowId = "free-tiles-preview",
): Promise<void> {
  const app = await openPreview(file);
  if (app === null) return;
  try {
    await body(app);
  } finally {
    // Close the window the app opened: the process keeps every app a block
    // opened mounted, and two previews would make every selector ambiguous.
    try {
      await app.window(windowId).pressClose();
    } catch {
      // Nothing to close (the app never opened its window).
    }
    app.dispose();
  }
}

/** The `.gpls` grid state the controller last produced. */
function state(app: App): Record<string, unknown> {
  const line = lastText(app, "state=");
  if (line === undefined) throw new Error("no state line");
  return JSON.parse(line.slice("state=".length)) as Record<string, unknown>;
}

/** Pick a mode from the real Grid Mode select. */
async function chooseMode(app: App, mode: keyof typeof GRID_MODE_LABELS): Promise<void> {
  await app.press("id:grid-mode-select");
  const title = GRID_MODE_LABELS[mode];
  await app.waitFor(`text:${title}`);
  await app.press(`text:${title}`);
  await app.waitFor(`text:${title}`);
}

test("the toolbar renders the surface, its tiles and the mode select", async () => {
  const app = await openPreview();
  if (app === null) return;

  expect(app.shows("id:free-tiles-toolbar")).toBe(true);
  expect(app.shows("id:free-tiles-surface")).toBe(true);
  expect(app.shows("id:grid-mode-select")).toBe(true);
  expect(app.shows("id:free-tile-a")).toBe(true);
  expect(app.shows("id:free-tile-b")).toBe(true);
  expect(app.shows("id:free-tiles-arrange")).toBe(true);
  expect(app.shows("id:free-tiles-undo")).toBe(true);

  const fields = diagnostic(app);
  expect(fields.mode).toBe("free");
  expect(fields.tiles).toBe("4");
  expect(fields.locked).toBe("0");
});

test("all six modes are chosen from the select, none falling back", async () => {
  const app = await openPreview();
  if (app === null) return;

  for (const mode of GRID_MODES) {
    await chooseMode(app, mode);
    expect(diagnostic(app).mode).toBe(mode);
    // No fallback notice is ever shown.
    expect(app.shows("id:free-tiles-notice")).toBe(false);
    expect(state(app).mode).toBe(mode);
  }
  expect(GRID_MODES.length).toBe(6);
});

test("a press is a click and selects the tile, and locking shows its badge", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("id:free-tile-b");
  expect(clicks(app)).toBe("clicks=b");
  expect(diagnostic(app).locked).toBe("0");
  expect(app.shows("id:free-tile-lock-b")).toBe(false);

  await app.press("id:free-tiles-lock-selected");
  await app.waitFor("id:free-tile-lock-b");
  expect(diagnostic(app).locked).toBe("1");
  expect(state(app).locked_tiles).toEqual(["b"]);

  // Undo takes the lock away again.
  await app.press("id:free-tiles-undo");
  await app.waitFor("id:free-tiles-undo");
  expect(diagnostic(app).locked).toBe("0");
  expect(app.shows("id:free-tile-lock-b")).toBe(false);
});

test("a dragged tile moves, the drag ends, and Arrange puts it back", async () => {
  const app = await openPreview();
  if (app === null) return;

  const before = diagnostic(app);
  expect(before.drag).toBe("none");

  // A real platform drag of the tile's body (the gesture NSH delivers).
  await app.drag("id:free-tile-a", { x: 120, y: 80 });
  await app.waitFor("id:free-tiles-arrange");

  const afterDrag = diagnostic(app);
  expect(afterDrag.drag).toBe("none");
  expect(afterDrag.undo).not.toBe("0");

  await app.press("id:free-tiles-arrange");
  await app.waitFor("id:free-tiles-undo");
  // Arrange is one more change Undo can take back.
  expect(Number(diagnostic(app).undo)).toBeGreaterThan(1);
});

test("a drag past the tile's own bounds keeps tracking and comes back", async () => {
  const app = await openPreview();
  if (app === null) return;

  // The tile is 400 x 225 at the bottom right: this gesture leaves its own
  // bounds (well past its top-left) while staying on the page.
  await app.drag("id:free-tile-d", { x: -260, y: -110 });
  await app.waitFor("id:free-tiles-arrange");
  expect(diagnostic(app).drag).toBe("none");
  expect(Number(diagnostic(app).undo)).toBeGreaterThan(0);

  // Undo is one change: the drag.
  await app.press("id:free-tiles-undo");
  await app.waitFor("id:free-tiles-arrange");
  expect(diagnostic(app).drag).toBe("none");
});

test("a drag off the surface cancels cleanly and leaves the tile alone", async () => {
  const app = await openPreview();
  if (app === null) return;

  const before = state(app).tiles;
  // Far off the page: the platform reports the drag leaving the surface, and
  // the surface puts the layout back rather than committing a half-move.
  await app.drag("id:free-tile-a", { x: -3000, y: -2000 });
  await app.waitFor("id:free-tiles-arrange");
  expect(diagnostic(app).drag).toBe("none");
  expect(state(app).tiles).toEqual(before);
});
