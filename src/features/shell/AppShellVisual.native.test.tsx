// Native visual-acceptance evidence for issue #76 (shell footer chrome, card
// separation, intake preview button wrapping).
//
// Cross-mode safe: on pure headless `nsh test` (GitHub `check`) `app.screenshot()`
// fails with `"needs a real platform"` or `ERR_NSH_TEST_UNSUPPORTED`, so every
// test returns from `nativeHost()` before touching a native service, before any
// assertion and before writing any PNG.
//
// The captures are written inside the native host to `/tmp` (never into the
// repository): the orchestrator reviews them, optimises them and commits the
// curated copies under `docs/screenshots/` under its own capture step.

import { type App, expect, open, test } from "nsh/test";

const EVIDENCE_DIR = "/tmp/np-i76-visual-evidence";

/** The nine developer probe anchors that must NOT reach the production footer. */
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
    dataDir: `/tmp/np-i76-visual-${tag}-${crypto.randomUUID()}`,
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

test("production root shell renders clean light and dark footers with separated cards", async () => {
  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: { params: safeLaunch("root") },
  });
  try {
    if (!(await nativeHost(app))) return;
    await app.waitFor("id:shell-card");

    // Light first: one clean human status line, zero developer probes.
    if (app.texts().some((t) => t.includes("Appearance: Dark"))) {
      await app.press("label:Toggle color scheme");
    }
    await app.waitFor("text:Appearance: Light");
    expect(app.shows("id:shell-footer-status")).toBe(true);
    assertProbesHidden(app);
    expect(app.shows("id:shell-workspace-scroll")).toBe(true);
    expect(app.shows("id:intake-panel")).toBe(true);
    expect(app.shows("id:shell-active-cell")).toBe(true);
    // Entrance fade is `motion.slow` (360 ms): let opacity land at 1.
    await localPause(700);
    const light = await app.screenshot(`${EVIDENCE_DIR}/root-shell-light.png`);
    expect(light.length).toBeGreaterThan(10_000);

    // Dark: the same clean footer and separation.
    await app.press("label:Toggle color scheme");
    await app.waitFor("text:Appearance: Dark");
    assertProbesHidden(app);
    await localPause(700);
    const dark = await app.screenshot(`${EVIDENCE_DIR}/root-shell-dark.png`);
    expect(dark.length).toBeGreaterThan(10_000);

    // Settings still opens over the shell and closes by native Escape.
    await app.press("id:shell-open-settings");
    await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "settings open on native host");
    await localPause(1_000);
    await app.keyboard.press("escape");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "settings closed by native Escape");

    // Nothing was handed off to a browser, and the intake toolbar still works on
    // the real native host: pressing Add Files… fills the clean footer.
    await app.press("id:shell-add-files");
    await untilLocal(
      app,
      () => app.texts().includes("Open files: cancelled (no plan)"),
      10_000,
      "clean footer shows intake outcome on native host",
    );
    assertProbesHidden(app);
    expect(app.openedUrls().length).toBe(0);
  } finally {
    await closeWindow(app, "main");
    await localPause(200);
  }
});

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
