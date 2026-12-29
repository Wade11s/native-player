// Headless-only real Rust handle-baseline check: under `--target` native module
// calls from a test file are refused by NSH ("under --target"), so this file
// skips itself there while App.test.tsx covers the native window path.

import { type App, expect, open, test } from "nsh/test";
import { MediaSession, SettingsStore } from "player-core";

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test("root App shell releases every real SettingsStore and MediaSession handle on window close", async () => {
  try {
    void SettingsStore.count();
  } catch (error) {
    if (String(error).includes("under --target")) return;
    throw error;
  }

  const storeBase = SettingsStore.count();
  const mediaBase = MediaSession.count();
  const app: App = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: {
      params: {
        dataDir: `/tmp/np-handle-lifecycle-${crypto.randomUUID()}`,
        nativeMediaSession: false,
        nativeLegacyImport: false,
        nativeDiagnostics: false,
        nativeOpenUrl: false,
        installLogging: false,
        nativeIntake: false,
        allowQuit: false,
      },
    },
  });
  try {
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(SettingsStore.count()).toBeGreaterThan(storeBase);
    expect(MediaSession.count()).toBeGreaterThan(mediaBase);
  } finally {
    try {
      await app.window("main").pressClose();
    } catch {
      // Already closed.
    }
    app.dispose();
  }
  const t0 = Date.now();
  while ((SettingsStore.count() !== storeBase || MediaSession.count() !== mediaBase) && Date.now() - t0 < 5_000) {
    await localPause(50);
  }
  expect(SettingsStore.count()).toBe(storeBase);
  expect(MediaSession.count()).toBe(mediaBase);
});
