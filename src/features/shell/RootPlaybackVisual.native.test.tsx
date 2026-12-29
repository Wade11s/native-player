// Native visual acceptance for issue #79 (updated for issue #83's player-only
// window): the root window's real multi-video playback canvas.
//
// Two things only a real target can prove, and this file proves them on the
// production `App.tsx` with real `libmpv` sources:
//
// 1. Four local test clips open into four live cells, all four load and render
//    frames through the real `gpuView("nativeplayer/video")`, and the transport
//    controls pause and resume them.
// 2. A `.gpls` playlist opens into its local videos (a remote entry is skipped,
//    never handed to mpv) and the canvas plays them.
//
// Since ADR 0032 the shipped window carries no developer probe lines, so every
// observation here goes through what a user sees: the stage's own
// `playback-canvas-summary` line (`4 videos playing`, `3 playing · 1 paused`),
// the `canvas-cell-<id>` testIDs, and the Settings Hub's `Appearance:` label
// (the theme toggle lives there now).
//
// Safety, on both modes:
//
// - Every source opens `playbackSilent: true` (`ao=null` + `mute=yes`), so a run
//   is inaudible.
// - `nativePlayback` comes with `silent` and the launch overrides of ADR 0028
//   §4 (a unique `/tmp` data dir, no Now Playing centers, no legacy scan, no
//   native panels, no browser hand-offs, no quit).
// - On pure headless (`GitHub`'s `check`) `isTargetHost()` is false, and the
//   test returns **before** opening the app: no libmpv is loaded, no clip is
//   enumerated, nothing is asserted and no PNG is written.
// - The captures go to `/tmp` (never into the repository): the orchestrator
//   reviews them and commits curated copies under `docs/screenshots/`.
// - The playlist case needs `python3 scripts/make_playback_visual_fixture.py`
//   first (it writes `/tmp/np-playback-visual/fixture-playlist.gpls`); a missing
//   or unreadable fixture fails the case with the app's own notice in the
//   message instead of passing quietly.

import { type App, expect, open, test } from "nsh/test";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-playback-visual-evidence";
/** `scripts/make_playback_visual_fixture.py` writes this file. */
const PLAYLIST_FIXTURE = "/tmp/np-playback-visual/fixture-playlist.gpls";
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

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** `ShellLaunchOverrides` (ADR 0028 §4) with a unique `/tmp` data directory. */
function safeLaunch(tag: string): Record<string, string | boolean> {
  return {
    dataDir: `/tmp/np-i79-visual-${tag}-${crypto.randomUUID()}`,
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

/** Whether the stage's own summary line says exactly this text. */
function showsSummary(app: App, summary: string): boolean {
  return app.texts().includes(summary);
}

/** The stage's summary line (`4 videos playing`, `3 playing · 1 paused`). */
function summaryText(app: App): string {
  const count = app.texts().filter((text) => /^\d+ (video|videos)/.test(text));
  if (count.length > 0) return count.join(" / ");
  return app.texts().filter((text) => /^\d+ playing/.test(text)).join(" / ");
}

/**
 * Reveal the canvas's global control bar (issue #89): the summary sentence
 * lives in it, and it is mounted only while the pointer is in the top band.
 * The pointer stays there until another pointer step moves it.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await app.wait(40);
}

/**
 * Wait until the revealed bar's summary says exactly this.
 *
 * Each look reveals the bar first (the previous step may have parked the
 * pointer on a cell, which hides it), so a group command can be observed even
 * though the bar is normally hidden at rest.
 */
async function untilSummary(app: App, want: string, ms: number, label: string): Promise<void> {
  const start = Date.now();
  for (;;) {
    await revealTopControls(app);
    if (showsSummary(app, want)) return;
    if (Date.now() - start > ms) {
      const lines = app.texts().filter((text) => text.includes("video") || text.includes("Error"));
      throw new Error(
        `timed out after ${ms}ms for ${label} (summary=${summaryText(app)}, lines=${JSON.stringify(lines)})`,
      );
    }
    await localPause(50);
  }
}

async function untilLocal(app: App, cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      const lines = app.texts().filter((text) => text.includes("video") || text.includes("Error"));
      throw new Error(`timed out after ${ms}ms for ${label} (lines=${JSON.stringify(lines)})`);
    }
    await localPause(50);
  }
}

/** Open the Settings Hub (the one place the theme toggle lives, ADR 0032). */
/**
 * Open the Settings Hub: the empty canvas's gear when it is on screen, else the
 * shipped `Settings…` shortcut (`⌘,`), the only entrance once videos play
 * (issue #87 removed the persistent gear from the player column).
 */
async function openHub(app: App): Promise<void> {
  if (app.shows("id:shell-open-settings")) await app.press("id:shell-open-settings");
  else await app.keyboard.press("mod+,");
  await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "the Settings Hub");
}

/** Close the Hub with its one primary action. */
async function closeHub(app: App): Promise<void> {
  await app.press("id:settings-hub-done");
  await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");
}

/** Put the shell in one appearance through the Hub and leave the Hub closed. */
async function setAppearance(app: App, scheme: "Light" | "Dark"): Promise<void> {
  await openHub(app);
  if (app.texts().some((text) => text === `Appearance: ${scheme}`) === false) {
    await app.press("label:Toggle color scheme");
    await untilLocal(
      app,
      () => app.texts().some((text) => text === `Appearance: ${scheme}`),
      15_000,
      `the ${scheme} appearance`,
    );
  }
  await closeHub(app);
}

/**
 * Put the pointer on a cell so its overlay chrome is up (the overlay's own
 * `overlay_show: pointer` rule plus its 300 ms delay), then press one of its
 * controls.
 *
 * A hover immediately before **every** press is deliberate: the chrome hides
 * after `overlay_timeout` (3 s), and a status wait may outlast that window, so a
 * press must never assume the controls are still up.
 */
async function pressOverlayControl(app: App, cellId: string, control: string): Promise<void> {
  await app.hover(`id:canvas-hit-${cellId}`);
  await app.waitFor(`id:overlay-${control}-${cellId}`);
  await app.press(`id:overlay-${control}-${cellId}`);
}

/**
 * Put the pointer on a cell so its overlay chrome is up for a capture.
 *
 * The pointer lands on the cell's hit layer, never on one of its
 * tooltip-bearing bar buttons, and the settle wait lets the host's tooltip
 * delay lapse: no hint bubble can photobomb the PNG.
 */
async function raiseOverlay(app: App, cellId: string): Promise<void> {
  await app.hover(`id:canvas-hit-${cellId}`);
  await app.waitFor(`id:overlay-play-pause-${cellId}`);
  await app.wait(600);
}

/** Capture one evidence PNG and prove it is a real image, not a blank frame. */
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

test("production App.tsx opens four local clips into live cells and plays, pauses and closes them silently", async () => {
  // Pure headless: never open the app, so no libmpv source is created.
  if (!isTargetHost()) return;

  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: {
      params: {
        ...safeLaunch("canvas4"),
        autoOpenTestClips: 4,
      },
    },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:playback-canvas");

    // All four real sources load, and the revealed bar's summary says so.
    await revealTopControls(app);
    await untilSummary(
      app,
      "4 videos playing",
      45_000,
      `four real libmpv sources playing (summary=${summaryText(app)})`,
    );
    for (const cellId of ["c1", "c2", "c3", "c4"]) {
      expect(app.shows(`id:canvas-cell-${cellId}`)).toBe(true);
    }

    // The shipped window stays clean: the status line, no probes, no options.
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);
    expect(app.shows("id:shell-card")).toBe(false);
    expect(app.shows("id:theme-toggle")).toBe(false);

    // Light capture, with the pointer on the first cell so its overlay is up.
    await setAppearance(app, "Light");
    await raiseOverlay(app, "c1");
    await capture(app, "root-4-videos-light.png");

    // The transport really pauses one playing source and resumes it.
    await pressOverlayControl(app, "c1", "play-pause");
    await untilSummary(
      app,
      "3 playing · 1 paused",
      15_000,
      `the first cell paused (summary=${summaryText(app)})`,
    );
    await pressOverlayControl(app, "c1", "play-pause");
    await untilSummary(
      app,
      "4 videos playing",
      15_000,
      `the first cell resumed (summary=${summaryText(app)})`,
    );

    // Dark capture.
    await setAppearance(app, "Dark");
    await raiseOverlay(app, "c1");
    await capture(app, "root-4-videos-dark.png");

    // Closing one cell closes exactly its source.
    await pressOverlayControl(app, "c4", "close");
    await untilLocal(
      app,
      () => !app.shows("id:canvas-cell-c4"),
      20_000,
      "the fourth cell to close",
    );
    expect(app.shows("id:canvas-cell-c1")).toBe(true);

    // Close All (in the revealed top bar) empties the stage and closes the
    // remaining three sources.
    await revealTopControls(app);
    await app.press("id:shell-close-all");
    await untilLocal(
      app,
      () => app.shows("id:canvas-open-files"),
      20_000,
      "every canvas cell closed",
    );
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    // No browser hand-off ever happened, and no window was opened.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 120_000);

test("production App.tsx opens a .gpls playlist's local videos and skips its remote entry", async () => {
  if (!isTargetHost()) return;

  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: {
      params: {
        ...safeLaunch("playlist"),
        autoOpenTestClips: 0,
        autoOpenPlaylistPath: PLAYLIST_FIXTURE,
      },
    },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:playback-canvas");

    // The fixture is written by `scripts/make_playback_visual_fixture.py` before
    // this run. Its three local entries must load and render: a missing or
    // malformed fixture fails here, with the app's own notice in the message
    // (`untilLocal` prints the texts that mention a failure).
    await untilSummary(
      app,
      "3 videos playing",
      45_000,
      `the playlist's three local videos played (run scripts/make_playback_visual_fixture.py first; fixture=${PLAYLIST_FIXTURE})`,
    );

    // Three local entries loaded; the playlist's `https://` entry was skipped,
    // so three — never four — sources exist.
    expect(app.shows("id:canvas-cell-c3")).toBe(true);
    expect(app.shows("id:canvas-cell-c4")).toBe(false);
    expect(app.shows("id:shell-footer-status")).toBe(true);

    await setAppearance(app, "Light");
    await raiseOverlay(app, "c1");
    await capture(app, "playlist-3-videos-light.png");

    await revealTopControls(app);
    await app.press("id:shell-close-all");
    await untilLocal(app, () => app.shows("id:canvas-open-files"), 20_000, "the playlist's cells to close");
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 120_000);
