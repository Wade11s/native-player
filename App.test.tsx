// Cross-mode tests of root `App.tsx` (no `modules` stand-ins — runs in pure
// headless `nsh test` and on `--target` native runs).
//
// Since issue #83 (ADR 0032) the shipped window is the PLAYER only: the canvas,
// its empty state and one slim transport strip. Every option lives in the
// GridPlayer-style Settings Hub, so each test below opens the Hub from the one
// gear button and drives the option it asserts there. What the tests keep is the
// behavioural coverage: intake outcomes reach the status line, the theme really
// flips, mute and volume really change, and each sub-dialog still opens.
//
// Launch safety: `host.params` passes explicit `ShellLaunchOverrides` (ADR 0028
// §4) with a unique `/tmp` `dataDir` and disables OS-global side effects (real
// Now Playing centers, legacy `~/Library` scans, process logger hooks, native
// panels, browser hand-offs and process quit), so no test ever touches user
// `settings.json`, user files or OS media keys on any Mac.

import { type App, type OpenOptions, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";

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

/** Open the Settings Hub from the transport strip's gear and wait for it. */
async function openHub(app: App): Promise<void> {
  await app.press("id:shell-open-settings");
  await untilLocal(() => app.shows("id:settings-dialog"), 15_000, "settings hub shown");
}

/** The label the Hub shows for the current appearance (`Appearance: Light`). */
function schemeLabel(app: App): string {
  return app.texts().find((text) => text.startsWith("Appearance: ")) ?? "";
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

/** Everything the Settings Hub owns: none of it may be on the shipped window. */
const HUB_ONLY_IDS = [
  "shell-card",
  "shell-workspace-scroll",
  "intake-panel",
  "shell-move-to-trash",
  "theme-toggle",
  "icon-theme-toggle",
  "switch-mute",
  "slider-volume",
  "core-version",
  "scheme-label",
  "shell-version-line",
  "shell-add-bookmark",
  "shell-open-bookmarks",
  "shell-open-bookmark-library",
  "shell-open-templates",
  "shell-open-checkup",
  "shell-open-shortcuts",
  "shell-open-legacy-import",
  "shell-open-credits",
  "shell-diagnostics",
  "shell-active-cell",
  "playback-engine-status",
] as const;

test("renders a player-only main window and keeps every option inside Settings", async () => {
  const app: App = await openShell("version");
  try {
    // The player: the empty canvas state and the one transport strip.
    for (const id of [
      "shell-main-column",
      "playback-canvas",
      "player-transport-bar",
      "shell-footer-status",
      "canvas-open-files",
      "canvas-open-folder",
      "canvas-open-playlist",
      "shell-add-files",
      "shell-add-folder",
      "shell-open-playlist",
      "shell-open-settings",
      "icon-shell-add-files",
      "icon-shell-add-folder",
      "icon-shell-open-playlist",
      "icon-shell-open-settings",
    ]) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    // ... and nothing else: no header card, no option toolbar, no probes.
    for (const id of HUB_ONLY_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }
    for (const id of PROBE_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }

    // The canvas owns the window's height, and the strip sits right under it.
    const window900 = 900;
    const canvas = app.layout("id:playback-canvas");
    const transport = app.layout("id:player-transport-bar");
    expect(canvas).not.toBeNull();
    expect(transport).not.toBeNull();
    if (canvas === null || transport === null) return;
    expect(canvas.height).toBeGreaterThanOrEqual(840);
    expect(canvas.height).toBeGreaterThanOrEqual(window900 * 0.92);
    expect(canvas.y).toBeLessThanOrEqual(2);
    expect(transport.height).toBeGreaterThanOrEqual(42);
    expect(transport.height).toBeLessThanOrEqual(46);
    // No overlap and no gap: the strip starts where the canvas ends.
    expect(transport.y).toBeGreaterThanOrEqual(canvas.y + canvas.height - 1);
    expect(transport.y).toBeLessThanOrEqual(canvas.y + canvas.height + 1);

    // The gear opens the Hub on General; the Rust core's version is there.
    await openHub(app);
    // The Hub is the wide paged surface, not the 384 pt form dialog.
    const hub = app.layout("id:settings-hub");
    expect(hub).not.toBeNull();
    if (hub !== null) {
      expect(hub.width).toBeGreaterThanOrEqual(800);
      expect(hub.height).toBe(500);
    }
    expect(app.shows("id:core-version")).toBe(true);
    expect(app.texts()).toContain("player-core 0.1.0");
    expect(app.shows("id:scheme-label")).toBe(true);

    // The Library page owns intake and the Trash action (gated off with no
    // local deletable session active).
    await app.press("id:settings-nav-library");
    await untilLocal(() => app.shows("id:intake-panel"), 15_000, "intake panel inside the hub");
    expect(app.shows("id:shell-move-to-trash")).toBe(true);
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);

    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");
    expect(app.shows("id:playback-canvas")).toBe(true);
  } finally {
    await closeRoot(app);
  }
});

test("the theme toggle in Settings changes the displayed scheme", async () => {
  const app: App = await openShell("theme");
  try {
    await openHub(app);
    const before = schemeLabel(app);
    expect(["Appearance: Light", "Appearance: Dark"]).toContain(before);
    const flipped = before === "Appearance: Light" ? "Appearance: Dark" : "Appearance: Light";
    await app.press("label:Toggle color scheme");
    await untilLocal(() => schemeLabel(app) === flipped, 10_000, `scheme label to ${flipped}`);
    // Restore, so a global appearance choice never leaks into the next test.
    await app.press("label:Toggle color scheme");
    await untilLocal(() => schemeLabel(app) === before, 10_000, `scheme label back to ${before}`);
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");
  } finally {
    await closeRoot(app);
  }
});

test("the mute switch on the Audio page flips its state", async () => {
  const app: App = await openShell("mute");
  try {
    await openHub(app);
    await app.press("id:settings-nav-audio");
    await untilLocal(() => app.shows("id:switch-mute"), 15_000, "the audio page's mute switch");
    expect(app.texts()).toContain("Off");
    await app.press("label:Mute audio");
    await untilLocal(
      () => app.texts().includes("On") && !app.texts().includes("Off"),
      10_000,
      "the mute value to read On",
    );
    await app.press("label:Mute audio");
    await untilLocal(() => app.texts().includes("Off"), 10_000, "the mute value back to Off");
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");
  } finally {
    await closeRoot(app);
  }
});

test("the volume slider on the Audio page drags to a new value", async () => {
  const app: App = await openShell("volume");
  try {
    await openHub(app);
    await app.press("id:settings-nav-audio");
    await untilLocal(() => app.shows("id:slider-volume"), 15_000, "the audio page's volume slider");
    expect(app.texts()).toContain("80%");
    await app.drag("label:Volume", { x: -400, y: 0 });
    await untilLocal(() => !app.texts().includes("80%"), 10_000, "a new volume value");
    expect(app.shows("id:volume-value")).toBe(true);
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");
  } finally {
    await closeRoot(app);
  }
});

test("the shell renders both appearances with real screenshots (on a target)", async () => {
  const app: App = await openShell("shots");
  try {
    await openHub(app);
    const startsDark = schemeLabel(app) === "Appearance: Dark";
    if (startsDark) {
      await app.press("label:Toggle color scheme");
    }
    await untilLocal(() => schemeLabel(app) === "Appearance: Light", 10_000, "the light appearance");
    const light = await app.screenshot(".nsh/p0.1-light.png");
    expect(light.length).toBeGreaterThan(0);
    await app.press("label:Toggle color scheme");
    await untilLocal(() => schemeLabel(app) === "Appearance: Dark", 10_000, "the dark appearance");
    const dark = await app.screenshot(".nsh/p0.1-dark.png");
    expect(dark.length).toBeGreaterThan(0);
    if (startsDark) {
      await app.press("label:Toggle color scheme");
      await untilLocal(() => schemeLabel(app) === "Appearance: Dark", 10_000, "the restored appearance");
    }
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
    expect(app.shows("id:player-transport-bar")).toBe(true);
    expect(app.shows("id:shell-card")).toBe(false);
    await openHub(app);
    const before = schemeLabel(app);
    const flipped = before === "Appearance: Light" ? "Appearance: Dark" : "Appearance: Light";
    await app.press("label:Toggle color scheme");
    await untilLocal(() => schemeLabel(app) === flipped, 10_000, `scheme label to ${flipped}`);
    await app.press("id:settings-nav-audio");
    await untilLocal(() => app.shows("id:switch-mute"), 15_000, "the audio page's mute switch");
    await app.press("label:Mute audio");
    await untilLocal(() => app.texts().includes("On"), 10_000, "the mute value to read On");
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");
  } finally {
    await closeRoot(app);
  }
});

test("root shell opens and closes the Settings Hub, Checkup and Shortcuts safely", async () => {
  const app: App = await openShell("dialogs");
  try {
    await openHub(app);
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");

    // Checkup is a page action: the Hub closes first, then Checkup opens.
    await openHub(app);
    await app.press("id:settings-nav-system");
    await untilLocal(() => app.shows("id:shell-open-checkup"), 15_000, "the system page's checkup button");
    await app.press("id:shell-open-checkup");
    await untilLocal(() => app.shows("id:checkup-dialog"), 15_000, "checkup dialog shown");
    expect(app.shows("id:settings-dialog")).toBe(false);
    // Do not press Run: in cross-mode production deps Checkup holds real Diagnostics.
    await app.press("id:checkup-close");
    await untilLocal(() => !app.shows("id:checkup-dialog"), 15_000, "checkup dialog closed");

    // The Keymap Editor is the shortcuts page's action, the same way.
    await openHub(app);
    await app.press("id:settings-nav-shortcuts");
    await untilLocal(() => app.shows("id:shell-open-shortcuts"), 15_000, "the shortcuts page's button");
    await app.press("id:shell-open-shortcuts");
    await untilLocal(() => app.shows("id:keymap-list"), 15_000, "keymap list shown");
    expect(app.shows("id:settings-dialog")).toBe(false);
    await app.press("id:keymap-done");
    await untilLocal(() => !app.shows("id:keymap-list"), 15_000, "keymap editor closed");

    expect(app.shows("id:playback-canvas")).toBe(true);
  } finally {
    await closeRoot(app);
  }
});

test("root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers", async () => {
  const app: App = await openShell("intake");
  try {
    // The transport strip starts on the shell's short human status string.
    await untilLocal(() => app.texts().includes("ready"), 10_000, "initial ready status");
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);

    // Pressing Add Files… runs the production intake path (`nativeIntake: false`
    // resolves with no plan, so no real panel or browser hand-off happens) and
    // the outcome reaches the status line as one human sentence.
    await app.press("id:shell-add-files");
    await untilLocal(
      () => app.texts().includes("Open files: cancelled (no plan)"),
      15_000,
      "add files intake outcome reflected in the status line",
    );
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);
    expect(app.openedUrls()).toEqual([]);

    // Pressing Add Folder… stays in-process the same way, with its own copy.
    await app.press("id:shell-add-folder");
    await untilLocal(
      () => app.texts().includes("Open folder: cancelled (no plan)"),
      15_000,
      "add folder intake outcome reflected in the status line",
    );
    expect(app.openedUrls()).toEqual([]);
    // Move to Trash is gated off when no local deletable session is active —
    // the action lives on the Library page now.
    await openHub(app);
    await app.press("id:settings-nav-library");
    await untilLocal(() => app.shows("id:shell-move-to-trash"), 15_000, "the trash action inside the hub");
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);
  } finally {
    await closeRoot(app);
  }
});

test("production window shows one clean human status line and no developer probes", async () => {
  const app: App = await openShell("footer");
  try {
    // The single user-facing status line lives in the transport strip.
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);
    for (const id of PROBE_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }
    expect(app.shows("id:shell-active-cell")).toBe(false);
    expect(app.shows("id:playback-engine-status")).toBe(false);

    const texts = app.texts();
    // Clean copy: the shell's short human status string is rendered.
    expect(texts).toContain("ready");
    // No raw `key=value` probe dumps survive on the shipped window.
    expect(texts.some((t) => t.startsWith("decodeOptions="))).toBe(false);
    expect(texts.some((t) => t.startsWith("grid="))).toBe(false);
    expect(texts.some((t) => t.startsWith("bookmarks="))).toBe(false);
    expect(texts.some((t) => t.startsWith("checkup="))).toBe(false);
    expect(texts.some((t) => t.startsWith("updateMsg="))).toBe(false);
    expect(texts.some((t) => t.startsWith("mediaNotice="))).toBe(false);
    expect(texts.some((t) => t.startsWith("dialogs="))).toBe(false);
    expect(texts.some((t) => t.startsWith("active="))).toBe(false);
    expect(texts.some((t) => t.startsWith("sources="))).toBe(false);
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

// --- Issue #85: native file drop onto the canvas (ADR 0033) ----------------
//
// `app.dropFiles` is NSH's Finder-drop driver: the same `onFileDragEnter`,
// `onFileDrop` and `onFileDragLeave` sequence the macOS host sends, with the
// `file:` URLs a file manager offers. A test VM may not touch the filesystem,
// so the dropped paths are real files of this checkout found from the test
// module's own absolute URL (`import.meta.url`, `asset:/…`/`file:`) — the
// production deps then run the real Rust planner (`Library.intakePaths`)
// against them, exactly as a Finder drop does.
//
// `safeLaunch` keeps `nativeIntake: false` (no panel can open) and
// `nativePlayback: false` (the in-memory bridge, so no libmpv source is ever
// created); a drop port that never opens a panel is available in both.

/** This checkout's root, from the test module's own absolute path. */
function repoRoot(): string {
  const url = import.meta.url;
  const path = url.startsWith("file://")
    ? decodeURIComponent(url.slice("file://".length))
    : decodeURIComponent(url.replace(/^asset:/, ""));
  const marker = "/src/features/";
  const at = path.indexOf(marker);
  return at >= 0 ? path.slice(0, at) : path.slice(0, path.lastIndexOf("/"));
}

/** The `file:` URL a file manager drags for one of this checkout's files. */
function fileUrl(relativePath: string): string {
  return pathToFileURL(`${repoRoot()}/${relativePath}`).href;
}

test("a Finder drop of local files on the shipped canvas adds cells and states the outcome", async () => {
  const app = await openShell("drop-files");
  try {
    // The empty canvas is the drop destination itself: no cell is open, and
    // nothing is dragged over it yet.
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);

    const urls = [fileUrl("App.test.tsx"), fileUrl("README.md")];
    await app.dropFiles("id:playback-canvas", urls);

    // Two placements → two cells, added (not replacing anything).
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the first dropped cell");
    expect(app.shows("id:canvas-cell-c2")).toBe(true);
    expect(app.shows("id:canvas-open-files")).toBe(false);
    await untilLocal(
      () => app.texts().includes("Drop: added 2 items"),
      15_000,
      "the drop outcome on the status line",
    );
    expect(app.shows("id:shell-footer-status")).toBe(true);
    // The overlay is gone the moment the drop lands: the trailing
    // `FileDragLeave` never leaves a stale scrim behind.
    expect(app.shows("id:canvas-drop-overlay")).toBe(false);
    expect(app.shows("id:canvas-drop-label")).toBe(false);
    // A drop adds local media only: no browser, no panel, no streaming.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

test("a dropped file over a playing cell adds a cell instead of replacing it (insert)", async () => {
  const app = await openShell("drop-insert");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");

    // One file first: the canvas owns `c1`.
    await app.dropFiles("id:playback-canvas", [fileUrl("App.test.tsx")]);
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the first cell");

    // A second file dropped on the middle of that cell. `insert` (the
    // `playlist/drop_action_external` default) adds a cell: the Rust planner
    // keeps a single placement's target cell even for `insert`, so the drop
    // controller passes no target at all — otherwise `applyIntakePlan` would
    // replace `c1`'s source in place.
    await app.dropFiles("id:canvas-hit-c1", [fileUrl("README.md")]);
    await untilLocal(() => app.shows("id:canvas-cell-c2"), 15_000, "the second cell");
    await untilLocal(
      () => app.texts().includes("Drop: added 1 item"),
      15_000,
      "the second drop's outcome",
    );
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

test("a dropped web link is refused by the intake and never fills a cell", async () => {
  const app = await openShell("drop-link");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");

    // `onFileDrop` puts `http:`/`https:` links in `links`, never in `uris`;
    // the Rust planner refuses them with its own sentence and places nothing.
    await app.dropFiles("id:playback-canvas", ["https://example.com/video.mp4"]);
    await untilLocal(
      () => app.texts().some((text) => text.startsWith("Drop: nothing added — ")),
      15_000,
      "the streaming refusal sentence",
    );
    const status = app.texts().find((text) => text.startsWith("Drop: ")) ?? "";
    expect(status).toContain("Streaming URLs are not supported in this version");
    expect(status).toContain("local video files only");
    // Zero cells, and the empty state is still the way in.
    expect(app.shows("id:canvas-cell-c1")).toBe(false);
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});
