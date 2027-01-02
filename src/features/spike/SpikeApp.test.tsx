// P0.4 cross-mode tests (issue #5): they run green under BOTH plain headless
// `nsh test` and the off-screen native host
// `nsh test --target macos --headless` (no `modules` stand-ins here).
//
// What each test proves is written in its name and, where a step is
// headless-only by NSH's own documentation (`app.wheel`, aux-button presses),
// the test asserts the target's documented rejection code instead of
// pretending it ran. Every finding is collected in
// `docs/spike/p0.4-input-and-overlay.md`.
//
// Review fixes carried by this file:
// - H1: `modeOf` catches ONLY `ERR_NSH_TEST_UNSUPPORTED`; any other screenshot
//   failure is a test failure, never a silent "not native".
// - M1: an idle app must report `videoPlan=unprobed` — importing the screen
//   never loads libmpv (see `./videoSession`).
// - M2: a pending single click is cancelled by Close/Remove/reset, and the
//   helper's `cancel()` and triple-click behavior are unit-tested.
// - M3: a double click really expands one cell to the grid's width (measured
//   geometry), and Escape / the Grid button bring the four cells back.
// - M4/M5: shortcut ownership and every auxiliary button are asserted
//   exactly, per mode.
// - M7/M8: folds, right-click counters, `dropAt`/`files`, folder drops and
//   empty-space drops are asserted at event level.
// - M9: the app-owned light/dark theme is asserted on real token colors.
import { platform as osPlatform } from "os";
import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";

const absNativePath = (posixPath: string): string =>
  osPlatform() === "windows" ? `C:${posixPath.replace(/\//g, "\\")}` : posixPath;
import { createClickDisambiguator } from "./clickDisambiguator";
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

/** The message NSH 0.10.1 gives `app.screenshot()` on a pure headless run
 * (`screenshot` in `.nsh/types/nsh/test.d.ts`: "a real platform's … a headless
 * run draws nothing"). Measured on 0.10.1 the rejection is a plain `Error`
 * with NO `code` property, so the documented message is the only
 * discriminator — and anything else is rethrown (review H1). */
const HEADLESS_SCREENSHOT_MESSAGE = "a screenshot needs a real platform, which draws the app";

/** The run's mode. Only the documented headless rejection (that message, or
 * an `ERR_NSH_TEST_UNSUPPORTED` code) counts as headless; every other failure
 * is rethrown, so a broken native screenshot can never turn a test green. */
async function modeOf(app: App): Promise<"native" | "headless"> {
  try {
    await app.screenshot();
    return "native";
  } catch (error) {
    const code = (error as { code?: string }).code;
    const message = String((error as { message?: string }).message ?? "");
    if (code === "ERR_NSH_TEST_UNSUPPORTED" || message.includes(HEADLESS_SCREENSHOT_MESSAGE)) {
      return "headless";
    }
    throw error;
  }
}

function clockOf(app: App) {
  const clock = app.clock;
  if (clock === null) throw new Error("the app must be opened with `clock`");
  return clock;
}

/** Luminance (0–255) of a `#rrggbbaa` color a view style reports. */
function lumaOfColor(color: string | null | undefined): number {
  if (color === null || color === undefined) throw new Error("no color");
  const hex = /^#([0-9a-f]{6})/i.exec(color);
  if (hex === null) throw new Error(`not an #rrggbb color: ${color}`);
  const value = Number.parseInt(hex[1], 16);
  const red = (value >> 16) & 0xff;
  const green = (value >> 8) & 0xff;
  const blue = value & 0xff;
  return (299 * red + 587 * green + 114 * blue) / 1000;
}

test("importing the screen never loads libmpv: an idle app reports videoPlan=unprobed", async () => {
  const app = await openSpike();
  try {
    // Review M1: `VideoGrid.engine()` (dlopen) and `VideoGrid.testMedia()` (a
    // filesystem scan) are behind `ensureVideoPlan()`, which only a video action
    // calls. Before any of them, the plan says so.
    const plan = readLine(app, "videoPlan=");
    expect(plan.startsWith("videoPlan=unprobed")).toBe(true);
    expect(plan).toContain("reason=unprobed");
    expect(plan).toContain("engine=off");
    expect(plan).toContain("clips=0");
    expect(readLine(app, "videos=")).toContain("videos=0 order=1,2,3,4");
    expect(readLine(app, "clip=")).toBe("clip=none");
  } finally {
    app.dispose();
  }
});

test("the four cells clip to rounded corners and carry their overlay controls", async () => {
  const app = await openSpike();
  try {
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
  } finally {
    app.dispose();
  }
});

test("an overlay press changes its own cell only and never reaches the hit layer", async () => {
  const app = await openSpike();
  try {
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
  } finally {
    app.dispose();
  }
});

test("a single click waits out the double-click window, then toggles playback once", async () => {
  const app = await openSpikeWithClock();
  try {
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
  } finally {
    app.dispose();
  }
});

test("a double click cancels the single click and expands the cell to the grid's width", async () => {
  const app = await openSpikeWithClock();
  try {
    const clock = clockOf(app);
    const grid = layoutNow(app, "id:cell-1");
    const neighbour = layoutNow(app, "id:cell-2");
    expect(grid).not.toBeNull();
    expect(neighbour).not.toBeNull();

    await app.press("id:hit-1");
    await app.press("id:hit-1");
    await clock.runFor(600);
    expect(numberStat(app, "1", "double")).toBe(1);
    expect(numberStat(app, "1", "single")).toBe(0);
    expect(readLine(app, "expanded=")).toBe("expanded=1");
    // The double click never left playback toggled: still playing, one state
    // change total (none).
    expect(app.shows("label:Pause cell 1")).toBe(true);

    // M3 — a real layout change, not an accent border: the cell grew and the
    // other three cells are gone from the grid.
    expect(app.shows("id:cell-2")).toBe(false);
    expect(app.shows("id:cell-3")).toBe(false);
    expect(app.shows("id:cell-4")).toBe(false);
    expect(app.shows("id:close-large")).toBe(true);
    const large = layoutNow(app, "id:cell-1");
    expect(large).not.toBeNull();
    if (grid !== null && neighbour !== null && large !== null) {
      // Two cells shared the row; the large cell fills it (minus the padding).
      expect(large.width).toBeGreaterThan(grid.width + neighbour.width);
      expect(large.height).toBeGreaterThan(grid.height);
    }

    // The Grid button leaves Single Mode and the four cells come back at their
    // old geometry.
    await app.press("id:close-large");
    await app.waitUntil(() => app.shows("id:cell-2"), { timeout: 5_000 });
    expect(readLine(app, "expanded=")).toBe("expanded=none");
    const back = layoutNow(app, "id:cell-1");
    if (grid !== null && back !== null) {
      expect(back.width).toBe(grid.width);
      expect(back.height).toBe(grid.height);
    }
  } finally {
    app.dispose();
  }
});

test("Escape leaves the large cell", async () => {
  // A fresh app and one double click: on the native host AppKit's own click
  // counter decides `clickCount`, and a manual clock jumping 600 ms between
  // pairs makes a third double click unreliable there.
  const app = await openSpike();
  try {
    await app.press("id:hit-1");
    await app.press("id:hit-1");
    await app.waitUntil(() => readLine(app, "expanded=") === "expanded=1", { timeout: 5_000 });
    expect(numberStat(app, "1", "double")).toBe(1);
    expect(numberStat(app, "1", "single")).toBe(0);
    expect(app.shows("id:cell-2")).toBe(false);
    await app.keyboard.press("escape");
    await app.waitUntil(() => app.shows("id:cell-2"), { timeout: 5_000 });
    expect(readLine(app, "expanded=")).toBe("expanded=none");
    expect(app.shows("id:play-1")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("closing a cell cancels its pending single click, and Remove does too", async () => {
  const app = await openSpikeWithClock();
  try {
    const clock = clockOf(app);
    const mode = await modeOf(app);
    expect(layoutNow(app, "id:hit-1")).not.toBeNull();

    if (mode === "headless") {
      // A press is queued (it would toggle playback 500 ms later); the cell goes
      // away before the window elapses, and the pending click is dropped.
      await app.press("id:hit-1");
      await app.press("id:close-1");
      expect(app.shows("id:hit-1")).toBe(false);
      await clock.runFor(600);
      expect(numberStat(app, "1", "single")).toBe(0);
      await app.press("id:reopen-1");
      // Playback was never toggled by the cancelled click.
      expect(app.shows("label:Pause cell 1")).toBe(true);

      // The same through the context menu's Remove action.
      await app.press("id:hit-3");
      await app.rightClick("id:hit-3");
      await app.chooseMenuItem("Remove");
      await app.waitFor("id:hit-3", { state: "gone" });
      await clock.runFor(600);
      expect(numberStat(app, "3", "single")).toBe(0);
      expect(app.shows("id:hit-3")).toBe(false);
      return;
    }

    // Measured limitation of the off-screen host: `clock.pause()` is unsupported
    // there ("`clock.pause` is unsupported here … runs on Windows only for
    // now"), and a step takes longer than the 500 ms double-click window, so a
    // queued click runs *before* the next step can close the cell. The native
    // assertions are therefore what this host can prove: the queued click ran
    // once, the close unmounts the cell, and no second click runs afterwards
    // (the close cancelled anything left).
    await app.press("id:hit-1");
    await app.waitUntil(() => numberStat(app, "1", "single") === 1, { timeout: 5_000 });
    await app.press("id:close-1");
    await app.waitUntil(() => !app.shows("id:hit-1"), { timeout: 5_000 });
    await clock.runFor(600);
    expect(numberStat(app, "1", "single")).toBe(1);
    expect(numberStat(app, "1", "double")).toBe(0);
    await app.press("id:reopen-1");
    expect(app.shows("label:Play cell 1")).toBe(true);

    // Remove: the menu action goes through the same cancel path.
    await app.press("id:hit-3");
    await app.rightClick("id:hit-3");
    await app.chooseMenuItem("Remove");
    await app.waitFor("id:hit-3", { state: "gone" });
    const before = numberStat(app, "3", "single");
    await clock.runFor(600);
    expect(numberStat(app, "3", "single")).toBe(before);
    expect(app.shows("id:hit-3")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("a cancelled disambiguator never fires, and a triple click is not a second double click", async () => {
  // Pure helper test on real (short) timers: `cancel()` is what suppresses the
  // pending single click, proven by a control disambiguator that is not
  // cancelled.
  let cancelledSingles = 0;
  let cancelledDoubles = 0;
  const cancelled = createClickDisambiguator({
    delayMs: 0,
    onSingleClick: () => {
      cancelledSingles += 1;
    },
    onDoubleClick: () => {
      cancelledDoubles += 1;
    },
  });
  cancelled.click(1);
  cancelled.cancel();

  let liveSingles = 0;
  const live = createClickDisambiguator({
    delayMs: 0,
    onSingleClick: () => {
      liveSingles += 1;
    },
    onDoubleClick: () => undefined,
  });
  live.click(1);
  await new Promise<void>((resolve) => setTimeout(resolve, 50));
  expect(cancelledSingles).toBe(0);
  expect(cancelledDoubles).toBe(0);
  expect(liveSingles).toBe(1);

  // Triple click = one double, no single (`clickCount >= 3` is ignored).
  let tripleSingles = 0;
  let tripleDoubles = 0;
  const triple = createClickDisambiguator({
    delayMs: 0,
    onSingleClick: () => {
      tripleSingles += 1;
    },
    onDoubleClick: () => {
      tripleDoubles += 1;
    },
  });
  triple.click(1);
  triple.click(2);
  triple.click(3);
  await new Promise<void>((resolve) => setTimeout(resolve, 50));
  expect(tripleSingles).toBe(0);
  expect(tripleDoubles).toBe(1);
});

test("a right click opens the native menu for the clicked cell at where it landed, and only that cell changes", async () => {
  const app = await openSpike();
  try {
    const beforeAux = numberStat(app, "2", "aux");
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

    // M7 — the exact counters the report claims: one context-menu request and no
    // auxiliary click (`onContextMenu` consumed the right button), at the cell's
    // middle (the off-screen/test press lands in the middle of the hit layer).
    expect(numberStat(app, "2", "ctx")).toBe(1);
    expect(numberStat(app, "2", "aux")).toBe(beforeAux);
    const at = String(statsOf(app, "2").ctxAt).split(",").map(Number);
    expect(at.length).toBe(2);
    const hit = layoutNow(app, "id:hit-2");
    if (hit !== null) {
      expect(Math.abs(at[0] - (hit.x + hit.width / 2))).toBeLessThan(3);
      expect(Math.abs(at[1] - (hit.y + hit.height / 2))).toBeLessThan(3);
    }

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
  } finally {
    app.dispose();
  }
});

test("dismissing a context menu without a choice resolves the popup promise", async () => {
  const app = await openSpike();
  try {
    await app.rightClick("id:hit-1");
    expect(app.menu()).not.toBeNull();
    await app.closeMenu();
    expect(app.menu()).toBeNull();
    await app.waitFor("text:/popupClosed=1/");
    expect(readNumber(app, "popupClosed=", "popupClosed")).toBe(1);
  } finally {
    app.dispose();
  }
});

test("a disabled context-menu item rejects the choice and leaves the app intact", async () => {
  const app = await openSpike();
  try {
    await app.rightClick("id:hit-2");
    await expect(app.chooseMenuItem("Remove")).rejects.toMatchObject({ code: "ERR_NSH_TEST_DISABLED" });
    await app.closeMenu();
    expect(app.shows("id:hit-2")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("choosing Remove closes that cell only", async () => {
  const app = await openSpike();
  try {
    await app.rightClick("id:hit-1");
    await app.chooseMenuItem("Remove");
    // The native host dispatches the chosen item's action asynchronously.
    await app.waitFor("id:hit-1", { state: "gone" });
    expect(app.shows("id:hit-1")).toBe(false);
    expect(app.shows("id:hit-3")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("the src/ui Dialog opens above the grid, absorbs background input, and closes on Escape", async () => {
  const app = await openSpike();
  try {
    const mode = await modeOf(app);
    await app.press("id:open-dialog");
    await app.waitFor("id:spike-dialog");
    expect(readLine(app, "dialog=")).toBe("dialog=open");

    // Review H4 — what the app-drawn modal does to input, measured per mode. A
    // press aimed at a background control is attempted in both modes and its
    // outcome is asserted, not assumed.
    const touched = numberStat(app, "1", "hit");
    let backgroundCode = "none";
    try {
      await app.press("id:play-1");
    } catch (error) {
      backgroundCode = (error as { code?: string }).code ?? "no-code";
    }
    // In both modes the background control never acted and the hit layer never
    // heard the press.
    expect(app.shows("label:Pause cell 1")).toBe(true);
    expect(numberStat(app, "1", "hit")).toBe(touched);
    if (mode === "headless") {
      // NSH's layer model rejects the step with the covering view and leaves the
      // dialog open.
      const modalRejections = ["ERR_NSH_TEST_COVERED", "ERR_NSH_TEST_NOT_FOUND"];
      expect(modalRejections.indexOf(backgroundCode) >= 0).toBe(true);
      expect(app.shows("id:spike-dialog")).toBe(true);
      await app.press("id:dialog-cancel");
      await app.waitFor("id:spike-dialog", { state: "gone" });
    } else {
      // Measured on the macOS host: no covering rejection is reported; the
      // press lands on the dialog's backdrop, which closes the dialog (the base
      // Dialog's default) and leaves the background control untouched. The view
      // stays in the accessibility tree (the Dialog is drawn in the same
      // window, not as an AppKit modal panel), so P1.6 must not use
      // `app.press` failing as its modal proof.
      expect(backgroundCode).toBe("none");
      expect(app.accessibility("id:play-1")?.name).toBe("Pause cell 1");
      await app.waitFor("id:spike-dialog", { state: "gone" });
    }
    expect(readLine(app, "dialog=")).toBe("dialog=closed");

    // The background control is reachable again.
    await app.press("id:play-1");
    expect(app.shows("label:Play cell 1")).toBe(true);
    await app.press("id:play-1");
    expect(app.shows("label:Pause cell 1")).toBe(true);

    // Escape closes the dialog too.
    await app.press("id:open-dialog");
    await app.waitFor("id:spike-dialog");
    await app.keyboard.press("escape");
    await app.waitFor("id:spike-dialog", { state: "gone" });
    expect(readLine(app, "dialog=")).toBe("dialog=closed");
  } finally {
    app.dispose();
  }
});

test("the system alert is visible while it is open, and Cancel, confirm and dismissal each report honestly", async () => {
  const app = await openSpike();
  try {
    const seen: { title: string | null; buttons: string[]; cancelable: boolean; texts: string[]; background: boolean }[] = [];

    // Branch 1: Cancel. The handler runs *while the native modal is up*, so the
    // assertions inside it see the real open state (review H4: `app.dialogs()`
    // is a history, not proof of visibility).
    app.onDialog((dialog) => {
      seen.push({
        title: dialog.title ?? null,
        buttons: dialog.buttons,
        cancelable: dialog.cancelable,
        texts: app.texts().filter((text) => text.startsWith("alert=") || text.startsWith("dialog=")),
        background: app.shows("id:play-1"),
      });
      return "Cancel";
    });
    await app.press("id:show-alert");
    await app.waitFor("text:alert=cancel");
    expect(seen.length).toBe(1);
    expect(seen[0].title).toBe("Remove cell Two?");
    expect(seen[0].buttons).toEqual(["Cancel", "Remove"]);
    expect(seen[0].cancelable).toBe(true);
    // The screen is still behind the alert, and nothing was removed.
    expect(seen[0].background).toBe(true);
    expect(seen[0].texts).toContain("dialog=closed");
    expect(app.shows("id:cell-2")).toBe(true);
    expect(app.dialogs()).toHaveLength(1);
    expect(app.dialogs()[0]).toMatchObject({ title: "Remove cell Two?", sheet: false });

    // Branch 2: the destructive confirm.
    app.onDialog(() => "Remove");
    await app.press("id:show-alert");
    await app.waitFor("text:alert=remove");
    expect(app.dialogs()).toHaveLength(2);
    expect(app.shows("id:cell-2")).toBe(true);

    // Branch 3: dismissed without an action (what Escape does with
    // `closeOnEscape: true`; `onDialog` answering `null` closes it the same way).
    app.onDialog(() => null);
    await app.press("id:show-alert");
    await app.waitFor("text:alert=none");
    expect(readLine(app, "alert=")).toBe("alert=none");
    expect(app.shows("id:cell-2")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("hovering a cell reports enter/move, and leaving it reports leave", async () => {
  const app = await openSpike();
  try {
    await app.hover("id:hit-1");
    expect(numberStat(app, "1", "enter")).toBeGreaterThanOrEqual(1);
    expect(numberStat(app, "1", "move")).toBeGreaterThanOrEqual(1);
    expect(numberStat(app, "1", "leave")).toBe(0);
    await app.hover("id:hit-2");
    expect(numberStat(app, "1", "leave")).toBeGreaterThanOrEqual(1);
    expect(numberStat(app, "2", "enter")).toBeGreaterThanOrEqual(1);
  } finally {
    app.dispose();
  }
});

test("a wheel over a cell reaches the cell and does not scroll the outer Scroll", async () => {
  const app = await openSpike();
  try {
    const before = layoutNow(app, "id:cell-1");
    try {
      await app.keyboard.down("ctrl");
      await app.wheel("id:hit-1", { y: 40 });
      await app.keyboard.up("ctrl");
    } catch (error) {
      // `app.wheel` is documented headless-only; the native host rejects it —
      // and ONLY that code means "unsupported" (review H1's rule applied here
      // too).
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
  } finally {
    app.dispose();
  }
});

/** Attempts an auxiliary press and reports the outcome: `"ok"`, or the exact
 * rejection code NSH gave. Any other error is rethrown. */
async function auxPress(app: App, selector: string, button: "middle" | "back" | "forward"): Promise<string> {
  try {
    await app.press(selector, { button });
    return "ok";
  } catch (error) {
    const code = (error as { code?: string }).code;
    if (code === "ERR_NSH_TEST_UNSUPPORTED" || code === "ERR_NSH_TEST_NO_BACK") return code;
    throw error;
  }
}

test("auxiliary buttons arrive as onAuxClick, never onPress, and report exactly per button", async () => {
  const app = await openSpike();
  try {
    const mode = await modeOf(app);
    const before = numberStat(app, "1", "hit");

    const middle = await auxPress(app, "id:hit-1", "middle");
    const back = await auxPress(app, "id:hit-1", "back");
    const forward = await auxPress(app, "id:hit-2", "forward");

    if (mode === "headless") {
      // Measured in NSH 0.10.1 headless: all three arrive as `onAuxClick`
      // (middle, back and forward) with the button named; nothing goes back
      // because the spike has no back stack, and no `onPress` follows.
      expect(middle).toBe("ok");
      expect(back).toBe("ok");
      expect(forward).toBe("ok");
      expect(numberStat(app, "1", "aux")).toBe(2);
      expect(statsOf(app, "1").auxButton).toBe("back");
      expect(statsOf(app, "2").auxButton).toBe("forward");
      expect(numberStat(app, "2", "aux")).toBe(1);
    } else {
      // Measured on the macOS host: all three auxiliary presses are unsupported
      // there (`.nsh/types/nsh/test.d.ts`, `press`: "Desktops and the web,
      // headless and on Windows for now"), each rejecting with the documented
      // code, so no `onAuxClick` fires natively. Asserted exactly — the report
      // matrix records this, not a cross-mode "green".
      expect(middle).toBe("ERR_NSH_TEST_UNSUPPORTED");
      expect(back).toBe("ERR_NSH_TEST_UNSUPPORTED");
      expect(forward).toBe("ERR_NSH_TEST_UNSUPPORTED");
      expect(numberStat(app, "1", "aux")).toBe(0);
      expect(numberStat(app, "2", "aux")).toBe(0);
    }
    // An auxiliary click is not a click: no `onPress`, no single-click timer.
    expect(numberStat(app, "1", "hit")).toBe(before);
    expect(numberStat(app, "1", "single")).toBe(0);
    expect(numberStat(app, "1", "double")).toBe(0);
  } finally {
    app.dispose();
  }
});

test("dragging one cell onto another swaps them and fires the destination's drag events", async () => {
  const app = await openSpike();
  try {
    const beforeOrder = readLine(app, "videos=");
    expect(beforeOrder).toContain("order=1,2,3,4");
    await app.drag("id:hit-1", "id:hit-2");
    expect(readLine(app, "videos=")).toContain("order=2,1,3,4");
    const dropped = statsOf(app, "2");
    expect(Number(dropped.drop)).toBe(1);
    expect(Number(dropped.dragEnter)).toBeGreaterThanOrEqual(1);
    expect(String(dropped.dropAt)).not.toBe("-");
    // M7: the drag's own events, asserted instead of only claimed — the source
    // saw the drag enter and leave, and the source cell received no drop.
    const source = statsOf(app, "1");
    expect(Number(source.dragEnter)).toBeGreaterThanOrEqual(1);
    expect(Number(source.dragLeave)).toBeGreaterThanOrEqual(1);
    expect(Number(source.drop)).toBe(0);
    const hit = layoutNow(app, "id:hit-2");
    if (hit !== null) {
      // `dropAt` is `x,y,WxH` (the hit layer's box).
      const box = /^(-?\d+),(-?\d+),(\d+)x(\d+)$/.exec(String(dropped.dropAt));
      expect(box).not.toBeNull();
      expect(Math.abs(Number(box?.[3]) - hit.width)).toBeLessThan(3);
      expect(Math.abs(Number(box?.[4]) - hit.height)).toBeLessThan(3);
    }
  } finally {
    app.dispose();
  }
});

test("a Finder file drop on a cell reports that cell and the decoded absolute path", async () => {
  const app = await openSpike();
  try {
    const path = absNativePath("/tmp/np-p0.4 drop #1 测试.mp4");
    const url = pathToFileURL(path).href;
    expect(url).toContain("%20");
    expect(url).toContain("%23");
    await app.dropFiles("id:hit-3", [url]);
    const dropped = statsOf(app, "3");
    expect(Number(dropped.fileDrop)).toBe(1);
    expect(dropped.filePaths).toBe(path);
    // M7: `files` is empty off the web (the payload carries only URIs) and the
    // drop reported where it landed.
    expect(Number(dropped.fileFiles)).toBe(0);
    expect(String(dropped.dropAt)).not.toBe("-");
    expect(String(dropped.dropAt)).not.toBe("none");
    // Other cells did not hear it.
    expect(numberStat(app, "2", "fileDrop")).toBe(0);

    // A web link is classified apart (local-only player: never played).
    await app.dropFiles("id:hit-3", ["https://example.com/stream.m3u8"]);
    const linked = statsOf(app, "3");
    expect(Number(linked.fileDrop)).toBe(2);
    expect(Number(linked.fileLinks)).toBe(1);
    expect(String(linked.filePaths)).toBe("links:https://example.com/stream.m3u8");
  } finally {
    app.dispose();
  }
});

test("a folder dropped on a cell arrives as a decoded directory path", async () => {
  const app = await openSpike();
  try {
    const folder = absNativePath("/tmp/My Folder #2/日本語");
    const sep = osPlatform() === "windows" ? "\\" : "/";
    const url = pathToFileURL(`${folder}${sep}`).href;
    // NSH 0.10.1's `pathToFileURL` drops a directory's trailing slash (Node
    // keeps it), so the drop carries the folder's path without one. Recorded
    // here and in the report: P1.1's intake must `stat`, not rely on the slash.
    expect(url.endsWith("/")).toBe(false);
    await app.dropFiles("id:hit-4", [url]);
    const dropped = statsOf(app, "4");
    expect(Number(dropped.fileDrop)).toBe(1);
    expect(dropped.filePaths).toBe(folder);
    expect(Number(dropped.fileLinks)).toBe(0);
    expect(numberStat(app, "1", "fileDrop")).toBe(0);
  } finally {
    app.dispose();
  }
});

test("a drop on the grid's empty space reports the grid target, not a cell", async () => {
  const app = await openSpike();
  try {
    const path = absNativePath("/tmp/empty space drop #3.mkv");
    await app.dropFiles("id:grid-empty", [pathToFileURL(path).href]);
    const dropped = statsOf(app, "grid");
    expect(Number(dropped.fileDrop)).toBe(1);
    expect(dropped.filePaths).toBe(path);
    expect(Number(dropped.fileFiles)).toBe(0);
    expect(String(dropped.dropAt)).not.toBe("-");
    for (const id of ["1", "2", "3", "4"]) {
      expect(numberStat(app, id, "fileDrop")).toBe(0);
    }

    // A link dropped on the empty space is classified, not played.
    await app.dropFiles("id:grid-empty", ["https://example.com/a.m3u8"]);
    const linked = statsOf(app, "grid");
    expect(Number(linked.fileDrop)).toBe(2);
    expect(Number(linked.fileLinks)).toBe(1);
  } finally {
    app.dispose();
  }
});

test("a drag over a view without dragValue is a pan gesture, not a stream of pressed onMouseMove", async () => {
  const app = await openSpike();
  try {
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
    const nativeHost = (await modeOf(app)) === "native";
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
  } finally {
    app.dispose();
  }
});

test("the container under a gpuView surrogate still hears presses (probe cell)", async () => {
  const app = await openSpike();
  try {
    await app.press("id:probe");
    expect(numberStat(app, "probe", "press")).toBe(1);
  } finally {
    app.dispose();
  }
});

test("space dispatches exactly once, to the keymap binding (menu item does not fire)", async () => {
  const app = await openSpike();
  try {
    await app.keyboard.press("space");
    // M4 — the report's claim is the *owner*, so each counter is asserted
    // separately: `key + menu === 1` would also pass for `key=0 menu=1`.
    expect(readNumber(app, "key=", "key")).toBe(1);
    expect(readNumber(app, "key=", "menu")).toBe(0);
    // A menu-only shortcut (no keymap binding) does reach its item.
    await app.keyboard.press("mod+shift+t");
    expect(readNumber(app, "key=", "toggle")).toBe(1);
    // …and that press did not touch the colliding counters.
    expect(readNumber(app, "key=", "key")).toBe(1);
    expect(readNumber(app, "key=", "menu")).toBe(0);
  } finally {
    app.dispose();
  }
});

test("the app-owned light and dark themes change the surface tokens, without touching the system appearance", async () => {
  const app = await openSpike();
  try {
    // The build's own theme: whatever appearance this machine is in (a headless
    // run is light; a macOS host follows the user's setting). The spike does not
    // depend on it — the switch is explicit token maps.
    expect(readLine(app, "theme=")).toBe("theme=built");
    const builtBackground = app.viewStyle("id:spike-root")?.backgroundColor ?? null;
    expect(builtBackground).not.toBeNull();

    await app.press("id:theme-dark");
    await app.waitFor("text:theme=dark");
    const darkBackground = app.viewStyle("id:spike-root")?.backgroundColor ?? null;
    const darkCard = app.viewStyle("id:pan-probe")?.backgroundColor ?? null;
    expect(darkBackground).not.toBeNull();
    // theme.json dark `background` is 0.16 oklch: a near-black surface.
    expect(lumaOfColor(darkBackground)).toBeLessThan(60);

    await app.press("id:theme-light");
    await app.waitFor("text:theme=light");
    const lightBackground = app.viewStyle("id:spike-root")?.backgroundColor ?? null;
    const lightCard = app.viewStyle("id:pan-probe")?.backgroundColor ?? null;
    expect(lightBackground).not.toBeNull();
    expect(lightCard).not.toBeNull();
    expect(lightBackground).not.toBe(darkBackground);
    expect(lightCard).not.toBe(darkCard);
    // Not just different: light `background` (0.985) is far lighter than dark
    // `background` (0.16), in either appearance.
    expect(lumaOfColor(lightBackground)).toBeGreaterThan(lumaOfColor(darkBackground) + 100);
    expect(lumaOfColor(lightCard)).toBeGreaterThan(lumaOfColor(darkCard) + 100);


    // …and the app's own tokens only: no system appearance was touched, so the
    // video surface stays the dark `video-bg` in both themes.
    expect(app.viewStyle("id:cell-1")?.backgroundColor).toBe(
      app.viewStyle("id:cell-2")?.backgroundColor,
    );
    expect(lumaOfColor(app.viewStyle("id:cell-1")?.backgroundColor)).toBeLessThan(60);
  } finally {
    app.dispose();
  }
});

test("dropped file: URLs decode spaces, # and non-ASCII names; links are classified apart", () => {
  const p1 = absNativePath("/tmp/a b.mp4");
  const p2 = absNativePath("/tmp/hash#tag.mkv");
  const p3 = absNativePath("/tmp/日本語 テスト.mov");
  const folderUrl =
    osPlatform() === "windows"
      ? "file:///C:/tmp/folder%20with%20space/"
      : "file:///tmp/folder%20with%20space/";
  const folderExpected =
    osPlatform() === "windows" ? "C:\\tmp\\folder with space\\" : "/tmp/folder with space/";
  const dropped = extractDroppedLocalPaths({
    uris: [
      pathToFileURL(p1).href,
      pathToFileURL(p2).href,
      pathToFileURL(p3).href,
      folderUrl,
      "https://example.com/a.mp4",
      "ftp://example.com/a.mp4",
      // `fileURLToPath` rejects only a non-local host (verified).
      "file://nas/share/clip.mp4",
    ],
    links: ["https://example.com/live.m3u8", "http://example.com/x", "file:///tmp/ignored"],
  });
  const expectedLocal =
    osPlatform() === "windows"
      ? [p1, p2, p3, folderExpected, "\\\\nas\\share\\clip.mp4"]
      : [p1, p2, p3, folderExpected];
  const expectedRejected =
    osPlatform() === "windows"
      ? ["https://example.com/a.mp4", "ftp://example.com/a.mp4", "file:///tmp/ignored"]
      : [
          "https://example.com/a.mp4",
          "ftp://example.com/a.mp4",
          "file://nas/share/clip.mp4",
          "file:///tmp/ignored",
        ];
  expect(dropped.localPaths).toEqual(expectedLocal);
  expect(dropped.links).toEqual(["https://example.com/live.m3u8", "http://example.com/x"]);
  expect(dropped.rejected).toEqual(expectedRejected);

  if (osPlatform() !== "windows") {
    // Leniency recorded for P1.1: a bad escape decodes literally and `file:`
    // decodes to the root on POSIX, so the intake must `stat` what it gets.
    expect(extractDroppedLocalPaths({ uris: ["file:///%zz", "file:"] }).localPaths).toEqual([
      "/%zz",
      "/",
    ]);

    // M7 — the two lenient forms the report claims, asserted (a relative
    // `file:` path gains a leading slash; only a non-local host throws).
    expect(extractDroppedLocalPaths({ uris: ["file:relative/path"] }).localPaths).toEqual([
      "/relative/path",
    ]);
    expect(extractDroppedLocalPaths({ uris: ["file://nas/share/clip.mp4"] }).rejected).toEqual([
      "file://nas/share/clip.mp4",
    ]);
  }

  // A `#` inside a path must be encoded before it becomes a URL: the raw
  // form would parse as a fragment.
  const encoded = extractDroppedLocalPaths({
    uris: [
      osPlatform() === "windows" ? "file:///C:/tmp/hash%23tag.mkv" : "file:///tmp/hash%23tag.mkv",
    ],
  });
  expect(encoded.localPaths).toEqual([absNativePath("/tmp/hash#tag.mkv")]);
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
