// The grid's TSX store (P1.4, issue #10): the **only** place the app talks to
// `player-core`'s `GridEngine`.
//
// The layout state itself lives in Rust (`LayoutState`) so it survives a TSX
// hot reload and so every computation is the oracle-tested pure code. This
// store keeps one handle, mirrors the last snapshot into a JS signal, and
// sends typed actions. All of it runs on the UI thread from event handlers,
// which is where writing a signal is allowed; the module never receives a
// write from a foreign thread (there is none: `GridEngine` is synchronous).
//
// Reading the snapshot: `gridView()` in a JSX binding. Do not read it in a
// component body (the value would be a stale snapshot, as with any signal).

import { signal } from "nsh";
import { GridEngine } from "player-core";
import type {
  GridAction,
  GridApplyResult,
  GridDefaults,
  GridSnapshot,
} from "./types";

/** The Rust layout handle, created on first use. */
let handle: string | undefined;

/** The upstream settings defaults, read once (a synchronous module call). */
const defaults: GridDefaults = JSON.parse(GridEngine.defaults()) as GridDefaults;

/** The last snapshot Rust answered, `null` until the first call. */
const snapshot = signal<GridSnapshot | null>(null);

/** The current snapshot. Read it in JSX: `{gridView()?.cells.length}`. */
export const gridView = snapshot;

/** The settings the store starts a layout with (upstream defaults). */
export function gridDefaults(): GridDefaults {
  return defaults;
}

/** The layout handle, creating the layout on first use.
 *
 * `gridStateJson` is a `.gpls` `grid_state` object when a playlist is opened
 * (the codec's `settings.grid_state.to_file_value()` JSON); `undefined` for a
 * fresh grid. Calling it again with a different state replaces the handle, so
 * opening a playlist adopts its saved layout. */
export function ensureGrid(gridStateJson?: string | null): string {
  if (handle === undefined) {
    handle = createLayout(gridStateJson);
    refreshSnapshot(handle);
  }
  return handle;
}

/** The settings JSON a new layout starts with (upstream defaults). */
function settingsJson(): string {
  return JSON.stringify({
    gridLineSnap: defaults.gridLineSnap,
    showGridLines: defaults.showGridLines,
    dropActionInternal: defaults.dropActionInternal,
    stripMode: defaults.singleModeStrip,
    stripSide: defaults.singleModeStripSide,
    singleModeCrop: defaults.singleModeCrop,
  });
}

function createLayout(gridStateJson: string | null | undefined): string {
  return GridEngine.create(gridStateJson ?? null, settingsJson());
}

function parseSnapshot(text: string): GridSnapshot {
  return JSON.parse(text) as GridSnapshot;
}

/** Adopt a playlist's saved grid state (a new layout handle). */
export function loadGridState(gridStateJson: string | null): void {
  if (handle !== undefined) {
    GridEngine.destroy(handle);
  }
  handle = undefined;
  ensureGrid(gridStateJson);
}

/** The layout's current `.gpls` grid state, to save with the playlist.
 *
 * It reads `gridView()` first so a JSX binding calling it re-runs whenever the
 * snapshot changes: the JSON is Rust's answer for the current state, so a
 * weight moved by hand is in it (`stripShare`, `col_weights`, ...). */
export function gridStateJson(): string {
  gridView();
  return GridEngine.stateJson(ensureGrid());
}

function refreshSnapshot(current: string): void {
  const parsed = JSON.parse(GridEngine.snapshot(current)) as GridSnapshot | { error: string };
  if ("error" in parsed) {
    // A lost handle is a bug in this store, not a user-facing condition:
    // recreate the layout rather than leaving a blank grid forever.
    GridEngine.destroy(current);
    handle = createLayout(null);
    snapshot.set(parseSnapshot(GridEngine.snapshot(handle)));
    return;
  }
  snapshot.set(parsed);
}

/** Apply one action and update the mirror. Returns whether the layout
 * changed; a refused action leaves the snapshot as it was (Rust answers an
 * `error` and the UI keeps drawing the last good layout). */
export function applyGridAction(action: GridAction): boolean {
  const current = ensureGrid();
  const result = JSON.parse(GridEngine.apply(current, JSON.stringify(action))) as GridApplyResult;
  if (result.snapshot !== undefined) {
    snapshot.set(result.snapshot);
  }
  return result.changed === true;
}

/** Tell the layout how big its container is (from `onLayout`). */
export function setGridContainer(width: number, height: number): boolean {
  const current = snapshot();
  if (current !== null && current.width === width && current.height === height) {
    return false;
  }
  return applyGridAction({
    type: "setContainerSize",
    width: Math.max(1, Math.round(width)),
    height: Math.max(1, Math.round(height)),
  });
}

/** Tell the layout which videos there are, in order (a playlist change). */
export function setGridVideos(videoIds: readonly string[]): boolean {
  return applyGridAction({ type: "setVideos", videoIds: [...videoIds] });
}

/** Tell the layout a video's picture shape (width / height). */
export function setGridVideoShape(videoId: string, ratio: number | null): boolean {
  return applyGridAction({ type: "setShape", videoId, ratio });
}

/** The mode actions the menus will call (P1.7 wires the menu bar). */
export const gridActions = {
  setGridMode(mode: string): boolean {
    return applyGridAction({ type: "setMode", mode });
  },
  setFixedRowsCols(rows: number, cols: number): boolean {
    return applyGridAction({ type: "setFixedRowsCols", rows, cols });
  },
  increaseGridSize(): boolean {
    return applyGridAction({ type: "increaseGridSize" });
  },
  decreaseGridSize(): boolean {
    return applyGridAction({ type: "decreaseGridSize" });
  },
  setFit(isFit: boolean): boolean {
    return applyGridAction({ type: "setFit", isFit });
  },
  toggleFit(): boolean {
    return applyGridAction({ type: "toggleFit" });
  },
  setLinked(isLinked: boolean): boolean {
    return applyGridAction({ type: "setLinked", isLinked });
  },
  resetWeights(): boolean {
    return applyGridAction({ type: "resetWeights" });
  },
  togglePreallocate(): boolean {
    return applyGridAction({ type: "togglePreallocate" });
  },
  enterSingleMode(videoId: string): boolean {
    return applyGridAction({ type: "enterSingleMode", videoId });
  },
  exitSingleMode(): boolean {
    return applyGridAction({ type: "exitSingleMode" });
  },
  toggleSingleMode(videoId?: string): boolean {
    return applyGridAction({ type: "toggleSingleMode", videoId: videoId ?? null });
  },
  showBig(videoId: string): boolean {
    return applyGridAction({ type: "showBig", videoId });
  },
  setStripMode(mode: "off" | "swap" | "fixed"): boolean {
    return applyGridAction({ type: "setStripMode", mode });
  },
  setStripSide(side: "auto" | "right" | "left" | "bottom" | "top"): boolean {
    return applyGridAction({ type: "setStripSide", side });
  },
  removeVideo(videoId: string): boolean {
    return applyGridAction({ type: "removeVideo", videoId });
  },
  /** What an internal tile drop does: insert at the target or replace it
   * (`playlist/drop_action_internal`). */
  setDropAction(action: "insert" | "replace"): boolean {
    return applyGridAction({
      type: "setSettings",
      settingsJson: JSON.stringify({ dropActionInternal: action }),
    });
  },
};
