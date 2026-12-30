// Native visual acceptance for issue #83 (ADR 0032): the GridPlayer-style
// player-only window and the dedicated Settings Hub.
//
// This is the owner's own acceptance: 「应用本身显示的只有视频播放器部分，其余选项的
// 应该都放在另外的 settings 页面之类的」. It proves, on the production `App.tsx`
// with real `libmpv` sources and a real AppKit window:
//
// 1. The empty window is the canvas only: a dashed GridPlayer `EmptyCell`, a
//    large `+`, one gear and nothing else — no card, no options, no bottom
//    strip (issue #87 removed the 44 pt transport bar).
// 2. Four clips play in the grid while the canvas keeps the WHOLE 900 pt window
//    height, the global play/pause and mute toggles float over it, and the
//    status sentence floats above the cells' bottom bars.
// 3. The theme really flips from the Hub's General page, and closing the Hub
//    never restarts playback (all four cells survive).
// 4. The Hub's paged-dialog layout (icon index + page header + cards) and its
//    Library page (intake + Trash) render on the real host.
//
// Safety, on both modes:
//
// - Every source opens `playbackSilent: true` (`ao=null` + `mute=yes`).
// - Launch overrides of ADR 0028 §4: a unique `/tmp` data dir, no Now Playing
//   centers, no legacy scan, no native panels, no browser hand-offs, no quit.
// - On pure headless (`GitHub`'s `check`) `isTargetHost()` is false and the test
//   returns **before** opening the app: no libmpv, no clip enumeration, no PNG.
// - Captures go to `/tmp/np-i83-visual-evidence/` (the orchestrator creates it,
//   reviews the PNGs and commits curated copies under
//   `docs/screenshots/gridplayer-ux/`). Every PNG is asserted to be a real
//   image, never a blank frame.

import { type App, expect, open, test } from "nsh/test";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-i83-visual-evidence";
/** A real canvas screenshot is far larger than this; a blank frame is not. */
const MIN_PNG_BYTES = 10_000;
/** The window this file opens, in points (the shipped default). */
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

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** `ShellLaunchOverrides` (ADR 0028 §4) with a unique `/tmp` data directory. */
function safeLaunch(tag: string): Record<string, string | boolean> {
  return {
    dataDir: `/tmp/np-i83-ux-${tag}-${crypto.randomUUID()}`,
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
      throw new Error(`timed out after ${ms}ms for ${label} (texts=${JSON.stringify(app.texts().slice(-10))})`);
    }
    await localPause(50);
  }
}

/**
 * Park the pointer on a spot that can never own a tooltip, then let the host's
 * tooltip delay lapse, so no hint bubble can photobomb the next PNG.
 *
 * - A Hub capture parks on the page SUBTITLE (a plain `Text` in the header row).
 * - A canvas capture parks on the canvas itself, whose centre is a cell's own
 *   hit layer: no tooltip, no hover style (issue #87 removed the strip that
 *   used to be the parking spot), and the cells' bars raise as a user expects.
 *
 * Pressing a control first (`theme-toggle`, `Done`, a cell's bar buttons) leaves
 * the real pointer over that button, and macOS shows its tooltip bubble there;
 * both targets were verified hoverable in pure headless before being used here.
 */
async function parkPointer(app: App, where: "hub" | "canvas"): Promise<void> {
  await app.hover(where === "hub" ? "id:settings-page-subtitle" : "id:playback-canvas");
  await app.wait(600);
}

async function capture(app: App, name: string): Promise<void> {
  const png = await app.screenshot(`${EVIDENCE_DIR}/${name}`);
  expect(png.length).toBeGreaterThan(MIN_PNG_BYTES);
}

/**
 * Reveal the canvas's global control bar (issue #89): the summary sentence, the
 * two group toggles and Close All live in it, and it is mounted only while the
 * pointer is in the canvas's top band.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await app.wait(40);
}

/**
 * Wait until the revealed bar's summary says exactly this.
 *
 * The bar is hidden at rest, so each look reveals it first (and the pointer is
 * parked on a cell for the captures, which hides it again).
 */
async function untilSummary(app: App, want: string, ms: number, label: string): Promise<void> {
  const start = Date.now();
  for (;;) {
    await revealTopControls(app);
    if (app.texts().includes(want)) return;
    if (Date.now() - start > ms) {
      throw new Error(
        `timed out after ${ms}ms for ${label} (texts=${JSON.stringify(app.texts().slice(-8))})`,
      );
    }
    await localPause(50);
  }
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
 * shipped `Settings…` shortcut (`⌘,`), which is the only entrance once videos
 * are playing (issue #87 removed the persistent gear from the player column).
 */
async function openHub(app: App): Promise<void> {
  if (app.shows("id:shell-open-settings")) await app.press("id:shell-open-settings");
  else await app.keyboard.press("mod+,");
  await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "the Settings Hub");
}

async function closeHub(app: App): Promise<void> {
  await app.press("id:settings-hub-done");
  await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");
}

test("production window is the player only and the Settings Hub holds every option", async () => {
  // Pure headless: never open the app, so no libmpv source is created.
  if (!isTargetHost()) return;

  // --- 1. the empty canvas (no clips) -------------------------------------
  const empty = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: WINDOW_HEIGHT,
    host: { params: { ...safeLaunch("empty"), autoOpenTestClips: 0 } },
  });
  try {
    if (!(await nativeHost(empty))) return;
    await empty.waitFor("id:canvas-open-files");

    // The GridPlayer EmptyCell: the big `+` in its dashed frame and the two
    // secondary ways in, with nothing else on the window.
    expect(empty.shows("id:canvas-open-folder")).toBe(true);
    expect(empty.shows("id:canvas-open-playlist")).toBe(true);
    expect(empty.texts()).toContain("Click + to open videos, or add a folder or playlist");
    expect(empty.shows("id:shell-card")).toBe(false);
    expect(empty.shows("id:intake-panel")).toBe(false);
    expect(empty.shows("id:shell-add-bookmark")).toBe(false);
    // The theme toggle only exists inside the Hub (ADR 0032), the open-media
    // buttons live on its Library page and the strip is gone (issue #87).
    expect(empty.shows("id:theme-toggle")).toBe(false);
    expect(empty.shows("id:shell-diagnostics")).toBe(false);
    expect(empty.shows("id:shell-add-files")).toBe(false);
    expect(empty.shows("id:player-transport-bar")).toBe(false);
    // The one Settings entrance on an empty window is the EmptyCell's gear.
    expect(empty.shows("id:shell-open-settings")).toBe(true);

    // The canvas is the WHOLE content viewport: no 44 pt strip is subtracted.
    const canvas = empty.layout("id:playback-canvas");
    const viewport = empty.layout("id:shell-main-column");
    expect(canvas).not.toBeNull();
    expect(viewport).not.toBeNull();
    if (canvas === null || viewport === null) return;
    // The canvas must be 100% of the CONTENT viewport, not of the outer window:
    // since issue #91 the title bar is hidden (ADR 0036), so the content view
    // starts at the window's top edge and is the whole 900 pt window (before
    // #91 a system title bar taxed it 9 pt, 891 of 900). The comparison against
    // `shell-main-column` — the column that fills the content view — is the
    // honest measurement, and the floor below tolerates both geometries.
    expect(Math.abs(canvas.height - viewport.height)).toBeLessThanOrEqual(1.5);
    expect(canvas.height).toBeGreaterThanOrEqual(WINDOW_HEIGHT - 16);
    expect(canvas.y).toBeLessThanOrEqual(2);

    // Light, with the empty state in full view.
    await openHub(empty);
    if (!schemeIs(empty, "Light")) {
      await empty.press("label:Toggle color scheme");
      await untilLocal(empty, () => schemeIs(empty, "Light"), 15_000, "the light appearance");
    }
    await closeHub(empty);
    await parkPointer(empty, "canvas");
    await capture(empty, "empty-canvas-light.png");
  } finally {
    await closeWindow(empty, "main");
    await localPause(200);
  }

  // --- 2. four clips, the measured grid, and the Hub -----------------------
  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: WINDOW_HEIGHT,
    host: { params: { ...safeLaunch("clips"), autoOpenTestClips: 4 } },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:playback-canvas");
    await untilSummary(
      app,
      "4 videos playing",
      45_000,
      "four real libmpv sources playing",
    );

    // Numeric layout: with the strip gone and the title bar hidden (ADR 0036)
    // the canvas is the whole content viewport — the whole 900 pt window on the
    // native host since #91 (891 before it; both pass the floor below).
    const canvas = app.layout("id:playback-canvas");
    const viewport = app.layout("id:shell-main-column");
    expect(canvas).not.toBeNull();
    expect(viewport).not.toBeNull();
    if (canvas === null || viewport === null) return;
    expect(Math.abs(canvas.height - viewport.height)).toBeLessThanOrEqual(1.5);
    expect(canvas.height).toBeGreaterThanOrEqual(WINDOW_HEIGHT - 16);
    expect(canvas.y).toBeLessThanOrEqual(2);
    expect(app.shows("id:player-transport-bar")).toBe(false);

    // The status sentence floats over the canvas, near its bottom edge but
    // inside it, so it covers neither a cell's top bar nor the window chrome.
    const status = app.layout("id:shell-footer-status");
    expect(status).not.toBeNull();
    if (status !== null) {
      expect(status.y).toBeGreaterThan(canvas.y + canvas.height / 2);
      expect(status.y + status.height).toBeLessThanOrEqual(canvas.y + canvas.height);
    }

    // The global controls the owner asked for are in the top bar, which is
    // hidden at rest and revealed by reaching the canvas's top band
    // (issue #89): before the hover nothing of it is in the tree, so no
    // invisible capsule sits over the videos.
    await parkPointer(app, "canvas");
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    expect(app.shows("id:canvas-toggle-all-playback")).toBe(false);
    expect(app.shows("id:canvas-toggle-all-mute")).toBe(false);
    expect(app.shows("id:shell-close-all")).toBe(false);
    await revealTopControls(app);
    expect(app.shows("id:playback-summary-pill")).toBe(true);
    expect(app.shows("id:canvas-toggle-all-playback")).toBe(true);
    expect(app.shows("id:canvas-toggle-all-mute")).toBe(true);
    // Every video opened muted (`video_defaults/muted`), so the group toggle
    // offers to unmute them all.
    expect(app.accessibility("id:canvas-toggle-all-mute")?.label).toBe("Unmute all videos");

    // The four cells own the canvas and the per-cell bars are up.
    for (const cellId of ["c1", "c2", "c3", "c4"]) {
      expect(app.shows(`id:canvas-cell-${cellId}`)).toBe(true);
    }
    expect(app.shows("id:overlay-play-pause-c1")).toBe(true);
    expect(app.shows("id:playback-canvas-summary")).toBe(true);
    expect(app.shows("id:shell-close-all")).toBe(true);

    // Light capture of the playing grid, with the first cell's bars up.
    await openHub(app);
    if (!schemeIs(app, "Light")) {
      await app.press("label:Toggle color scheme");
      await untilLocal(app, () => schemeIs(app, "Light"), 15_000, "the light appearance");
    }
    await closeHub(app);
    // Raise the first cell's bars: the pointer lands on the cell's hit layer,
    // never on one of its tooltip-bearing buttons, so no bubble is in the PNG.
    await app.hover("id:canvas-hit-c1");
    await app.waitFor("id:overlay-play-pause-c1");
    await localPause(600);
    await capture(app, "player-4-videos-light.png");

    // --- 3. dark, toggled from the Hub, with playback untouched -----------
    await openHub(app);
    await app.press("label:Toggle color scheme");
    await untilLocal(app, () => schemeIs(app, "Dark"), 15_000, "the dark appearance");
    // The Hub's General page is its own evidence.
    expect(app.shows("id:settings-page-title")).toBe(true);
    expect(app.shows("id:core-version")).toBe(true);
    const hub = app.layout("id:settings-hub");
    expect(hub).not.toBeNull();
    if (hub !== null) expect(hub.width).toBeGreaterThanOrEqual(800);
    await parkPointer(app, "hub");
    await capture(app, "settings-hub-general-dark.png");

    await closeHub(app);
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to stay closed");
    // Closing Settings never restarts playback: the same four cells keep going.
    for (const cellId of ["c1", "c2", "c3", "c4"]) {
      expect(app.shows(`id:canvas-cell-${cellId}`)).toBe(true);
    }
    await untilSummary(
      app,
      "4 videos playing",
      20_000,
      "all four cells still playing after the Hub closed",
    );
    // The pointer is on the cell's hit layer, never on a tooltip-bearing bar
    // button, so the dark capture shows no hint bubble.
    await app.hover("id:canvas-hit-c1");
    await app.waitFor("id:overlay-play-pause-c1");
    await localPause(600);
    await capture(app, "player-4-videos-dark.png");

    // --- 4. the Library page: intake and the Trash action inside the Hub ---
    await openHub(app);
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:intake-panel"), 15_000, "the library page's intake card");
    expect(app.shows("id:shell-move-to-trash")).toBe(true);
    expect(app.shows("id:settings-page-title")).toBe(true);
    await parkPointer(app, "hub");
    await capture(app, "settings-hub-library.png");
    await closeHub(app);
    expect(app.shows("id:settings-dialog")).toBe(false);
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
