// Native visual acceptance for issue #81: the shell's icon buttons.
//
// What only a real target can prove, and this file proves on the production
// `App.tsx` with real `libmpv` sources:
//
// 1. The toolbar's icon-only buttons draw their `src/ui` `Icon` glyphs (Lucide
//    vectors tinted from semantic tokens) beside the visible `Appearance:`
//    label, in both appearances.
// 2. The per-cell bars are icon-only too, and pressing a Play/Pause icon
//    pauses exactly that cell and swapping to the theme's moon icon repaints
//    the whole shell.
//
// Safety, on both modes:
//
// - Every source opens `playbackSilent: true` (`ao=null` + `mute=yes`), so a
//   run is inaudible.
// - `nativePlayback` comes with the launch overrides of ADR 0028 §4 (a unique
//   `/tmp` data dir, no Now Playing centers, no legacy scan, no native panels,
//   no browser hand-offs, no quit).
// - On pure headless (`GitHub`'s `check`) `isTargetHost()` is false, and the
//   test returns **before** opening the app: no libmpv is loaded, no clip is
//   enumerated, nothing is asserted and no PNG is written.
// - The captures go to `/tmp` (never into the repository): the orchestrator
//   runs `mkdir -p /tmp/np-i81-visual-evidence`, reviews the PNGs and commits
//   curated copies under `docs/screenshots/nsh-icon-buttons/`.

import { type App, expect, open, test } from "nsh/test";
import { GridEngine } from "player-core";

const EVIDENCE_DIR = "/tmp/np-i81-visual-evidence";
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
    dataDir: `/tmp/np-i81-visual-${tag}-${crypto.randomUUID()}`,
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

/** The icon-only controls the shell draws, by `testID`. */
const TOOLBAR_ICONS = [
  "icon-theme-toggle",
  "icon-shell-open-settings",
  "icon-shell-open-checkup",
  "icon-shell-add-bookmark",
  "icon-shell-open-templates",
  "icon-shell-open-shortcuts",
  "icon-shell-add-files",
  "icon-shell-add-folder",
  "icon-shell-open-playlist",
  "icon-shell-close-all",
] as const;

/** One cell's icon-only transport controls. */
function cellIcons(cellId: string): string[] {
  return [
    `icon-overlay-play-pause-${cellId}`,
    `icon-overlay-mute-${cellId}`,
    `icon-overlay-close-${cellId}`,
    `icon-overlay-single-${cellId}`,
  ];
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

test("production App.tsx renders icon-only controls over four playing videos and drives them", async () => {
  // Pure headless: never open the app, so no libmpv source is created.
  if (!isTargetHost()) return;

  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: {
      params: {
        ...safeLaunch("icons"),
        autoOpenTestClips: 4,
      },
    },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:shell-card");

    // Four real sources load and render frames through the real renderer.
    await untilLocal(
      app,
      () => {
        const status = engineStatus(app);
        return status.includes("sources=4") && status.includes("loaded=4") && status.includes("frames=yes");
      },
      45_000,
      "four real libmpv sources loaded and rendered",
    );
    await untilLocal(
      app,
      () => engineStatus(app).includes("playing=4"),
      45_000,
      `all four sources playing (status=${engineStatus(app)})`,
    );

    // Light first: one clean icon toolbar over four live cells.
    if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
      await app.press("label:Toggle color scheme");
    }
    await app.waitFor("text:Appearance: Light");
    await localPause(700);
    for (const id of TOOLBAR_ICONS) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    for (const id of cellIcons("c1")) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    expect(app.shows("id:overlay-play-pause-c3")).toBe(true);
    expect(app.openedUrls().length).toBe(0);
    await capture(app, "icon-canvas-light.png");

    // Pausing two cells by their Play/Pause icons shows `play` triangles on
    // `c1`/`c3` beside `pause` bars on `c2`/`c4`. The label of each icon-only
    // button is bound to the same `cellNow()?.paused` as its glyph, so reading
    // it back proves the glyph flipped on screen.
    await app.press("id:overlay-play-pause-c1");
    await app.press("id:overlay-play-pause-c3");
    await untilLocal(
      app,
      () => engineStatus(app).includes("playing=2"),
      20_000,
      `the first and third cells paused (status=${engineStatus(app)})`,
    );
    await untilLocal(
      app,
      () => app.accessibility("id:overlay-play-pause-c1")?.label === "Play",
      10_000,
      "the first cell's Play/Pause glyph followed it into Play",
    );
    expect(app.accessibility("id:overlay-play-pause-c1")?.label).toBe("Play");
    expect(app.accessibility("id:overlay-play-pause-c3")?.label).toBe("Play");
    expect(app.accessibility("id:overlay-play-pause-c2")?.label).toBe("Pause");
    await capture(app, "icon-paused-icons.png");

    // The same icons resume them, and the label follows back.
    await app.press("id:overlay-play-pause-c1");
    await app.press("id:overlay-play-pause-c3");
    await untilLocal(
      app,
      () => engineStatus(app).includes("playing=4"),
      20_000,
      `the first and third cells resumed (status=${engineStatus(app)})`,
    );
    await untilLocal(
      app,
      () => app.accessibility("id:overlay-play-pause-c1")?.label === "Pause",
      10_000,
      "the first cell's Play/Pause glyph followed it back into Pause",
    );
    expect(app.accessibility("id:overlay-play-pause-c1")?.label).toBe("Pause");

    // Dark: the theme toggle's icon swapped to the moon and the shell repainted.
    await app.press("label:Toggle color scheme");
    await app.waitFor("text:Appearance: Dark");
    await localPause(600);
    await capture(app, "icon-canvas-dark.png");

    // Closing one cell by its Close icon closes exactly that source.
    await app.press("id:overlay-close-c4");
    await untilLocal(
      app,
      () => activeLine(app).includes("cells=3") && engineStatus(app).includes("sources=3"),
      20_000,
      `the fourth cell closed (status=${engineStatus(app)})`,
    );

    // Close All empties the stage.
    await app.press("id:shell-close-all");
    await untilLocal(
      app,
      () => app.texts().some((text) => text.startsWith("active=") && text.includes("cells=0")),
      20_000,
      "every canvas cell closed",
    );
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    // No browser hand-off ever happened.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
