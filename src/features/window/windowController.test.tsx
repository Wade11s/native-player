// The window controller against a recording fake window and the **real**
// `Windowing` module: the title is pushed only when it changed (per window),
// Always on Top and fullscreen go through `WindowRef` (and fullscreen returns
// to the mode it left), a loaded playlist's mode is applied, and the cursor
// policy answers with balanced hide/unhide.
//
// A fake stands in for the window because a test file owns no window of its
// own (the native suite drives the real one in `Window.native.test.tsx`). The
// fake implements exactly the `WindowHandle` the controller asks for, so no
// cast hides a mismatch.
//
// This file opens no app, so under `nsh test --target macos --headless` a
// module member is not reachable from it: it skips itself there with the
// runner's own "not available in the test file under --target" error, the
// same honest pattern as `PlaylistCodec.test.tsx`. The native run covers the
// controller through the app instead.
import { expect, test } from "nsh/test";
import type { Point, Size } from "nsh";
import type { WindowMode, WindowState } from "nsh/desktop";
import { Windowing } from "player-core";
import type { WindowHandle } from "./windowController";
import { WindowController } from "./windowController";

/** What the fake window was asked to do, in order. */
interface Recorded {
  titles: string[];
  levels: string[];
  modes: WindowMode[];
  minimized: number;
  restored: number;
}

/** A `WindowHandle` that records every request and reports a scripted state. */
class FakeWindow implements WindowHandle {
  readonly id: string;
  readonly recorded: Recorded = {
    titles: [],
    levels: [],
    modes: [],
    minimized: 0,
    restored: 0,
  };
  private mode: WindowMode;
  private isMinimized = false;

  constructor(id = "main", mode: WindowMode = "normal") {
    this.id = id;
    this.mode = mode;
  }

  set(attributes: { title?: string; level?: string }): void {
    if (attributes.title !== undefined) {
      this.recorded.titles.push(attributes.title);
    }
    if (attributes.level !== undefined) {
      this.recorded.levels.push(attributes.level);
    }
  }

  state(): WindowState | null {
    const origin: Point = { x: 100, y: 100 };
    const size: Size = { width: 900, height: 700 };
    const bounds = { origin, size };
    return {
      mode: this.mode,
      minimized: this.isMinimized,
      visible: !this.isMinimized,
      focused: true,
      bounds,
      contentBounds: bounds,
      placement: { mode: this.mode, bounds },
      display: null,
      scaleFactor: 2,
    };
  }

  setMode(mode: WindowMode): void {
    this.mode = mode;
    this.recorded.modes.push(mode);
  }

  /**
   * The window **really** entered `mode` (the platform reporting it, not the
   * app requesting it): no request is recorded.
   */
  report(mode: WindowMode): void {
    this.mode = mode;
  }

  minimize(): void {
    this.isMinimized = true;
    this.recorded.minimized += 1;
  }

  restore(): void {
    this.isMinimized = false;
    this.recorded.restored += 1;
  }
}

/**
 * Whether native module members are reachable from this test file: under a
 * target they are not, and this file then skips itself (never the asserts).
 */
function moduleReachableFromTestFile(): boolean {
  try {
    // A synchronous member: the cheapest reachability probe.
    return Windowing.displayTitle("probe").length >= 0;
  } catch (error) {
    const message = String((error as { message?: string }).message ?? error);
    if (message.includes("not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}

const ONE_CELL = {
  cells: [{ id: "one", title: "Sunset", uriName: "clip.mp4" }],
  singleMode: false,
  singleModeCellId: null,
  playlistPath: null,
  isModified: false,
};

const TWO_CELLS = {
  ...ONE_CELL,
  cells: [
    { id: "one", title: "Sunset", uriName: "clip.mp4" },
    { id: "two", title: null, uriName: "clip-2.mp4" },
  ],
};

test("the title is pushed only when it changed", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-title");
  const controller = new WindowController(window, { windowId: "test-win-title" });

  expect(controller.syncTitle(ONE_CELL)).toBe(true);
  expect(window.recorded.titles).toEqual(["Sunset - NativePlayer"]);
  expect(controller.currentTitle()).toBe("Sunset - NativePlayer");

  // Three unchanged updates tell the window nothing (upstream
  // `test_the_system_is_told_only_of_a_change`).
  expect(controller.syncTitle(ONE_CELL)).toBe(false);
  expect(controller.syncTitle(ONE_CELL)).toBe(false);
  expect(controller.syncTitle(ONE_CELL)).toBe(false);
  expect(window.recorded.titles.length).toBe(1);

  // A second cell takes the name away: the window hears the change.
  expect(controller.syncTitle(TWO_CELLS)).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("NativePlayer");

  // A playlist names it, with the unsaved marker.
  expect(
    controller.syncTitle({
      ...ONE_CELL,
      playlistPath: "/a/list.gpls",
      isModified: true,
    }),
  ).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("Sunset - list.gpls*");

  controller.dispose();
});

test("two windows keep independent titles and never overwrite each other", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  // The same grid in two controllers with different window ids: each window
  // hears its own first title, and a change in one never reaches the other
  // (the title's change-only memory is per window, M4).
  const firstWindow = new FakeWindow("test-win-a");
  const secondWindow = new FakeWindow("test-win-b");
  const first = new WindowController(firstWindow, { windowId: "test-win-a" });
  const second = new WindowController(secondWindow, { windowId: "test-win-b" });

  expect(first.syncTitle(ONE_CELL)).toBe(true);
  expect(second.syncTitle(ONE_CELL)).toBe(true);
  expect(firstWindow.recorded.titles).toEqual(["Sunset - NativePlayer"]);
  expect(secondWindow.recorded.titles).toEqual(["Sunset - NativePlayer"]);

  // The first window goes to two cells: only it is told.
  expect(first.syncTitle(TWO_CELLS)).toBe(true);
  expect(firstWindow.recorded.titles.at(-1)).toBe("NativePlayer");
  expect(secondWindow.recorded.titles.length).toBe(1);
  expect(second.currentTitle()).toBe("Sunset - NativePlayer");

  // A playlist in the second window leaves the first's title alone.
  expect(
    second.syncTitle({ ...ONE_CELL, playlistPath: "/b/list.gpls" }),
  ).toBe(true);
  expect(secondWindow.recorded.titles.at(-1)).toBe("Sunset - list.gpls");
  expect(first.currentTitle()).toBe("NativePlayer");

  first.dispose();
  second.dispose();
});

test("turning the video title off keeps the playlist's name", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-video-title");
  const controller = new WindowController(window, { windowId: "test-win-video-title" });
  controller.syncTitle({ ...ONE_CELL, playlistPath: "/a/list.gpls" });

  expect(controller.setVideoTitleEnabled(false)).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("list.gpls");
  expect(controller.setVideoTitleEnabled(true)).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("Sunset - list.gpls");
  controller.dispose();
});

test("Always on Top floats the window and turns back to normal", () => {
  const window = new FakeWindow("test-win-top");
  const controller = new WindowController(window, { windowId: "test-win-top" });

  controller.setAlwaysOnTop(true);
  expect(controller.isAlwaysOnTop()).toBe(true);
  controller.setAlwaysOnTop(false);
  expect(controller.isAlwaysOnTop()).toBe(false);
  expect(window.recorded.levels).toEqual(["floating", "normal"]);
});

test("a fullscreen toggle comes back to the mode it left (normal)", () => {
  const window = new FakeWindow("test-win-fs-normal", "normal");
  const controller = new WindowController(window, { windowId: "test-win-fs-normal" });

  expect(controller.toggleFullscreen()).toBe("fullScreen");
  expect(window.recorded.modes).toEqual(["fullScreen"]);
  // Leaving returns to normal, because that is where it came from (M2).
  expect(controller.toggleFullscreen()).toBe("normal");
  expect(window.recorded.modes).toEqual(["fullScreen", "normal"]);
  expect(controller.fullscreenRestoreMode()).toBe("normal");
});

test("a maximized window comes back maximized from full screen", () => {
  // Upstream `window_state.py:178-191,397-400`: fullscreen remembers whether
  // the window was maximized, and returns there.
  const window = new FakeWindow("test-win-fs-max", "maximized");
  const controller = new WindowController(window, { windowId: "test-win-fs-max" });

  // The window starts maximized, so that is what an exit would return to.
  expect(controller.fullscreenRestoreMode()).toBe("maximized");
  expect(controller.toggleFullscreen()).toBe("fullScreen");
  expect(controller.fullscreenRestoreMode()).toBe("maximized");
  expect(controller.toggleFullscreen()).toBe("maximized");
  expect(window.recorded.modes).toEqual(["fullScreen", "maximized"]);

  // And again from maximized: the note is still maximized.
  expect(controller.toggleFullscreen()).toBe("fullScreen");
  expect(controller.toggleFullscreen()).toBe("maximized");
});

test("the system's own fullscreen change is remembered too", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }
  // The green traffic light or the Dock's menu changes the mode without the
  // window's toggle: `onModeChange` is where that arrives.
  const window = new FakeWindow("test-win-fs-system", "maximized");
  const controller = new WindowController(window, { windowId: "test-win-fs-system" });

  const outcome = controller.onModeChange({ mode: "fullScreen", minimized: false });
  expect(outcome.away).toBe(false);
  expect(controller.fullscreenRestoreMode()).toBe("maximized");

  // Back to maximized (the system reported it), then full screen again: the
  // note follows the reported mode. `setMode` is the window reporting its new
  // mode, as AppKit does after the Space transition.
  window.setMode("maximized");
  controller.onModeChange({ mode: "maximized", minimized: false });
  expect(controller.toggleFullscreen()).toBe("fullScreen");
  expect(controller.fullscreenRestoreMode()).toBe("maximized");

  window.setMode("normal");
  controller.onModeChange({ mode: "normal", minimized: false });
  expect(controller.toggleFullscreen()).toBe("fullScreen");
  expect(controller.fullscreenRestoreMode()).toBe("normal");
});

test("a playlist's fullscreen window state remembers maximized", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-playlist-fs", "normal");
  const controller = new WindowController(window, {
    windowId: "test-win-playlist-fs",
  });

  // `is_fullscreen: true` with `is_maximized: true`: the window goes full
  // screen and its exit restores maximized, not normal.
  const plan = controller.applyWindowState({
    isMaximized: true,
    isFullscreen: true,
    geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMg",
  });
  expect(plan.mode).toBe("fullScreen");
  expect(plan.fullscreenRestoreMode).toBe("maximized");
  expect(window.recorded.modes).toEqual(["fullScreen"]);
  expect(controller.fullscreenRestoreMode()).toBe("maximized");
  expect(controller.toggleFullscreen()).toBe("maximized");

  // A windowed maximized playlist does not change the fullscreen note.
  const windowed = new FakeWindow("test-win-playlist-max", "normal");
  const other = new WindowController(windowed, { windowId: "test-win-playlist-max" });
  const maximized = other.applyWindowState({
    isMaximized: true,
    isFullscreen: false,
    geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMg",
  });
  expect(maximized.mode).toBe("maximized");
  expect(maximized.fullscreenRestoreMode).toBe(null);
  expect(windowed.recorded.modes).toEqual(["maximized"]);
  other.dispose();
  controller.dispose();
});

test("a loaded playlist's window state sets the mode, geometry untouched", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-plan");
  const controller = new WindowController(window, { windowId: "test-win-plan" });

  const plan = controller.applyWindowState({
    isMaximized: false,
    isFullscreen: true,
    geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMg",
  });
  expect(plan.mode).toBe("fullScreen");
  expect(plan.geometry).toBe("AdnQywADAAAAAAB4AAAAeAAABLAAAAMg");
  expect(window.recorded.modes).toEqual(["fullScreen"]);

  // A playlist without a window state leaves the window alone.
  expect(controller.applyWindowState(null)).toEqual({
    mode: null,
    fullscreenRestoreMode: null,
    geometry: null,
  });
  expect(window.recorded.modes.length).toBe(1);
  controller.dispose();
});

test("minimize and restore go through the window", () => {
  const window = new FakeWindow("test-win-minimize");
  const controller = new WindowController(window, { windowId: "test-win-minimize" });

  controller.minimize();
  controller.restore();
  expect(window.recorded.minimized).toBe(1);
  expect(window.recorded.restored).toBe(1);
});

test("the cells' visibility is the layout's and the window's", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-cells");
  const controller = new WindowController(window, { windowId: "test-win-cells" });

  // Two cells: the first shown by the layout, the second hidden by it.
  expect(controller.setCellVisible("cell-a", true)).toBe(true);
  expect(controller.setCellVisible("cell-b", false)).toBe(false);
  expect(controller.cellVisible("cell-a")).toBe(true);
  expect(controller.cellVisible("cell-b")).toBe(false);

  // The window going away hides the cell the layout still shows, and coming
  // back shows it again — through the same controller call (M5).
  controller.setAway(true);
  expect(controller.cellVisible("cell-a")).toBe(false);
  expect(controller.cellVisible("cell-b")).toBe(false);
  controller.setAway(false);
  expect(controller.cellVisible("cell-a")).toBe(true);
  expect(controller.cellVisible("cell-b")).toBe(false);
  controller.dispose();
});

test("the cursor hides only over a playing video and is always balanced", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-cursor");
  const controller = new WindowController(window, { windowId: "test-win-cursor" });
  // Other tests (and other windows) share the process-wide cursor counters:
  // every assertion below is a delta from this baseline.
  const baseline = await controller.configureCursor(true, 5_000);
  const startHides = baseline.hideCalls;
  const startUnhides = baseline.unhideCalls;

  // Nothing plays: the tick leaves the pointer alone.
  await controller.setPlaying(false);
  let view = await controller.idleTick();
  expect(view.hidden).toBe(false);
  expect(view.hideCalls - startHides).toBe(0);

  // A playing video with the pointer over it: the tick hides it once.
  await controller.setPlaying(true);
  await controller.setPointerOverVideo(true);
  view = await controller.idleTick();
  expect(view.hidden).toBe(true);
  expect(view.hideCalls - startHides).toBe(1);
  expect(view.hideCalls - view.unhideCalls).toBe(1);

  // Losing the focus shows it at once (the balanced unhide).
  await controller.onFocusChange(false);
  view = await controller.noteActivity();
  expect(view.hidden).toBe(false);
  expect(view.hideCalls - view.unhideCalls).toBe(0);

  // And activity costs no extra unhide.
  view = await controller.noteActivity();
  expect(view.hideCalls).toBe(view.unhideCalls);

  controller.clearTimers();
  view = await controller.shutdown();
  expect(view.hidden).toBe(false);
  expect(view.hideCalls).toBe(view.unhideCalls);
});

test("turning the cursor setting off never hides it", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow("test-win-cursor-off");
  const controller = new WindowController(window, {
    windowId: "test-win-cursor-off",
  });
  await controller.configureCursor(false, 5_000);
  await controller.setPlaying(true);
  await controller.setPointerOverVideo(true);

  const view = await controller.idleTick();
  expect(view.hidden).toBe(false);
  expect(view.enabled).toBe(false);
  expect(controller.cursorTimerArmed()).toBe(false);
  controller.clearTimers();
  await controller.shutdown();
});

test("a playlist's fullscreen request survives the event that follows it", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  // Review N1: the request asks for full screen and notes "maximized" as the
  // mode to return to. AppKit then reports the change (`onModeChange`), and the
  // note must survive that event — it used to be overwritten with
  // `windowedModeOf(lastMode)`, so the exit returned to `normal`.
  const window = new FakeWindow("test-win-playlist-event", "normal");
  const controller = new WindowController(window, {
    windowId: "test-win-playlist-event",
  });

  const plan = controller.applyWindowState({
    isMaximized: true,
    isFullscreen: true,
    geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMg",
  });
  expect(plan.fullscreenRestoreMode).toBe("maximized");
  expect(window.recorded.modes).toEqual(["fullScreen"]);

  // The window really entered full screen and says so.
  window.report("fullScreen");
  const outcome = controller.onModeChange({ mode: "fullScreen", minimized: false });
  expect(outcome.away).toBe(false);
  expect(controller.fullscreenRestoreMode()).toBe("maximized");

  // Leaving returns to the playlist's saved mode, not to the mode the window
  // was in when the request was made.
  expect(controller.toggleFullscreen()).toBe("maximized");
  expect(window.recorded.modes).toEqual(["fullScreen", "maximized"]);
  expect(controller.fullscreenRestoreMode()).toBe("maximized");
  controller.dispose();
});

test("a rapid double fullscreen toggle keeps the mode it started from", () => {
  // Review N1: two presses before any event settles. The second one leaves full
  // screen, so it must return to the original windowed mode and must not
  // overwrite the note with `fullScreen`.
  const maximized = new FakeWindow("test-win-rapid-max", "maximized");
  const a = new WindowController(maximized, { windowId: "test-win-rapid-max" });
  expect(a.fullscreenRestoreMode()).toBe("maximized");
  expect(a.toggleFullscreen()).toBe("fullScreen");
  expect(a.toggleFullscreen()).toBe("maximized");
  expect(maximized.recorded.modes).toEqual(["fullScreen", "maximized"]);
  expect(a.fullscreenRestoreMode()).toBe("maximized");

  // The stale events arrive afterwards: the window reports where it really is.
  // `onModeChange` also reports the away state through `Windowing`, so this
  // half needs the module (returning early under `--target`, like the file's
  // other module tests). The toggle bookkeeping above is pure.
  if (moduleReachableFromTestFile()) {
    a.onModeChange({ mode: "maximized", minimized: false });
    expect(a.fullscreenRestoreMode()).toBe("maximized");
    // And the next round trip still returns there.
    expect(a.toggleFullscreen()).toBe("fullScreen");
    expect(a.toggleFullscreen()).toBe("maximized");
    a.dispose();
  }

  const normal = new FakeWindow("test-win-rapid-normal", "normal");
  const b = new WindowController(normal, { windowId: "test-win-rapid-normal" });
  expect(b.toggleFullscreen()).toBe("fullScreen");
  expect(b.toggleFullscreen()).toBe("normal");
  expect(normal.recorded.modes).toEqual(["fullScreen", "normal"]);
  expect(b.fullscreenRestoreMode()).toBe("normal");
  if (moduleReachableFromTestFile()) {
    b.dispose();
  }
});

test("an unrelated mode change makes a pending fullscreen note stale", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  // Review N1: the note is consumed by the matching event only. A fullscreen
  // request from a normal window notes "normal"; if the window is maximized
  // (and says so) before it reaches full screen, that note is stale and the
  // later fullscreen event remembers the maximized mode it really left.
  const window = new FakeWindow("test-win-note-stale", "normal");
  const controller = new WindowController(window, {
    windowId: "test-win-note-stale",
  });
  controller.applyWindowState({
    isMaximized: false,
    isFullscreen: true,
    geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMg",
  });
  expect(controller.fullscreenRestoreMode()).toBe("normal");

  window.report("maximized");
  controller.onModeChange({ mode: "maximized", minimized: false });
  window.report("fullScreen");
  controller.onModeChange({ mode: "fullScreen", minimized: false });
  expect(controller.fullscreenRestoreMode()).toBe("maximized");
  expect(controller.toggleFullscreen()).toBe("maximized");
  controller.dispose();
});

test("each window reports its own sessions and keeps the other window's", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  // Review N3: the controller tells `Windowing` which engine sessions its
  // window owns, per window. The real-roster pause behavior (window A's away
  // transition leaving window B's session playing) is driven with real
  // sessions in `ext/player-core/tests/windowing_sessions.rs`; this asserts the
  // wrapper's exact arguments and per-window isolation.
  const first = new WindowController(new FakeWindow("test-win-own-a"), {
    windowId: "test-win-own-a",
  });
  const second = new WindowController(new FakeWindow("test-win-own-b"), {
    windowId: "test-win-own-b",
  });

  first.setWindowSessions(["session-a"]);
  second.setWindowSessions(["session-b"]);
  expect(Windowing.windowSessions("test-win-own-a")).toEqual(["session-a"]);
  expect(Windowing.windowSessions("test-win-own-b")).toEqual(["session-b"]);
  expect(first.windowSessionIds()).toEqual(["session-a"]);

  // Closing a cell replaces this window's set and leaves the other's alone.
  first.setWindowSessions([]);
  expect(Windowing.windowSessions("test-win-own-a")).toEqual([]);
  expect(Windowing.windowSessions("test-win-own-b")).toEqual(["session-b"]);
  expect(second.windowSessionIds()).toEqual(["session-b"]);

  first.dispose();
  second.dispose();
});

test("closing a window forgets its own state and leaves the other's", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  // Review N4: `shutdown` (quit, or a window close) ends in `dispose`, which
  // removes the window from `Windowing`'s per-window maps — a closed window can
  // no longer keep the display-sleep aggregate awake/away or hold title and
  // session state.
  const first = new WindowController(new FakeWindow("test-win-close-a"), {
    windowId: "test-win-close-a",
  });
  const second = new WindowController(new FakeWindow("test-win-close-b"), {
    windowId: "test-win-close-b",
  });
  first.syncTitle(ONE_CELL);
  second.syncTitle(ONE_CELL);
  second.setWindowSessions(["session-b"]);
  first.setAway(true);
  second.setAway(false);

  expect(Windowing.isAway("test-win-close-a")).toBe(true);
  expect(Windowing.windowIds()).toContain("test-win-close-a");
  expect(Windowing.windowIds()).toContain("test-win-close-b");

  await first.shutdown();
  expect(Windowing.windowIds()).not.toContain("test-win-close-a");
  expect(Windowing.windowIds()).toContain("test-win-close-b");
  // A forgotten window is in sight: the away aggregate is computed from the
  // windows that remain (the bridge's `all_windows_away` is unit-tested for the
  // same rule).
  expect(Windowing.isAway("test-win-close-a")).toBe(false);
  // `dispose` is idempotent, so a close handler can call it after `shutdown`.
  first.dispose();
  expect(Windowing.windowIds()).not.toContain("test-win-close-a");

  // The other window kept everything it had.
  expect(Windowing.displayTitle("test-win-close-b")).toBe("Sunset - NativePlayer");
  expect(Windowing.windowSessions("test-win-close-b")).toEqual(["session-b"]);
  second.dispose();
  expect(Windowing.windowIds()).not.toContain("test-win-close-b");
});

test("a manual pause is recorded for the controller's window, not the cell", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  // Review N9: the wrapper passes its own window id and the session id. A wrong
  // window id would show up in `windowIds()`, and the cell id must never become
  // one (the old bridge silently dropped a note for an unknown window).
  const controller = new WindowController(new FakeWindow("test-win-manual"), {
    windowId: "test-win-manual",
  });
  controller.setPauseMinimized(true);
  controller.noteManualPause("cell-1");

  expect(Windowing.windowIds()).toContain("test-win-manual");
  expect(Windowing.windowIds()).not.toContain("cell-1");
  expect(Windowing.autoPausedSessions("test-win-manual")).toEqual([]);

  // Nothing is the app's to resume for this window: the away round trip asks
  // for no resume, which is what keeps a manually paused cell paused. Its real
  // transport state is asserted with real sessions in `windowing_sessions.rs`.
  controller.setAway(true);
  const back = controller.setAway(false);
  expect(back.resumed).toEqual([]);
  expect(controller.autoPausedSessions()).toEqual([]);
  controller.dispose();
});

test("a disposed controller never re-registers its window in the bridge", () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }
  const windowId = "headless-dispose-no-resurrect";
  Windowing.forgetWindow(windowId);
  const fake = new FakeWindow("main");
  const controller = new WindowController(fake, { windowId });
  try {
    controller.setWindowSessions(["s-owned"]);
    controller.setPauseMinimized(true);
    expect(Windowing.windowIds()).toContain(windowId);

    controller.dispose();
    expect(controller.isDisposed()).toBe(true);
    expect(Windowing.windowIds()).not.toContain(windowId);

    controller.setWindowSessions([]);
    controller.setWindowSessions(["s-other"]);
    controller.setPauseMinimized(false);
    controller.setVideoTitleEnabled(false);
    controller.syncTitle({ cells: [], singleMode: false, singleModeCellId: null, playlistPath: null, isModified: false });
    controller.setAway(true);
    controller.onModeChange({ mode: "normal", minimized: true });
    controller.noteManualPause("cell-1");
    controller.forgetMinimizePause();
    controller.setCellVisible("cell-1", true);

    controller.dispose();
    expect(Windowing.windowIds()).not.toContain(windowId);
    expect(Windowing.windowIds().filter((id) => id === windowId).length).toBe(0);
  } finally {
    Windowing.forgetWindow(windowId);
  }
});
