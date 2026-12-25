// The grid layout engine's wire types (P1.4, issue #10): exactly what
// `player-core`'s `GridEngine.snapshot()` / `apply()` JSON holds.
//
// The Rust side (`ext/player-core/src/layout/state.rs`) owns the state and the
// geometry; this file only names the fields, camelCased by serde. Every field
// here is a thing TSX actually reads: nothing is invented, and anything the
// UI needs that is not here would be a Rust change.

/** A rectangle inside the grid's container, in points. */
export interface PixelRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** One cell the grid draws. */
export interface GridCellView {
  /** A stable id for the slot: the video's id, `slot-<row>-<col>` for an
   * empty preallocated place, or `held-<video>` for a Fixed Strip's held
   * place. Safe as a `testID` and as `Each`'s key. */
  slotKey: string;
  /** The video in it, `null` for an empty place. */
  videoId: string | null;
  row: number;
  col: number;
  rowspan: number;
  colspan: number;
  /** The box as `[left, top, right, bottom]` fractions of the container. */
  box: [number, number, number, number];
  /** The rectangle in the container, in points. */
  rect: PixelRect;
  /** Stacking: a Single Mode big video draws over the strip. */
  zIndex: number;
  /** Whether it is an empty place waiting for a video. */
  isPlaceholder: boolean;
  /** Whether it is one of the Single Mode strip's cells. */
  isInStrip: boolean;
  /** Whether it is the video shown big in Single Mode. */
  isMain: boolean;
}

/** A divider to hit-test and drag. */
export interface GridDividerView {
  /** Whether it is between columns (else between rows). */
  isColumn: boolean;
  /** Its zero-based internal index: its position is `edges[index + 1]`. */
  index: number;
  /** The row (column) whose own line it is, if any. */
  own: number | null;
  /** Where the line is, in points from the container's left (top). */
  positionPx: number;
  /** Where the line starts across its cells, in points. */
  spanStartPx: number;
  /** Where it ends across its cells, in points. */
  spanEndPx: number;
  /** The hit target (at least 8 pt thick, centered on the line). */
  hitRect: PixelRect;
  /** How near the pointer takes the line, in points. */
  reachPx: number;
  /** A stable id and accessibility label (`col-divider-0`). */
  label: string;
}

/** A message the layout needs shown. */
export interface GridNotice {
  code: string;
  message: string;
}

/** Single Mode's state. */
export interface GridSingleModeView {
  active: boolean;
  videoId: string | null;
  stripMode: "off" | "swap" | "fixed";
  stripSide: "auto" | "right" | "left" | "bottom" | "top";
  stripSideEffective: "right" | "left" | "bottom" | "top";
  share: number | null;
  isStrip: boolean;
}

/** The whole grid as the Rust engine answers it. */
export interface GridSnapshot {
  /** The mode string the playlist has (a `free`/`mosaic` file keeps it). */
  mode: string;
  /** The mode actually laid out. */
  resolvedMode: string;
  isFit: boolean;
  isLinked: boolean;
  isMatchShapes: boolean;
  preallocate: boolean;
  showGridLines: boolean;
  gridLineSnap: boolean;
  /** What an internal tile drop does (`insert` or `replace`). */
  dropAction: "insert" | "replace";
  rows: number;
  cols: number;
  size: number;
  lineSize: number;
  isColumns: boolean;
  lines: number[];
  displayedCols: number;
  displayedRows: number;
  width: number;
  height: number;
  cells: GridCellView[];
  dividers: GridDividerView[];
  notices: GridNotice[];
  singleMode: GridSingleModeView;
  order: string[];
  detached: string[];
  dropIndicator: string;
}

/** What `GridEngine.apply` answers. */
export interface GridApplyResult {
  changed?: boolean;
  snapshot?: GridSnapshot;
  error?: string;
}

/** One action the UI can ask the layout to do (the Rust `LayoutAction`
 * enum's tagged JSON). */
export type GridAction =
  | { type: "setMode"; mode: string }
  | { type: "setFixedRowsCols"; rows: number; cols: number }
  | { type: "increaseGridSize" }
  | { type: "decreaseGridSize" }
  | { type: "setFit"; isFit: boolean }
  | { type: "toggleFit" }
  | { type: "setLinked"; isLinked: boolean }
  | { type: "resetWeights" }
  | { type: "setColWeights"; weights: number[] }
  | { type: "setRowWeights"; weights: number[] }
  | { type: "setLineWeights"; line: number; weights: number[] }
  | { type: "togglePreallocate" }
  | { type: "startDividerDrag"; isColumn: boolean; index: number; own?: number | null }
  | { type: "moveDivider"; positionPx: number; isSnapping: boolean }
  | { type: "endDividerDrag" }
  | { type: "cancelDividerDrag" }
  | { type: "startStripDrag" }
  | { type: "moveStripDivider"; positionPx: number; isSnapping: boolean }
  | { type: "endStripDrag" }
  | { type: "cancelStripDrag" }
  | {
      type: "dropTile";
      srcId: string;
      dstId?: string | null;
      row?: number | null;
      col?: number | null;
      zone?: string | null;
      isReplace?: boolean | null;
    }
  | {
      type: "dropFiles";
      videoIds: string[];
      dstId?: string | null;
      row?: number | null;
      col?: number | null;
      zone?: string | null;
    }
  | { type: "removeVideo"; videoId: string }
  | { type: "enterSingleMode"; videoId: string }
  | { type: "exitSingleMode" }
  | { type: "toggleSingleMode"; videoId?: string | null }
  | { type: "showBig"; videoId: string }
  | { type: "setStripMode"; mode: string }
  | { type: "setStripSide"; side: string }
  | { type: "setStripShare"; share: number | null }
  | { type: "setContainerSize"; width: number; height: number }
  | { type: "setShape"; videoId: string; ratio?: number | null }
  | { type: "setVideos"; videoIds: string[] }
  | { type: "setSettings"; settingsJson: string };

/** The upstream settings defaults `GridEngine.defaults()` reports
 * (`gridplayer/settings.py:151-170, 231, 243-247`). */
export interface GridDefaults {
  gridMode: string;
  gridFit: boolean;
  gridMatchShapes: boolean;
  gridLink: boolean;
  gridSize: number;
  gridRows: number;
  gridCols: number;
  gridPreallocate: boolean;
  gridLineSnap: boolean;
  showGridLines: boolean;
  dropActionInternal: "insert" | "replace";
  singleModeStrip: "off" | "swap" | "fixed";
  singleModeStripSide: "auto" | "right" | "left" | "bottom" | "top";
  singleModeCrop: number;
}
