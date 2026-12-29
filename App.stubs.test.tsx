// Headless-only stand-in test: `open`'s `modules` fakes `player-core`'s
// exports. Under `nsh test --target …` the `modules` option is rejected with
// `ERR_NSH_TEST_UNSUPPORTED`, so this test skips itself there (the cross-mode
// suite in `App.test.tsx` covers the app against the real crate).

import { type App, expect, open, test } from "nsh/test";

test("stand-ins replace player-core exports (headless)", async () => {
  let app: App | undefined;
  try {
    app = await open("./App.tsx", {
      platform: "macos",
      width: 1440,
      height: 900,
      host: {
        params: {
          dataDir: `/tmp/np-app-stub-${crypto.randomUUID()}`,
          nativeMediaSession: false,
          nativeLegacyImport: false,
          nativeDiagnostics: false,
          nativeOpenUrl: false,
          installLogging: false,
          nativeIntake: false,
          allowQuit: false,
        },
      },
      modules: {
        "player-core": {
          // A module member's key is "<Export>.<member>": a value takes the
          // export's place, returned at once, synchronously.
          "PlayerCore.version": "0.0.0-test",
        },
      },
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return;
    }
    throw error;
  }
  try {
    // The player-only window carries no option anywhere (ADR 0032) ...
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.shows("id:core-version")).toBe(false);
    // ... until the Settings Hub is opened from the gear.
    await app.press("id:shell-open-settings");
    expect(app.shows("id:settings-dialog")).toBe(true);
    // The stubbed version crossed into the Hub's `core-version` line.
    expect(app.texts()).toContain("player-core 0.0.0-test");
    expect(app.shows("id:core-version")).toBe(true);
    await app.press("id:settings-nav-library");
    expect(app.shows("id:intake-panel")).toBe(true);
    expect(app.shows("id:shell-open-bookmarks")).toBe(true);
  } finally {
    app.dispose();
  }
});
