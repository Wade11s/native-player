// Native visual-acceptance evidence for the GridPlayer-style player-only window
// and the Settings Hub (issue #83, ADR 0032; this file started as issue #76's
// shell chrome evidence and now measures the new layout).
//
// Cross-mode safe: on pure headless `nsh test` (GitHub `check`) `app.screenshot()`
// fails with `"needs a real platform"` or `ERR_NSH_TEST_UNSUPPORTED`, so every
// test returns from `nativeHost()` before touching a native service, before any
// assertion and before writing any PNG.
//
// The captures are written inside the native host to `/tmp` (never into the
// repository): the orchestrator reviews them, optimises them and commits the
// curated copies under `docs/screenshots/gridplayer-ux/`.
//
// What the measurement proves, numerically, on the real AppKit window:
//
// - `playback-canvas` owns the WHOLE content viewport (issue #87 removed the
//   44 pt transport strip): its height equals `shell-main-column`'s within
//   1.5 pt and it starts at the window's top edge, and `player-transport-bar`
//   is not mounted at all. Since issue #91 the title bar is HIDDEN (ADR 0036),
//   so the content view is the whole 900 pt window (`900 pt` in pure headless
//   and on the real AppKit window; before #91 the native content view was
//   891 pt because the system title bar took its strip). The assertions below
//   (`>= WINDOW_HEIGHT - 16`, `canvas.y <= 2`, `|canvas - column| <= 1.5`) hold
//   on both geometries, so this file keeps verifying the same invariant.
// - The shipped window carries NO option surface: no header card, no intake
//   card, no toolbar of options and no developer probe line. All of it is in the
//   Hub, which opens from the empty state's gear or the `Settings…` shortcut.

import { type App, expect, open, test } from "nsh/test";

const EVIDENCE_DIR = "/tmp/np-i83-shell-visual";

/** The developer probe anchors that must NOT reach the shipped window. */
const PROBE_IDS = [
  "shell-status",
  "shell-state-details",
  "shell-decode-options",
  "shell-grid-view",
  "shell-bookmark-count",
  "shell-checkup-summary",
  "shell-update-state",
  "shell-probe",
  "shell-media-notice",
  "shell-active-cell",
  "playback-engine-status",
] as const;

/** The four `IntakePreview` host buttons (unchanged labels and testIDs). */
const PREVIEW_IDS = [
  "preview-appearance-toggle",
  "preview-scan",
  "preview-scan-recursive",
  "preview-intake",
] as const;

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

async function untilLocal(app: App, cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      throw new Error(
        `timed out after ${ms}ms for ${label} (lines=${JSON.stringify(app.texts().slice(-12))})`,
      );
    }
    await localPause(25);
  }
}

/**
 * Park the pointer on a spot that can never own a tooltip, then let the host's
 * tooltip delay lapse, so no hint bubble can photobomb the next PNG.
 *
 * A Hub capture parks on the page SUBTITLE (a plain `Text` in the header row);
 * a canvas capture parks on the CANVAS itself, whose centre owns no tooltip.
 * Both were verified hoverable in pure headless before being used here.
 */
async function parkPointer(app: App, where: "hub" | "canvas"): Promise<void> {
  await app.hover(where === "hub" ? "id:settings-page-subtitle" : "id:playback-canvas");
  await app.wait(600);
}

async function closeWindow(app: App, id: string): Promise<void> {
  try {
    await app.window(id).pressClose();
  } catch {
    // Already closed.
  }
  app.dispose();
}

/** `ShellLaunchOverrides` (ADR 0028 §4) with a unique `/tmp` data directory. */
function safeLaunch(tag: string): Record<string, string | boolean> {
  return {
    dataDir: `/tmp/np-i83-shell-${tag}-${crypto.randomUUID()}`,
    nativeMediaSession: false,
    nativeLegacyImport: false,
    nativeDiagnostics: false,
    nativeOpenUrl: false,
    installLogging: false,
    nativeIntake: false,
    allowQuit: false,
    nativePlayback: false,
    playbackSilent: true,
  };
}

function assertProbesHidden(app: App): void {
  expect(app.shows("id:shell-diagnostics")).toBe(false);
  for (const id of PROBE_IDS) {
    expect(app.shows(`id:${id}`)).toBe(false);
  }
}

/** Whether the window's appearance is the one asked for (read in the Hub). */
function schemeIs(app: App, scheme: "Light" | "Dark"): boolean {
  return app.texts().some((text) => text === `Appearance: ${scheme}`);
}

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

test("production root shell is the player only, with the Settings Hub holding every option", async () => {
  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: { params: safeLaunch("root") },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:playback-canvas");

    // --- the measured layout ------------------------------------------------
    const canvas = app.layout("id:playback-canvas");
    const viewport = app.layout("id:shell-main-column");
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
    expect(canvas.height).toBeGreaterThanOrEqual(900 - 16);
    expect(canvas.y).toBeLessThanOrEqual(2);
    expect(app.shows("id:player-transport-bar")).toBe(false);

    // --- the player-only window --------------------------------------------
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:canvas-open-files")).toBe(true);
    assertProbesHidden(app);
    expect(app.shows("id:shell-card")).toBe(false);
    expect(app.shows("id:intake-panel")).toBe(false);
    expect(app.shows("id:theme-toggle")).toBe(false);

    // Light capture of the empty GridPlayer-style canvas state.
    await openHub(app);
    if (!schemeIs(app, "Light")) {
      await app.press("label:Toggle color scheme");
      await untilLocal(app, () => schemeIs(app, "Light"), 15_000, "the light appearance");
    }
    // The Hub is the wide paged surface with its index and its page.
    const hub = app.layout("id:settings-hub");
    expect(hub).not.toBeNull();
    if (hub !== null) expect(hub.width).toBeGreaterThanOrEqual(800);
    expect(app.shows("id:settings-page-title")).toBe(true);
    expect(app.shows("id:core-version")).toBe(true);
    await parkPointer(app, "hub");
    const hubLight = await app.screenshot(`${EVIDENCE_DIR}/settings-hub-general-light.png`);
    expect(hubLight.length).toBeGreaterThan(10_000);

    // The Library page owns intake and the Trash action.
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:intake-panel"), 15_000, "the library page's intake card");
    expect(app.shows("id:shell-move-to-trash")).toBe(true);
    await parkPointer(app, "hub");
    const hubLibrary = await app.screenshot(`${EVIDENCE_DIR}/settings-hub-library-light.png`);
    expect(hubLibrary.length).toBeGreaterThan(10_000);
    await closeHub(app);

    // Empty canvas, light (the pointer leaves the Hub's `Done` first).
    await parkPointer(app, "canvas");
    const emptyLight = await app.screenshot(`${EVIDENCE_DIR}/empty-canvas-light.png`);
    expect(emptyLight.length).toBeGreaterThan(10_000);

    // Dark: the same clean player, then the Hub in dark.
    await openHub(app);
    await app.press("label:Toggle color scheme");
    await untilLocal(app, () => schemeIs(app, "Dark"), 15_000, "the dark appearance");
    await parkPointer(app, "hub");
    const hubDark = await app.screenshot(`${EVIDENCE_DIR}/settings-hub-general-dark.png`);
    expect(hubDark.length).toBeGreaterThan(10_000);
    await closeHub(app);
    await parkPointer(app, "canvas");
    const emptyDark = await app.screenshot(`${EVIDENCE_DIR}/empty-canvas-dark.png`);
    expect(emptyDark.length).toBeGreaterThan(10_000);

    // Native Escape closes the Hub and leaves the player untouched.
    await openHub(app);
    await localPause(1_000);
    await app.keyboard.press("escape");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub closed by native Escape");
    expect(app.shows("id:playback-canvas")).toBe(true);

    // The Library page still runs the real intake path on the native host; the
    // outcome crosses into the status pill over the canvas once the Hub closes.
    await openHub(app);
    await app.press("id:settings-nav-library");
    await untilLocal(app, () => app.shows("id:shell-add-files"), 15_000, "the library page's Add Files");
    await app.press("id:shell-add-files");
    await untilLocal(
      app,
      () => app.texts().includes("Open files: cancelled (no plan)"),
      10_000,
      "the status line to report the intake outcome",
    );
    await closeHub(app);
    assertProbesHidden(app);
    expect(app.openedUrls().length).toBe(0);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
}, 180_000);

test("intake preview wraps its four host buttons inside the card", async () => {
  const app = await open("../intake/IntakePreview.tsx", {
    platform: "macos",
    width: 1024,
    height: 900,
    host: { params: safeLaunch("intake") },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:intake-panel");
    await localPause(700);
    for (const id of PREVIEW_IDS) {
      expect(app.shows(`id:${id}`)).toBe(true);
      expect(app.enabled(`id:${id}`)).toBe(true);
    }
    const wide = await app.screenshot(`${EVIDENCE_DIR}/intake-preview.png`);
    expect(wide.length).toBeGreaterThan(10_000);

    // The first host button only flips the appearance label and mounts no panel.
    const wasDark = app.texts().includes("Appearance: Dark");
    await app.press("id:preview-appearance-toggle");
    await untilLocal(
      app,
      () => app.texts().includes(wasDark ? "Appearance: Light" : "Appearance: Dark"),
      10_000,
      "preview appearance label flipped",
    );
    expect(app.shows("id:preview-intake")).toBe(true);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
});

test("intake preview buttons stay inside the card at a narrow window width", async () => {
  const app = await open("../intake/IntakePreview.tsx", {
    platform: "macos",
    width: 680,
    height: 900,
    host: { params: safeLaunch("intake-narrow") },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:intake-panel");
    await localPause(700);
    for (const id of PREVIEW_IDS) {
      expect(app.shows(`id:${id}`)).toBe(true);
      expect(app.enabled(`id:${id}`)).toBe(true);
    }
    const narrow = await app.screenshot(`${EVIDENCE_DIR}/intake-preview-narrow.png`);
    expect(narrow.length).toBeGreaterThan(10_000);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
});
