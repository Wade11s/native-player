// Cross-mode tests of root `App.tsx` (no `modules` stand-ins — runs in pure
// headless `nsh test` and on `--target` native runs).
//
// Since issue #83 (ADR 0032) the shipped window is the PLAYER only, and since
// issue #87 it is the canvas alone: the 44 pt transport strip is gone, the
// canvas fills the window, the status sentence floats over it, and every
// control (Add Files/Folder/Playlist, Settings) lives in the GridPlayer-style
// Settings Hub behind the empty state's gear or `⌘,`. What the tests keep is the
// behavioural coverage: intake outcomes reach the status pill, the theme really
// flips, mute and volume really change, Space toggles every video while
// Control+Space toggles only the Active Cell, new videos start muted, and each
// sub-dialog still opens.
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

/**
 * Open the Settings Hub and wait for it.
 *
 * Two entrances, both shipped (issue #87): the empty canvas's one gear button,
 * and the `Settings…` menu item's `⌘,` shortcut, which is the only way to reach
 * Settings while videos are playing. A fresh window has the gear, so that path
 * is pressed where it exists; every other window uses the shortcut.
 */
async function openHub(app: App): Promise<void> {
  if (app.shows("id:shell-open-settings")) await app.press("id:shell-open-settings");
  else await app.keyboard.press("mod+,");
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

/** The three open-media controls ship inside the Hub's Library page (#87). */
const HUB_LIBRARY_IDS = [
  "shell-add-files",
  "shell-add-folder",
  "shell-open-playlist",
  "icon-shell-add-files",
  "icon-shell-add-folder",
  "icon-shell-open-playlist",
] as const;

test("renders a player-only main window and keeps every option inside Settings", async () => {
  const app: App = await openShell("version");
  try {
    // The player: the empty canvas state and its one gear, and nothing else.
    for (const id of [
      "shell-main-column",
      "playback-canvas",
      "shell-footer-status",
      "canvas-open-files",
      "canvas-open-folder",
      "canvas-open-playlist",
      "shell-open-settings",
      "icon-shell-open-settings",
    ]) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }
    // ... and nothing else: no header card, no option toolbar, no probes and
    // no open-media buttons (they are the Hub's Library page).
    for (const id of HUB_ONLY_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }
    for (const id of HUB_LIBRARY_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }
    for (const id of PROBE_IDS) {
      expect(app.shows(`id:${id}`)).toBe(false);
    }

    // The canvas owns the WHOLE window (issues #87 and #91): there is no bottom
    // strip to subtract, and since ADR 0036 the title bar is HIDDEN, so the
    // content view starts at the window's top edge — 900 pt of video stage in
    // pure headless (a system title bar would have inset it).
    const window900 = 900;
    const canvas = app.layout("id:playback-canvas");
    const column = app.layout("id:shell-main-column");
    expect(canvas).not.toBeNull();
    expect(column).not.toBeNull();
    if (canvas === null || column === null) return;
    expect(canvas.height).toBe(column.height);
    expect(canvas.height).toBeGreaterThanOrEqual(window900 - 4);
    expect(canvas.height).toBeLessThanOrEqual(window900 + 2);
    // No title-bar strip above it: the dark video surface is the window's top.
    expect(canvas.y).toBe(0);
    expect(column.y).toBe(0);
    // The old 44 pt transport strip is gone from the mounted tree entirely.
    expect(app.shows("id:player-transport-bar")).toBe(false);

    // The gear opens the Hub on General; the Rust core's version is there.
    await openHub(app);
    // The Hub is the wide paged surface, not the 384 pt form dialog.
    const hub = app.layout("id:settings-hub");
    expect(hub).not.toBeNull();
    if (hub !== null) {
      expect(hub.width).toBeGreaterThanOrEqual(800);
      expect(hub.height).toBe(540);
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
    // The three ways to open media moved here from the removed strip, with the
    // same testIDs, labels and handlers.
    for (const id of [
      "shell-add-files",
      "shell-add-folder",
      "shell-open-playlist",
      "icon-shell-add-files",
      "icon-shell-add-folder",
      "icon-shell-open-playlist",
    ]) {
      expect(app.shows(`id:${id}`)).toBe(true);
    }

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
    expect(app.shows("id:playback-canvas")).toBe(true);
    expect(app.shows("id:player-transport-bar")).toBe(false);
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
    // The floating status pill starts on the shell's short human sentence.
    await untilLocal(() => app.texts().includes("ready"), 10_000, "initial ready status");
    expect(app.shows("id:shell-footer-status")).toBe(true);
    expect(app.shows("id:shell-diagnostics")).toBe(false);

    // Pressing Add Files… runs the production intake path (`nativeIntake: false`
    // resolves with no plan, so no real panel or browser hand-off happens) and
    // the outcome reaches the status pill as one human sentence. The button is
    // the Library page's now (issue #87), and the Hub stays open like every
    // other page action.
    await openHub(app);
    await app.press("id:settings-nav-library");
    await untilLocal(() => app.shows("id:shell-add-files"), 15_000, "the library page's Add Files");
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
    // Move to Trash is gated off when no local deletable session is active.
    await untilLocal(() => app.shows("id:shell-move-to-trash"), 15_000, "the trash action inside the hub");
    expect(app.enabled("id:shell-move-to-trash")).toBe(false);
  } finally {
    await closeRoot(app);
  }
});

test("production window shows one clean human status line and no developer probes", async () => {
  const app: App = await openShell("footer");
  try {
    // The single user-facing status line floats over the canvas as a pill.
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
  const raw = url.startsWith("file://")
    ? decodeURIComponent(url.slice("file://".length))
    : decodeURIComponent(url.replace(/^asset:/, ""));
  // On Windows `file:///D:/...` leaves a leading `/` before the drive letter.
  const path = raw.replace(/^\/([A-Za-z]:\/)/, "$1");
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

// --- Issue #89: the dropped file's first frame is the whole canvas ---------
//
// A dropped file used to appear as a `320×180` box in the canvas's top-left
// corner for ~2.4 s, until mpv reported the source's shape and the layout was
// finally created (ADR 0035). The controller now lays the cell out before it
// publishes it, so the very first frame the cell is drawn in is the full
// canvas — the assertion below reads that frame, not a later one.

test("a dropped file's first cell frame is the whole canvas, never a small box", async () => {
  const app: App = await openShell("first-frame");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");
    const canvasBefore = app.layout("id:playback-canvas");
    expect(canvasBefore).not.toBeNull();

    await app.dropFiles("id:playback-canvas", [fileUrl("App.test.tsx")]);
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the dropped cell");

    const canvas = app.layout("id:playback-canvas");
    const cell = app.layout("id:canvas-cell-c1");
    expect(canvas).not.toBeNull();
    expect(cell).not.toBeNull();
    if (canvas === null || cell === null) return;
    // The cell fills the canvas from its first frame (the ≤ 2 pt allowance is
    // the Active Cell's own border, which is drawn inside the same rect).
    expect(cell.x - canvas.x).toBe(0);
    expect(cell.y - canvas.y).toBe(0);
    expect(Math.abs(cell.width - canvas.width)).toBeLessThanOrEqual(2);
    expect(Math.abs(cell.height - canvas.height)).toBeLessThanOrEqual(2);
    // The placeholder this issue fixed, named so a regression says which bug it
    // is: a `320×180` cell in the corner.
    expect(cell.width).toBeGreaterThan(320);
    expect(cell.height).toBeGreaterThan(180);
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

// --- Issue #87: global Space, the canvas's global controls, default mute ----
//
// GridPlayer's `params/actions.py` gives `Space` to `Play / Pause [ALL]` and
// `Ctrl+Space` to the Active Cell's own `Play / Pause`; our keymap now binds
// exactly that, and the canvas draws the two group toggles the owner asked for.
// Every observation below is a rendered label or text, never an internal call.

/** A cell's Play/Pause label: `"Pause"` while it plays, `"Play"` while paused. */
function playPauseLabel(app: App, cellId: string): string {
  return app.accessibility(`id:overlay-play-pause-${cellId}`)?.label ?? "";
}

/** The stage's summary sentence (`2 videos playing`, `1 playing · 1 paused`).
 *
 * Since issue #89 it lives in the global control capsule, which is unmounted
 * until the pointer reaches the player's top band: a reader must reveal it
 * first (`revealTopControls`) or it sees an empty string. */
function summary(app: App): string {
  return app.texts().find((text) => /^\d+ (video|videos|playing)/.test(text)) ?? "";
}

/**
 * Reveal the global control capsule (issue #89): put the pointer in the top
 * band and wait for it to mount.
 *
 * The pointer then STAYS there for as long as no other pointer step moves it, so
 * the capsule (`playback-summary-pill`, the two group toggles, the summary and
 * Close All) stays up while the test reads labels, presses buttons or sends
 * keyboard commands.
 */
async function revealTopControls(app: App): Promise<void> {
  await app.hover("id:canvas-top-hover-zone");
  await untilLocal(() => app.shows("id:playback-summary-pill"), 5_000, "the top control bar");
}

/**
 * Park the pointer on the canvas's middle and let the hide grace lapse, so the
 * capsule has unmounted (issue #89's resting state).
 */
async function hideTopControls(app: App): Promise<void> {
  await app.hover("id:playback-canvas");
  await app.wait(500);
}

/** The global mute button's label: `"Unmute all videos"` only when ALL mute. */
function muteAllLabel(app: App): string {
  return app.accessibility("id:canvas-toggle-all-mute")?.label ?? "";
}

test("Space toggles every video, Control+Space only the active cell, and new videos start muted", async () => {
  const app: App = await openShell("global-controls");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");

    // Two real local files through the shipped drop path (the same plan the
    // Finder gives), so two cells open and play.
    await app.dropFiles("id:playback-canvas", [fileUrl("App.test.tsx"), fileUrl("README.md")]);
    await untilLocal(() => app.shows("id:canvas-cell-c2"), 15_000, "two canvas cells");

    // Hidden by default (issue #89): with the pointer on the canvas's middle
    // and the grace lapsed, the global capsule is NOT in the tree at all — no
    // invisible layer, no summary sentence, no group buttons.
    await hideTopControls(app);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    expect(app.shows("id:canvas-toggle-all-playback")).toBe(false);
    expect(summary(app)).toBe("");

    // Reaching the top band reveals it, with the labels the initial state asks
    // for: a fresh store's `video_defaults/muted` is true, so every video
    // starts muted.
    await revealTopControls(app);
    await untilLocal(() => summary(app) === "2 videos playing", 15_000, "both cells playing");
    expect(app.shows("id:canvas-toggle-all-playback")).toBe(true);
    expect(app.shows("id:canvas-toggle-all-mute")).toBe(true);
    expect(app.shows("id:playback-summary-pill")).toBe(true);
    expect(muteAllLabel(app)).toBe("Unmute all videos");
    expect(app.accessibility("id:canvas-toggle-all-playback")?.label).toBe("Pause all videos");

    // Space pauses BOTH (upstream: at least one unpaused → pause all).
    await app.keyboard.press("space");
    await untilLocal(() => summary(app) === "2 videos paused", 15_000, "both cells paused by Space");
    expect(playPauseLabel(app, "c1")).toBe("Play");
    expect(playPauseLabel(app, "c2")).toBe("Play");
    expect(app.accessibility("id:canvas-toggle-all-playback")?.label).toBe("Play all videos");

    // Space again plays BOTH back (every video paused → play all).
    await app.keyboard.press("space");
    await untilLocal(() => summary(app) === "2 videos playing", 15_000, "both cells resumed by Space");
    expect(playPauseLabel(app, "c1")).toBe("Pause");
    expect(playPauseLabel(app, "c2")).toBe("Pause");

    // Control+Space is the ACTIVE cell's own toggle: exactly one flips.
    await app.keyboard.press("ctrl+space");
    await untilLocal(
      () => summary(app) === "1 playing · 1 paused",
      15_000,
      "one cell paused by Control+Space",
    );
    const paused = ["c1", "c2"].filter((cellId) => playPauseLabel(app, cellId) === "Play");
    expect(paused.length).toBe(1);
    await app.keyboard.press("ctrl+space");
    await untilLocal(() => summary(app) === "2 videos playing", 15_000, "both cells playing again");

    // Global mute: unmute all, then mute all, from the one button.
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(() => muteAllLabel(app) === "Mute all videos", 10_000, "every video unmuted");
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(() => muteAllLabel(app) === "Unmute all videos", 10_000, "every video muted again");

    // The global play/pause button runs the SAME action Space runs, so one
    // press pauses the group and the label flips with it.
    await app.press("id:canvas-toggle-all-playback");
    await untilLocal(() => summary(app) === "2 videos paused", 15_000, "the group button paused both");

    // And Space never steals a space from a text field: with the Hub's search
    // focused, `Space` types a space, so the two-word query matches the
    // `Keyboard Shortcuts` page (a concatenated query would match nothing).
    await app.keyboard.press("mod+,");
    await untilLocal(() => app.shows("id:settings-dialog"), 15_000, "the Hub from ⌘,");
    await app.type("label:Search settings", "Keyboard");
    await app.keyboard.press("space");
    await app.type("label:Search settings", "Short");
    await untilLocal(
      () => app.shows("id:settings-nav-shortcuts") && !app.shows("id:settings-nav-audio"),
      15_000,
      "the search to filter to Keyboard Shortcuts with a typed space",
    );
    // The cells were left paused by the group button, and stayed paused: the
    // space never reached the keymap while the field had focus.
    expect(summary(app)).toBe("2 videos paused");
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

test("the Settings toggle for Start new videos muted applies to the next video opened", async () => {
  const app: App = await openShell("live-mute");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");

    // The shipped default (GridPlayer's `video_defaults/muted`) mutes a new
    // video: one drop is enough to see it on the canvas's global mute button,
    // which is revealed from the top band (issue #89).
    await app.dropFiles("id:playback-canvas", [fileUrl("App.test.tsx")]);
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the first cell");
    await revealTopControls(app);
    await untilLocal(
      () => muteAllLabel(app) === "Unmute all videos",
      10_000,
      "the first video muted by default",
    );
    await app.press("id:shell-close-all");
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas again");
    // Close All takes the last cell with it, so the bar is gone too.
    expect(app.shows("id:playback-summary-pill")).toBe(false);

    // Turn the default off in Settings' Playback page, then open another video
    // IN THE SAME SESSION: the new cell must ask the live setting (review M1),
    // not the value snapshotted when the window mounted.
    await openHub(app);
    await app.press("id:settings-nav-playback");
    await untilLocal(
      () => app.shows("label:Start new videos muted"),
      15_000,
      "the playback page's initial-mute switch",
    );
    await app.press("label:Start new videos muted");
    await app.press("text:Done");
    await untilLocal(() => !app.shows("id:settings-dialog"), 15_000, "settings hub closed");

    await app.dropFiles("id:playback-canvas", [fileUrl("README.md")]);
    await untilLocal(() => app.shows("id:canvas-cell-c2"), 15_000, "the second cell");
    await revealTopControls(app);
    await untilLocal(
      () => muteAllLabel(app) === "Mute all videos",
      10_000,
      "the second video opened unmuted by the live setting",
    );
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

// --- Issue #89: the top hover-reveal control bar --------------------------
//
// The owner's ask: the global controls are a bar at the TOP of the video canvas
// that only appears when the pointer approaches it. At rest the window is the
// videos alone — no capsule pinned to a corner, no invisible layer over a
// cell's own bars, no summary sentence nobody asked for.

test("the global control bar lives at the top, appears on hover and hides again", async () => {
  const app: App = await openShell("top-bar");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");
    // The hover anchor exists on the empty canvas too, and nothing is revealed:
    // there are no cells, so there is nothing to control.
    expect(app.shows("id:canvas-top-hover-zone")).toBe(true);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    await app.hover("id:canvas-top-hover-zone");
    await app.wait(400);
    expect(app.shows("id:playback-summary-pill")).toBe(false);

    await app.dropFiles("id:playback-canvas", [fileUrl("App.test.tsx")]);
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the dropped cell");
    // At rest nothing of the bar is in the tree: no summary sentence either.
    expect(app.shows("id:playback-canvas-summary")).toBe(false);

    // Reveal it: the capsule is centered horizontally and sits at the canvas's
    // top edge, inside the reveal band (so pressing its buttons can never move
    // the pointer out of the band and hide it mid-press).
    await revealTopControls(app);
    await untilLocal(() => summary(app) === "1 video playing", 15_000, "the video playing");
    const canvas = app.layout("id:playback-canvas");
    const pill = app.layout("id:playback-summary-pill");
    expect(canvas).not.toBeNull();
    expect(pill).not.toBeNull();
    if (canvas !== null && pill !== null) {
      expect(Math.abs(pill.x + pill.width / 2 - (canvas.x + canvas.width / 2))).toBeLessThanOrEqual(12);
      expect(pill.y - canvas.y).toBeGreaterThanOrEqual(0);
      expect(pill.y - canvas.y).toBeLessThan(24);
    }
    expect(app.shows("id:playback-canvas-summary")).toBe(true);
    expect(app.shows("id:canvas-toggle-all-playback")).toBe(true);
    expect(app.shows("id:canvas-toggle-all-mute")).toBe(true);
    expect(app.shows("id:shell-close-all")).toBe(true);

    // The revealed buttons really drive the cell: a fresh store mutes every new
    // video, so the group toggle offers to unmute them all.
    expect(muteAllLabel(app)).toBe("Unmute all videos");
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(() => muteAllLabel(app) === "Mute all videos", 10_000, "the video unmuted");
    // Pressing a bar button keeps the bar up (the pointer never leaves the band).
    expect(app.shows("id:playback-summary-pill")).toBe(true);

    // Moving away from the top band hides it again, after the short grace, and
    // never pauses or closes the video: it still plays.
    await hideTopControls(app);
    expect(app.shows("id:playback-summary-pill")).toBe(false);
    expect(app.shows("id:canvas-toggle-all-mute")).toBe(false);
    expect(app.shows("id:canvas-cell-c1")).toBe(true);
    expect(playPauseLabel(app, "c1")).toBe("Pause");
    await revealTopControls(app);
    await untilLocal(() => summary(app) === "1 video playing", 15_000, "the cell still playing");
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});

// --- Issue #91: the hidden title bar and the top window-drag band -----------
//
// The root window ships `titleBar={{ style: "hidden", height: 28 }}` (ADR
// 0036): the system's light title bar strip is gone, the dark `video-bg`
// canvas is the window's top edge, macOS keeps its traffic lights over the
// canvas's top-left corner, and an explicit `desktop={{ windowDrag }}` band
// keeps that top strip draggable. Everything below is a rendered layout or a
// real drop, never an internal call.
test("the canvas reaches the window's top edge and carries the window-drag band", async () => {
  const app: App = await openShell("titlebar");
  try {
    await untilLocal(() => app.shows("id:canvas-open-files"), 15_000, "the empty canvas");

    // (1) The canvas IS the window's top edge, and the whole content viewport:
    // no system title bar strip above it, no gap between the two columns.
    const canvas = app.layout("id:playback-canvas");
    const column = app.layout("id:shell-main-column");
    expect(canvas).not.toBeNull();
    expect(column).not.toBeNull();
    if (canvas === null || column === null) return;
    expect(canvas.y).toBe(0);
    expect(column.y).toBe(0);
    expect(canvas.height).toBe(column.height);

    // (2) The window-drag band covers the hidden title bar's own height at the
    // canvas's top edge, exactly as wide as the canvas.
    const strip = app.layout("id:canvas-window-drag-strip");
    expect(strip).not.toBeNull();
    if (strip === null) return;
    expect(strip.y).toBe(canvas.y);
    expect(strip.x).toBe(canvas.x);
    expect(strip.width).toBe(canvas.width);
    expect(strip.height).toBeGreaterThanOrEqual(20);
    expect(strip.height).toBeLessThanOrEqual(30);

    // (3) The band never eats the empty state's controls: the dashed frame's
    // Open Videos button and the one Settings gear are both on screen.
    expect(app.shows("id:canvas-open-files")).toBe(true);
    expect(app.shows("id:shell-open-settings")).toBe(true);

    // (4) A Finder drop still reaches the canvas through the band (it has no
    // `onFileDrop`, so the nearest handler — `playback-canvas` — takes it).
    await app.dropFiles("id:playback-canvas", [fileUrl("App.test.tsx")]);
    await untilLocal(() => app.shows("id:canvas-cell-c1"), 15_000, "the dropped cell");

    // (5) The corner cell's title pill clears the hidden bar's window-control
    // zone when the platform reports one (`titleBar().left`), and always keeps
    // the bar's own 4 pt inset — never pushed off the cell either.
    const pill = app.layout("id:canvas-title-pill-c1");
    const cell = app.layout("id:canvas-cell-c1");
    expect(pill).not.toBeNull();
    expect(cell).not.toBeNull();
    if (pill === null || cell === null) return;
    expect(pill.x - cell.x).toBeGreaterThanOrEqual(4);
    expect(pill.x - cell.x).toBeLessThan(cell.width / 4);
    // ... and it never collides with the cell's own right-hand button cluster.
    const mute = app.layout("id:overlay-mute-c1");
    expect(mute).not.toBeNull();
    if (mute !== null) expect(pill.x + pill.width).toBeLessThanOrEqual(mute.x + 2);

    // (6) With a cell open the band is the cell's own (`...-c1`), as wide as the
    // cell and just as tall: the stage-level band is unmounted so it can never
    // cover a cell's top bar. It is no dead zone either — hovering IT (below the
    // bars) reaches the stage's pointer tracker and reveals the global top bar,
    // and that bar sits ABOVE the cells, so its group controls take their press.
    expect(app.shows("id:canvas-window-drag-strip")).toBe(false);
    const cellStrip = app.layout("id:canvas-window-drag-strip-c1");
    expect(cellStrip).not.toBeNull();
    if (cellStrip === null) return;
    // The strips sit in the cell's CONTENT box: the Active Cell's 2 pt border
    // (drawn inside the same rect) is the only offset they can have.
    expect(cellStrip.x - cell.x).toBeGreaterThanOrEqual(0);
    expect(cellStrip.x - cell.x).toBeLessThanOrEqual(2);
    expect(cellStrip.y - cell.y).toBeGreaterThanOrEqual(0);
    expect(cellStrip.y - cell.y).toBeLessThanOrEqual(2);
    expect(cell.width - cellStrip.width).toBeGreaterThanOrEqual(0);
    expect(cell.width - cellStrip.width).toBeLessThanOrEqual(4);
    expect(cellStrip.height).toBeGreaterThanOrEqual(20);
    expect(cellStrip.height).toBeLessThanOrEqual(30);
    await app.hover("id:canvas-window-drag-strip-c1");
    await untilLocal(
      () => app.shows("id:playback-summary-pill"),
      5_000,
      "the top bar revealed from the drag band",
    );
    expect(muteAllLabel(app)).toBe("Unmute all videos");
    await app.press("id:canvas-toggle-all-mute");
    await untilLocal(
      () => muteAllLabel(app) === "Mute all videos",
      10_000,
      "the drag band's overlay button unmuting every cell",
    );

    // The drag band changed nothing about the shell's OS side effects.
    expect(app.openedUrls()).toEqual([]);
  } finally {
    await closeRoot(app);
  }
});
