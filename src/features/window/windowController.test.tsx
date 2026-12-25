// The window controller against a recording fake window and the **real**
// `Windowing` module: the title is pushed only when it changed, Always on Top
// and fullscreen go through `WindowRef`, a loaded playlist's mode is applied,
// and the cursor policy answers with balanced hide/unhide.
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
  readonly id = "main";
  readonly recorded: Recorded = {
    titles: [],
    levels: [],
    modes: [],
    minimized: 0,
    restored: 0,
  };
  private mode: WindowMode = "normal";
  private isMinimized = false;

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
    return Windowing.displayTitle().length >= 0;
  } catch (error) {
    const message = String((error as { message?: string }).message ?? error);
    if (message.includes("not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}

test("the title is pushed only when it changed", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow();
  const controller = new WindowController(window);
  const grid = {
    cells: [{ id: "one", title: "Sunset", uriName: "clip.mp4" }],
    singleMode: false,
    singleModeCellId: null,
    playlistPath: null,
    isModified: false,
  };

  expect(controller.syncTitle(grid)).toBe(true);
  expect(window.recorded.titles).toEqual(["Sunset - NativePlayer"]);
  expect(controller.currentTitle()).toBe("Sunset - NativePlayer");

  // Three unchanged updates tell the window nothing (upstream
  // `test_the_system_is_told_only_of_a_change`).
  expect(controller.syncTitle(grid)).toBe(false);
  expect(controller.syncTitle(grid)).toBe(false);
  expect(controller.syncTitle(grid)).toBe(false);
  expect(window.recorded.titles.length).toBe(1);

  // A second cell takes the name away: the window hears the change.
  expect(
    controller.syncTitle({
      ...grid,
      cells: [
        { id: "one", title: "Sunset", uriName: "clip.mp4" },
        { id: "two", title: null, uriName: "clip-2.mp4" },
      ],
    }),
  ).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("NativePlayer");

  // A playlist names it, with the unsaved marker.
  expect(
    controller.syncTitle({
      ...grid,
      playlistPath: "/a/list.gpls",
      isModified: true,
    }),
  ).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("Sunset - list.gpls*");
});

test("turning the video title off keeps the playlist's name", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow();
  const controller = new WindowController(window);
  controller.syncTitle({
    cells: [{ id: "one", title: "Sunset", uriName: "clip.mp4" }],
    singleMode: false,
    singleModeCellId: null,
    playlistPath: "/a/list.gpls",
    isModified: false,
  });

  expect(controller.setVideoTitleEnabled(false)).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("list.gpls");
  expect(controller.setVideoTitleEnabled(true)).toBe(true);
  expect(window.recorded.titles.at(-1)).toBe("Sunset - list.gpls");
});

test("Always on Top floats the window and turns back to normal", () => {
  const window = new FakeWindow();
  const controller = new WindowController(window);

  controller.setAlwaysOnTop(true);
  expect(controller.isAlwaysOnTop()).toBe(true);
  controller.setAlwaysOnTop(false);
  expect(controller.isAlwaysOnTop()).toBe(false);
  expect(window.recorded.levels).toEqual(["floating", "normal"]);
});

test("a fullscreen toggle reads the window's mode and asks for the other", () => {
  const window = new FakeWindow();
  const controller = new WindowController(window);

  expect(controller.toggleFullscreen()).toBe("fullScreen");
  expect(window.recorded.modes).toEqual(["fullScreen"]);
  // Entering did not happen on the fake, which reports what it was told.
  expect(controller.toggleFullscreen()).toBe("normal");
  expect(window.recorded.modes).toEqual(["fullScreen", "normal"]);
});

test("a loaded playlist's window state sets the mode, geometry untouched", () => {
  const window = new FakeWindow();
  const controller = new WindowController(window);

  const plan = controller.applyWindowState({
    isMaximized: false,
    isFullscreen: true,
    geometry: "AdnQywADAAAAAAB4AAAAeAAABLAAAAMg",
  });
  expect(plan.mode).toBe("fullScreen");
  expect(plan.geometry).toBe("AdnQywADAAAAAAB4AAAAeAAABLAAAAMg");
  expect(window.recorded.modes).toEqual(["fullScreen"]);

  // A playlist without a window state leaves the window alone.
  expect(controller.applyWindowState(null)).toEqual({ mode: null, geometry: null });
  expect(window.recorded.modes.length).toBe(1);
});

test("minimize and restore go through the window", () => {
  const window = new FakeWindow();
  const controller = new WindowController(window);

  controller.minimize();
  controller.restore();
  expect(window.recorded.minimized).toBe(1);
  expect(window.recorded.restored).toBe(1);
});

test("the cursor hides only over a playing video and is always balanced", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow();
  const controller = new WindowController(window);
  await controller.configureCursor(true, 5_000);

  // Nothing plays: the tick leaves the pointer alone.
  controller.setPlaying(false);
  let view = await controller.idleTick();
  expect(view.hidden).toBe(false);
  expect(view.hideCalls).toBe(0);

  // A playing video with the pointer over it: the tick hides it once.
  controller.setPlaying(true);
  controller.setPointerOverVideo(true);
  view = await controller.idleTick();
  expect(view.hidden).toBe(true);
  expect(view.hideCalls - view.unhideCalls).toBe(1);

  // Losing the focus shows it at once (the balanced unhide).
  controller.onFocusChange(false);
  view = await controller.noteActivity();
  expect(view.hidden).toBe(false);
  expect(view.hideCalls).toBe(view.unhideCalls);

  // And activity costs no extra unhide.
  view = await controller.noteActivity();
  expect(view.hideCalls).toBe(view.unhideCalls);

  view = await controller.shutdown();
  expect(view.hidden).toBe(false);
  expect(view.hideCalls).toBe(view.unhideCalls);
});

test("turning the cursor setting off never hides it", async () => {
  if (!moduleReachableFromTestFile()) {
    return;
  }

  const window = new FakeWindow();
  const controller = new WindowController(window);
  await controller.configureCursor(false, 5_000);
  controller.setPlaying(true);
  controller.setPointerOverVideo(true);

  const view = await controller.idleTick();
  expect(view.hidden).toBe(false);
  expect(view.enabled).toBe(false);
  await controller.shutdown();
});
