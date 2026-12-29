// Native visual acceptance for issue #81 (updated for issue #83's player-only
// window and Settings Hub): the shell's icon buttons.
//
// What only a real target can prove, and this file proves on the production
// `App.tsx` with real `libmpv` sources:
//
// 1. The icon-only buttons draw their `src/ui` `Icon` glyphs (Lucide vectors
//    tinted from semantic tokens): the canvas's own global play/pause and mute
//    toggles and Close All over the playing cells, the empty state's gear, and
//    the Settings Hub's index (one glyph per page) beside the theme toggle's
//    sun/moon.
// 2. The per-cell bars are icon-only too, and pressing a Play/Pause icon
//    pauses exactly that cell, while the theme toggle repaints the whole shell.
//
// Since ADR 0032 the window carries no probe lines, so the appearance and the
// playback state are read from what a user sees: the stage's own summary line
// (`4 videos playing`, `3 playing · 1 paused`), the `canvas-cell-<id>` testIDs,
// and the Hub's `Appearance:` label.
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

/**
 * The icon-only controls the CANVAS draws over playing cells, by `testID`
 * (issue #87: the global group toggles and Close All; the open-media glyphs
 * moved to the Hub's Library page).
 */
const CANVAS_ICONS = [
  "icon-canvas-toggle-all-playback",
  "icon-canvas-toggle-all-mute",
  "icon-shell-close-all",
] as const;

/** The icon-only controls the Hub's Library page draws, by `testID`. */
const LIBRARY_ICONS = [
  "icon-shell-add-files",
  "icon-shell-add-folder",
  "icon-shell-open-playlist",
  "icon-shell-add-bookmark",
] as const;

/** The Hub's index glyphs, by page. */
const HUB_ICONS = [
  "icon-settings-nav-general",
  "icon-settings-nav-playback",
  "icon-settings-nav-audio",
  "icon-settings-nav-decoding",
  "icon-settings-nav-overlay",
  "icon-settings-nav-mouse",
  "icon-settings-nav-grid",
  "icon-settings-nav-library",
  "icon-settings-nav-shortcuts",
  "icon-settings-nav-language",
  "icon-settings-nav-system",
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

/** Open the Settings Hub (where the theme toggle and page index live). */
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
 * Park the pointer on a spot that can never own a tooltip, then let the host's
 * tooltip delay lapse, so no hint bubble can photobomb the next PNG: a Hub
 * capture parks on the page SUBTITLE, a canvas capture on the CANVAS itself
 * (issue #87 removed the strip whose status line used to be the spot). Both
 * were verified hoverable in pure headless before being used here.
 */
async function parkPointer(app: App, where: "hub" | "canvas"): Promise<void> {
  await app.hover(where === "hub" ? "id:settings-page-subtitle" : "id:playback-canvas");
  await app.wait(600);
}

/** Capture one evidence PNG and prove it is a real image, not a blank frame. */
async function capture(app: App, name: string): Promise<void> {
  const png = await app.screenshot(`${EVIDENCE_DIR}/${name}`);
  expect(png.length).toBeGreaterThan(MIN_PNG_BYTES);
}

/**
 * Reveal the canvas's global control bar (issue #89): the two group toggles and
 * Close All live in it, and it is mounted only while the pointer is in the
 * canvas's top band.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await app.wait(40);
}

/**
 * Wait until the revealed bar's summary says exactly this (issue #89: the bar is
 * hidden at rest, so each look reveals it first).
 */
async function untilSummary(app: App, want: string, ms: number, label: string): Promise<void> {
  const start = Date.now();
  for (;;) {
    await revealTopControls(app);
    if (app.texts().includes(want)) return;
    if (Date.now() - start > ms) {
      const lines = app.texts().filter((text) => text.includes("video") || text.includes("Error"));
      throw new Error(`timed out after ${ms}ms for ${label} (lines=${JSON.stringify(lines)})`);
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
    await app.waitFor("id:playback-canvas");

    // Four real sources load and the revealed bar's summary says all four play.
    await untilSummary(
      app,
      "4 videos playing",
      45_000,
      "four real libmpv sources playing",
    );

    // Light first: the canvas's global icon controls over four live cells. They
    // sit in the top bar, so the pointer reaches the top band first (issue #89);
    // at rest none of them is in the tree at all.
    await setAppearance(app, "Light");
    await localPause(700);
    await parkPointer(app, "canvas");
    for (const id of CANVAS_ICONS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }
    await revealTopControls(app);
    for (const id of CANVAS_ICONS) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    for (const id of cellIcons("c1")) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    expect(app.shows("id:overlay-play-pause-c3")).toBe(true);
    expect(app.openedUrls().length).toBe(0);
    await parkPointer(app, "canvas");
    await capture(app, "icon-canvas-light.png");

    // The Hub's index is icon-only too: one glyph per page beside the theme
    // toggle's sun (light already) and its `Appearance:` label.
    await openHub(app);
    for (const id of HUB_ICONS) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    expect(app.shows("id:icon-theme-toggle")).toBe(true);
    // The Library page draws the three open-media glyphs (issue #87).
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:icon-shell-add-files"), 15_000, "the library page glyphs");
    for (const id of LIBRARY_ICONS) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    await app.press("id:settings-nav-general");
    await untilLocal(app, () => app.shows("id:icon-theme-toggle"), 15_000, "the general page");
    await parkPointer(app, "hub");
    await capture(app, "icon-settings-hub.png");
    await closeHub(app);

    // Pausing two cells by their Play/Pause icons shows `play` triangles on
    // `c1`/`c3` beside `pause` bars on `c2`/`c4`. The label of each icon-only
    // button is bound to the same `cellNow()?.paused` as its glyph, so reading
    // it back proves the glyph flipped on screen.
    await app.press("id:overlay-play-pause-c1");
    await app.press("id:overlay-play-pause-c3");
    await untilSummary(
      app,
      "2 playing · 2 paused",
      20_000,
      "the first and third cells paused",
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
    await parkPointer(app, "canvas");
    await capture(app, "icon-paused-icons.png");

    // The same icons resume them, and the label follows back.
    await app.press("id:overlay-play-pause-c1");
    await app.press("id:overlay-play-pause-c3");
    await untilSummary(
      app,
      "4 videos playing",
      20_000,
      "the first and third cells resumed",
    );
    await untilLocal(
      app,
      () => app.accessibility("id:overlay-play-pause-c1")?.label === "Pause",
      10_000,
      "the first cell's Play/Pause glyph followed it back into Pause",
    );
    expect(app.accessibility("id:overlay-play-pause-c1")?.label).toBe("Pause");

    // Dark: the theme toggle's icon swapped to the moon and the shell repainted.
    await setAppearance(app, "Dark");
    await parkPointer(app, "canvas");
    await capture(app, "icon-canvas-dark.png");

    // Closing one cell by its Close icon closes exactly that source.
    await app.press("id:overlay-close-c4");
    await untilLocal(
      app,
      () => !app.shows("id:canvas-cell-c4"),
      20_000,
      "the fourth cell to close",
    );

    // Close All (in the revealed top bar) empties the stage.
    await revealTopControls(app);
    await app.press("id:shell-close-all");
    await untilLocal(
      app,
      () => app.shows("id:canvas-open-files"),
      20_000,
      "every canvas cell closed",
    );
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    // No browser hand-off ever happened.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 240_000);
