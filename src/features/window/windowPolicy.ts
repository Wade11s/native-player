// The window policies: what a fullscreen toggle, Always on Top, a saved
// `.gpls` `window_state` and a cell's visibility mean, as pure functions with
// no window, no engine and no timer. `windowController.ts` applies them to a
// real `WindowRef`; `windowPolicy.test.tsx` covers the rules themselves.
//
// Upstream references (`vzhd1701/gridplayer`, commit
// `0d395209d6a59a98c64019ab0fbe92d147602f83`):
//
// - `player/managers/window_state.py:178-191,397-400` (`cmd_fullscreen`) —
//   fullscreen is a mode of its own, and the mode it returns to is the one the
//   window had before (`self._window_was_maximized`): maximized stays
//   maximized, normal stays normal. NSH's `WindowMode` is
//   `normal | maximized | fullScreen`, so `windowedModeOf` is the note the app
//   keeps for that return trip.
// - `window_state()` / `restore_window_state` (`window_state.py:311-328`) — a
//   playlist carries `is_maximized`, `is_fullscreen` and Qt's base64
//   `geometry`; fullscreen wins over maximized, and the geometry blob is Qt's
//   own and never parsed.
// - `models/playlist.py` `_params_data` — `window_state` is written only while
//   `playlist/save_window` is on (its default is `false`, `settings.py:215`).

import type { WindowLevel, WindowMode } from "nsh/desktop";

/** A `.gpls` `WindowState`: upstream's three fields, in order. */
export interface PlaylistWindowState {
  /** The window was maximized (zoomed) when the playlist was saved. */
  isMaximized: boolean;
  /** The window was in full screen when the playlist was saved. */
  isFullscreen: boolean;
  /**
   * Qt's encoded window geometry (`QWidget.saveGeometry`, base64). Opaque to
   * this app: it round-trips byte for byte and is never decoded (SPEC §10.2).
   */
  geometry: string;
}

/** The modes a window can be in outside fullscreen (`WindowMode` minus it). */
export type WindowedMode = "normal" | "maximized";

/** What to do with the window when a playlist is loaded. */
export interface WindowStatePlan {
  /** The mode to put the window in, `null` to leave it as it is. */
  mode: WindowMode | null;
  /**
   * The mode a fullscreen exit must return to, `null` when this plan does not
   * enter full screen. A playlist saved `is_fullscreen` **and** `is_maximized`
   * returns to maximized, as upstream's `_window_was_maximized` does.
   */
  fullscreenRestoreMode: WindowedMode | null;
  /** The Qt geometry blob, carried through untouched (`null` when the
   * playlist has no window state). */
  geometry: string | null;
}

/**
 * The level Always on Top puts the window at (`WindowRef.set({ level })`).
 *
 * `floating` is the macOS film-player convention: above normal windows, below
 * the Dock and system panels, so a floating player never covers the menu bar,
 * the Dock or another app's modal. The issue offers `aboveDock` as the
 * alternative; it is not upstream behavior and would put the player over the
 * Dock, so it is not used (ADR 0009).
 */
export const ALWAYS_ON_TOP_LEVEL: WindowLevel = "floating";

/** The level for Always on Top on or off. */
export function alwaysOnTopLevel(on: boolean): WindowLevel {
  return on ? ALWAYS_ON_TOP_LEVEL : "normal";
}

/**
 * The windowed mode a mode stands for: what a fullscreen exit returns to
 * (upstream `_window_was_maximized`). Fullscreen itself is not a return mode.
 */
export function windowedModeOf(mode: WindowMode): WindowedMode {
  return mode === "maximized" ? "maximized" : "normal";
}

/** The mode a fullscreen toggle moves to, from the window's mode now. */
export function nextFullscreenMode(
  mode: WindowMode,
  restoreTo: WindowedMode = "normal",
): WindowMode {
  return mode === "fullScreen" ? restoreTo : "fullScreen";
}

/**
 * The mode a loaded playlist's `window_state` asks for: full screen wins over
 * maximized (`restore_window_state` checks fullscreen first), and a playlist
 * without one changes nothing.
 */
export function windowStatePlan(
  saved: PlaylistWindowState | null | undefined,
): WindowStatePlan {
  if (saved === undefined || saved === null) {
    return { mode: null, fullscreenRestoreMode: null, geometry: null };
  }
  if (saved.isFullscreen) {
    return {
      mode: "fullScreen",
      fullscreenRestoreMode: windowedModeOf(saved.isMaximized ? "maximized" : "normal"),
      geometry: saved.geometry,
    };
  }
  if (saved.isMaximized) {
    return { mode: "maximized", fullscreenRestoreMode: null, geometry: saved.geometry };
  }
  return { mode: "normal", fullscreenRestoreMode: null, geometry: saved.geometry };
}

/**
 * What to write into a playlist: the window state while
 * `playlist/save_window` is on, nothing while it is off (upstream drops the
 * whole `window_state` key, `models/playlist.py:511`). The default of the
 * setting is `false`, so a playlist the user never asked to remember leaves
 * the window alone.
 */
export function windowStateToSave(
  saveWindow: boolean,
  state: PlaylistWindowState | null,
): PlaylistWindowState | null {
  if (!saveWindow || state === null) {
    return null;
  }
  return { ...state };
}

/**
 * Whether a cell is drawn: it is visible in the layout and its window is not
 * away (minimized or hidden). The same rule as the Rust
 * `windowing::cell_visible`, so the `visible` prop a cell's `gpuView` gets and
 * the render worker's `skip_rendering` decision never disagree (SPEC §8.5).
 *
 * The `visible` prop's value comes from this function (through
 * `WindowController.cellVisible`), and the renderer behind it is
 * `windowing::bridge::Windowing.setCellVisibility`: one decision, two readers.
 */
export function cellVisible(
  windowAway: boolean,
  visibleInLayout: boolean,
): boolean {
  return !windowAway && visibleInLayout;
}

/**
 * How many of the session ids `trackedIds` the engine's roster still holds
 * (review R3-M2).
 *
 * Cleanup proves absence with the ids it **opened**, not with the array it just
 * emptied: a read-out that filtered an array the cleanup itself cleared would
 * answer `0` whether or not the sessions were really closed. Tracking the ids
 * cumulatively and filtering the roster by them keeps the check non-vacuous
 * across repeated cleanup (a test's "Close", then "Normalize" in `finally`):
 * a roster that still holds one of them answers `1` or more, which a leak (or
 * a `closeSession` that did nothing) cannot hide.
 *
 * Ids are counted once each, so a tracked list that repeats an id cannot
 * inflate the answer.
 */
export function countOwnedInRoster(
  trackedIds: readonly string[],
  rosterIds: readonly string[],
): number {
  const roster = new Set(rosterIds);
  let count = 0;
  for (const id of new Set(trackedIds)) {
    if (roster.has(id)) {
      count += 1;
    }
  }
  return count;
}
