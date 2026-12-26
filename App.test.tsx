// Cross-mode tests of root `App.tsx` (no `modules` stand-ins — runs in pure
// headless `nsh test` and on `--target` native runs).
//
// Launch safety: `host.params` passes explicit `ShellLaunchOverrides` (ADR 0028
// §4) with a unique `/tmp` `dataDir` and disables OS-global side effects (real
// Now Playing centers, legacy `~/Library` scans, process logger hooks, native
// panels, browser hand-offs and process quit), so no test ever touches user
// `settings.json`, user files or OS media keys on any Mac.

import { type App, type OpenOptions, expect, open, test } from "nsh/test";
import { MediaSession, SettingsStore } from "player-core";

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

test("renders the shell with the Rust core's version", async () => {
  const storeBase = SettingsStore.count();
  const mediaBase = MediaSession.count();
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
    // Both stores opened real Rust handles; disposal must release every one.
    expect(SettingsStore.count()).toBeGreaterThan(storeBase);
    expect(MediaSession.count()).toBeGreaterThan(mediaBase);
  } finally {
    await closeRoot(app);
  }
  const t0 = Date.now();
  while ((SettingsStore.count() !== storeBase || MediaSession.count() !== mediaBase) && Date.now() - t0 < 5_000) {
    await localPause(50);
  }
  expect(SettingsStore.count()).toBe(storeBase);
  expect(MediaSession.count()).toBe(mediaBase);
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

test("root shell intake buttons stay in-process under host launch overrides and Trash stays gated", async () => {
  const app: App = await openShell("intake");
  try {
    await app.press("id:shell-add-files");
    await untilLocal(
      () => app.texts().some((t) => t.includes("intent=toolbar:addFiles")),
      15_000,
      "add files intent recorded",
    );
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);
    // Pressing another action updates the status line while Move to Trash stays disabled.
    await app.press("id:shell-add-folder");
    await untilLocal(
      () => app.texts().some((t) => t.includes("intent=toolbar:addFolder")),
      15_000,
      "add folder intent recorded",
    );
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);
  } finally {
    await closeRoot(app);
  }
});
