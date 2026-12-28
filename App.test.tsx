// Cross-mode tests of root `App.tsx` (no `modules` stand-ins — runs in pure
// headless `nsh test` and on `--target` native runs).
//
// Launch safety: `host.params` passes explicit `ShellLaunchOverrides` (ADR 0028
// §4) with a unique `/tmp` `dataDir` and disables OS-global side effects (real
// Now Playing centers, legacy `~/Library` scans, process logger hooks, native
// panels, browser hand-offs and process quit), so no test ever touches user
// `settings.json`, user files or OS media keys on any Mac.

import { type App, type OpenOptions, expect, open, test } from "nsh/test";

function safeLaunch(tag: string): Record<string, string | boolean> {
  return {
    dataDir: `/tmp/np-app-root-${tag}-${crypto.randomUUID()}`,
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

async function openShell(tag: string, extra: Partial<OpenOptions> = {}): Promise<App> {
  const options: OpenOptions = {
    platform: "macos",
    width: 1440,
    height: 900,
    ...extra,
    host: { params: safeLaunch(tag) },
  };
  return open("./App.tsx", options);
}

async function closeRoot(app: App): Promise<void> {
  try {
    await app.window("main").pressClose();
  } catch {
    // Window already closed.
  }
  app.dispose();
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function untilLocal(cond: () => boolean, ms: number, label: string): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) throw new Error(`timed out waiting for ${label}`);
    await localPause(25);
  }
}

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

test("renders the shell with the Rust core's version", async () => {
  const app: App = await openShell("version");
  try {
    expect(app.texts()).toContain("NativePlayer");
    // The real `player-core` crate is linked into the runner: the version
    // string crossed the Rust → TSX bridge into the integrated shell.
    expect(app.texts()).toContain("player-core 0.1.0");
    expect(app.shows("id:core-version")).toBe(true);
    expect(app.shows("id:intake-panel")).toBe(true);
    expect(app.shows("id:shell-add-files")).toBe(true);
    expect(app.shows("id:shell-open-settings")).toBe(true);
    expect(app.shows("id:shell-card")).toBe(true);
    // Move to Trash is gated off when no local deletable session is active.
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);
    // Integrated shell scheme label also mounted on the host window.
    expect(app.shows("id:scheme-label")).toBe(true);
  } finally {
    await closeRoot(app);
  }
});

test("the theme toggle changes the displayed scheme", async () => {
  const app: App = await openShell("theme");
  try {
    const startsDark = app.texts().some((text) => text.includes("Appearance: Dark"));
    expect(app.shows("id:scheme-label")).toBe(true);
    await app.press("label:Toggle color scheme");
    await app.waitFor(startsDark ? "text:Appearance: Light" : "text:Appearance: Dark");
  } finally {
    await closeRoot(app);
  }
});

test("the mute switch flips its state", async () => {
  const app: App = await openShell("mute");
  try {
    expect(app.texts()).toContain("Off");
    await app.press("label:Mute audio");
    await app.waitFor("text:On");
    expect(app.texts()).not.toContain("Off");
  } finally {
    await closeRoot(app);
  }
});

test("the volume slider drags to a new value", async () => {
  const app: App = await openShell("volume");
  try {
    expect(app.texts()).toContain("80%");
    await app.drag("label:Volume", { x: -400, y: 0 });
    await app.waitFor("id:volume-value");
    expect(app.texts()).not.toContain("80%");
  } finally {
    await closeRoot(app);
  }
});

test("the shell renders both appearances with real screenshots (on a target)", async () => {
  const app: App = await openShell("shots");
  try {
    const startsDark = app.texts().some((text) => text.includes("Appearance: Dark"));
    if (startsDark) {
      await app.press("label:Toggle color scheme");
    }
    await app.waitFor("text:Appearance: Light");
    const light = await app.screenshot(".nsh/p0.1-light.png");
    expect(light.length).toBeGreaterThan(0);
    await app.press("label:Toggle color scheme");
    await app.waitFor("text:Appearance: Dark");
    const dark = await app.screenshot(".nsh/p0.1-dark.png");
    expect(dark.length).toBeGreaterThan(0);
  } catch (error) {
    if (String(error).includes("needs a real platform")) return;
    throw error;
  } finally {
    await closeRoot(app);
  }
});

test("the shell works with reduced motion", async () => {
  const app: App = await open("./App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    reducedMotion: true,
    host: { params: safeLaunch("reduced") },
  });
  try {
    expect(app.texts()).toContain("NativePlayer");
    expect(app.shows("id:shell-card")).toBe(true);
    const startsDark = app.texts().some((text) => text.includes("Appearance: Dark"));
    await app.press("label:Toggle color scheme");
    await app.waitFor(startsDark ? "text:Appearance: Light" : "text:Appearance: Dark");
    await app.press("label:Mute audio");
    await app.waitFor("text:On");
  } finally {
    await closeRoot(app);
  }
});

test("root shell opens and closes Settings, Checkup and Shortcuts dialogs safely", async () => {
  const app: App = await openShell("dialogs");
  try {
    await app.press("id:shell-open-settings");
    await untilLocal(() => app.shows("id:settings-dialog"), 15_000, "settings dialog shown");
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings dialog closed");

    await app.press("id:shell-open-checkup");
    await untilLocal(() => app.shows("id:checkup-dialog"), 15_000, "checkup dialog shown");
    // Do not press Run: in cross-mode production deps Checkup holds real Diagnostics.
    await app.press("id:checkup-close");
    await untilLocal(() => !app.shows("id:checkup-dialog"), 15_000, "checkup dialog closed");

    await app.press("id:shell-open-shortcuts");
    await untilLocal(() => app.shows("id:keymap-list"), 15_000, "keymap list shown");
    await app.press("id:keymap-done");
    await untilLocal(() => !app.shows("id:keymap-list"), 15_000, "keymap editor closed");

    expect(app.texts()).toContain("NativePlayer");
  } finally {
    await closeRoot(app);
  }
});

test("root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers", async () => {
  const app: App = await openShell("intake");
  try {
    // The shipped footer starts on the shell's short human status string.
    await untilLocal(() => app.texts().includes("ready"), 10_000, "initial ready status");
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);

    // Pressing Add Files… runs the production intake path (`nativeIntake: false`
    // resolves with no plan, so no real panel or browser hand-off happens) and
    // the outcome reaches the clean footer as one human sentence.
    await app.press("id:shell-add-files");
    await untilLocal(
      () => app.texts().includes("Open files: cancelled (no plan)"),
      15_000,
      "add files intake outcome reflected in clean status footer",
    );
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);
    expect(app.openedUrls()).toEqual([]);
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);

    // Pressing Add Folder… stays in-process the same way, with its own copy.
    await app.press("id:shell-add-folder");
    await untilLocal(
      () => app.texts().includes("Open folder: cancelled (no plan)"),
      15_000,
      "add folder intake outcome reflected in clean status footer",
    );
    expect(app.openedUrls()).toEqual([]);
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);
    expect(app.texts()).toContain("NativePlayer");
  } finally {
    await closeRoot(app);
  }
});

test("production footer shows one clean human status line and no developer probes", async () => {
  const app: App = await openShell("footer");
  try {
    // The single user-facing status line replaces the nine-row probe card.
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);
    for (const id of PROBE_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }

    const texts = app.texts();
    // Clean copy: the shell's short human status string is rendered.
    expect(texts).toContain("ready");
    // No raw `key=value` probe dumps survive in the shipped footer.
    expect(texts.some((t) => t.startsWith("decodeOptions="))).toBe(false);
    expect(texts.some((t) => t.startsWith("grid="))).toBe(false);
    expect(texts.some((t) => t.startsWith("bookmarks="))).toBe(false);
    expect(texts.some((t) => t.startsWith("checkup="))).toBe(false);
    expect(texts.some((t) => t.startsWith("updateMsg="))).toBe(false);
    expect(texts.some((t) => t.startsWith("mediaNotice="))).toBe(false);
    expect(texts.some((t) => t.startsWith("dialogs="))).toBe(false);
    expect(texts.some((t) => t.includes("notice="))).toBe(false);
    expect(texts.some((t) => t.includes("intent="))).toBe(false);
    expect(texts.some((t) => t.includes("decodeOptions="))).toBe(false);
    expect(texts.some((t) => t.includes("probe=off"))).toBe(false);
    expect(texts.some((t) => t.includes("big="))).toBe(false);
    expect(texts.some((t) => t.includes("handle="))).toBe(false);
  } finally {
    await closeRoot(app);
  }
});
