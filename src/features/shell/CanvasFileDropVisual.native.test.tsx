// Native visual acceptance for issue #85 (ADR 0033): files dragged from
// Finder onto the player canvas.
//
// It proves, on the production `App.tsx` with real `libmpv` sources and a real
// AppKit window, that the one listener set mounted on `playback-canvas` hears a
// real OS drop and that the drop becomes playing cells:
//
// 1. An empty window is the canvas only, and is already a drop destination.
// 2. Three `file:` URLs dropped on the canvas open three real (silent) sources,
//    the transport strip states the outcome, and no drag-over overlay is left
//    behind once the drop lands.
// 3. A fourth URL dropped onto cell `c1` adds a fourth cell (`insert`) rather
//    than replacing `c1`, and the grid keeps all four playing.
//
// Safety, in both modes:
//
// - Every source opens `playbackSilent: true` (`ao=null`; the mute state is the
//   shipped default `mute=yes`, issue #87).
// - Launch overrides of ADR 0028 §4: a unique `/tmp` data dir, no Now Playing
//   centers, no legacy scan, no native panels, no browser hand-offs, no quit.
//   `nativeIntake: false` keeps every panel off — a drop never needs one.
// - On pure headless (GitHub's `check`) `isTargetHost()` is false and the test
//   returns **before** opening the app: no libmpv, no clip enumeration, no PNG.
// - Captures go to `/tmp/np-i85-visual-evidence/` (the orchestrator creates it,
//   reviews the PNGs and commits curated copies under
//   `docs/screenshots/canvas-file-drop/`). Every PNG is asserted to be a real
//   image, never a blank frame.
//
// The dropped paths are this checkout's own generated clips, found from the
// test module's absolute URL (`import.meta.url`): a test VM has no `cwd` and no
// filesystem grant, and under `--target` it may not call a native module.

import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-i85-visual-evidence";
/** A real canvas screenshot is far larger than this; a blank frame is not. */
const MIN_PNG_BYTES = 10_000;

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
    dataDir: `/tmp/np-i85-drop-${tag}-${crypto.randomUUID()}`,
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
        `timed out after ${ms}ms for ${label} (texts=${JSON.stringify(app.texts().slice(-8))})`,
      );
    }
    await localPause(50);
  }
}

/**
 * Park the pointer on the canvas itself (whose centre is a cell's hit layer:
 * no tooltip, no hover chrome) and let the host's tooltip delay lapse, so no
 * hint bubble can photobomb the next PNG. Issue #87 removed the transport bar
 * that used to be the parking spot.
 */
async function parkPointer(app: App): Promise<void> {
  await app.hover("id:playback-canvas");
  await app.wait(600);
}

async function capture(app: App, name: string): Promise<void> {
  const png = await app.screenshot(`${EVIDENCE_DIR}/${name}`);
  expect(png.length).toBeGreaterThan(MIN_PNG_BYTES);
}

/**
 * Reveal the canvas's global control bar (issue #89): the summary sentence
 * lives in it, and it is mounted only while the pointer is in the top band.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await app.wait(40);
}

/**
 * Wait until the revealed bar's summary says exactly this.
 *
 * A drop parks the pointer where the drop landed, so the bar is hidden then;
 * each look reveals it first, which is the only way to read the sentence.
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
 * shipped `Settings…` shortcut (`⌘,`), the only entrance once videos play.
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

// A 240 s budget, like every native visual file here: two real-libmpv drop
// rounds (3 then 4 silent sources), two Hub round-trips and three captures far
// exceed NSH's 30 s default.
test("Finder drops on the production canvas open real clips, and a drop on a cell adds one", async () => {
  // Pure headless: never open the app, so no libmpv source is created.
  if (!isTargetHost()) return;

  // --- 1. the empty canvas is already a drop destination -------------------
  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: { params: { ...safeLaunch("empty"), autoOpenTestClips: 0 } },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:canvas-open-files");
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    // No drag has happened yet: no overlay, one clean status line.
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);
    expect(app.shows("id:shell-footer-status")).toBe(true);
    // Light, with the empty state in full view (the host's own appearance is
    // the user's, so the capture asks for the one it documents).
    await openHub(app);
    if (!schemeIs(app, "Light")) {
      await app.press("label:Toggle color scheme");
      await untilLocal(app, () => schemeIs(app, "Light"), 15_000, "the light appearance");
    }
    await closeHub(app);
    await parkPointer(app);
    await capture(app, "before-drop-empty.png");

    // --- 2. three files dropped on the canvas open three sources -----------
    await app.dropFiles("id:playback-canvas", [
      clipUrl("clip-1.mp4"),
      clipUrl("clip-2.mp4"),
      clipUrl("clip-3.mp4"),
    ]);
    await untilSummary(
      app,
      "3 videos playing",
      45_000,
      "three real libmpv sources playing after the drop",
    );
    // The Rust planner placed all three (no notice), and the strip says so.
    await untilLocal(
      app,
      () => app.texts().includes("Drop: added 3 items"),
      15_000,
      "the drop outcome in the floating status pill",
    );
    // The overlay cleared on the drop; the trailing FileDragLeave is a no-op.
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);
    expect(app.shows("id:canvas-drop-label")).toBe(false);
    // The summary sentence is in the top bar, which is up right now.
    expect(app.shows("id:playback-canvas-summary")).toBe(true);
    await parkPointer(app);
    await capture(app, "after-drop-3-videos-light.png");

    // --- 3. a fourth file dropped on cell c1 adds a cell --------------------
    await app.dropFiles("id:canvas-hit-c1", [clipUrl("clip-4.mp4")]);
    await untilSummary(
      app,
      "4 videos playing",
      45_000,
      "four real libmpv sources playing after the cell drop",
    );
    // `insert` adds: c1 is still there, and the fourth cell is a new one.
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(app.shows("id:canvas-cell-c4")).toBe(true);
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);

    // --- 4. the same four cells in the dark appearance ----------------------
    await openHub(app);
    if (!schemeIs(app, "Dark")) {
      await app.press("label:Toggle color scheme");
      await untilLocal(app, () => schemeIs(app, "Dark"), 15_000, "the dark appearance");
    }
    await closeHub(app);
    // Closing the Hub never restarts playback: the same four cells still play.
    expect(app.shows("id:canvas-cell-c4")).toBe(true);
    await untilSummary(
      app,
      "4 videos playing",
      15_000,
      "four sources still playing after the Hub closed",
    );
    await parkPointer(app);
    await capture(app, "after-drop-4-videos-dark.png");
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
