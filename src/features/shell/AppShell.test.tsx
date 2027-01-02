// Pure headless tests of the integrated `AppShell` over `createMemoryShellDeps`
// via `AppShellPreview.tsx`. All OS side-effect ports are memory ports or spies,
// and every observation goes through rendered `<Text>` testIDs in the app VM
// (`app.texts()` / `app.shows()`), never cross-VM spy imports.

import { platform as osPlatform } from "os";
import { type App, expect, open, test } from "nsh/test";

import { fileKeyOf } from "../libraryTools";

const PREVIEW = "./AppShellPreview.tsx";

async function openPreview(): Promise<App> {
  return open(PREVIEW, { platform: "macos", width: 1440, height: 960 });
}

async function closePreview(app: App): Promise<void> {
  try {
    await app.window("shell-preview").pressClose();
  } catch {
    // Window already closed.
  }
  app.dispose();
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function untilLocal(app: App, cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      const status = app.texts().filter((t) => t.startsWith("grid=") || t.includes("fetches=") || t.startsWith("mediaNotice=") || t.includes("dialogs="));
      throw new Error(`timed out after ${ms}ms waiting for ${label} (status=${JSON.stringify(status)})`);
    }
    await localPause(25);
  }
}

function lineOf(app: App, testId: string): string {
  if (!app.shows(`id:${testId}`)) return "";
  return app.texts().find((t) => matchesLine(testId, t)) ?? "";
}

function matchesLine(testId: string, text: string): boolean {
  switch (testId) {
    case "shell-state-details":
      return text.includes("dialogs=");
    case "shell-status":
      return text.includes("intent=");
    case "shell-decode-options":
      return text.startsWith("decodeOptions=");
    case "shell-probe":
      return text.includes("fetches=");
    case "shell-bookmark-count":
      return text.startsWith("bookmarks=");
    case "shell-checkup-summary":
      return text.startsWith("checkup=");
    case "shell-update-state":
      return text.startsWith("updateMsg=");
    case "shell-grid-view":
      return text.startsWith("grid=");
    case "shell-media-notice":
      return text.startsWith("mediaNotice=");
    default:
      return false;
  }
}

/**
 * Open the Settings Hub (issue #87: the empty canvas's gear, else `⌘,`).
 *
 * A fresh preview window has no cells, so its empty state carries the one gear
 * button; every window that already plays videos has no persistent chrome and
 * reaches the Hub through the shipped `Settings…` shortcut.
 */
async function openHub(app: App): Promise<void> {
  if (app.shows("id:shell-open-settings")) await app.press("id:shell-open-settings");
  else await app.keyboard.press("mod+,");
  await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "Settings Hub");
}

/** Open the Hub on one page through its index button. */
async function openHubPage(app: App, page: string): Promise<void> {
  await openHub(app);
  await app.press(`id:settings-nav-${page}`);
}

/** Close the Hub with its one primary action. */
async function closeHub(app: App): Promise<void> {
  await app.press("id:settings-hub-done");
  await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "Settings Hub closed");
}

/**
 * Press one of the three open-media buttons and close the Hub again.
 *
 * They live on the Library page since issue #87 (the removed transport strip
 * used to hold them), and the Hub must be closed before the canvas can take a
 * press or a hover.
 */
async function pressMediaAction(app: App, testId: string): Promise<void> {
  await openHubPage(app, "library");
  await untilLocal(app, () => app.shows(`id:${testId}`), 15_000, `the library page's ${testId}`);
  await app.press(`id:${testId}`);
  await closeHub(app);
}

function deleteButtonId(): string {
  const key = fileKeyOf("/tmp/np-shell-demo/movie-a.mp4");
  return `${key}-15000`.replace(/[^A-Za-z0-9._-]/g, "_");
}

test("integrated shell mounts clean with dialogs closed, decode pool cap set and zero startup fetches", async () => {
  const app = await openPreview();
  try {
    // The shipped window is the player only (ADR 0032): no header card, no
    // option toolbar, no intake card — those live in the Settings Hub.
    expect(app.shows("id:playback-canvas")).toBe(true);
    // Issue #87: the 44 pt transport strip is gone, and the canvas fills the
    // window instead of sitting above a bar.
    expect(app.shows("id:player-transport-bar")).toBe(false);
    expect(app.shows("id:shell-card")).toBe(false);
    expect(app.shows("id:intake-panel")).toBe(false);
    expect(app.shows("id:shell-move-to-trash")).toBe(false);
    // The developer probes stay readable in the test host's overlay.
    const expectedAutoHwdec = osPlatform() === "macos" ? "videotoolbox-copy" : "auto-copy";
    expect(lineOf(app, "shell-decode-options")).toContain(`"hwdec":"${expectedAutoHwdec}"`);
    expect(lineOf(app, "shell-decode-options")).toContain('"hwdec-extra-frames":"0"');
    expect(lineOf(app, "shell-state-details")).toContain("dialogs=none");
    expect(lineOf(app, "shell-probe")).toContain("fetches=0");
    expect(lineOf(app, "shell-probe")).toContain("keymap:bind");
    expect(lineOf(app, "shell-bookmark-count")).toBe("bookmarks=0");

    // The Library page owns intake and the (here enabled) Trash action.
    await openHubPage(app, "library");
    await untilLocal(app, () => app.shows("id:intake-panel"), 15_000, "intake panel inside the Hub");
    expect(app.enabled("id:shell-move-to-trash")).toBe(true);
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }
  } finally {
    await closePreview(app);
  }
});

test("shell intake toolbar buttons call injected intake ports and summarize plans", async () => {
  const app = await openPreview();
  try {
    await openHubPage(app, "library");
    await untilLocal(app, () => app.shows("id:shell-add-files"), 15_000, "the library page's Add Files");
    const pressFiles = app.press("id:shell-add-files").catch(() => {});
    await untilLocal(app, () => lineOf(app, "shell-status").includes("plan with 1 placement"), 15_000, "files intake summary");
    expect(lineOf(app, "shell-status")).toContain("intent=toolbar:addFiles");
    expect(lineOf(app, "shell-probe")).toContain("intake:files");
    await Promise.race([pressFiles, localPause(2_000)]);

    const pressFolder = app.press("id:shell-add-folder").catch(() => {});
    await untilLocal(app, () => lineOf(app, "shell-status").includes("plan with 2 placements"), 15_000, "folder intake summary");
    expect(lineOf(app, "shell-status")).toContain("intent=toolbar:addFolder");
    expect(lineOf(app, "shell-probe")).toContain("intake:folder");
    await Promise.race([pressFolder, localPause(2_000)]);
  } finally {
    await closePreview(app);
  }
});

test("Settings and Checkup dialogs mount and run Checkup entirely against fakes", async () => {
  const app = await openPreview();
  try {
    await openHub(app);
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }

    // Checkup is the Diagnostics page's action: the Hub closes first.
    await openHubPage(app, "system");
    await untilLocal(app, () => app.shows("id:shell-open-checkup"), 15_000, "Checkup button on the system page");
    await app.press("id:shell-open-checkup");
    await untilLocal(app, () => app.shows("id:checkup-dialog"), 15_000, "Checkup dialog");
    expect(app.shows("id:settings-dialog")).toBe(false);
    const before = lineOf(app, "shell-checkup-summary");
    await app.press("id:checkup-run");
    await untilLocal(
      app,
      () => lineOf(app, "shell-checkup-summary") !== before && !lineOf(app, "shell-checkup-summary").includes("Not run"),
      15_000,
      "Checkup summary produced by fake diagnostics",
    );
    await app.press("id:checkup-copy-report");
    await untilLocal(app, () => lineOf(app, "shell-probe").includes("checkupCopy:"), 15_000, "clipboard spy called");
    await app.press("id:checkup-close");
    await untilLocal(app, () => !app.shows("id:checkup-dialog"), 15_000, "Checkup closed");
  } finally {
    await closePreview(app);
  }
});

test("Bookmarks and Bookmark Library share one BookmarkController with working Add, Delete, Undo and safe Export", async () => {
  const app = await openPreview();
  try {
    // A quick action: adding a bookmark keeps the Hub open, and the probe
    // outside the Hub updates while it is.
    await openHubPage(app, "library");
    await app.press("id:shell-add-bookmark");
    await untilLocal(app, () => lineOf(app, "shell-bookmark-count") === "bookmarks=1", 15_000, "bookmark added");
    expect(app.shows("id:settings-dialog")).toBe(true);

    await app.press("id:shell-open-bookmarks");
    await untilLocal(app, () => app.shows("id:shell-bookmarks-dialog"), 15_000, "Bookmarks dialog");
    expect(app.shows("id:settings-dialog")).toBe(false);
    const delId = `id:bookmarks-delete-${deleteButtonId()}`;
    await untilLocal(app, () => app.shows(delId), 15_000, `bookmark delete button ${delId}`);
    await app.press(delId);
    await untilLocal(app, () => lineOf(app, "shell-bookmark-count") === "bookmarks=0", 15_000, "bookmark deleted");

    await app.press("id:bookmarks-undo");
    await untilLocal(app, () => lineOf(app, "shell-bookmark-count") === "bookmarks=1", 15_000, "bookmark undo restored");
    await app.press("id:bookmarks-done");
    await untilLocal(app, () => !app.shows("id:shell-bookmarks-dialog"), 15_000, "Bookmarks closed");

    await openHubPage(app, "library");
    await app.press("id:shell-open-bookmark-library");
    await untilLocal(app, () => app.shows("id:bookmark-library-dialog"), 15_000, "Bookmark Library dialog");
    // The bookmark created above is visible in the shared library dialog too.
    expect(app.texts().some((t) => t.includes("Bookmark 1") || t.includes("movie-a"))).toBe(true);
    await app.press("id:library-export");
    await untilLocal(app, () => lineOf(app, "shell-probe").includes("libraryExport:"), 15_000, "export spy called");
    await app.press("id:library-done");
    await untilLocal(app, () => !app.shows("id:bookmark-library-dialog"), 15_000, "Bookmark Library closed");
  } finally {
    await closePreview(app);
  }
});

test("Grid Template Manager applies a built-in preset through the real Rust planner", async () => {
  const app = await openPreview();
  try {
    await openHubPage(app, "grid");
    await app.press("id:shell-open-templates");
    await untilLocal(app, () => app.shows("id:grid-templates-dialog"), 15_000, "Grid Templates dialog");
    await untilLocal(app, () => app.shows("id:grid-preset-1-5"), 15_000, "1 + 5 preset visible");
    let asked = 0;
    app.onDialog((dialog) => {
      asked += 1;
      const nonCancel = dialog.buttons.find((b) => b !== "Cancel");
      return nonCancel ?? dialog.buttons[0] ?? null;
    });
    try {
      await app.press("id:grid-preset-1-5");
      await untilLocal(app, () => lineOf(app, "shell-grid-view").includes("applyRes=1 + 5=true"), 15_000, `applyBuiltIn resolved true (asked=${asked}, line=${lineOf(app, "shell-grid-view")})`);
    expect(lineOf(app, "shell-grid-view")).toContain("0,0,2,2");
    } finally {
      app.onDialog(() => null);
    }
    await app.press("id:grid-templates-close");
    await untilLocal(app, () => !app.shows("id:grid-templates-dialog"), 15_000, "Grid Templates closed");
  } finally {
    await closePreview(app);
  }
});

test("Keymap Editor filters real rows by search and unbinds store cleanly on unmount", async () => {
  const app = await openPreview();
  try {
    expect(lineOf(app, "shell-probe")).toContain("keymap:bind");
    await openHubPage(app, "shortcuts");
    await app.press("id:shell-open-shortcuts");
    await untilLocal(app, () => app.shows("id:keymap-list"), 15_000, "Keymap list");
    await untilLocal(app, () => app.count("role:button[Change]") > 3, 15_000, "keymap Change buttons rendered");
    const beforeCount = app.count("role:button[Change]");
    await app.type("label:Search", "volume");
    await untilLocal(
      app,
      () => app.count("role:button[Change]") > 0 && app.count("role:button[Change]") < beforeCount,
      15_000,
      "search narrowed visible Change buttons",
    );
    expect(app.texts().some((t) => t.toLowerCase().includes("volume"))).toBe(true);
    await app.press("id:keymap-done");
    await untilLocal(app, () => !app.shows("id:keymap-list"), 15_000, "Keymap closed");
  } finally {
    await closePreview(app);
  }
});

test("Decoding & Playback section switches hwdec to Software with extra-frames=0 and toggles Now Playing memory session", async () => {
  const app = await openPreview();
  try {
    await openHubPage(app, "decoding");
    await untilLocal(app, () => app.shows("id:decode-mode"), 15_000, "the decoding page");

    await app.press("id:decode-mode >> nth=0");
    await app.waitFor("text:Software");
    await app.press("text:Software >> nth=0");
    await untilLocal(app, () => lineOf(app, "shell-decode-options").includes('"hwdec":"no"'), 15_000, "software hwdec options");
    expect(lineOf(app, "shell-decode-options")).toContain('"hwdec-extra-frames":"0"');

    const initiallyEnabled = lineOf(app, "shell-state-details").includes("mediaEnabled=true");
    const afterFirst = !initiallyEnabled;
    await app.press("label:Control playback with media keys globally");
    await untilLocal(
      app,
      () => lineOf(app, "shell-state-details").includes(`mediaEnabled=${String(afterFirst)}`),
      15_000,
      `media session first toggle to ${String(afterFirst)}`,
    );
    await app.press("label:Control playback with media keys globally");
    await untilLocal(
      app,
      () => lineOf(app, "shell-state-details").includes(`mediaEnabled=${String(initiallyEnabled)}`),
      15_000,
      `media session second toggle back to ${String(initiallyEnabled)}`,
    );

    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }
  } finally {
    await closePreview(app);
  }
});

test("Language & Updates runs a manual update check against fake fetcher and never auto-fetches at startup", async () => {
  const app = await openPreview();
  try {
    expect(lineOf(app, "shell-probe")).toContain("fetches=0");
    await openHubPage(app, "language");
    await untilLocal(app, () => app.shows("id:update-check-now"), 15_000, "the language page's update card");
    await app.press("id:update-check-now");
    await untilLocal(app, () => lineOf(app, "shell-probe").includes("fetches=1"), 15_000, "one manual fetch made");
    await untilLocal(app, () => lineOf(app, "shell-update-state").includes("updateOffer=0.2.0"), 15_000, "update offer parsed");
    // Close the feature's update notice dialog if it presented one, then close shell dialog.
    if (app.shows("id:update-later")) {
      await app.press("id:update-later");
      await localPause(50);
    }
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }
    expect(lineOf(app, "shell-probe")).toContain("fetches=1");
  } finally {
    await closePreview(app);
  }
});

test("Window close runs shell cleanup so a fresh mount starts with zero leftover state", async () => {
  const first = await openPreview();
  try {
    await openHubPage(first, "library");
    await first.press("id:shell-add-bookmark");
    await untilLocal(first, () => lineOf(first, "shell-bookmark-count") === "bookmarks=1", 15_000, "bookmark added in first mount");
    await closeHub(first);
    expect(lineOf(first, "shell-probe")).toContain("fetches=0");
  } finally {
    await closePreview(first);
  }

  const second = await openPreview();
  try {
    expect(lineOf(second, "shell-bookmark-count")).toBe("bookmarks=0");
    expect(lineOf(second, "shell-probe")).toContain("fetches=0");
    expect(lineOf(second, "shell-probe")).toContain("openSettingsHandles=1");
    expect(lineOf(second, "shell-state-details")).toContain("dialogs=none");
    expect(lineOf(second, "shell-probe")).toContain("keymap:bind");
  } finally {
    await closePreview(second);
  }
});

test("Credits dialog opens Crowdin link through injected OpenUrlPort and never opens a browser", async () => {
  const app = await openPreview();
  try {
    await openHubPage(app, "system");
    await app.press("id:shell-open-credits");
    await untilLocal(app, () => app.shows("id:translations-credits"), 15_000, "Credits dialog");
    expect(app.shows("id:credits-crowdin-url")).toBe(true);
    await app.press("text:Crowdin");
    await untilLocal(app, () => lineOf(app, "shell-state-details").includes("url=https://crowdin.com"), 15_000, "Crowdin URL recorded in status");
    expect(lineOf(app, "shell-probe")).toContain("openUrl:https://crowdin.com");
    await app.press("id:translations-credits >> text:Done");
    await untilLocal(app, () => !app.shows("id:translations-credits"), 15_000, "Credits dialog closed");
  } finally {
    await closePreview(app);
  }
});

test("Legacy Import manual open presents review dialog over memory port and closes cleanly", async () => {
  const app = await openPreview();
  try {
    expect(app.shows("id:legacy-import-dialog")).toBe(false);
    await openHubPage(app, "system");
    await app.press("id:shell-open-legacy-import");
    await untilLocal(app, () => app.shows("id:legacy-import-dialog"), 15_000, "Legacy Import dialog visible");
    if (app.shows("id:legacy-import-cancel")) {
      await app.press("id:legacy-import-cancel");
    } else if (app.shows("id:legacy-import-close")) {
      await app.press("id:legacy-import-close");
    }
    await untilLocal(app, () => !app.shows("id:legacy-import-dialog"), 15_000, "Legacy Import dialog closed");
  } finally {
    await closePreview(app);
  }
});

test("preview host opts into the diagnostics footer, keeps all nine probe lines and scrolls its workspace", async () => {
  const app = await openPreview();
  try {
    // The test host is the ONE place the probe card is mounted (ADR 0029), so
    // every `lineOf` assertion above stays non-vacuous.
    expect(app.shows("id:shell-diagnostics")).toBe(true);
    expect(app.shows("id:shell-footer-status")).toBe(false);
    for (const id of [
      "shell-status",
      "shell-state-details",
      "shell-decode-options",
      "shell-grid-view",
      "shell-bookmark-count",
      "shell-checkup-summary",
      "shell-update-state",
      "shell-probe",
      "shell-media-notice",
    ]) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    expect(lineOf(app, "shell-status")).toContain("intent=none");
    expect(lineOf(app, "shell-decode-options")).toContain("decodeOptions=");
    expect(lineOf(app, "shell-media-notice")).toContain("mediaNotice=");
    // The player-only window: no header card, no workspace scroll.
    expect(app.shows("id:shell-workspace-scroll")).toBe(false);
    expect(app.shows("id:shell-card")).toBe(false);
    expect(app.shows("id:playback-canvas")).toBe(true);
    // Issue #87: the strip is gone, so the canvas is the whole window.
    expect(app.shows("id:player-transport-bar")).toBe(false);
    // The test host measures the same full-height canvas a user gets: the probe
    // overlay is absolute, never a flex row (ADR 0029, ADR 0032 §4).
    const previewCanvas = app.layout("id:playback-canvas");
    const previewColumn = app.layout("id:shell-main-column");
    expect(previewCanvas).not.toBeNull();
    expect(previewColumn).not.toBeNull();
    if (previewCanvas !== null && previewColumn !== null) {
      // The canvas equals the content column (the native files' invariant).
      expect(previewCanvas.height).toBe(previewColumn.height);
      expect(previewCanvas.height).toBeGreaterThanOrEqual(960 - 4);
      expect(previewCanvas.y).toBeLessThanOrEqual(2);
    }
    expect(app.shows("id:shell-active-cell")).toBe(true);
    expect(app.shows("id:playback-engine-status")).toBe(false);
    // Intake is the Library page's card, not part of the window.
    expect(app.shows("id:intake-panel")).toBe(false);
    await openHubPage(app, "library");
    await untilLocal(app, () => app.shows("id:intake-panel"), 15_000, "intake panel inside the Hub");
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }
  } finally {
    await closePreview(app);
  }
});

// -- the playback canvas (issue #79) ---------------------------------------
//
// Appended additive tests: they read the stage through the rendered
// `playback-*` lines, so nothing here touches the in-memory bridge directly
// (an app VM's modules are not the test VM's).

/** The `playback-engine-status` line (`sources=1 loaded=1 frames=yes playing=1`). */
function playbackEngineLine(app: App): string {
  return app.texts().find((text) => text.startsWith("sources=")) ?? "";
}

/** The `shell-active-cell` line (`active=c1 · cells=1`). */
function activeCellLine(app: App): string {
  return app.texts().find((text) => text.startsWith("active=")) ?? "";
}

/**
 * Reveal the canvas's global control bar (issue #89).
 *
 * The bar — the summary sentence, the two group toggles and Close All — is
 * mounted only when the pointer is in the canvas's top band, so every reader of
 * `playback-canvas-summary` (and every press on `shell-close-all`) reveals it
 * first. The pointer stays there until another pointer step moves it.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await untilLocal(app, () => app.shows("id:playback-summary-pill"), 5_000, "the top control bar");
}

test("the canvas opens an intake plan's file into a cell, pauses it and closes it", async () => {
  const app = await openPreview();
  try {
    // The empty stage offers the three ways in, and no cell exists yet.
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.shows("id:canvas-open-folder")).toBe(true);
    expect(app.shows("id:canvas-open-playlist")).toBe(true);
    expect(activeCellLine(app)).toContain("cells=0");
    expect(playbackEngineLine(app)).toBe("");

    await pressMediaAction(app, "shell-add-files");
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=1"),
      15_000,
      `one canvas cell (active=${activeCellLine(app)})`,
    );
    // The cell is on the stage and the empty state is gone.
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(app.shows("id:canvas-hit-c1")).toBe(true);
    expect(app.shows("id:canvas-open-files")).toBe(false);
    // The active-cell line names the cell the cell id says.
    expect(activeCellLine(app)).toContain("active=c1");

    // The engine status line reports one loaded, playing source (the memory
    // bridge reports a complete simulated status, so this is not vacuous).
    await untilLocal(
      app,
      () => playbackEngineLine(app).includes("loaded=1"),
      15_000,
      `a loaded source (status=${playbackEngineLine(app)})`,
    );
    expect(playbackEngineLine(app)).toContain("sources=1");
    expect(playbackEngineLine(app)).toContain("frames=yes");
    expect(playbackEngineLine(app)).toContain("playing=1");
    // The summary sentence lives in the global bar now (issue #89), so it is
    // read with the bar revealed.
    await revealTopControls(app);
    expect(app.texts()).toContain("1 video playing");

    // Play/pause: the pointer arrives on the cell (the overlay's own show
    // rule), then its Play/Pause control is pressed.
    await app.hover("id:canvas-hit-c1");
    await app.wait(450);
    if (app.shows("id:overlay-play-pause-c1")) {
      await app.press("id:overlay-play-pause-c1");
    } else {
      await app.press("id:canvas-hit-c1");
    }
    await untilLocal(
      app,
      () => playbackEngineLine(app).includes("playing=0"),
      15_000,
      `the cell paused (status=${playbackEngineLine(app)})`,
    );
    await revealTopControls(app);
    expect(app.texts()).toContain("1 video paused");

    // Close All (in the revealed bar) empties the stage again.
    await app.press("id:shell-close-all");
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=0"),
      15_000,
      `no cells (active=${activeCellLine(app)})`,
    );
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    expect(playbackEngineLine(app)).toBe("");
    // The status line still reports the intake outcome as one clean sentence.
    expect(lineOf(app, "shell-status")).toContain("Open files: plan with 1 placement");
  } finally {
    await closePreview(app);
  }
});

test("the canvas lays a folder's placements out as two cells with real rectangles", async () => {
  const app = await openPreview();
  try {
    await pressMediaAction(app, "shell-add-folder");
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=2"),
      15_000,
      `two canvas cells (active=${activeCellLine(app)})`,
    );
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(app.shows("id:canvas-cell-c2")).toBe(true);
    // Both sources are open and playing, and the summary counts them.
    await untilLocal(
      app,
      () => playbackEngineLine(app).includes("playing=2"),
      15_000,
      `both cells playing (status=${playbackEngineLine(app)})`,
    );
    expect(playbackEngineLine(app)).toContain("sources=2");
    expect(playbackEngineLine(app)).toContain("loaded=2");
    await revealTopControls(app);
    expect(app.texts()).toContain("2 videos playing");

    // Closing one cell leaves the other playing. The pointer arrives first, so
    // the cell's overlay is up and its Close is the control the press lands on.
    await app.hover("id:canvas-hit-c1");
    await app.wait(450);
    await app.press("id:overlay-close-c1");
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=1"),
      15_000,
      `one cell after closing the first (active=${activeCellLine(app)})`,
    );
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    expect(app.shows("id:canvas-cell-c2")).toBe(true);
    expect(playbackEngineLine(app)).toContain("sources=1");
  } finally {
    await closePreview(app);
  }
});

test("the Hub's Library page exposes Open Playlist and the stage's own buttons drive the same ports", async () => {
  const app = await openPreview();
  try {
    // Issue #87: the three open-media buttons sit on the Hub's Library page,
    // together with the intake card and the Trash action.
    await openHubPage(app, "library");
    await untilLocal(app, () => app.shows("id:shell-open-playlist"), 15_000, "the library page's Open Playlist");
    expect(app.enabled("id:shell-open-playlist")).toBe(true);
    expect(app.shows("id:shell-add-files")).toBe(true);
    expect(app.shows("id:shell-add-folder")).toBe(true);
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }

    // The stage's Open Folder button runs the same intake port as the Hub.
    await app.press("id:canvas-open-folder");
    await untilLocal(
      app,
      () => lineOf(app, "shell-probe").includes("intake:folder"),
      15_000,
      "the canvas's Open Folder reached the intake port",
    );
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=2"),
      15_000,
      `two cells from the canvas button (active=${activeCellLine(app)})`,
    );
  } finally {
    await closePreview(app);
  }
});

test("closing the window with cells open leaves a fresh mount with an empty canvas", async () => {
  const first = await openPreview();
  try {
    await pressMediaAction(first, "shell-add-files");
    await untilLocal(
      first,
      () => activeCellLine(first).includes("cells=1"),
      15_000,
      "one cell in the first mount",
    );
  } finally {
    await closePreview(first);
  }

  const second = await openPreview();
  try {
    // A clean store: no active cell, no slots, and the empty stage.
    expect(activeCellLine(second)).toBe("active=none · cells=0");
    expect(second.shows("id:canvas-open-files")).toBe(true);
    expect(second.shows("id:canvas-cell-c1")).toBe(false);
    expect(playbackEngineLine(second)).toBe("");
    expect(lineOf(second, "shell-probe")).toContain("openSettingsHandles=1");
  } finally {
    await closePreview(second);
  }
});

// -- icon-only controls (issue #81) ----------------------------------------
//
// The same controls as above, now drawn as `src/ui` `Icon` glyphs inside
// icon-only buttons. Every row keeps its old `testID`, `accessibilityLabel`
// and press handler, and this test presses them for real, so it proves the
// glyph swap did not cost a control its semantics or its hit area.

test("the theme toggle and toolbar draw ui/Icon glyphs while icon-only cell bars still take presses", async () => {
  const app = await openPreview();
  try {
    // Issue #87: the empty canvas keeps ONE icon-only control (the gear); the
    // three open-media glyphs moved to the Hub's Library page.
    expect(app.shows("id:icon-shell-open-settings")).toBe(true);
    expect(app.enabled("id:shell-open-settings")).toBe(true);
    for (const id of ["icon-shell-add-files", "icon-shell-add-folder", "icon-shell-open-playlist"]) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }
    await openHubPage(app, "library");
    for (const id of ["icon-shell-add-files", "icon-shell-add-folder", "icon-shell-open-playlist"]) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }

    // The theme toggle is one icon-only button on the Hub's General page, and
    // its visible scheme label stays beside it.
    await openHub(app);
    expect(app.shows("id:icon-theme-toggle")).toBe(true);
    expect(app.enabled("id:theme-toggle")).toBe(true);
    const schemeNow = (): string => app.texts().find((text) => text.startsWith("Appearance: ")) ?? "";
    const before = schemeNow();
    expect(["Appearance: Light", "Appearance: Dark"]).toContain(before);
    const flipped = before === "Appearance: Light" ? "Appearance: Dark" : "Appearance: Light";
    await app.press("id:theme-toggle");
    await untilLocal(app, () => schemeNow() === flipped, 15_000, `the scheme label flipped to ${flipped}`);
    await app.press("id:theme-toggle");
    await untilLocal(app, () => schemeNow() === before, 15_000, `the scheme label flipped back to ${before}`);

    // Each page's action keeps its `icon-…` glyph: navigating to the page is
    // what mounts it, so this also proves the one-active-page rule.
    await app.press("id:settings-nav-system");
    await untilLocal(app, () => app.shows("id:icon-shell-open-checkup"), 15_000, "the checkup page icon");
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:icon-shell-add-bookmark"), 15_000, "the add-bookmark icon");
    await app.press("id:settings-nav-grid");
    await untilLocal(app, () => app.shows("id:icon-shell-open-templates"), 15_000, "the templates icon");
    await app.press("id:settings-nav-shortcuts");
    await untilLocal(app, () => app.shows("id:icon-shell-open-shortcuts"), 15_000, "the shortcuts icon");
    // Every page also draws its own index glyph.
    for (const page of ["general", "playback", "audio", "decoding", "overlay", "mouse", "grid", "library", "shortcuts", "language", "system"]) {
      expect(app.shows(`id:icon-settings-nav-${page}`)).toBe(true);
    }
    if (app.shows("id:settings-hub-done")) {
      await closeHub(app);
    }

    // A cell's bars are icon-only too, and their presses still reach the engine.
    await pressMediaAction(app, "shell-add-files");
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=1"),
      15_000,
      `one canvas cell (active=${activeCellLine(app)})`,
    );
    for (const id of [
      "icon-overlay-play-pause-c1",
      "icon-overlay-mute-c1",
      "icon-overlay-close-c1",
      "icon-overlay-single-c1",
    ]) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    await app.press("id:overlay-play-pause-c1");
    await untilLocal(
      app,
      () => playbackEngineLine(app).includes("playing=0"),
      15_000,
      `the cell paused from its Play icon (status=${playbackEngineLine(app)})`,
    );
    await app.press("id:overlay-close-c1");
    await untilLocal(
      app,
      () => activeCellLine(app).includes("cells=0"),
      15_000,
      `the cell closed from its Close icon (active=${activeCellLine(app)})`,
    );
    expect(app.shows("id:canvas-open-files")).toBe(true);
  } finally {
    await closePreview(app);
  }
});

test("per-cell icon buttons update their label and glyph binding after play-pause and mute presses", async () => {
  const app = await openPreview();
  try {
    await pressMediaAction(app, "shell-add-files");
    await untilLocal(
      app,
      () => playbackEngineLine(app).includes("playing=1"),
      15_000,
      `one cell playing (status=${playbackEngineLine(app)})`,
    );

    // The label, tooltip and glyph of the icon-only Play/Pause control all read
    // the same `cellNow()?.paused` expression. A stale binding would leave the
    // label "Pause" forever (the pre-fix regression), so this label flip is the
    // end-to-end proof that the per-cell read is signal-tracked.
    const playPauseLabel = (): string => app.accessibility("id:overlay-play-pause-c1")?.label ?? "";
    expect(playPauseLabel()).toBe("Pause");

    await app.press("id:overlay-play-pause-c1");
    await untilLocal(
      app,
      () => playbackEngineLine(app).includes("playing=0"),
      15_000,
      `the cell paused (status=${playbackEngineLine(app)})`,
    );
    await untilLocal(
      app,
      () => playPauseLabel() === "Play",
      5_000,
      "the icon button's label followed the cell into Play",
    );
    expect(playPauseLabel()).toBe("Play");

    // Resuming flips it back, so the binding tracks both directions.
    await app.press("id:overlay-play-pause-c1");
    await untilLocal(
      app,
      () => playPauseLabel() === "Pause",
      15_000,
      "the icon button's label followed the cell back into Pause",
    );
    expect(playbackEngineLine(app)).toContain("playing=1");

    // The Mute control shares the same `cellNow()` binding (`muted` drives its
    // `volume-2`/`volume-x` glyph); its presses stay live and keep its label.
    expect(app.enabled("id:overlay-mute-c1")).toBe(true);
    await app.press("id:overlay-mute-c1");
    await untilLocal(
      app,
      () => app.enabled("id:overlay-mute-c1"),
      5_000,
      "the mute icon button stayed enabled after its press",
    );
    expect(app.accessibility("id:overlay-mute-c1")?.label).toBe("Mute or unmute cell");
    expect(app.shows("id:icon-overlay-mute-c1")).toBe(true);
  } finally {
    await closePreview(app);
  }
});
