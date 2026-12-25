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
  countOwnedInRoster,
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

test("the roster absence check counts the ids that were opened, not an emptied array", () => {
  // Review R3-M2: the preview used to overwrite its closed-id list on every
  // cleanup, so a second cleanup made `owned sessions 0` a tautology. The
  // check filters the **roster** by every id the preview ever opened.
  const tracked = ["s1", "s2"];

  // (a) A close that did nothing leaves the id in the roster: the answer is
  // non-zero (the leak this test exists to catch), not `0`.
  expect(countOwnedInRoster(tracked, ["s1", "s9"])).toBe(1);
  expect(countOwnedInRoster(tracked, ["s1", "s2"])).toBe(2);

  // (b) Both really closed: the roster no longer holds them.
  expect(countOwnedInRoster(tracked, [])).toBe(0);
  expect(countOwnedInRoster(tracked, ["s9"])).toBe(0);

  // (c) A repeated cleanup does not erase what was tracked: the same list
  // still answers `0` only because the roster is empty, and it keeps its
  // length (the read-out's `tracked` count). A cleanup that reassigned the
  // list to `[]` would answer `0` for the wrong reason.
  const allOpened: string[] = [...tracked];
  const cleanup = (): number => countOwnedInRoster(allOpened, []);
  expect(cleanup()).toBe(0);
  expect(cleanup()).toBe(0);
  expect(allOpened.length).toBe(2);
  expect(countOwnedInRoster(allOpened, ["s2"])).toBe(1);

  // An id tracked twice is one session, not two.
  expect(countOwnedInRoster(["s1", "s1"], ["s1"])).toBe(1);
});
