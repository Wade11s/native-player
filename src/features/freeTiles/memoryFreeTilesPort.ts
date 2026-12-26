// An in-memory `FreeTilesPort` for the pure-headless UI tests (P3.1, issue
// #25).
//
// It is a stand-in, and says so: it models the **rules the UI is tested on** —
// a drag is computed from the pointer's absolute position from the press (so
// there is no accumulated drift), a tile stops at the page's edges, a drag that
// pushes another tile moves it, snapping happens within the real snap reach,
// Undo pops the last layout, and locking keeps a tile in front — while the
// geometry itself is proved by the Rust port against upstream's golden oracle
// (`cargo test --test freetiles_oracle`). Nothing here pretends to be the
// arrangement algorithm: `arrange` lays the tiles out in a square-ish grid.
//
// Using it means no `settings.json`, no window, no native module and no shared
// process state: each test opens the preview and gets a fresh world.

import type { GridMode, TileOverlap, TileSnap } from "./gridModes";
import { GRID_MODES } from "./gridModes";
import type {
  Box,
  CreateLayoutRequest,
  FreeTilesAction,
  FreeTilesPort,
  FreeTilesSnapshot,
  GridStateJson,
  Guide,
  ModeLayout,
  ModesLayoutRequest,
  Rect,
} from "./types";

/** How many steps bigger or smaller a Fit Shapes video may be made each way
 * (upstream `MAX_SIZE_STEPS`). */
export const MAX_SIZE_STEPS = 8;

/** How near an edge must be to snap to it, in page pixels (upstream
 * `SNAP_REACH`). */
export const SNAP_REACH = 8;

/** How small a tile may be dragged, in page pixels (upstream `MIN_CELL`). */
export const MIN_CELL = 48;

interface DragSession {
  id: string;
  handle: [number, number];
  pressX: number;
  pressY: number;
  start: Rect;
  startTiles: [string, Rect][];
}

/** A layout as Undo keeps it: the tiles, the locks, the homes, the sizes. */
interface LayoutSnapshot {
  tiles: [string, Box][];
  locked: string[];
  homes: [string, [Box, number, number]][];
  sizes: Record<string, number>;
}

interface Layout {
  mode: GridMode;
  area: [number, number];
  tiles: [string, Box][];
  locked: string[];
  homes: [string, [Box, number, number]][];
  sizes: Record<string, number>;
  tileCrop: number;
  isReordered: boolean;
  undo: LayoutSnapshot[];
  drag: DragSession | null;
  dragBefore: [string, Box][] | null;
  dragRect: Rect | null;
  pushed: [string, Rect][];
  guides: Guide[];
}

/** A square-ish grid of boxes for these ids. */
function gridBoxes(ids: string[]): [string, Box][] {
  const count = Math.max(ids.length, 1);
  const columns = Math.max(1, Math.ceil(Math.sqrt(count)));
  const rows = Math.max(1, Math.ceil(count / columns));
  return ids.map((id, at) => {
    const column = at % columns;
    const row = Math.floor(at / columns);
    return [
      id,
      [
        column / columns,
        row / rows,
        (column + 1) / columns,
        (row + 1) / rows,
      ] as Box,
    ];
  });
}

function toRects(tiles: [string, Box][], area: [number, number]): [string, Rect][] {
  return tiles.map(([id, box]) => [
    id,
    [box[0] * area[0], box[1] * area[1], box[2] * area[0], box[3] * area[1]] as Rect,
  ]);
}

function asBox(rect: Rect, area: [number, number]): Box {
  return [rect[0] / area[0], rect[1] / area[1], rect[2] / area[0], rect[3] / area[1]];
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(Math.max(value, low), high);
}

/** The guides a rect is in line with, among the others and the page. */
function guidesFor(rect: Rect, others: Rect[], area: [number, number]): Guide[] {
  const guides: Guide[] = [];
  const columns: { position: number; kind: Guide["kind"] }[] = [
    { position: 0, kind: "PAGE_EDGE" },
    { position: area[0], kind: "PAGE_EDGE" },
  ];
  const rows: { position: number; kind: Guide["kind"] }[] = [
    { position: 0, kind: "PAGE_EDGE" },
    { position: area[1], kind: "PAGE_EDGE" },
  ];
  for (const other of others) {
    columns.push({ position: other[0], kind: "TOUCHING" });
    columns.push({ position: other[2], kind: "TOUCHING" });
    rows.push({ position: other[1], kind: "TOUCHING" });
    rows.push({ position: other[3], kind: "TOUCHING" });
  }

  const seen: string[] = [];
  for (const [edge, isColumn] of [
    [rect[0], true] as const,
    [rect[2], true] as const,
    [rect[1], false] as const,
    [rect[3], false] as const,
  ]) {
    const targets = isColumn ? columns : rows;
    for (const target of targets) {
      if (Math.abs(edge - target.position) > 0.5) continue;
      const key = `${isColumn ? "c" : "r"}${target.position}${target.kind}`;
      if (seen.includes(key)) continue;
      seen.push(key);
      guides.push({
        isColumn,
        position: target.position,
        start: isColumn ? Math.min(rect[1], 0) : Math.min(rect[0], 0),
        end: isColumn ? Math.max(rect[3], area[1]) : Math.max(rect[2], area[0]),
        kind: target.kind,
        points: isColumn ? [rect[1], rect[3]] : [rect[0], rect[2]],
      });
    }
  }
  return guides;
}

/** The rect a drag puts the tile at: from the press's snapshot, never from
 * the last move, so going back to a pointer gives the very same rect. */
function draggedRect(session: DragSession, x: number, y: number, area: [number, number]): Rect {
  const dx = x - session.pressX;
  const dy = y - session.pressY;
  let [left, top, right, bottom] = session.start;

  if (session.handle[0] === 0 && session.handle[1] === 0) {
    const width = right - left;
    const height = bottom - top;
    left = clamp(left + dx, 0, area[0] - width);
    top = clamp(top + dy, 0, area[1] - height);
    return [left, top, left + width, top + height];
  }

  if (session.handle[0] < 0) left = Math.min(left + dx, right - MIN_CELL);
  if (session.handle[0] > 0) right = Math.max(right + dx, left + MIN_CELL);
  if (session.handle[1] < 0) top = Math.min(top + dy, bottom - MIN_CELL);
  if (session.handle[1] > 0) bottom = Math.max(bottom + dy, top + MIN_CELL);
  return [
    clamp(left, 0, area[0]),
    clamp(top, 0, area[1]),
    clamp(right, 0, area[0]),
    clamp(bottom, 0, area[1]),
  ];
}

/** The port, in memory. */
export function createMemoryFreeTilesPort(): FreeTilesPort {
  const layouts = new Map<string, Layout>();
  let nextHandle = 1;

  const snapshotOf = (layout: Layout): FreeTilesSnapshot => {
    const rects = toRects(layout.tiles, layout.area);
    return {
      mode: layout.mode,
      area: layout.area,
      boxes: layout.tiles,
      rects,
      zOrder: layout.tiles.map(([id]) => id),
      readOrder: [...layout.tiles]
        .sort((a, b) => a[1][1] - b[1][1] || a[1][0] - b[1][0])
        .map(([id]) => id),
      lockedIds: layout.locked.filter((id) => layout.tiles.some(([tile]) => tile === id)),
      guides: layout.guides,
      pushed: layout.pushed,
      drag:
        layout.drag !== null && layout.dragRect !== null
          ? {
              id: layout.drag.id,
              rect: layout.dragRect,
              handle: layout.drag.handle,
              isMove: layout.drag.handle[0] === 0 && layout.drag.handle[1] === 0,
              fits: false,
            }
          : null,
      undoCount: layout.undo.length,
      displayedSize: [
        Math.max(1, Math.ceil(Math.sqrt(layout.tiles.length))),
        Math.max(1, Math.ceil(Math.sqrt(layout.tiles.length))),
      ],
      gridState: stateOf(layout),
      shapesBoxes: layout.mode === "auto_shapes" ? layout.tiles : [],
      sizes: layout.sizes,
    };
  };

  const stateOf = (layout: Layout): GridStateJson => ({
    mode: layout.mode,
    tile_resize: "fit",
    tile_crop: layout.tileCrop,
    is_reordered: layout.isReordered,
    tiles: layout.tiles.map(([video_id, box]) => ({ video_id, box: [...box] })),
    page_shape: layout.tiles.length === 0 ? undefined : layout.area[0] / layout.area[1],
    page_height: layout.tiles.length === 0 ? undefined : layout.area[1],
    locked_tiles: layout.locked.filter((id) => layout.tiles.some(([tile]) => tile === id)),
    locked_homes: layout.homes.map(([video_id, [box, width, height]]) => ({
      video_id,
      box: [...box],
      page: [width, height],
    })),
    // Upstream writes `sizes=self._flow.sized()` (grid.py:443): the nonzero
    // steps of videos the layout holds, exactly as the Rust engine does.
    sizes: Object.fromEntries(
      Object.entries(layout.sizes).filter(
        ([id, size]) => size !== 0 && layout.tiles.some(([tile]) => tile === id),
      ),
    ),
  });

  /** The layout as Undo remembers it: everything a change may touch. */
  const remember = (layout: Layout): void => {
    layout.undo.push({
      tiles: layout.tiles.map(([id, box]) => [id, [...box] as Box]),
      locked: [...layout.locked],
      homes: layout.homes.map(([id, home]) => [id, [home[0], home[1], home[2]]]),
      sizes: { ...layout.sizes },
    });
    // Upstream `UNDO_LIMIT` is 50 (grid.py:71).
    if (layout.undo.length > 50) layout.undo.shift();
  };

  /** Put a remembered layout back. */
  const restore = (layout: Layout, snapshot: LayoutSnapshot): void => {
    layout.tiles = snapshot.tiles.map(([id, box]) => [id, [...box] as Box]);
    layout.locked = [...snapshot.locked];
    layout.homes = snapshot.homes.map(([id, home]) => [id, [home[0], home[1], home[2]]]);
    layout.sizes = { ...snapshot.sizes };
  };

  /** A drag put back where it started, if one was under way. */
  const cancelDragUnderWay = (layout: Layout): void => {
    if (layout.dragBefore !== null) layout.tiles = layout.dragBefore;
    layout.drag = null;
    layout.dragBefore = null;
    layout.dragRect = null;
    layout.guides = [];
    layout.pushed = [];
  };

  /** Whether a Fit Shapes step would change a video's tile: this port models
   * the availability rule, not the geometry — the real search is the Rust
   * engine's, proved against the golden oracle. */
  const steppable = (layout: Layout, id: string, way: 1 | -1): boolean => {
    if (layout.mode !== "auto_shapes") return false;
    if (!layout.tiles.some(([tile]) => tile === id)) return false;
    const next = (layout.sizes[id] ?? 0) + way;
    return Math.abs(next) <= MAX_SIZE_STEPS;
  };

  const withHandle = (handle: string): Layout => {
    const layout = layouts.get(handle);
    if (layout === undefined) throw new Error(`no such layout handle: ${handle}`);
    return layout;
  };

  const gridModeLayout = (request: ModesLayoutRequest): ModeLayout => {
    // Every mode answers a real set of boxes; none falls back.
    return {
      mode: request.mode,
      boxes: gridBoxes(request.ids),
      isFallback: false,
      notice: null,
    };
  };

  return {
    modesLayout(request: ModesLayoutRequest): ModeLayout {
      return gridModeLayout(request);
    },

    create(request: CreateLayoutRequest): { handle: string; snapshot: FreeTilesSnapshot } {
      const layout: Layout = {
        mode: request.mode,
        area: [request.width, request.height],
        tiles: [],
        locked: [],
        homes: [],
        sizes: {},
        tileCrop: request.tileCrop ?? 0,
        isReordered: request.isReordered ?? false,
        undo: [],
        drag: null,
        dragBefore: null,
        dragRect: null,
        pushed: [],
        guides: [],
      };
      if (request.ids !== undefined) {
        layout.tiles = gridBoxes(request.ids);
      }
      if (request.gridState !== undefined && request.gridState !== null) {
        const state = request.gridState;
        if (state.mode !== undefined) layout.mode = state.mode;
        layout.tiles = (state.tiles ?? []).map((tile) => [
          tile.video_id,
          [tile.box[0], tile.box[1], tile.box[2], tile.box[3]] as Box,
        ]);
        layout.locked = [...(state.locked_tiles ?? [])];
        layout.homes = (state.locked_homes ?? []).map((home) => [
          home.video_id,
          [
            [home.box[0], home.box[1], home.box[2], home.box[3]] as Box,
            home.page[0],
            home.page[1],
          ],
        ]);
        layout.sizes = { ...(state.sizes ?? {}) };
        if (state.page_shape !== undefined && state.page_height !== undefined) {
          layout.area = [state.page_shape * state.page_height, state.page_height];
        }
      }
      const handle = `memory-freetiles-${nextHandle}`;
      nextHandle += 1;
      layouts.set(handle, layout);
      return { handle, snapshot: snapshotOf(layout) };
    },

    snapshot(handle: string): FreeTilesSnapshot {
      return snapshotOf(withHandle(handle));
    },

    apply(handle: string, action: FreeTilesAction): FreeTilesSnapshot {
      const layout = withHandle(handle);
      switch (action.type) {
        case "setVideos": {
          remember(layout);
          layout.tiles = gridBoxes(action.ids);
          layout.locked = layout.locked.filter((id) => action.ids.includes(id));
          break;
        }
        case "setArea": {
          layout.area = [action.width, action.height];
          break;
        }
        case "setMode": {
          // The mode switch cancels a drag under way: its drop must never
          // land on the new mode's page (as the Rust engine does).
          cancelDragUnderWay(layout);
          layout.mode = action.mode;
          break;
        }
        case "setOptions": {
          if (action.tileCrop !== undefined) layout.tileCrop = action.tileCrop;
          if (action.isReordered !== undefined) layout.isReordered = action.isReordered;
          break;
        }
        case "arrange": {
          remember(layout);
          const ids = layout.tiles.map(([id]) => id);
          layout.tiles = gridBoxes(ids);
          break;
        }
        case "setLocked": {
          remember(layout);
          if (action.isLocked) {
            if (!layout.locked.includes(action.id)) layout.locked.push(action.id);
            const entry = layout.tiles.find(([id]) => id === action.id);
            if (entry !== undefined) {
              layout.homes = layout.homes.filter(([id]) => id !== action.id);
              layout.homes.push([action.id, [entry[1], layout.area[0], layout.area[1]]]);
            }
            // Locked tiles come in front.
            layout.tiles = [
              ...layout.tiles.filter(([id]) => !layout.locked.includes(id)),
              ...layout.tiles.filter(([id]) => layout.locked.includes(id)),
            ];
          } else {
            layout.locked = layout.locked.filter((id) => id !== action.id);
            layout.homes = layout.homes.filter(([id]) => id !== action.id);
          }
          break;
        }
        case "unlockAll": {
          remember(layout);
          layout.locked = [];
          layout.homes = [];
          break;
        }
        case "setRect": {
          remember(layout);
          const box = asBox(action.rect, layout.area);
          layout.tiles = layout.tiles.map(([id, existing]) =>
            id === action.id ? [id, box] : [id, existing],
          );
          break;
        }
        case "beginDrag": {
          const rect = toRects(layout.tiles, layout.area).find(([id]) => id === action.id);
          if (rect === undefined) throw new Error(`no tile ${action.id}`);
          layout.dragBefore = layout.tiles.map(([id, box]) => [id, [...box] as Box]);
          layout.drag = {
            id: action.id,
            handle: handleOf(action.handle),
            pressX: action.x,
            pressY: action.y,
            start: rect[1],
            startTiles: toRects(layout.tiles, layout.area),
          };
          layout.dragRect = rect[1];
          layout.guides = [];
          layout.pushed = [];
          break;
        }
        case "updateDrag": {
          const session = layout.drag;
          if (session === null) throw new Error("updateDrag: no drag under way");
          const rect = draggedRect(session, action.x, action.y, layout.area);
          layout.dragRect = rect;
          const others = toRects(layout.tiles, layout.area)
            .filter(([id]) => id !== session.id)
            .map(([, other]) => other);
          layout.guides = guidesFor(rect, others, layout.area);
          break;
        }
        case "endDrag": {
          const session = layout.drag;
          if (session === null) throw new Error("endDrag: no drag under way");
          const before = layout.dragBefore;
          const rect = layout.dragRect ?? session.start;
          const box = asBox(rect, layout.area);
          layout.tiles = layout.tiles.map(([id, existing]) =>
            id === session.id ? [id, box] : [id, existing],
          );
          layout.drag = null;
          layout.dragRect = null;
          layout.guides = [];
          layout.pushed = [];
          // The drag was one change: Undo goes back to the layout it started
          // from.
          if (before !== null) {
            layout.undo.push({
              tiles: before,
              locked: [...layout.locked],
              homes: layout.homes.map(([id, home]) => [id, [home[0], home[1], home[2]]]),
              sizes: { ...layout.sizes },
            });
          }
          layout.dragBefore = null;
          break;
        }
        case "cancelDrag": {
          cancelDragUnderWay(layout);
          break;
        }
        case "undo": {
          const before = layout.undo.pop();
          if (before === undefined) throw new Error("undo: nothing to undo");
          restore(layout, before);
          break;
        }
        case "stepCellSize": {
          if (!steppable(layout, action.id, action.way)) break;
          remember(layout);
          const size = (layout.sizes[action.id] ?? 0) + action.way;
          if (size === 0) delete layout.sizes[action.id];
          else layout.sizes[action.id] = size;
          break;
        }
        case "loadGridState": {
          const state = action.state;
          if (state.mode !== undefined) layout.mode = state.mode;
          layout.tiles = (state.tiles ?? []).map((tile) => [
            tile.video_id,
            [tile.box[0], tile.box[1], tile.box[2], tile.box[3]] as Box,
          ]);
          layout.locked = [...(state.locked_tiles ?? [])];
          layout.sizes = { ...(state.sizes ?? {}) };
          break;
        }
      }
      return snapshotOf(layout);
    },

    stateJson(handle: string): GridStateJson {
      return stateOf(withHandle(handle));
    },

    sizeSteppable(handle: string, id: string, way: 1 | -1): boolean {
      return steppable(withHandle(handle), id, way);
    },

    destroy(handle: string): boolean {
      return layouts.delete(handle);
    },

    activeDragCount(): number {
      let count = 0;
      for (const layout of layouts.values()) {
        if (layout.drag !== null) count += 1;
      }
      return count;
    },
  };
}

/** The handle a name names. */
function handleOf(name: string): [number, number] {
  switch (name) {
    case "TL":
      return [-1, -1];
    case "TOP":
      return [0, -1];
    case "TR":
      return [1, -1];
    case "LEFT":
      return [-1, 0];
    case "RIGHT":
      return [1, 0];
    case "BL":
      return [-1, 1];
    case "BOTTOM":
      return [0, 1];
    case "BR":
      return [1, 1];
    default:
      return [0, 0];
  }
}

/** Every mode the memory port answers a layout for (a test asserts all six). */
export function memoryPortModes(): GridMode[] {
  return GRID_MODES.map((mode) => mode);
}

/** The overlap a memory-port drag behaves as: it never pushes. */
export function memoryPortOverlap(): TileOverlap {
  return "off";
}

/** The snaps a memory-port drag honours. */
export const MEMORY_PORT_SNAPS: TileSnap[] = ["tile_edges", "window_edges"];
