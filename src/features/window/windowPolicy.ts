// The window policies: what a fullscreen toggle, Always on Top, a saved
// `.gpls` `window_state` and a cell's visibility mean, as pure functions with
// no window, no engine and no timer. `windowController.ts` applies them to a
// real `WindowRef`; `windowPolicy.test.tsx` covers the rules themselves.
//
// Upstream references (`vzhd1701/gridplayer`, commit
// `0d395209d6a59a98c64019ab0fbe92d147602f83`):
//
// - `player/managers/window_state.py` `cmd_fullscreen` — fullscreen is a mode
//   of its own and the window's maximized state is what it returns to. NSH's
//   `WindowMode` is `normal | maximized | fullScreen`, so going back is
//   `normal` (the notes the app keeps for the maximized-before-fullscreen
//   state are the parent shell's, not a window attribute NSH exposes).
// - `window_state()` / `restore_window_state` — a playlist carries
//   `is_maximized`, `is_fullscreen` and Qt's base64 `geometry`; fullscreen
//   wins over maximized, and the geometry blob is Qt's own and never parsed.
// - `models/playlist.py` `_params_data` — `window_state` is written only while
//   `playlist/save_window` is on (its default is `false`,
//   `settings.py:215`).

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

/** What to do with the window when a playlist is loaded. */
export interface WindowStatePlan {
  /** The mode to put the window in, `null` to leave it as it is. */
  mode: WindowMode | null;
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

/** The mode a fullscreen toggle moves to, from the window's mode now. */
export function nextFullscreenMode(mode: WindowMode): WindowMode {
  return mode === "fullScreen" ? "normal" : "fullScreen";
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
    return { mode: null, geometry: null };
  }
  if (saved.isFullscreen) {
    return { mode: "fullScreen", geometry: saved.geometry };
  }
  if (saved.isMaximized) {
    return { mode: "maximized", geometry: saved.geometry };
  }
  return { mode: "normal", geometry: saved.geometry };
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
 */
export function cellVisible(
  windowAway: boolean,
  visibleInLayout: boolean,
): boolean {
  return !windowAway && visibleInLayout;
}
