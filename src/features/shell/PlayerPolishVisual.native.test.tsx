// Native visual acceptance for issue #87: the strip-free canvas, the global
// Space / mute controls and the modern Settings surface. Issue #89 extends it
// with the top hover-reveal control bar (hidden at rest, revealed by the top
// band, centered on the canvas) and the resting state that shows no bar at all.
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
// - Captures go to `/tmp/np-i89-visual-evidence/` (the orchestrator creates it,
//   reviews the PNGs and commits curated copies under
//   `docs/screenshots/canvas-topbar-drop-flash/`, with the captures this file
//   shares with issue #87 also curated under `docs/screenshots/player-polish/`).
//   Every PNG is asserted to be a real image, never a blank frame.
//
// The dropped paths are this checkout's own generated clips, found from the
// test module's absolute URL (`import.meta.url`): a test VM has no `cwd` and no
// filesystem grant, and under `--target` it may not call a native module.

import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-i89-visual-evidence";
/** A real canvas screenshot is far larger than this; a blank frame is not. */
const MIN_PNG_BYTES = 10_000;
/**
 * The per-step wait budgets, in ms (issue #87 review M2, extended by #89).
 *
 * A single `test(..., 240_000)` runs this whole file, so every wait along one
 * straight-line path adds up. Each number below is generous for what it waits
 * for on a local Mac with real `libmpv`, and their worst-case sum is bounded:
 *
 * ```text
 * openFourClips   30_000 x 2  =  60_000   two `untilLocal` over 4 real sources
 * playbackGroup   10_000 x 7  =  70_000   both Space rounds, both group-button
 *                                         rounds, after-appearance, after-Hub,
 *                                         and the dark pause (revealed summary)
 * muteGroup        6_000 x 2  =  12_000   unmute all, mute all
 * topBar           1_500 x 4  =   6_000   4 `untilTopControlsGone` waits
 * hubOpen          8_000 x 3  =  24_000   two `setAppearance`s + one explicit open
 * hubClose         8_000 x 3  =  24_000   the same three closings
 * hubPage          6_000 x 2  =  12_000   the library page, then General again
 * appearance       6_000 x 2  =  12_000   worst case: both Light and Dark flip
 *                     total   = 220_000   < 240_000 timeout
 *                                         (214_000 if Light already active)
 * ```
 *
 * The six `parkPointer` calls add 6 x 600 ms = 3_600 ms of fixed `app.wait`
 * (worst case 223_600 ms < 240_000 ms, ~16.4 s headroom before IPC overhead;
 * measured native body run was 1m28s). Verified by independent review L1.
 */
const BUDGET = {
  /** One drop opening four real `libmpv` sources, and the summary that says so. */
  openFourClips: 30_000,
  /** A group play/pause command taking effect on four real sources. */
  playbackGroup: 10_000,
  /** One mute/unmute command reaching all four real sources. */
  muteGroup: 6_000,
  /** The global bar's 250 ms hide grace, plus the IPC around it. */
  topBar: 1_500,
  /** The Settings Hub's dialog mounting. */
  hubOpen: 8_000,
  /** The Settings Hub's dialog unmounting. */
  hubClose: 8_000,
  /** A mounted Hub switching to another page (one frame). */
  hubPage: 6_000,
  /** One appearance flip and its label repaint. */
  appearance: 6_000,
} as const;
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

/** Every cell's Play/Pause label is this one (`"Pause"`: all four playing). */
function everyCellLabelIs(app: App, want: "Play" | "Pause"): boolean {
  return cellLabels(app).every((label) => label === want);
}

/**
 * Reveal the canvas's global control bar (issue #89).
 *
 * The bar — the summary sentence, the two group toggles and Close All — is
 * mounted only while the pointer is in the canvas's top band, so the pointer
 * stays at the anchor for as long as no other pointer step moves it. Its middle
 * is the summary `Text`, which owns no tooltip, so a capture taken right after
 * it shows no hint bubble.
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
// four group toggles in both directions, real mute commands, three Hub
// round-trips and five captures far exceed NSH's 30 s default.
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
    const emptyViewport = app.layout("id:shell-main-column");
    expect(emptyCanvas).not.toBeNull();
    expect(emptyViewport).not.toBeNull();
    if (emptyCanvas === null || emptyViewport === null) return;
    // The canvas must be 100% of the CONTENT viewport, not of the outer window:
    // since issue #91 the title bar is hidden (ADR 0036), so the content view
    // starts at the window's top edge and is the whole 900 pt window (before
    // #91 a system title bar taxed it 9 pt: 891 of 900; the same file asserts
    // 900 in pure headless). Comparing against `shell-main-column` — the column
    // that fills the content view — is the honest measurement; the loose floor
    // allows that native inset.
    expect(Math.abs(emptyCanvas.height - emptyViewport.height)).toBeLessThanOrEqual(1.5);
    expect(emptyCanvas.height).toBeGreaterThanOrEqual(WINDOW_HEIGHT - 16);
    expect(emptyCanvas.y).toBeLessThanOrEqual(2);

    await setAppearance(app, "Light");
    await parkPointer(app, "canvas");
    await capture(app, "polish-empty-canvas-light.png");

    // --- 2. four real clips: the top bar is hidden until the pointer comes --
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
    // At rest — the pointer on the canvas's middle — the global bar is NOT in
    // the tree (issue #89): no capsule over the videos, no summary sentence, no
    // group buttons, nothing to intercept a press or a tooltip.
    await parkPointer(app, "canvas");
    await untilTopControlsGone(app, BUDGET.topBar);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    expect(app.shows("id:canvas-toggle-all-playback")).toBe(false);
    expect(app.shows("id:canvas-toggle-all-mute")).toBe(false);
    expect(app.shows("id:shell-close-all")).toBe(false);
    expect(summary(app)).toBe("");

    // Reaching the top band brings it down: centered on the canvas, at its top
    // edge, with the group controls one press away. All four sources opened
    // muted (`video_defaults/muted`), so the mute toggles offers "Unmute all".
    await revealTopControls(app);
    await untilLocal(
      app,
      () => summary(app) === "4 videos playing",
      BUDGET.openFourClips,
      `four real libmpv sources playing (summary=${summary(app)})`,
    );
    for (const cellId of CELL_IDS) {
      expect(app.shows(`id:canvas-cell-${cellId}`)).toBe(true);
      expect(playPauseLabel(app, cellId)).toBe("Pause");
    }
    expect(app.shows("id:playback-summary-pill")).toBe(true);
    expect(app.accessibility("id:canvas-toggle-all-playback")?.label).toBe("Pause all videos");
    expect(muteAllLabel(app)).toBe("Unmute all videos");
    const canvas = app.layout("id:playback-canvas");
    const pill = app.layout("id:playback-summary-pill");
    expect(canvas).not.toBeNull();
    expect(pill).not.toBeNull();
    if (canvas !== null && pill !== null) {
      // Centered horizontally (±12 pt: real AppKit metrics and the capsule's own
      // rounding), at the canvas's TOP edge — not pinned to a corner.
      expect(Math.abs(pill.x + pill.width / 2 - (canvas.x + canvas.width / 2)))
        .toBeLessThanOrEqual(12);
      expect(pill.y - canvas.y).toBeGreaterThanOrEqual(0);
      expect(pill.y - canvas.y).toBeLessThan(24);
      // It also clears the first row's own bottom bars: it is an OSD strip on
      // the top edge, never a block over a seek bar.
      const seek = app.layout("id:overlay-seek-c1");
      if (seek !== null) expect(pill.y + pill.height).toBeLessThan(seek.y);
    }
    // The pointer is on the bar's own summary text (no tooltip): capture it up.
    await capture(app, "topbar-revealed-4-videos-muted-light.png");

    // --- 3. Space pauses and resumes ALL four while the bar is hidden -------
    // The group chords never need the bar: the window is the videos alone, and
    // the per-cell labels say what each source really does.
    await parkPointer(app, "canvas");
    await untilTopControlsGone(app, BUDGET.topBar);
    await app.keyboard.press("space");
    await untilLocal(
      app,
      () => everyCellLabelIs(app, "Play"),
      BUDGET.playbackGroup,
      `all four cells paused by Space (labels=${JSON.stringify(cellLabels(app))})`,
    );
    // The paused grid with no bar over it is this issue's resting state.
    await capture(app, "4-videos-paused-by-space-bar-hidden.png");

    await app.keyboard.press("space");
    await untilLocal(
      app,
      () => everyCellLabelIs(app, "Pause"),
      BUDGET.playbackGroup,
      `all four cells resumed by Space (labels=${JSON.stringify(cellLabels(app))})`,
    );

    // --- 4. the revealed bar's own group controls run the same commands -----
    await revealTopControls(app);
    await app.press("id:canvas-toggle-all-playback");
    await untilLocal(
      app,
      () => everyCellLabelIs(app, "Play"),
      BUDGET.playbackGroup,
      "the group toggle paused all four",
    );
    expect(app.shows("id:playback-summary-pill")).toBe(true);
    await app.press("id:canvas-toggle-all-playback");
    await untilLocal(
      app,
      () => everyCellLabelIs(app, "Pause"),
      BUDGET.playbackGroup,
      "the group toggle resumed all four",
    );

    // Real mute commands: unmute every source, then mute them again.
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(
      app,
      () => muteAllLabel(app) === "Mute all videos",
      BUDGET.muteGroup,
      "every video unmuted",
    );
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(
      app,
      () => muteAllLabel(app) === "Unmute all videos",
      BUDGET.muteGroup,
      "every video muted",
    );

    // Leaving the top band takes the bar away again, and changes nothing about
    // what is playing.
    await parkPointer(app, "canvas");
    await untilTopControlsGone(app, BUDGET.topBar);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    expect(everyCellLabelIs(app, "Pause")).toBe(true);
    expect(app.shows("id:canvas-cell-c4")).toBe(true);

    // --- 5. the modern Settings surface, in dark, over playing videos ------
    await setAppearance(app, "Dark");
    await untilSummary(
      app,
      "4 videos playing",
      BUDGET.playbackGroup,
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
      BUDGET.hubPage,
      "the library page's Add Files",
    );
    expect(app.shows("id:shell-add-folder")).toBe(true);
    expect(app.shows("id:shell-open-playlist")).toBe(true);
    expect(app.shows("id:intake-panel")).toBe(true);
    await app.press("id:settings-nav-general");
    await untilLocal(app, () => app.shows("id:theme-toggle"), BUDGET.hubPage, "the general page again");
    await parkPointer(app, "hub");
    await capture(app, "polish-settings-general-dark.png");
    await closeHub(app);

    // Closing the Hub never restarts playback: the same four cells keep going.
    await untilSummary(
      app,
      "4 videos playing",
      BUDGET.playbackGroup,
      "all four cells still playing after the Hub closed",
    );
    expect(app.shows("id:canvas-cell-c4")).toBe(true);
    expect(app.openedUrls()).toEqual([]);

    // --- 6. the same group pause in dark, for the "no bar" evidence --------
    await app.keyboard.press("space");
    await untilSummary(
      app,
      "4 videos paused",
      BUDGET.playbackGroup,
      "all four cells paused in the dark appearance",
    );
    await parkPointer(app, "canvas");
    await untilTopControlsGone(app, BUDGET.topBar);
    await capture(app, "polish-4-videos-paused-dark.png");
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
