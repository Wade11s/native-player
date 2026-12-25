// The window policies, as pure rules: the mode a fullscreen toggle asks for,
// the level Always on Top uses, what a loaded playlist's `window_state` means
// and what is written back, and when a cell counts as on screen.
//
// No window, no engine, no clock: these are the rules behind
// `windowController.ts`, and the ones a native test cannot check without
// animating a Space on the user's screen (full screen) or decoding a video.
import { expect, test } from "nsh/test";
import {
  ALWAYS_ON_TOP_LEVEL,
  alwaysOnTopLevel,
  cellVisible,
  nextFullscreenMode,
  windowStatePlan,
  windowStateToSave,
} from "./windowPolicy";

/** Qt's opaque `saveGeometry` blob: preserved byte for byte. */
const QT_GEOMETRY =
  "AdnQywADAAAAAAB4AAAAeAAABLAAAAMgAAAADgAAAAB4AAAAeAAABLAAAAMg";

test("Always on Top floats the window and nothing else does", () => {
  expect(ALWAYS_ON_TOP_LEVEL).toBe("floating");
  expect(alwaysOnTopLevel(true)).toBe("floating");
  expect(alwaysOnTopLevel(false)).toBe("normal");
});

test("a fullscreen toggle enters full screen and comes back to normal", () => {
  expect(nextFullscreenMode("normal")).toBe("fullScreen");
  expect(nextFullscreenMode("maximized")).toBe("fullScreen");
  expect(nextFullscreenMode("fullScreen")).toBe("normal");
  // And again: the toggle is its own inverse.
  expect(nextFullscreenMode(nextFullscreenMode("normal"))).toBe("normal");
});

test("a playlist's window state puts the window in its mode", () => {
  expect(
    windowStatePlan({ isMaximized: false, isFullscreen: true, geometry: QT_GEOMETRY }),
  ).toEqual({
    mode: "fullScreen",
    fullscreenRestoreMode: "normal",
    geometry: QT_GEOMETRY,
  });

  expect(
    windowStatePlan({ isMaximized: true, isFullscreen: false, geometry: QT_GEOMETRY }),
  ).toEqual({
    mode: "maximized",
    fullscreenRestoreMode: null,
    geometry: QT_GEOMETRY,
  });

  expect(
    windowStatePlan({ isMaximized: false, isFullscreen: false, geometry: QT_GEOMETRY }),
  ).toEqual({
    mode: "normal",
    fullscreenRestoreMode: null,
    geometry: QT_GEOMETRY,
  });

  // Full screen wins over maximized, as upstream checks it first — and the
  // exit returns to maximized, because that is where it came from (M2).
  expect(
    windowStatePlan({ isMaximized: true, isFullscreen: true, geometry: QT_GEOMETRY }),
  ).toEqual({
    mode: "fullScreen",
    fullscreenRestoreMode: "maximized",
    geometry: QT_GEOMETRY,
  });

  // A playlist without one changes nothing.
  expect(windowStatePlan(null)).toEqual({
    mode: null,
    fullscreenRestoreMode: null,
    geometry: null,
  });
});

test("the Qt geometry blob is carried through and never parsed", () => {
  const plan = windowStatePlan({
    isMaximized: true,
    isFullscreen: false,
    geometry: QT_GEOMETRY,
  });
  expect(plan.geometry).toBe(QT_GEOMETRY);

  const saved = windowStateToSave(true, {
    isMaximized: true,
    isFullscreen: false,
    geometry: QT_GEOMETRY,
  });
  expect(saved?.geometry).toBe(QT_GEOMETRY);
  expect(saved?.isMaximized).toBe(true);
});

test("save_window off writes no window state (its default is off)", () => {
  expect(
    windowStateToSave(false, {
      isMaximized: true,
      isFullscreen: true,
      geometry: QT_GEOMETRY,
    }),
  ).toBeNull();
  expect(windowStateToSave(true, null)).toBeNull();
});

test("a cell is drawn only while its layout and its window say so", () => {
  expect(cellVisible(false, true)).toBe(true);
  expect(cellVisible(false, false)).toBe(false);
  expect(cellVisible(true, true)).toBe(false);
  expect(cellVisible(true, false)).toBe(false);
});
