// Native AppKit window + OS-global checks. Cross-mode safe: on pure headless
// `nsh test` (CI) `app.screenshot()` fails with `"needs a real platform"` or
// `ERR_NSH_TEST_UNSUPPORTED`, so each test returns before touching any native
// service (no native module calls, no fs capability, no network).

import { type App, expect, open, test } from "nsh/test";

const EVIDENCE_DIR = "/tmp/np-native-evidence";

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
      throw new Error(`timed out after ${ms}ms for ${label} (lines=${JSON.stringify(app.texts().filter((t) => t.includes("=")).slice(-12))})`);
    }
    await localPause(25);
  }
}

function msHandlesFrom(app: App): number {
  const line = app.texts().find((t) => t.startsWith("msHandles=")) ?? "msHandles=0";
  const m = /msHandles=(\d+)/.exec(line);
  return m ? Number(m[1]) : 0;
}

async function closeAppWindow(app: App, id: string): Promise<void> {
  try {
    await app.window(id).pressClose();
  } catch {
    // Window already closed.
  }
  app.dispose();
}

test("on-screen probe window renders its real controls for OS window sampling", async () => {
  const app = await open("./NativeOsCheckHost.tsx", { platform: "macos", width: 1280, height: 860 });
  try {
    if (!(await nativeHost(app))) return;
    expect(app.shows("id:np-session-line")).toBe(true);
    expect(app.texts()).toContain("Native OS Global Behavior Probe");
    await localPause(500);
  } finally {
    await closeAppWindow(app, "native-os-check");
  }
});

test("real native MPNowPlayingInfoCenter & MPRemoteCommandCenter session drives silent libmpv pause/play and disposes cleanly", async () => {
  const app = await open("./NativeOsCheckHost.tsx", { platform: "macos", width: 1280, height: 860 });
  try {
    if (!(await nativeHost(app))) return;
    await untilLocal(app, () => app.texts().some((t) => t.startsWith("msHandles=")), 10_000, "host handle count line");
    const msBase = msHandlesFrom(app);

    await app.press("id:np-open-session");
    await untilLocal(
      app,
      () => {
        const line = app.texts().find((t) => t.startsWith("session=live")) ?? "";
        const w = / w=(\d+)/.exec(line);
        return w !== null && Number(w[1]) > 0 && line.includes("playback=playing");
      },
      30_000,
      "silent libmpv session playing with real video dimensions",
    );
    const sLine1 = app.texts().find((t) => t.startsWith("session=live")) ?? "";
    expect(sLine1).toContain("w=1920");
    expect(sLine1).toContain("h=1080");

    await app.press("id:np-np-start");
    await untilLocal(
      app,
      () => {
        const m = app.texts().find((t) => t.startsWith("media=snapshot")) ?? "";
        return m.includes("sessionActive=true") && m.includes("targets=6") && m.includes("title=Native Round Probe");
      },
      20_000,
      "native Now Playing session active with 6 command targets and probe title",
    );
    await untilLocal(app, () => msHandlesFrom(app) > msBase, 10_000, "MediaSession handle count increased in host process");

    await localPause(1_000);

    await app.press("id:np-cmd-pause");
    await untilLocal(
      app,
      () => {
        const s = app.texts().find((t) => t.startsWith("session=live")) ?? "";
        const m = app.texts().find((t) => t.startsWith("media=snapshot")) ?? "";
        return s.includes("playback=paused") && m.includes("rate=0");
      },
      20_000,
      "pauseCommand pauses real libmpv session and Now Playing playbackRate=0",
    );
    expect(app.texts().some((t) => t.includes("mediaAction:playback.pause"))).toBe(true);

    await app.press("id:np-cmd-play");
    await untilLocal(
      app,
      () => {
        const s = app.texts().find((t) => t.startsWith("session=live")) ?? "";
        return s.includes("playback=playing");
      },
      20_000,
      "playCommand resumes real libmpv session",
    );

    await app.press("id:np-np-dispose");
    await untilLocal(app, () => app.texts().some((line) => line.includes("media=disposed")), 15_000, "media controller disposed");
    await localPause(600);
    expect(msHandlesFrom(app)).toBe(msBase);
  } finally {
    await closeAppWindow(app, "native-os-check");
    await localPause(200);
  }
});

test("real AppKit NSOpenPanel and NSSavePanel inspect configuration without modal panels, and openUrl is recorded only", async () => {
  const app = await open("./NativeOsCheckHost.tsx", { platform: "macos", width: 1280, height: 860 });
  try {
    if (!(await nativeHost(app))) return;

    await app.press("id:np-inspect-panels");
    await untilLocal(
      app,
      () => app.texts().filter((t) => t.startsWith("{") && t.includes("\"allowedFileTypes\"")).length >= 2,
      20_000,
      "both inspect panel JSON lines rendered",
    );
    const jsonLines = app.texts().filter((t) => t.startsWith("{") && t.includes("\"kind\":"));
    expect(jsonLines.length).toBeGreaterThanOrEqual(2);
    const openCfg = JSON.parse(jsonLines.find((s) => s.includes('"kind":"open"')) ?? "{}");
    const saveCfg = JSON.parse(jsonLines.find((s) => s.includes('"kind":"save"')) ?? "{}");

    expect(openCfg.appRunning).toBe(true);
    expect(openCfg.kind).toBe("open");
    expect(openCfg.canChooseFiles).toBe(true);
    expect(openCfg.allowsMultipleSelection).toBe(true);
    expect(openCfg.allowedFileTypes).toContain("mp4");
    expect(openCfg.allowedFileTypes).toContain("mkv");

    expect(saveCfg.appRunning).toBe(true);
    expect(saveCfg.kind).toBe("save");
    expect(saveCfg.nameFieldValue).toBe("NativeProbe.gpls");
    expect(saveCfg.allowedFileTypes).toContain("gpls");

    await app.press("id:np-open-url");
    await untilLocal(app, () => app.openedUrls().includes("https://native-round.invalid/probe"), 15_000, "URL recorded in app.openedUrls()");
    expect(app.openedUrls()).toContain("https://native-round.invalid/probe");
  } finally {
    await closeAppWindow(app, "native-os-check");
  }
});

test("integrated root App.tsx renders native light and dark windows, closes the Settings Hub via native keyboard Escape, and closes cleanly", async () => {
  const app = await open("../../../App.tsx", {
    platform: "macos",
    width: 1440,
    height: 900,
    host: {
      params: {
        dataDir: `/tmp/np-native-root-app-${crypto.randomUUID()}`,
        nativeMediaSession: false,
        nativeLegacyImport: false,
        nativeDiagnostics: false,
        nativeOpenUrl: false,
        installLogging: false,
        nativeIntake: false,
        allowQuit: false,
        nativePlayback: false,
        playbackSilent: true,
      },
    },
  });
  try {
    if (!(await nativeHost(app))) return;
    // Issue #87: the window is the canvas only, and the fresh empty window's
    // one Settings entrance is the gear on its `EmptyCell`.
    await app.waitFor("id:playback-canvas");
    expect(app.shows("id:player-transport-bar")).toBe(false);
    // ADR 0032: the version line and the theme toggle live in the Settings
    // Hub, so the Hub is opened first and the shell is captured with it closed.
    await app.press("id:shell-open-settings");
    await untilLocal(app, () => app.shows("id:core-version"), 15_000, "the Hub's About card");
    expect(app.texts()).toContain("player-core 0.1.0");

    const schemeIs = (scheme: "Light" | "Dark"): boolean =>
      app.texts().some((text) => text === `Appearance: ${scheme}`);

    if (!schemeIs("Light")) await app.press("label:Toggle color scheme");
    await untilLocal(app, () => schemeIs("Light"), 15_000, "the light appearance");
    await app.press("id:settings-hub-done");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");
    await localPause(500);
    const light = await app.screenshot(`${EVIDENCE_DIR}/root-shell-native-light.png`);
    expect(light.length).toBeGreaterThan(10_000);

    await app.press("id:shell-open-settings");
    await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "the Hub to reopen");
    await app.press("label:Toggle color scheme");
    await untilLocal(app, () => schemeIs("Dark"), 15_000, "the dark appearance");
    await app.press("id:settings-hub-done");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "the Hub to close");
    await localPause(500);
    const dark = await app.screenshot(`${EVIDENCE_DIR}/root-shell-native-dark.png`);
    expect(dark.length).toBeGreaterThan(10_000);

    // The real AppKit window closes the Hub with one Escape press.
    await app.press("id:shell-open-settings");
    await untilLocal(app, () => app.shows("id:settings-dialog"), 15_000, "settings hub open on native host");
    await localPause(1_000);
    await app.keyboard.press("escape");
    await untilLocal(app, () => !app.shows("id:settings-dialog"), 15_000, "settings hub closed by native Escape");
    expect(app.shows("id:playback-canvas")).toBe(true);
  } finally {
    await closeAppWindow(app, "main");
    await localPause(200);
  }
});
