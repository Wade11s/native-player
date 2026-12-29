// Native visual acceptance for issue #87: the strip-free canvas, the global
// Space / mute controls and the modern Settings surface.
//
// It proves, on the production `App.tsx` with real `libmpv` sources and a real
// AppKit window, the three things the owner asked for:
//
// 1. 「不需要最下方一栏」 — the 44 pt transport bar is gone and `playback-canvas`
//    is the WHOLE 900 pt window, with no open-media button left on the player.
// 2. 「和 GridPlayer 一致的全局空格」 — four real clips open, ALL start muted
//    (`video_defaults/muted`), `Space` pauses and resumes all four as one group
//    with real mpv commands, and the two global toggles on the canvas do the
//    same for the pointer.
// 3. 「Settings 更 modern」 — the Hub renders its sidebar + page header + row
//    cards over the still-playing grid, from the shipped `⌘,` entrance.
//
// Safety, on both modes:
//
// - Every source opens `playbackSilent: true`: the `ao=null` rule of
//   `AGENTS.md` is absolute for automated tests. The shipped default mute is
//   still real — `PlaybackController` passes `muted: true` in the open options,
//   so the Rust bridge sets `mute=yes` on the source and every later
//   unmute/mute command is a real mpv command; `source_control.rs` unit tests
//   prove `mute` and `ao` are independent options, so a production build opens
//   real CoreAudio muted.
// - Launch overrides of ADR 0028 §4: a unique `/tmp` data dir, no Now Playing
//   centers, no legacy scan, no native panels, no browser hand-offs, no quit.
// - On pure headless (GitHub's `check`) `isTargetHost()` is false and the test
//   returns **before** opening the app: no libmpv, no clip enumeration, no PNG.
// - Captures go to `/tmp/np-i87-visual-evidence/` (the orchestrator creates it,
//   reviews the PNGs and commits curated copies under
//   `docs/screenshots/player-polish/`). Every PNG is asserted to be a real
//   image, never a blank frame.
//
// The dropped paths are this checkout's own generated clips, found from the
// test module's absolute URL (`import.meta.url`): a test VM has no `cwd` and no
// filesystem grant, and under `--target` it may not call a native module.

import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-i87-visual-evidence";
/** A real canvas screenshot is far larger than this; a blank frame is not. */
const MIN_PNG_BYTES = 10_000;
/** The window this file opens, in points (the shipped default). */
const WINDOW_HEIGHT = 900;
/** The four cells of the 2x2 grid this file drops. */
const CELL_IDS = ["c1", "c2", "c3", "c4"] as const;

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
    dataDir: `/tmp/np-i87-polish-${tag}-${crypto.randomUUID()}`,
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
 * Park the pointer on a spot that can never own a tooltip, then let the host's
 * tooltip delay lapse, so no hint bubble can photobomb the next PNG: a Hub
 * capture parks on the page SUBTITLE (a plain `Text` in the header row), a
 * canvas capture on the CANVAS itself (its centre is a cell's hit layer).
 */
async function parkPointer(app: App, where: "hub" | "canvas"): Promise<void> {
  await app.hover(where === "hub" ? "id:settings-page-subtitle" : "id:playback-canvas");
  await app.wait(600);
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
  await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "the Settings Hub");
}

async function closeHub(app: App): Promise<void> {
  await app.press("id:settings-hub-done");
  await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");
}

/** Put the shell in one appearance through the Hub and leave the Hub closed. */
async function setAppearance(app: App, scheme: "Light" | "Dark"): Promise<void> {
  await openHub(app);
  if (!schemeIs(app, scheme)) {
    await app.press("label:Toggle color scheme");
    await untilLocal(app, () => schemeIs(app, scheme), 15_000, `the ${scheme} appearance`);
  }
  await closeHub(app);
}

/** One cell's Play/Pause label: `"Pause"` while it plays, `"Play"` while paused. */
function playPauseLabel(app: App, cellId: string): string {
  return app.accessibility(`id:overlay-play-pause-${cellId}`)?.label ?? "";
}

/** Every cell's Play/Pause label, in cell order. */
function cellLabels(app: App): string[] {
  return CELL_IDS.map((cellId) => playPauseLabel(app, cellId));
}

/** The stage's summary sentence (`4 videos playing`, `4 videos paused`). */
function summary(app: App): string {
  return app.texts().find((text) => /^\d+ (video|videos|playing)/.test(text)) ?? "";
}

/** The global mute button's label: `"Unmute all videos"` only when ALL mute. */
function muteAllLabel(app: App): string {
  return app.accessibility("id:canvas-toggle-all-mute")?.label ?? "";
}

// A 240 s budget, like every native visual file here: four real-libmpv sources,
// a full Space group toggle in both directions, real mute commands, four Hub
// round-trips and four captures far exceed NSH's 30 s default.
test("production canvas fills the window, Space toggles every video and the modern Settings renders", async () => {
  // Pure headless: never open the app, so no libmpv source is created.
  if (!isTargetHost()) return;

  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: WINDOW_HEIGHT,
    host: { params: { ...safeLaunch("polish"), autoOpenTestClips: 0 } },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:canvas-open-files");

    // --- 1. the empty window: the canvas, and nothing under it -------------
    expect(app.shows("id:player-transport-bar")).toBe(false);
    expect(app.shows("id:shell-add-files")).toBe(false);
    expect(app.shows("id:shell-add-folder")).toBe(false);
    expect(app.shows("id:shell-open-playlist")).toBe(false);
    // The one Settings entrance on an empty window is the EmptyCell gear.
    expect(app.shows("id:shell-open-settings")).toBe(true);
    const emptyCanvas = app.layout("id:playback-canvas");
    expect(emptyCanvas).not.toBeNull();
    if (emptyCanvas === null) return;
    expect(emptyCanvas.height).toBeGreaterThanOrEqual(WINDOW_HEIGHT - 4);
    expect(emptyCanvas.height).toBeLessThanOrEqual(WINDOW_HEIGHT + 2);
    expect(emptyCanvas.y).toBeLessThanOrEqual(2);

    await setAppearance(app, "Light");
    await parkPointer(app, "canvas");
    await capture(app, "polish-empty-canvas-light.png");

    // --- 2. four real clips, all muted by default --------------------------
    await app.dropFiles("id:playback-canvas", [
      clipUrl("clip-1.mp4"),
      clipUrl("clip-2.mp4"),
      clipUrl("clip-3.mp4"),
      clipUrl("clip-4.mp4"),
    ]);
    await untilLocal(
      app,
      () => summary(app) === "4 videos playing",
      45_000,
      `four real libmpv sources playing (summary=${summary(app)})`,
    );
    for (const cellId of CELL_IDS) {
      expect(app.shows(`id:canvas-cell-${cellId}`)).toBe(true);
      expect(playPauseLabel(app, cellId)).toBe("Pause");
    }
    // The canvas's global controls exist, and every source opened muted:
    // `video_defaults/muted` is true, so the group toggle offers "Unmute all".
    expect(app.shows("id:playback-summary-pill")).toBe(true);
    expect(app.accessibility("id:canvas-toggle-all-playback")?.label).toBe("Pause all videos");
    expect(muteAllLabel(app)).toBe("Unmute all videos");
    // The OSD pill never covers a cell's own seek bar: it sits between the
    // cell's top bar and its bottom bar.
    const pill = app.layout("id:playback-summary-pill");
    const seek = app.layout("id:overlay-seek-c1");
    const mute = app.layout("id:overlay-mute-c1");
    expect(pill).not.toBeNull();
    expect(seek).not.toBeNull();
    if (pill !== null && seek !== null) {
      expect(pill.y + pill.height).toBeLessThanOrEqual(seek.y);
      if (mute !== null) expect(pill.y).toBeGreaterThanOrEqual(mute.y + mute.height - 1);
    }
    await parkPointer(app, "canvas");
    await capture(app, "polish-4-videos-muted-light.png");

    // --- 3. Space pauses and resumes ALL four, on real sources -------------
    await app.keyboard.press("space");
    await untilLocal(
      app,
      () => summary(app) === "4 videos paused",
      30_000,
      `all four cells paused by Space (summary=${summary(app)})`,
    );
    expect(cellLabels(app)).toEqual(["Play", "Play", "Play", "Play"]);
    expect(app.accessibility("id:canvas-toggle-all-playback")?.label).toBe("Play all videos");

    await app.keyboard.press("space");
    await untilLocal(
      app,
      () => summary(app) === "4 videos playing",
      30_000,
      `all four cells resumed by Space (summary=${summary(app)})`,
    );
    expect(cellLabels(app)).toEqual(["Pause", "Pause", "Pause", "Pause"]);

    // The pointer's group controls run the same two commands.
    await app.press("id:canvas-toggle-all-playback");
    await untilLocal(
      app,
      () => summary(app) === "4 videos paused",
      30_000,
      "the group toggle paused all four",
    );
    await app.press("id:canvas-toggle-all-playback");
    await untilLocal(
      app,
      () => summary(app) === "4 videos playing",
      30_000,
      "the group toggle resumed all four",
    );

    // Real mute commands: unmute every source, then mute them again.
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(
      app,
      () => muteAllLabel(app) === "Mute all videos",
      20_000,
      "every video unmuted",
    );
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(
      app,
      () => muteAllLabel(app) === "Unmute all videos",
      20_000,
      "every video muted",
    );

    // --- 4. the modern Settings surface, in dark, over playing videos ------
    await setAppearance(app, "Dark");
    await untilLocal(
      app,
      () => summary(app) === "4 videos playing",
      20_000,
      "all four cells still playing after the appearance change",
    );
    await openHub(app);
    expect(app.shows("id:settings-page-title")).toBe(true);
    expect(app.shows("id:core-version")).toBe(true);
    expect(schemeIs(app, "Dark")).toBe(true);
    const hub = app.layout("id:settings-hub");
    expect(hub).not.toBeNull();
    if (hub !== null) {
      expect(hub.width).toBeGreaterThanOrEqual(800);
      expect(hub.height).toBe(540);
    }
    // The Library page is the new home of the three open-media buttons.
    await app.press("id:settings-nav-library");
    await untilLocal(
      app,
      () => app.shows("id:shell-add-files"),
      15_000,
      "the library page's Add Files",
    );
    expect(app.shows("id:shell-add-folder")).toBe(true);
    expect(app.shows("id:shell-open-playlist")).toBe(true);
    expect(app.shows("id:intake-panel")).toBe(true);
    await app.press("id:settings-nav-general");
    await untilLocal(app, () => app.shows("id:theme-toggle"), 15_000, "the general page again");
    await parkPointer(app, "hub");
    await capture(app, "polish-settings-general-dark.png");
    await closeHub(app);

    // Closing the Hub never restarts playback: the same four cells keep going.
    await untilLocal(
      app,
      () => summary(app) === "4 videos playing",
      20_000,
      "all four cells still playing after the Hub closed",
    );
    expect(app.shows("id:canvas-cell-c4")).toBe(true);
    expect(app.openedUrls()).toEqual([]);

    // --- 5. the same group pause in dark, for the "no bar" evidence --------
    await app.keyboard.press("space");
    await untilLocal(
      app,
      () => summary(app) === "4 videos paused",
      30_000,
      "all four cells paused in the dark appearance",
    );
    await parkPointer(app, "canvas");
    await capture(app, "polish-4-videos-paused-dark.png");
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
