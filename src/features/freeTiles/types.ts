// The shapes `player-core`'s `FreeTilesEngine` answers with (P3.1, issue #25),
// and the port through which the feature talks to it.
//
// Every call answers a JSON envelope `{ ok: true, value }` or
// `{ ok: false, error }`; the port unwraps it and throws the error, so a
// refusal (an unknown id, a drag with nothing under way) reaches the UI as an
// exception it can show rather than a silent no-op. No call ever hands JS a
// NaN: the engine checks its geometry is finite before writing it.

import type { GridMode, TileOverlap, TileSnap } from "./gridModes";

/** A rectangle in page pixels: `[left, top, right, bottom]`. */
export type Rect = [number, number, number, number];

/** A tile's box as shares of the page: `[left, top, right, bottom]`. */
export type Box = [number, number, number, number];

/** One guide line a moved tile is in line with. */
export interface Guide {
  isColumn: boolean;
  position: number;
  start: number;
  end: number;
  kind:
    | "TOUCHING"
    | "EDGES"
    | "MIDDLES"
    | "PAGE_EDGE"
    | "PAGE_MIDDLE"
    | "CENTERED"
    | "START";
  points: number[];
}

/** The drag under way, as the engine has it. */
export interface DragView {
  id: string;
  rect: Rect;
  handle: [number, number];
  isMove: boolean;
  fits: boolean;
}

/** The `grid_state` object the engine hands back for a `.gpls` file. */
export interface GridStateJson {
  mode?: GridMode;
  tile_resize?: "fit" | "keep";
  tile_crop?: number;
  is_reordered?: boolean;
  tiles?: { video_id: string; box: number[] }[];
  page_shape?: number;
  page_height?: number;
  locked_tiles?: string[];
  locked_homes?: { video_id: string; box: number[]; page: number[] }[];
  sizes?: Record<string, number>;
}

/** Everything the surface draws, from one engine call. */
export interface FreeTilesSnapshot {
  mode: GridMode;
  area: [number, number];
  boxes: [string, Box][];
  rects: [string, Rect][];
  zOrder: string[];
  readOrder: string[];
  lockedIds: string[];
  guides: Guide[];
  pushed: [string, Rect][];
  drag: DragView | null;
  undoCount: number;
  displayedSize: [number, number];
  gridState: GridStateJson;
  shapesBoxes: [string, Box][];
  sizes: Record<string, number>;
}

/** What one of the six modes computes. */
export interface ModeLayout {
  mode: GridMode;
  boxes: [string, Box][];
  isFallback: boolean;
  notice: string | null;
}

/** What a mode layout is asked for. */
export interface ModesLayoutRequest {
  mode: GridMode;
  ids: string[];
  shapes: Record<string, number>;
  width: number;
  height: number;
  rows: number;
  cols: number;
}

/** What a layout is created with. */
export interface CreateLayoutRequest {
  mode: GridMode;
  width: number;
  height: number;
  ids?: string[];
  shapes?: Record<string, number>;
  tileCrop?: number;
  isReordered?: boolean;
  gridState?: GridStateJson | null;
}

/** An action a layout understands. */
export type FreeTilesAction =
  | { type: "setVideos"; ids: string[]; shapes: Record<string, number> }
  | { type: "setArea"; width: number; height: number }
  | { type: "setMode"; mode: GridMode }
  | {
      type: "setOptions";
      tileCrop?: number;
      isReordered?: boolean;
      shapes?: Record<string, number>;
    }
  | { type: "arrange" }
  | { type: "setLocked"; id: string; isLocked: boolean }
  | { type: "unlockAll" }
  | { type: "setRect"; id: string; rect: Rect }
  | {
      type: "beginDrag";
      id: string;
      handle: string;
      x: number;
      y: number;
      snaps?: TileSnap[];
      overlap?: TileOverlap;
    }
  | { type: "updateDrag"; x: number; y: number; isSnapping?: boolean; keepsShape?: boolean }
  | { type: "endDrag" }
  | { type: "cancelDrag" }
  | { type: "undo" }
  | { type: "stepCellSize"; id: string; way: 1 | -1 }
  | { type: "loadGridState"; state: GridStateJson };

/** The engine, as the feature sees it. One implementation talks to Rust, one
 * keeps everything in memory for the UI tests. */
export interface FreeTilesPort {
  /** The layout of one of the six modes, for the mode selector. */
  modesLayout(request: ModesLayoutRequest): ModeLayout;
  /** A layout, with its first snapshot. */
  create(request: CreateLayoutRequest): { handle: string; snapshot: FreeTilesSnapshot };
  snapshot(handle: string): FreeTilesSnapshot;
  apply(handle: string, action: FreeTilesAction): FreeTilesSnapshot;
  /** The `.gpls` grid state to save. */
  stateJson(handle: string): GridStateJson;
  /** Whether a Fit Shapes step would change a video's tile: a query that
   * changes nothing (upstream `is_grid_cell_steppable`), for a step button's
   * enabled state. */
  sizeSteppable(handle: string, id: string, way: 1 | -1): boolean;
  destroy(handle: string): boolean;
  /** How many drag sessions are open, across every layout (the leak test). */
  activeDragCount(): number;
}
