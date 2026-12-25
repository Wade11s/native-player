// P0.4 cross-mode tests (issue #5): they run green under BOTH plain headless
// `nsh test` and the off-screen native host
// `nsh test --target macos --headless` (no `modules` stand-ins here).
//
// What each test proves is written in its name and, where a step is
// headless-only by NSH's own documentation (`app.wheel`, aux-button presses),
// the test says so and records the target's documented rejection instead of
// pretending it ran. Every finding is collected in
// `docs/spike/p0.4-input-and-overlay.md`.
import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";
import { extractDroppedLocalPaths } from "./dropPaths";
import { applyPinchZoom, MAX_PICTURE_ZOOM } from "./zoom";

const ENTRY = "./SpikeApp.tsx";

async function openSpike(): Promise<App> {
  return open(ENTRY, { platform: "macos", width: 1280, height: 800 });
}

/** The same screen on a manual clock: single/double-click timing is proven
 * with `app.clock.runFor`, never with a real sleep. */
async function openSpikeWithClock(): Promise<App> {
  return open(ENTRY, {
    platform: "macos",
    width: 1280,
    height: 800,
    clock: { time: new Date("2026-01-01T09:00:00Z") },
  });
}

type Stats = Record<string, string | number | boolean>;

/** The diagnostic line `"<id>|{...json}"` for one cell. */
function statsOf(app: App, id: string): Stats {
  const prefix = `${id}|`;
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no stats line for ${id}`);
  return JSON.parse(line.slice(prefix.length)) as Stats;
}

function numberStat(app: App, id: string, key: string): number {
  return Number(statsOf(app, id)[key]);
}

/** A global diagnostic line (`popupClosed=…`, `key=…`, `expanded=…`). */
function readLine(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no text starting with ${prefix}`);
  return line;
}

function readNumber(app: App, prefix: string, key: string): number {
  const match = new RegExp(`${key}=(-?\\d+)`).exec(readLine(app, prefix));
  return match === null ? Number.NaN : Number(match[1]);
}

/** Reads a view's layout when the run can (`app.layout` is documented
 * headless-only; it also answers on the macOS host in 0.10.1 — either way the
 * assertion is skipped when it cannot, never faked). */
function layoutNow(app: App, selector: string) {
  try {
    return app.layout(selector);
  } catch {
    return null;
  }
}

/** Whether the app runs on the native macOS host (`--target`) rather than
 * headless: only a real platform draws a screenshot. */
async function isNativeHost(app: App): Promise<boolean> {
  try {
    await app.screenshot();
    return true;
  } catch {
    return false;
  }
}

function clockOf(app: App) {
  const clock = app.clock;
  if (clock === null) throw new Error("the app must be opened with `clock`");
  return clock;
}

test("the four cells clip to rounded corners and carry their overlay controls", async () => {
  const app = await openSpike();
  for (const id of ["1", "2", "3", "4"]) {
    expect(app.count(`id:cell-${id}`)).toBe(1);
    expect(app.shows(`id:hit-${id}`)).toBe(true);
    expect(app.shows(`id:play-${id}`)).toBe(true);
    expect(app.shows(`id:seek-${id}`)).toBe(true);
    expect(app.shows(`id:mute-${id}`)).toBe(true);
    expect(app.shows(`id:close-${id}`)).toBe(true);
    expect(app.shows(`id:time-${id}`)).toBe(true);
  }
  expect(app.texts()).toContain("One");
  expect(app.texts()).toContain("Four");

  // The rounded container really clips (SPEC §9.4's rounded video box): the
  // style the app set carries four radii.
  const style = app.viewStyle("id:cell-1");
  expect(style).not.toBeNull();
  expect(style?.cornerRadii?.length ?? 0).toBe(4);
  expect((style?.cornerRadii?.[0] ?? 0) > 0).toBe(true);

  // When layout is readable (headless), the overlay controls are inside the
  // cell's frame, not spilling out of it.
  const cell = layoutNow(app, "id:cell-1");
  const play = layoutNow(app, "id:play-1");
  if (cell !== null && play !== null) {
    expect(play.x >= cell.x && play.y >= cell.y).toBe(true);
    expect(play.x + play.width <= cell.x + cell.width + 1).toBe(true);
    expect(play.y + play.height <= cell.y + cell.height + 1).toBe(true);
  }
});

test("an overlay press changes its own cell only and never reaches the hit layer", async () => {
  const app = await openSpike();
  await app.press("id:play-2");
  expect(app.shows("label:Play cell 2")).toBe(true);
  expect(app.shows("label:Pause cell 1")).toBe(true);
  // The hit layer (and the container probe) heard nothing: overlay controls
  // are siblings above it.
  expect(numberStat(app, "2", "hit")).toBe(0);
  expect(numberStat(app, "2", "press")).toBe(0);
  expect(numberStat(app, "2", "single")).toBe(0);

  // Mute switch and seek slider are hit by their own labels, over the same
  // cell, without reaching the hit layer.
  await app.press("label:Mute cell 2");
  expect(app.texts()).toContain("PAUSED · MUTED");
  await app.drag("label:Seek cell 2", { x: -60, y: 0 });
  expect(app.texts()).not.toContain("50% · 1×");
  expect(numberStat(app, "2", "hit")).toBe(0);

  // Close unmounts the hit layer; reopen brings it back.
  await app.press("id:close-4");
  expect(app.shows("id:hit-4")).toBe(false);
  await app.press("id:reopen-4");
  expect(app.shows("id:hit-4")).toBe(true);
});

test("a single click waits out the double-click window, then toggles playback once", async () => {
  const app = await openSpikeWithClock();
  const clock = clockOf(app);
  expect(numberStat(app, "1", "single")).toBe(0);

  await app.press("id:hit-1");
  // Not yet: the single click waits for a possible second press.
  expect(numberStat(app, "1", "single")).toBe(0);
  expect(app.shows("label:Pause cell 1")).toBe(true);
  await clock.runFor(250);
  expect(numberStat(app, "1", "single")).toBe(0);
  await clock.runFor(300);
  expect(numberStat(app, "1", "single")).toBe(1);
  expect(app.shows("label:Play cell 1")).toBe(true);
  expect(numberStat(app, "1", "double")).toBe(0);
});

test("a double click cancels the single click and expands without toggling playback again", async () => {
  const app = await openSpikeWithClock();
  const clock = clockOf(app);
  await app.press("id:hit-1");
  await app.press("id:hit-1");
  await clock.runFor(600);
  expect(numberStat(app, "1", "double")).toBe(1);
  expect(numberStat(app, "1", "single")).toBe(0);
  expect(readLine(app, "expanded=")).toBe("expanded=1");
  // The double click never left playback toggled: still playing, one state
  // change total (none).
  expect(app.shows("label:Pause cell 1")).toBe(true);
});

test("a right click opens the native menu for the clicked cell, and only that cell changes", async () => {
  const app = await openSpike();
  await app.rightClick("id:hit-2");
  const menu = app.menu();
  expect(menu).not.toBeNull();
  const entries = menu ?? [];
  expect(entries.map((entry) => entry.label)).toEqual([
    "Play/Pause",
    "Mute",
    "Speed > 0.5×",
    "Speed > 1×",
    "Speed > 2×",
    "Remove",
  ]);
  const checkedOf = (label: string) => entries.find((entry) => entry.label === label)?.checked ?? null;
  expect(checkedOf("Play/Pause")).toBe(true);
  expect(checkedOf("Mute")).toBe(false);
  expect(checkedOf("Speed > 1×")).toBe(true);
  expect(entries.find((entry) => entry.label === "Remove")?.disabled).toBe(true);

  await app.chooseMenuItem("Mute");
  // On the native host the item's `onSelect` runs after the step resolves
  // (the menu's action is dispatched through the app's own event loop): wait
  // for its effect instead of assuming the step waited for it.
  await app.waitFor("text:/PLAYING · MUTED/");
  // Only cell 2 is muted: the other three badges still say plain PLAYING.
  expect(app.texts().filter((text) => text === "PLAYING · MUTED").length).toBe(1);
  expect(app.texts().filter((text) => text === "PLAYING").length).toBe(3);
  // Closing the menu resolved the `Menu.popup` promise.
  await app.waitFor("text:/popupClosed=1/");
  expect(readNumber(app, "popupClosed=", "popupClosed")).toBe(1);
  expect(app.menu()).toBeNull();

  // Reopening on another cell reflects that cell (closure captured its id).
  await app.rightClick("id:hit-3");
  const third = app.menu() ?? [];
  expect(third.find((entry) => entry.label === "Mute")?.checked).toBe(false);
  expect(third.find((entry) => entry.label === "Remove")?.disabled).toBe(false);
  await app.chooseMenuItem("Speed > 2×");
  // As above: the native host dispatches the action after the step.
  await app.waitFor("text:/20% · 2×/");
  expect(app.texts()).toContain("20% · 2×");
  await app.waitFor("text:/popupClosed=2/");
  expect(readNumber(app, "popupClosed=", "popupClosed")).toBe(2);
});

test("dismissing a context menu without a choice resolves the popup promise", async () => {
  const app = await openSpike();
  await app.rightClick("id:hit-1");
  expect(app.menu()).not.toBeNull();
  await app.closeMenu();
  expect(app.menu()).toBeNull();
  await app.waitFor("text:/popupClosed=1/");
  expect(readNumber(app, "popupClosed=", "popupClosed")).toBe(1);
});

test("a disabled context-menu item rejects the choice and leaves the app intact", async () => {
  const app = await openSpike();
  await app.rightClick("id:hit-2");
  await expect(app.chooseMenuItem("Remove")).rejects.toMatchObject({ code: "ERR_NSH_TEST_DISABLED" });
  await app.closeMenu();
  expect(app.shows("id:hit-2")).toBe(true);
});

test("choosing Remove closes that cell only", async () => {
  const app = await openSpike();
  await app.rightClick("id:hit-1");
  await app.chooseMenuItem("Remove");
  // The native host dispatches the chosen item's action asynchronously.
  await app.waitFor("id:hit-1", { state: "gone" });
  expect(app.shows("id:hit-1")).toBe(false);
  expect(app.shows("id:hit-3")).toBe(true);
});

test("the src/ui Dialog opens above the grid and closes on Escape", async () => {
  const app = await openSpike();
  await app.press("id:open-dialog");
  await app.waitFor("id:spike-dialog");
  expect(readLine(app, "dialog=")).toBe("dialog=open");
  // Its controls work while it is the top modal.
  await app.press("id:dialog-cancel");
  await app.waitFor("id:spike-dialog", { state: "gone" });
  expect(readLine(app, "dialog=")).toBe("dialog=closed");

  await app.press("id:open-dialog");
  await app.waitFor("id:spike-dialog");
  await app.keyboard.press("escape");
  await app.waitFor("id:spike-dialog", { state: "gone" });
  expect(readLine(app, "dialog=")).toBe("dialog=closed");
});

test("AlertDialog.show opens above the grid and reports the chosen action", async () => {
  const app = await openSpike();
  const asked: { value: { title: string | null; buttons: string[]; cancelable: boolean } | null } = {
    value: null,
  };
  app.onDialog((dialog) => {
    asked.value = { title: dialog.title ?? null, buttons: dialog.buttons, cancelable: dialog.cancelable };
    return "Remove";
  });
  await app.press("id:show-alert");
  await app.waitFor("text:alert=remove");
  expect(asked.value).not.toBeNull();
  expect(asked.value?.title).toBe("Remove cell Two?");
  expect(asked.value?.buttons).toEqual(["Cancel", "Remove"]);
  const dialogs = app.dialogs();
  expect(dialogs.length).toBe(1);
  expect(dialogs[0]).toMatchObject({ title: "Remove cell Two?", sheet: false });
});

test("hovering a cell reports enter/move, and leaving it reports leave", async () => {
  const app = await openSpike();
  await app.hover("id:hit-1");
  expect(numberStat(app, "1", "enter")).toBeGreaterThanOrEqual(1);
  expect(numberStat(app, "1", "move")).toBeGreaterThanOrEqual(1);
  expect(numberStat(app, "1", "leave")).toBe(0);
  await app.hover("id:hit-2");
  expect(numberStat(app, "1", "leave")).toBeGreaterThanOrEqual(1);
  expect(numberStat(app, "2", "enter")).toBeGreaterThanOrEqual(1);
});

test("a wheel over a cell reaches the cell and does not scroll the outer Scroll", async () => {
  const app = await openSpike();
  const before = layoutNow(app, "id:cell-1");
  try {
    await app.keyboard.down("ctrl");
    await app.wheel("id:hit-1", { y: 40 });
    await app.keyboard.up("ctrl");
  } catch (error) {
    // `app.wheel` is documented headless-only; the native host rejects it.
    expect((error as { code?: string }).code).toBe("ERR_NSH_TEST_UNSUPPORTED");
    return;
  }
  const once = statsOf(app, "1");
  expect(Number(once.wheel)).toBe(1);
  expect(Number(once.wheelDelta) > 0).toBe(true);
  expect(once.wheelCtrl).toBe(true);
  expect(["lines", "points"]).toContain(String(once.wheelMode));
  const after = layoutNow(app, "id:cell-1");
  if (before !== null && after !== null) {
    expect(after.y).toBe(before.y);
  }

  // Not vacuous: the same wheel over a visible strip with no listener scrolls
  // the outer Scroll (cell-1's y moves). Guarded by layout (headless).
  if (before !== null) {
    await app.wheel("id:scroll-gap", { y: 40 });
    const scrolled = layoutNow(app, "id:cell-1");
    expect(scrolled).not.toBeNull();
    expect(scrolled?.y).not.toBe(before.y);
  }
});

test("middle/forward auxiliary presses arrive as onAuxClick, not onPress (headless only)", async () => {
  const app = await openSpike();
  const before = numberStat(app, "1", "hit");
  try {
    await app.press("id:hit-1", { button: "middle" });
    await app.press("id:hit-2", { button: "forward" });
  } catch (error) {
    // Aux presses are documented desktop/headless/Windows-only for now.
    expect((error as { code?: string }).code).toBe("ERR_NSH_TEST_UNSUPPORTED");
    return;
  }
  expect(numberStat(app, "1", "aux")).toBe(1);
  expect(statsOf(app, "1").auxButton).toBe("middle");
  expect(statsOf(app, "2").auxButton).toBe("forward");
  // No `onPress`: an auxiliary click is not a click (the hit press counter and
  // the single-click timer never ran).
  expect(numberStat(app, "1", "hit")).toBe(before);
  expect(numberStat(app, "1", "single")).toBe(0);
});

test("dragging one cell onto another swaps them and fires the drag/drop events", async () => {
  const app = await openSpike();
  const beforeOrder = readLine(app, "videos=");
  expect(beforeOrder).toContain("order=1,2,3,4");
  await app.drag("id:hit-1", "id:hit-2");
  expect(readLine(app, "videos=")).toContain("order=2,1,3,4");
  const dropped = statsOf(app, "2");
  expect(Number(dropped.drop)).toBe(1);
  expect(Number(dropped.dragEnter)).toBeGreaterThanOrEqual(1);
  expect(String(dropped.dropAt)).not.toBe("-");
});

test("a Finder file drop on a cell reports that cell and the decoded absolute path", async () => {
  const app = await openSpike();
  const path = "/tmp/np-p0.4 drop #1 测试.mp4";
  const url = pathToFileURL(path).href;
  expect(url).toContain("%20");
  await app.dropFiles("id:hit-3", [url]);
  const dropped = statsOf(app, "3");
  expect(Number(dropped.fileDrop)).toBe(1);
  expect(dropped.filePaths).toBe(path);
  // Other cells did not hear it.
  expect(numberStat(app, "2", "fileDrop")).toBe(0);

  // A web link is classified apart (local-only player: never played).
  await app.dropFiles("id:hit-3", ["https://example.com/stream.m3u8"]);
  const linked = statsOf(app, "3");
  expect(Number(linked.fileDrop)).toBe(2);
  expect(Number(linked.fileLinks)).toBe(1);
});

test("a drag over a view without dragValue is a pan gesture, not a stream of pressed onMouseMove", async () => {
  const app = await openSpike();
  await app.drag("id:pan-probe", { x: 60, y: 0 });
  const pan = statsOf(app, "pan");
  // Both modes start and end a pan.
  expect(Number(pan.panStart)).toBe(1);
  expect(Number(pan.panEnd)).toBe(1);
  // The modes differ, and P1.6 must not rely on the pressed-move stream
  // alone: headless `app.drag` is NSH's gesture (pan only, NO onMouseMove
  // with a button down, no onMouseUp, no onPress), while the macOS host's
  // drag is a real mouse (onMouseMove with pressedButton "left" and one
  // onMouseUp).
  const nativeHost = await isNativeHost(app);
  if (!nativeHost) {
    expect(Number(pan.move)).toBe(0);
    expect(Number(pan.movePressed)).toBe(0);
    expect(Number(pan.up)).toBe(0);
    expect(Number(pan.press)).toBe(0);
  } else {
    expect(Number(pan.movePressed)).toBeGreaterThanOrEqual(1);
    expect(Number(pan.up)).toBeGreaterThanOrEqual(1);
    expect(Number(pan.press)).toBe(0);
  }
});

test("the container under a gpuView surrogate still hears presses (probe cell)", async () => {
  const app = await openSpike();
  await app.press("id:probe");
  expect(numberStat(app, "probe", "press")).toBe(1);
});

test("space dispatches exactly once with both keymap.bind and a menu shortcut", async () => {
  const app = await openSpike();
  await app.keyboard.press("space");
  const key = readNumber(app, "key=", "key");
  const menu = readNumber(app, "key=", "menu");
  // NSH's documented order: the keymap binding hears the key first, else the
  // application menu's item. Exactly one action ran.
  expect(key + menu).toBe(1);
  // A menu-only shortcut (no keymap binding) does reach its item.
  await app.keyboard.press("mod+shift+t");
  expect(readNumber(app, "key=", "toggle")).toBe(1);
});

test("dropped file: URLs decode spaces, # and non-ASCII names; links are classified apart", () => {
  const dropped = extractDroppedLocalPaths({
    uris: [
      pathToFileURL("/tmp/a b.mp4").href,
      pathToFileURL("/tmp/hash#tag.mkv").href,
      pathToFileURL("/tmp/日本語 テスト.mov").href,
      "file:///tmp/folder%20with%20space/",
      "https://example.com/a.mp4",
      "ftp://example.com/a.mp4",
      // `fileURLToPath` rejects only a non-local host (verified).
      "file://nas/share/clip.mp4",
    ],
    links: ["https://example.com/live.m3u8", "http://example.com/x", "file:///tmp/ignored"],
  });
  expect(dropped.localPaths).toEqual([
    "/tmp/a b.mp4",
    "/tmp/hash#tag.mkv",
    "/tmp/日本語 テスト.mov",
    "/tmp/folder with space/",
  ]);
  expect(dropped.links).toEqual(["https://example.com/live.m3u8", "http://example.com/x"]);
  expect(dropped.rejected).toEqual([
    "https://example.com/a.mp4",
    "ftp://example.com/a.mp4",
    "file://nas/share/clip.mp4",
    "file:///tmp/ignored",
  ]);

  // Leniency recorded for P1.1: a bad escape decodes literally and `file:`
  // decodes to the root, so the intake must `stat` what it gets.
  expect(extractDroppedLocalPaths({ uris: ["file:///%zz", "file:"] }).localPaths).toEqual([
    "/%zz",
    "/",
  ]);

  // A `#` inside a path must be encoded before it becomes a URL: the raw
  // form would parse as a fragment.
  const encoded = extractDroppedLocalPaths({ uris: ["file:///tmp/hash%23tag.mkv"] });
  expect(encoded.localPaths).toEqual(["/tmp/hash#tag.mkv"]);
});

test("pinch zoom is multiplicative and clamped to the picture-zoom range", () => {
  expect(applyPinchZoom(1, 0.1)).toBe(1.1);
  expect(applyPinchZoom(2, 0.5)).toBe(3);
  expect(applyPinchZoom(1, -0.5)).toBe(1);
  expect(applyPinchZoom(3, 10)).toBe(MAX_PICTURE_ZOOM);
  expect(applyPinchZoom(MAX_PICTURE_ZOOM, -0.9)).toBe(1);
  expect(applyPinchZoom(Number.NaN, 0.1)).toBe(1);
  expect(applyPinchZoom(1.5, Number.NaN)).toBe(1.5);
});
