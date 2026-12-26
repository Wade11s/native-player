// The six grid modes, their upstream labels, and the Grid Mode menu items
// (P3.1, issue #25).
//
// The order and the labels are upstream's own: `gridplayer/params/
// settings_fields/choices.py` `grid_modes()` (context `"Grid Mode"`) in the
// dict's order, which is the order the menu shows them in.
//
// Issue #25's acceptance criterion: all six are selectable in the Grid Mode
// menu and every one renders with **no fallback notice**. `ModeLayout` from
// `player-core`'s `FreeTilesEngine.modesLayout` answers a real layout for each
// (`auto_rows`/`auto_cols`/`auto_shapes`/`fixed` through P1.4's modules,
// `free`/`mosaic` through this feature's engine), so `isFallback` is never set.

import type { MenuItem } from "nsh/desktop";

/** The six grid modes, as the `.gpls` file names them. */
export type GridMode =
  | "auto_rows"
  | "auto_cols"
  | "auto_shapes"
  | "fixed"
  | "free"
  | "mosaic";

/** Every grid mode, in upstream's declaration order. */
export const GRID_MODES: readonly GridMode[] = [
  "auto_rows",
  "auto_cols",
  "auto_shapes",
  "fixed",
  "free",
  "mosaic",
] as const;

/** What each mode is called (upstream `grid_modes()`, context `Grid Mode`). */
export const GRID_MODE_LABELS: Record<GridMode, string> = {
  auto_rows: "Auto (Rows First)",
  auto_cols: "Auto (Columns First)",
  auto_shapes: "Auto (Fit Shapes)",
  fixed: "Fixed Grid",
  free: "Free Tiles",
  mosaic: "Mosaic",
};

/** The label of a mode. */
export function gridModeLabel(mode: GridMode): string {
  return GRID_MODE_LABELS[mode];
}

/**
 * Whether a value is one of the six modes: the guard a `Select` payload goes
 * through, so an unknown string can never be cast into `GridMode` and reach
 * the engine.
 */
export function isGridMode(value: unknown): value is GridMode {
  return typeof value === "string" && (GRID_MODES as readonly string[]).includes(value);
}

/** What the Snap To list is called (upstream `tile_snaps()`). */
export const TILE_SNAP_LABELS = {
  tile_edges: "Tile edges",
  tile_middles: "Tile middles",
  window_edges: "Window edges",
  window_middle: "Window middle",
  old_place: "Old place",
  video_shape: "Video shape",
  equal_gaps: "Equal gaps",
} as const;

/** What the Tile Overlap list is called (upstream `tile_overlap()`). */
export const TILE_OVERLAP_LABELS = {
  off: "Off",
  on: "On",
  push: "Push Aside",
} as const;

/** Every tile snap, in upstream's order. */
export const TILE_SNAPS = [
  "tile_edges",
  "tile_middles",
  "window_edges",
  "window_middle",
  "old_place",
  "video_shape",
  "equal_gaps",
] as const;

/** A tile snap setting. */
export type TileSnap = (typeof TILE_SNAPS)[number];

/** How a moved tile may overlap the others. */
export type TileOverlap = keyof typeof TILE_OVERLAP_LABELS;

/** Whether a mode lays its cells out as Free Tiles does (tiles of their own
 * on a page, not a flow of cells). */
export function isTiledMode(mode: GridMode): boolean {
  return mode === "free" || mode === "mosaic";
}

/**
 * The Grid Mode menu's items: the six modes, each a checkable choice with the
 * mode's own label, the active one ticked.
 *
 * The shell merges these into its Grid Mode submenu (see the ADR's
 * integration snippet); nothing here touches the application menu itself, so a
 * test can assert the items and press one without a global menu to clean up.
 */
export function buildGridModeMenuItems(
  active: GridMode,
  onSelect: (mode: GridMode) => void,
): MenuItem[] {
  return GRID_MODES.map((mode) => ({
    label: GRID_MODE_LABELS[mode],
    checked: mode === active,
    onSelect: () => onSelect(mode),
  }));
}

/** The six modes as `nsh/base` `Select` items, for `<GridModeSelect>`. */
export function gridModeItems(): { value: GridMode; title: string }[] {
  return GRID_MODES.map((mode) => ({ value: mode, title: GRID_MODE_LABELS[mode] }));
}
