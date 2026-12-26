// The Free Tiles / Mosaic / Fit Shapes controller (P3.1, issue #25).
//
// One reactive store over a `FreeTilesPort`: the layout's snapshot as a
// signal, the mode, the selected tile, the drag under way, and the toolbar's
// actions. The geometry itself is never computed here — Rust computes it (the
// port), this keeps the last answer and forwards intent. A test injects the
// in-memory port, so the same controller runs with no native module.
//
// The rules this file owns:
//
// - **a drag is a session**, from `beginDrag` to `endDrag`/`cancelDrag`, and
//   every `updateDrag` carries the pointer's absolute position: the rect always
//   comes from the press snapshot, so a pointer that goes out and comes back
//   lands exactly where it started (no accumulated drift);
// - **Undo** pops the layout's own snapshot stack, so a move, a resize, a lock
//   or an arrange is one step each;
// - **the mode selector never falls back**: `modesLayout` answers a real layout
//   for all six modes, and the controller records `isFallback` (always false)
//   so a UI that had to fall back could say so;
// - **tile animation** honours the `tile_animate` setting *and* the system's
//   reduced-motion preference, through `shouldAnimateTiles`.
//
// The drag's snap set and overlap are the preview surface's fixed defaults
// (every snap on; overlap `off` in Free Tiles and `on` in Mosaic). The shell
// integration owns the real `playlist/tile_snaps` and `playlist/tile_overlap`
// settings, including `TileOverlap.PUSH` (`is_pushing`) for Free Tiles; see
// ADR 0022's shell-integration checklist before wiring this surface into the
// app window.

import { reduceMotion as nshReduceMotion, signal, type Accessor } from "nsh";

import type { GridMode, TileOverlap, TileSnap } from "./gridModes";
import { GRID_MODES } from "./gridModes";
import type {
  FreeTilesPort,
  FreeTilesSnapshot,
  GridStateJson,
  ModeLayout,
  Rect,
} from "./types";

/** How long a tile takes to slide to its new place, in milliseconds (the
 * `base` motion token; `reduceMotion` makes it instant). */
export const TILE_MOVE_MS = 240;

/** Whether the tiles should animate into place: the setting **and** the
 * system's motion preference. Pure, so every combination is a unit test. */
export function shouldAnimateTiles(tileAnimate: boolean, reduceMotion: boolean): boolean {
  return tileAnimate && !reduceMotion;
}

/** What the controller needs. */
export interface FreeTilesControllerOptions {
  port: FreeTilesPort;
  /** The mode the layout starts in. */
  mode?: GridMode;
  /** The videos on the page, and their picture shapes (width over height). */
  videos?: { id: string; shape?: number }[];
  /** The area, when it is known up front (a test passes it; the surface
   * reports its own size through `setArea`). */
  width?: number;
  height?: number;
  /** `tile_animate` from the settings. */
  tileAnimate?: boolean;
  /** The system's reduced-motion preference; defaults to reading `nsh`'s
   * `reduceMotion` accessor **at call time** (see `animates`), so the
   * preference is honoured as the system changes it, not once at startup. */
  reduceMotion?: () => boolean;
}

/** One layout, and the handles the UI presses. */
export interface FreeTilesController {
  /** The last snapshot. Read it in JSX. */
  view: Accessor<FreeTilesSnapshot | null>;
  /** The mode the layout is in. */
  mode: Accessor<GridMode>;
  /** The tile the user selected, if any. */
  selected: Accessor<string | null>;
  /** Whether the drag under way is animating nothing (a test reads it). */
  isDragging: Accessor<boolean>;
  /** The last mode layout, for the selector's proof of no fallback. */
  modeLayout: Accessor<ModeLayout | null>;
  /** A notice to show, or `null`. */
  notice: Accessor<string | null>;

  /** The layout handle, for a direct bridge call in a test. */
  handle(): string;

  /** Move the page to an area of this size (the surface's `onLayout`). */
  setArea(width: number, height: number): void;
  /** Switch the grid mode. Every one of the six is real. */
  setMode(mode: GridMode): void;
  /** The videos on the page. */
  setVideos(videos: { id: string; shape?: number }[]): void;
  /** Select a tile (a click), or clear the selection. */
  select(id: string | null): void;
  /** Lock or unlock a tile: a locked tile is in front and stays put. */
  setLocked(id: string, isLocked: boolean): void;
  /** Let every tile go. */
  unlockAll(): void;
  /** Arrange the unlocked tiles around the locked ones. */
  arrange(): void;
  /** Undo the last change. */
  undo(): void;
  /** A tile put at a rect (the shell may place one from a saved layout). */
  setRect(id: string, rect: Rect): void;
  /** A Fit Shapes cell, a step bigger (`1`) or smaller (`-1`). An unavailable
   * step changes nothing, exactly as upstream's disabled command does. */
  stepCellSize(id: string, way: 1 | -1): void;
  /** Whether that step is available at all (the button's enabled state). */
  canStepCellSize(id: string, way: 1 | -1): boolean;
  /** The layout's `.gpls` grid state to save. */
  gridState(): GridStateJson;
  /** A drag of a tile's handle, from the pointer's position at the press. */
  beginDrag(id: string, handle: string, x: number, y: number): void;
  /** The pointer is here now (absolute, from the press). */
  updateDrag(x: number, y: number, options?: { isSnapping?: boolean; keepsShape?: boolean }): void;
  /** Let go: the tile stays where the drag has it. */
  endDrag(): void;
  /** Put the drag back where it started. */
  cancelDrag(): void;
  /** The tile a drag would land on a rect (a test asks; nothing is written). */
  dragRect(): Rect | null;

  /** Whether tiles should animate into place (the setting, reduced motion
   * honoured). */
  animates(): boolean;
  /** Forget the layout (the preview's teardown). */
  dispose(): void;
}

/** A controller over one layout. */
export function createFreeTilesController(
  options: FreeTilesControllerOptions,
): FreeTilesController {
  // The system's preference, read every time `animates` is asked. Aliased so
  // the local accessor never shadows — and never reads — itself.
  const readReduceMotion = options.reduceMotion ?? (() => nshReduceMotion());
  const width = options.width ?? 1280;
  const height = options.height ?? 720;
  const ids = (options.videos ?? []).map((video) => video.id);

  const { handle, snapshot } = options.port.create({
    mode: options.mode ?? "free",
    width,
    height,
    ids,
    shapes: shapesOf(options.videos ?? []),
    tileCrop: 0,
    isReordered: false,
  });

  const view = signal<FreeTilesSnapshot | null>(snapshot);
  const mode = signal<GridMode>(snapshot.mode);
  const selected = signal<string | null>(null);
  const isDragging = signal(false);
  const modeLayout = signal<ModeLayout | null>(null);
  const notice = signal<string | null>(null);
  const tileAnimate = options.tileAnimate ?? true;
  let currentDrag: Rect | null = null;
  let disposed = false;

  const publish = (next: FreeTilesSnapshot): void => {
    view.set(next);
    mode.set(next.mode);
    currentDrag = next.drag?.rect ?? null;
    isDragging.set(next.drag !== null);
  };

  const apply = (action: Parameters<FreeTilesPort["apply"]>[1]): void => {
    if (disposed) return;
    try {
      publish(options.port.apply(handle, action));
    } catch (error) {
      notice.set(error instanceof Error ? error.message : String(error));
    }
  };

  return {
    view,
    mode,
    selected,
    isDragging,
    modeLayout,
    notice,

    handle(): string {
      return handle;
    },

    setArea(nextWidth: number, nextHeight: number): void {
      if (nextWidth <= 0 || nextHeight <= 0) return;
      apply({ type: "setArea", width: nextWidth, height: nextHeight });
    },

    setMode(next: GridMode): void {
      if (!GRID_MODES.includes(next)) {
        notice.set(`unknown grid mode ${next}`);
        return;
      }
      const layout = options.port.modesLayout({
        mode: next,
        ids: view()?.zOrder ?? [],
        shapes: {},
        width: view()?.area[0] ?? width,
        height: view()?.area[1] ?? height,
        rows: 3,
        cols: 3,
      });
      modeLayout.set(layout);
      if (layout.isFallback) {
        notice.set(layout.notice ?? `${next} is not available`);
      }
      apply({ type: "setMode", mode: next });
    },

    setVideos(videos: { id: string; shape?: number }[]): void {
      apply({ type: "setVideos", ids: videos.map((video) => video.id), shapes: shapesOf(videos) });
    },

    select(id: string | null): void {
      selected.set(id);
    },

    setLocked(id: string, isLocked: boolean): void {
      apply({ type: "setLocked", id, isLocked });
    },

    unlockAll(): void {
      apply({ type: "unlockAll" });
    },

    arrange(): void {
      apply({ type: "arrange" });
    },

    undo(): void {
      apply({ type: "undo" });
    },

    setRect(id: string, rect: Rect): void {
      apply({ type: "setRect", id, rect });
    },

    stepCellSize(id: string, way: 1 | -1): void {
      apply({ type: "stepCellSize", id, way });
    },

    canStepCellSize(id: string, way: 1 | -1): boolean {
      return options.port.sizeSteppable(handle, id, way);
    },

    gridState(): GridStateJson {
      return options.port.stateJson(handle);
    },

    beginDrag(id: string, handleName: string, x: number, y: number): void {
      // The preview surface's fixed defaults: every snap, and the mode's own
      // overlap. The shell reads `playlist/tile_snaps` and
      // `playlist/tile_overlap` instead (ADR 0022: shell integration).
      const snaps: TileSnap[] = [
        "tile_edges",
        "tile_middles",
        "window_edges",
        "window_middle",
        "old_place",
        "video_shape",
        "equal_gaps",
      ];
      const overlap: TileOverlap = view()?.mode === "mosaic" ? "on" : "off";
      apply({ type: "beginDrag", id, handle: handleName, x, y, snaps, overlap });
      selected.set(id);
      // The press rect is the tile's own: the drag never adds a delta to it.
      currentDrag = view()?.drag?.rect ?? null;
    },

    updateDrag(
      x: number,
      y: number,
      dragOptions?: { isSnapping?: boolean; keepsShape?: boolean },
    ): void {
      apply({
        type: "updateDrag",
        x,
        y,
        isSnapping: dragOptions?.isSnapping ?? true,
        keepsShape: dragOptions?.keepsShape ?? true,
      });
    },

    endDrag(): void {
      apply({ type: "endDrag" });
      currentDrag = null;
    },

    cancelDrag(): void {
      apply({ type: "cancelDrag" });
      currentDrag = null;
    },

    dragRect(): Rect | null {
      return currentDrag;
    },

    animates(): boolean {
      return shouldAnimateTiles(tileAnimate, readReduceMotion());
    },

    dispose(): void {
      if (disposed) return;
      try {
        options.port.apply(handle, { type: "cancelDrag" });
      } catch {
        // Nothing was under way: nothing to cancel.
      }
      options.port.destroy(handle);
      disposed = true;
    },
  };
}

/** The shapes map a port call takes, from the videos. */
function shapesOf(videos: { id: string; shape?: number }[]): Record<string, number> {
  const shapes: Record<string, number> = {};
  for (const video of videos) {
    if (video.shape !== undefined && video.shape > 0) shapes[video.id] = video.shape;
  }
  return shapes;
}
