// Native visual acceptance for issue #79: the root window's real multi-video
// playback canvas.
//
// Two things only a real target can prove, and this file proves them on the
// production `App.tsx` with real `libmpv` sources:
//
// 1. Four local test clips open into four live cells, all four load, all four
//    render frames through the real `gpuView("nativeplayer/video")`, and the
//    transport controls pause and resume them.
// 2. A `.gpls` playlist opens into its local videos (a remote entry is skipped,
//    never handed to mpv) and the canvas plays them.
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

/** The `playback-engine-status` line. */
function engineStatus(app: App): string {
  return app.texts().find((text) => text.startsWith("sources=")) ?? "";
}

/** The `shell-active-cell` line (`active=c1 · cells=4`). */
function activeLine(app: App): string {
  return app.texts().find((text) => text.startsWith("active=")) ?? "";
}

async function untilLocal(app: App, cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      const lines = app.texts().filter(
        (text) =>
          text.startsWith("sources=") ||
          text.startsWith("active=") ||
          text.includes("could not") ||
          text.includes("Error"),
      );
      throw new Error(`timed out after ${ms}ms for ${label} (lines=${JSON.stringify(lines)})`);
    }
    await localPause(50);
  }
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
  await app.wait(450);
  await app.press(`id:overlay-${control}-${cellId}`);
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
    await app.waitFor("id:shell-card");

    // All four real sources load and render frames through the real renderer.
    await untilLocal(
      app,
      () => {
        const status = engineStatus(app);
        return status.includes("sources=4") && status.includes("loaded=4") && status.includes("frames=yes");
      },
      45_000,
      "four real libmpv sources loaded and rendered",
    );

    // The production footer stays clean, and the stage owns the window's height.
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);
    expect(activeLine(app)).toContain("cells=4");
    expect(engineStatus(app)).toContain("playing=4");
    expect(app.texts()).toContain("4 videos playing");

    // Light capture, with the pointer on the first cell so its overlay is up.
    if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
      await app.press("label:Toggle color scheme");
    }
    await app.waitFor("text:Appearance: Light");
    await app.hover("id:canvas-hit-c1");
    await app.wait(450);
    await capture(app, "root-4-videos-light.png");

    // The transport really pauses one playing source and resumes it.
    await pressOverlayControl(app, "c1", "play-pause");
    await untilLocal(
      app,
      () => engineStatus(app).includes("playing=3"),
      15_000,
      `the first cell paused (status=${engineStatus(app)})`,
    );
    expect(app.texts()).toContain("3 playing · 1 paused");
    await pressOverlayControl(app, "c1", "play-pause");
    await untilLocal(
      app,
      () => engineStatus(app).includes("playing=4"),
      15_000,
      `the first cell resumed (status=${engineStatus(app)})`,
    );

    // Dark capture.
    await app.press("label:Toggle color scheme");
    await app.waitFor("text:Appearance: Dark");
    await app.hover("id:canvas-hit-c2");
    await app.wait(450);
    await capture(app, "root-4-videos-dark.png");

    // Closing one cell closes exactly its source.
    await pressOverlayControl(app, "c4", "close");
    await untilLocal(
      app,
      () => engineStatus(app).includes("sources=3"),
      20_000,
      `the fourth cell closed (status=${engineStatus(app)})`,
    );
    expect(activeLine(app)).toContain("cells=3");

    // Close All empties the stage and closes the remaining three sources.
    await app.press("id:shell-close-all");
    await untilLocal(
      app,
      () => app.texts().some((text) => text.startsWith("active=") && text.includes("cells=0")),
      20_000,
      "every canvas cell closed",
    );
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    // No browser hand-off ever happened, and no window was opened.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
});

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
    await app.waitFor("id:shell-card");

    // The fixture is written by `scripts/make_playback_visual_fixture.py` before
    // this run. Its three local entries must load and render: a missing or
    // malformed fixture fails here, with the app's own notice in the message
    // (`untilLocal` prints the texts that mention a failure).
    await untilLocal(
      app,
      () => {
        const status = engineStatus(app);
        return status.includes("sources=3") && status.includes("loaded=3") && status.includes("frames=yes");
      },
      45_000,
      `the playlist's three local videos loaded (run scripts/make_playback_visual_fixture.py first; fixture=${PLAYLIST_FIXTURE})`,
    );

    // Three local entries loaded; the playlist's `https://` entry was skipped,
    // so three — never four — sources exist.
    expect(activeLine(app)).toContain("cells=3");
    expect(app.texts().some((text) => text.includes("Playlist opened"))).toBe(true);
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(app.shows("id:canvas-cell-c3")).toBe(true);
    expect(app.shows("id:canvas-cell-c4")).toBe(false);

    if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
      await app.press("label:Toggle color scheme");
    }
    await app.waitFor("text:Appearance: Light");
    await app.hover("id:canvas-hit-c1");
    await app.wait(450);
    await capture(app, "playlist-3-videos-light.png");

    await app.press("id:shell-close-all");
    await untilLocal(
      app,
      () => app.texts().some((text) => text.startsWith("active=") && text.includes("cells=0")),
      20_000,
      "the playlist's cells closed",
    );
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
});
