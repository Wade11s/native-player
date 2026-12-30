// Native visual acceptance for issue #91: the HIDDEN macOS title bar, so the
// dark video canvas is the window's top edge (ADR 0036).
//
// What only a real AppKit window can prove, and this file proves it on the
// production `App.tsx` with real `libmpv` sources:
//
// 1. The root window has no system title bar strip: `playback-canvas` starts at
//    the window's top edge (`y = 0`) and fills the whole content viewport, so
//    the light strip and the `video-bg` seam are gone in BOTH appearances.
// 2. The hidden bar's own drag band is there, at the canvas's top edge, the
//    bar's height (28 pt) tall and exactly as wide as the canvas — the window
//    stays draggable where the system bar used to be.
// 3. The system traffic lights keep their place: the top-left cell's title pill
//    starts AFTER them (`titleBar().left` + a gap) and never runs into that
//    cell's own Mute/Close buttons.
// 4. Issue #89's top bar still reveals over the drag band (no dead zone) and
//    the four sources keep playing with the bar hidden again.
//
// Safety, on both modes:
//
// - Every source opens `playbackSilent: true` (`ao=null`), so a run is silent.
// - `nativePlayback` comes with the launch overrides of ADR 0028 §4: a unique
//   `/tmp` data dir, no Now Playing centers, no legacy scan, no native panels,
//   no browser hand-offs, no quit.
// - On pure headless (GitHub's `check`) `isTargetHost()` is false and the test
//   returns **before** opening the app: no libmpv, no clip enumeration, no PNG.
// - Captures go to `/tmp/np-i91-visual-evidence/` (the orchestrator creates the
//   directory, reviews the PNGs and commits curated copies under
//   `docs/screenshots/window-titlebar/`). Every PNG is asserted to be a real
//   image, never a blank frame.
//
// The dropped paths are this checkout's own generated clips, found from the
// test module's absolute URL (`import.meta.url`): a test VM has no `cwd` and no
// filesystem grant, and under `--target` it may not call a native module.

import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-i91-visual-evidence";
/** A real canvas screenshot is far larger than this; a blank frame is not. */
const MIN_PNG_BYTES = 10_000;
/**
 * The per-step wait budgets, in ms.
 *
 * A single `test(..., 240_000)` runs this whole file, so every wait along one
 * straight-line path adds up. Each number is generous for what it waits for on
 * a local Mac with real `libmpv`, and the actual call graph is counted here:
 *
 * ```text
 * openFourClips   30_000 x 3  =  90_000   four cells; four sources playing;
 *                                         four playing again in the dark
 * topBar           1_500 x 5  =   7_500   gone at rest, reveal (anchor),
 *                                         reveal (cell band), reveal (dark),
 *                                         gone again after the dark capture
 * hubOpen          8_000 x 2  =  16_000   `openHub` runs inside the two `setAppearance` calls
 * hubClose         8_000 x 2  =  16_000   `closeHub` runs inside the same two closings
 * appearance       6_000 x 2  =  12_000   worst case: both Light and Dark flip
 *                     total   = 141_500   inner `untilLocal`/`untilSummary` budgets
 * ```
 *
 * Fixed waits outside those loop budgets: three `parkPointer` calls add
 * 3 x 600 ms = 1_800 ms, two `settleFrames` calls 2 x 1_500 ms = 3_000 ms, four
 * direct `revealTopControls` calls (lines calling it directly, excluding the
 * per-iteration call inside `untilSummary`, which is already bounded by that
 * loop's `openFourClips` budget) 4 x 40 ms = 160 ms, and `finally` adds one
 * `localPause(200)` = 200 ms — fixed total 5_160 ms, so 146_660 ms in all
 * (~93.3 s of headroom before the 240 s outer timeout; each polling loop's
 * single-iteration sleep overshoot also stays well inside that margin).
 */
const BUDGET = {
  /** Four real `libmpv` sources opening, and their own playing state. */
  openFourClips: 30_000,
  /** The global top bar's reveal, and its 250 ms hide grace plus IPC. */
  topBar: 1_500,
  /** The Settings Hub's dialog mounting. */
  hubOpen: 8_000,
  /** The Settings Hub's dialog unmounting. */
  hubClose: 8_000,
  /** One appearance flip and its label repaint. */
  appearance: 6_000,
} as const;
/** The window this file opens, in points (the shipped default). */
const WINDOW_WIDTH = 1440;
const WINDOW_HEIGHT = 900;

/**
 * Whether this run is a native `--target` one.
 *
 * On pure headless a native module call works (`GridEngine` runs in the runner),
 * so `defaults()` succeeds and this answers `false`. Under `--target` a test
 * file may not call a native module and NSH refuses with a message naming
 * `--target`; that is the one error this treats as "native host".
 */
function isTargetHost(): boolean {
  try {
    GridEngine.defaults();
    return false;
  } catch (error) {
    const message = String((error as { message?: string }).message ?? error);
    if (message.includes("is not available in the test file under --target")) return true;
    throw error;
  }
}

async function nativeHost(app: App): Promise<boolean> {
  try {
    const probe = await app.screenshot();
    return probe.length > 0;
  } catch (error) {
    const message = String((error as { message?: string }).message ?? error);
    if (message.includes("needs a real platform") || message.includes("ERR_NSH_TEST_UNSUPPORTED")) {
      return false;
    }
    throw error;
  }
}

/** This checkout's root, from the test module's own absolute path. */
function repoRoot(): string {
  const url = import.meta.url;
  const path = url.startsWith("file://")
    ? decodeURIComponent(url.slice("file://".length))
    : decodeURIComponent(url.replace(/^asset:/, ""));
  const marker = "/src/features/";
  const at = path.indexOf(marker);
  return at >= 0 ? path.slice(0, at) : path.slice(0, path.lastIndexOf("/"));
}

/** The `file:` URL Finder drags for one of this checkout's generated clips. */
function clipUrl(name: string): string {
  return pathToFileURL(`${repoRoot()}/testdata/${name}`).href;
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** `ShellLaunchOverrides` (ADR 0028 §4) with a unique `/tmp` data directory. */
function safeLaunch(tag: string): Record<string, string | boolean> {
  return {
    dataDir: `/tmp/np-i91-titlebar-${tag}-${crypto.randomUUID()}`,
    nativeMediaSession: false,
    nativeLegacyImport: false,
    nativeDiagnostics: false,
    nativeOpenUrl: false,
    installLogging: false,
    nativeIntake: false,
    allowQuit: false,
    nativePlayback: true,
    playbackSilent: true,
  };
}

async function untilLocal(app: App, cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      throw new Error(
        `timed out after ${ms}ms for ${label} (texts=${JSON.stringify(app.texts().slice(-10))})`,
      );
    }
    await localPause(50);
  }
}

/**
 * Park the pointer where it can never own a tooltip, then let the host's
 * tooltip delay lapse: a Hub capture parks on the page SUBTITLE (a plain
 * `Text`), a canvas capture on the CANVAS itself (its centre is a cell's hit
 * layer).
 */
async function parkPointer(app: App, where: "hub" | "canvas"): Promise<void> {
  await app.hover(where === "hub" ? "id:settings-page-subtitle" : "id:playback-canvas");
  await app.wait(600);
}

/** Let real decoder frames reach the grid before a capture. */
async function settleFrames(app: App): Promise<void> {
  await app.wait(1_500);
}

async function capture(app: App, name: string): Promise<void> {
  const png = await app.screenshot(`${EVIDENCE_DIR}/${name}`);
  expect(png.length).toBeGreaterThan(MIN_PNG_BYTES);
}

async function closeWindow(app: App, id: string): Promise<void> {
  try {
    await app.window(id).pressClose();
  } catch {
    // Already closed.
  }
  app.dispose();
}

/** Whether the window's appearance is the one asked for (read in the Hub). */
function schemeIs(app: App, scheme: "Light" | "Dark"): boolean {
  return app.texts().some((text) => text === `Appearance: ${scheme}`);
}

/**
 * Open the Settings Hub: the empty canvas's gear when it is on screen, else the
 * shipped `Settings…` shortcut (`⌘,`), the only entrance once videos play.
 */
async function openHub(app: App): Promise<void> {
  if (app.shows("id:shell-open-settings")) await app.press("id:shell-open-settings");
  else await app.keyboard.press("mod+,");
  await untilLocal(app, () => app.shows("id:settings-dialog"), BUDGET.hubOpen, "the Settings Hub");
}

async function closeHub(app: App): Promise<void> {
  await app.press("id:settings-hub-done");
  await untilLocal(app, () => !app.shows("id:settings-dialog"), BUDGET.hubClose, "the Hub to close");
}

/** Put the shell in one appearance through the Hub and leave the Hub closed. */
async function setAppearance(app: App, scheme: "Light" | "Dark"): Promise<void> {
  await openHub(app);
  if (!schemeIs(app, scheme)) {
    await app.press("label:Toggle color scheme");
    await untilLocal(app, () => schemeIs(app, scheme), BUDGET.appearance, `the ${scheme} appearance`);
  }
  await closeHub(app);
}

/** One cell's Play/Pause label: `"Pause"` while it plays, `"Play"` while paused. */
function playPauseLabel(app: App, cellId: string): string {
  return app.accessibility(`id:overlay-play-pause-${cellId}`)?.label ?? "";
}

/** The stage's summary sentence (`4 videos playing`). */
function summary(app: App): string {
  return app.texts().find((text) => /^\d+ (video|videos|playing)/.test(text)) ?? "";
}

/**
 * Reveal the canvas's global control bar (issue #89) from its hover anchor.
 * The pointer stays there until another pointer step moves it, so a capture
 * taken right after it shows the bar up.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await app.wait(40);
}

/** Wait until the revealed bar's summary says exactly this. */
async function untilSummary(app: App, want: string, ms: number, label: string): Promise<void> {
  const start = Date.now();
  for (;;) {
    await revealTopControls(app);
    if (summary(app) === want) return;
    if (Date.now() - start > ms) {
      throw new Error(`timed out after ${ms}ms for ${label} (summary=${summary(app)})`);
    }
    await localPause(50);
  }
}

/**
 * Wait until the bar has unmounted after the pointer left the top band.
 *
 * It hides after a 250 ms grace (`TOP_CONTROLS_HIDE_GRACE_MS`), so the wait is
 * generous and bounded: the bar must be GONE, not merely transparent.
 */
async function untilTopControlsGone(app: App, ms: number): Promise<void> {
  const start = Date.now();
  while (app.shows("id:playback-summary-pill")) {
    if (Date.now() - start > ms) throw new Error("the top control bar did not hide");
    await localPause(25);
  }
}

// A 240 s budget, like every native visual file here: four real-libmpv sources,
// two appearance round-trips through the Hub and four captures far exceed NSH's
// 30 s default (the counted straight-line budget is documented on `BUDGET`).
test("the hidden title bar puts the dark canvas on the window's top edge", async () => {
  // Pure headless: never open the app, so no libmpv source is created.
  if (!isTargetHost()) return;

  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: WINDOW_WIDTH,
    height: WINDOW_HEIGHT,
    host: { params: { ...safeLaunch("titlebar"), autoOpenTestClips: 0 } },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:canvas-open-files");

    // --- 1. the empty window in LIGHT: no light strip above the canvas ------
    await setAppearance(app, "Light");
    const emptyCanvas = app.layout("id:playback-canvas");
    const emptyViewport = app.layout("id:shell-main-column");
    expect(emptyCanvas).not.toBeNull();
    expect(emptyViewport).not.toBeNull();
    if (emptyCanvas === null || emptyViewport === null) return;
    // Hidden title bar (ADR 0036): the dark canvas IS the window's top edge —
    // there is no system title bar strip above it in any appearance.
    expect(emptyCanvas.y).toBeLessThanOrEqual(0.5);
    expect(Math.abs(emptyCanvas.height - emptyViewport.height)).toBeLessThanOrEqual(1.5);
    expect(emptyCanvas.height).toBeGreaterThanOrEqual(WINDOW_HEIGHT - 16);
    // The bar's own drag band covers it, the full canvas width, 28 pt tall.
    const strip = app.layout("id:canvas-window-drag-strip");
    expect(strip).not.toBeNull();
    if (strip !== null) {
      expect(strip.y).toBeLessThanOrEqual(0.5);
      expect(Math.abs(strip.width - emptyCanvas.width)).toBeLessThanOrEqual(1.5);
      expect(strip.height).toBeGreaterThanOrEqual(22);
      expect(strip.height).toBeLessThanOrEqual(32);
    }
    // The empty state's one gear is still reachable (it sits below the band).
    expect(app.shows("id:shell-open-settings")).toBe(true);

    await parkPointer(app, "canvas");
    await capture(app, "titlebar-empty-light.png");

    // --- 2. four real clips in LIGHT: the corner pill clears the lights -----
    await app.dropFiles("id:playback-canvas", [
      clipUrl("clip-1.mp4"),
      clipUrl("clip-2.mp4"),
      clipUrl("clip-3.mp4"),
      clipUrl("clip-4.mp4"),
    ]);
    await untilLocal(
      app,
      () => app.shows("id:canvas-cell-c4"),
      BUDGET.openFourClips,
      "four canvas cells",
    );
    await untilSummary(app, "4 videos playing", BUDGET.openFourClips, "four real sources playing");
    await settleFrames(app);

    // The window controls the hidden bar keeps (macOS traffic lights) sit over
    // the canvas's top-left corner, so the corner cell's title pill starts
    // after them (titleBar().left + a 10 pt gap) and stays clear of that cell's
    // own buttons.
    const pill = app.layout("id:canvas-title-pill-c1");
    const cell1 = app.layout("id:canvas-cell-c1");
    const mute1 = app.layout("id:overlay-mute-c1");
    expect(pill).not.toBeNull();
    expect(cell1).not.toBeNull();
    if (pill === null || cell1 === null) return;
    expect(pill.x).toBeGreaterThanOrEqual(60);
    expect(pill.x).toBeLessThan(cell1.width / 4);
    if (mute1 !== null) expect(pill.x + pill.width).toBeLessThanOrEqual(mute1.x + 2);
    // With cells open the band is theirs: a stage-level band would cover their
    // top bars, so it is unmounted and each cell carries its own.
    expect(app.shows("id:canvas-window-drag-strip")).toBe(false);
    const cellStrip = app.layout("id:canvas-window-drag-strip-c1");
    expect(cellStrip).not.toBeNull();
    if (cellStrip !== null) {
      expect(cellStrip.height).toBeGreaterThanOrEqual(22);
      expect(cellStrip.height).toBeLessThanOrEqual(32);
    }

    // At rest the global bar is NOT in the tree (issue #89), and the videos
    // reach the window's top edge with nothing over them.
    await parkPointer(app, "canvas");
    await untilTopControlsGone(app, BUDGET.topBar);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    await capture(app, "titlebar-4-videos-light.png");

    // --- 3. the revealed bar over the band, then the same in DARK -----------
    await revealTopControls(app);
    await untilLocal(
      app,
      () => app.shows("id:playback-summary-pill"),
      BUDGET.topBar,
      "the top bar revealed from the hover anchor",
    );
    // The pointer itself proves the band is no dead zone: hovering the drag
    // strip below the bar's own controls also reveals it.
    await app.hover("id:canvas-window-drag-strip-c1");
    await untilLocal(
      app,
      () => app.shows("id:playback-summary-pill"),
      BUDGET.topBar,
      "the top bar revealed from the cell's drag band",
    );
    await revealTopControls(app);
    await capture(app, "titlebar-hover-bar-light.png");

    await setAppearance(app, "Dark");
    await untilSummary(app, "4 videos playing", BUDGET.openFourClips, "four videos playing in dark");
    await settleFrames(app);
    await revealTopControls(app);
    await untilLocal(
      app,
      () => app.shows("id:playback-summary-pill"),
      BUDGET.topBar,
      "the top bar revealed over dark playing videos",
    );
    const darkCanvas = app.layout("id:playback-canvas");
    expect(darkCanvas).not.toBeNull();
    if (darkCanvas !== null) expect(darkCanvas.y).toBeLessThanOrEqual(0.5);
    await capture(app, "titlebar-hover-bar-dark.png");

    // Parking the pointer hides the bar again without touching playback.
    await parkPointer(app, "canvas");
    await untilTopControlsGone(app, BUDGET.topBar);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    expect(app.shows("id:canvas-cell-c4")).toBe(true);
    expect(playPauseLabel(app, "c1")).toBe("Pause");
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
