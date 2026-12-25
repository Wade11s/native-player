// The tile drag-and-drop rules (P1.4, issue #10), pure and testable.
//
// **What the shipped UI uses** (`GridSurface.tsx`): `hoverFor` (which zone the
// pointer is on and what the drop would do), `commitOf` (the action JSON's
// content), `resolvedReplace` (the insert/replace decision from the playlist
// setting), `indicatorFor` (the overlay's mark), and `idleDragState` (the
// overlay's resting state). The zones come from `zoneAt`, a documented port of
// upstream's `utils/drop_zone.py` rule:
//
// - a Fixed grid splits the target into a middle (a quarter in from every
//   edge) and four bands, the nearest edge winning;
// - every Auto mode splits one axis into thirds, before / on / after;
//   Rows First across the width, Columns First down the height;
// - a target with no size, or a point outside it, is `"none"` — exactly what
//   Rust's `zone_at` answers.
//
// `GridLayout.test.tsx` compares `zoneAt` to the Rust `GridEngine.zoneAt` for a
// table of points (including degenerate sizes) so the two cannot drift.
//
// **`press`/`move`/`release`/`cancel` are a reference state machine, not the
// shipped gesture.** They port upstream GridPlayer's own pointer rule
// (`drag_n_drop.py:188-203`): a left press is a candidate, and the drag starts
// once the pointer has moved `QApplication.startDragDistance()` — Qt's default
// 10 points, Manhattan. The app cannot run that rule: NSH 0.10.1 delivers no
// `onMouseMove` while a mouse button is held, so the shipped gesture is NSH's
// own platform drag, which starts at **4 points** (recorded in ADR 0007). The
// reference machine is kept because it documents upstream's threshold and the
// reducer's contract (press → dragging → commit/cancel), and it is tested for
// parity with that rule; the UI never calls it.
//
// Shift (`gridplayer/utils/drag_n_drop.py:24-33`: with Insert the default,
// Shift replaces; with Replace the default, Shift inserts — the upstream
// `gesture:drop_switch` at `params/gestures.py:44`) is likewise the reference
// machine's modifier; NSH drag events carry no modifiers, so the shipped path
// takes the playlist's `drop_action_internal` and `resolvedReplace` is called
// without Shift held.
//
// Nothing here reads a signal or touches the host: the functions take points,
// a hit-test result, keys and options in, and return state and the action to
// commit out.

/** Qt's default `startDragDistance`, in points (the drag start threshold). */
export const DRAG_START_DISTANCE = 10;

/** The five drop zones, as the Rust action JSON spells them. */
export type DropZoneName = "before" | "center" | "after" | "above" | "below";

/** Modifier keys, as NSH's `Modifiers` reports them (the one this module
 * reads is `shift`, the upstream default drop switch). */
export interface DropModifiers {
  control: boolean;
  alt: boolean;
  shift: boolean;
  platform: boolean;
  altGraph: boolean;
}

/** A point in the grid's container. */
export interface GridPoint {
  x: number;
  y: number;
}

/** A cell a pointer is over, with where it is in the cell's rectangle. */
export interface DragHit {
  /** The cell's stable slot key. */
  slotKey: string;
  /** The video in it, `null` for an empty preallocated place. */
  videoId: string | null;
  /** The cell's row and column in the layout. */
  row: number;
  col: number;
  /** The pointer inside the cell, in points from its top left. */
  local: GridPoint;
  /** The cell's rectangle in the container, in points. */
  rect: { x: number; y: number; w: number; h: number };
  /** The cell's size in points (the rectangle's). */
  width: number;
  height: number;
}

/** What the drag would do if dropped where it is. */
export interface DropHover {
  /** The target's stable slot key. */
  slotKey: string;
  /** The video in it, `null` for an empty place. */
  videoId: string | null;
  row: number;
  col: number;
  /** Which part of the target the pointer is on. */
  zone: DropZoneName;
  /** Whether it replaces the target (else the videos swap or insert). */
  isReplace: boolean;
  /** What the overlay draws (upstream `DropIndicator` names). */
  indicator: string;
  /** The target's outline, drawn by the overlay. */
  preview: { x: number; y: number; w: number; h: number } | null;
}

/** The committed drop: the action the Rust reducer applies. */
export interface DropCommit {
  srcId: string;
  dstId: string | null;
  row: number | null;
  col: number | null;
  zone: DropZoneName;
  isReplace: boolean;
}

/** Where the drag is. */
export type DragPhase = "idle" | "pressed" | "dragging";

/** The controller's whole state: plain data, so a test can read it. */
export interface DragState {
  phase: DragPhase;
  /** The pressed video, empty when idle. */
  srcId: string;
  /** The pressed cell's slot key, empty when idle. */
  srcSlotKey: string;
  /** Where the press was. */
  start: GridPoint;
  /** The pointer now. */
  point: GridPoint;
  /** What the drop would do now, while dragging. */
  hover: DropHover | null;
  /** Whether the press came from the cell's drag handle (informational: a
   * press anywhere on a cell is a candidate, as upstream's is). */
  fromHandle: boolean;
}

/** A press the controller might turn into a drag. */
export interface PressInput {
  point: GridPoint;
  slotKey: string;
  videoId: string;
  /** `true` when the press landed on the cell's drag handle. */
  fromHandle: boolean;
}

/** Everything the controller needs to say what a drop would do. */
export interface DragOptions {
  /** The grid mode the zones are read by (`auto_rows`, `auto_cols`,
   * `auto_shapes`, `fixed`, `free`, `mosaic`). */
  gridMode: string;
  /** The playlist's internal drop action (`insert` or `replace`). */
  dropAction: "insert" | "replace";
  /** Whether Single Mode is on: no tile drags there. */
  isSingleMode: boolean;
}

/** A fresh, idle controller. */
export function idleDragState(): DragState {
  return {
    phase: "idle",
    srcId: "",
    srcSlotKey: "",
    start: { x: 0, y: 0 },
    point: { x: 0, y: 0 },
    hover: null,
    fromHandle: false,
  };
}

/** Take a press as a drag candidate (no drag yet: the threshold decides). */
export function press(
  state: DragState,
  input: PressInput,
  options: DragOptions,
): DragState {
  if (options.isSingleMode) return idleDragState();
  return {
    phase: "pressed",
    srcId: input.videoId,
    srcSlotKey: input.slotKey,
    start: { x: input.point.x, y: input.point.y },
    point: { x: input.point.x, y: input.point.y },
    hover: null,
    fromHandle: input.fromHandle,
  };
}

/** Move the pointer: starts the drag past the threshold, then tracks the
 * target under it. */
export function move(
  state: DragState,
  point: GridPoint,
  hit: DragHit | null,
  options: DragOptions,
  modifiers: DropModifiers,
): DragState {
  if (state.phase === "idle") return state;

  let phase = state.phase;
  if (phase === "pressed") {
    const distance =
      Math.abs(point.x - state.start.x) + Math.abs(point.y - state.start.y);
    if (distance >= DRAG_START_DISTANCE) {
      phase = "dragging";
    } else {
      return { ...state, point: { x: point.x, y: point.y } };
    }
  }

  return {
    ...state,
    phase,
    point: { x: point.x, y: point.y },
    hover: hit === null ? null : hoverFor(hit, state.srcId, options, modifiers),
  };
}

/** The drop a hover commits, for a dragged video. */
export function commitOf(
  srcId: string,
  hover: DropHover,
  modifiers: DropModifiers,
  options: DragOptions,
): DropCommit {
  return {
    srcId,
    dstId: hover.videoId,
    // An empty preallocated place takes the drop at its exact position.
    row: hover.videoId === null ? hover.row : null,
    col: hover.videoId === null ? hover.col : null,
    zone: hover.zone,
    isReplace: resolvedReplace(hover.zone, modifiers, options.dropAction),
  };
}

/** Let go: the drop to commit, if a drag was under way. */
export function release(
  state: DragState,
  modifiers: DropModifiers,
  options: DragOptions,
): { state: DragState; commit: DropCommit | null } {
  if (state.phase !== "dragging" || state.hover === null) {
    return { state: idleDragState(), commit: null };
  }
  return {
    state: idleDragState(),
    commit: commitOf(state.srcId, state.hover, modifiers, options),
  };
}

/** Cancel a drag (Escape): nothing is committed and the layout is untouched. */
export function cancel(): DragState {
  return idleDragState();
}

/** What a drop on `hit` would do (upstream `zone_at` + `drop_is_replace`), or
 * `null` when the target cannot take it (no size, or the point outside it:
 * `zoneAt`'s `"none"`), which the overlay draws as no hover and a release
 * commits as nothing. */
export function hoverFor(
  hit: DragHit,
  srcId: string,
  options: DragOptions,
  modifiers: DropModifiers,
): DropHover | null {
  const zone = zoneAt(
    hit.local.x,
    hit.local.y,
    hit.width,
    hit.height,
    options.gridMode,
  );
  if (zone === "none") return null;
  const isReplace = resolvedReplace(zone, modifiers, options.dropAction);
  return {
    slotKey: hit.slotKey,
    videoId: hit.videoId,
    row: hit.row,
    col: hit.col,
    zone,
    isReplace,
    indicator: indicatorFor(zone, hit.videoId !== null, options.gridMode, isReplace, srcId === hit.videoId),
    preview: { x: hit.rect.x, y: hit.rect.y, w: hit.rect.w, h: hit.rect.h },
  };
}

/** Whether a drop replaces, with Shift (the upstream default switch key)
 * switching the playlist's own action. Upstream:
 * `drop_is_replace(qt_modifiers, action, modifier)`. */
export function resolvedReplace(
  _zone: DropZoneName,
  modifiers: DropModifiers,
  dropAction: "insert" | "replace",
): boolean {
  const held = modifiers.shift;
  if (dropAction === "replace") return !held;
  return held;
}

/** The drop zone of a point inside a block, ported from upstream
 * `utils/drop_zone.py` — and from our Rust `zone_at`, which adds the
 * degenerate cases: a block with no size, or a point outside it, is `"none"`
 * (a target that cannot take a drop), exactly as `GridEngine.zoneAt` reports
 * it. Both bounds are inclusive, as Rust's `0.0..=width` is. */
export function zoneAt(
  x: number,
  y: number,
  width: number,
  height: number,
  gridMode: string,
): DropZoneName | "none" {
  if (
    !Number.isFinite(x) ||
    !Number.isFinite(y) ||
    !Number.isFinite(width) ||
    !Number.isFinite(height)
  ) {
    return "none";
  }
  if (width <= 0 || height <= 0) return "none";
  if (x < 0 || x > width || y < 0 || y > height) return "none";
  if (gridMode === "fixed") {
    return zoneAtFixed(x, y, width, height);
  }
  if (gridMode === "free") return "center";

  const t = gridMode === "auto_cols" ? y / height : x / width;
  if (t < 1 / 3) return "before";
  if (t > 2 / 3) return "after";
  return "center";
}

function zoneAtFixed(x: number, y: number, width: number, height: number): DropZoneName {
  const nx = x / width;
  const ny = y / height;
  const inner = 0.25;
  if (nx >= inner && nx <= 1 - inner && ny >= inner && ny <= 1 - inner) {
    return "center";
  }
  const distances: [number, DropZoneName][] = [
    [inner - nx, "before"],
    [nx - (1 - inner), "after"],
    [inner - ny, "above"],
    [ny - (1 - inner), "below"],
  ];
  let best = distances[0];
  for (const candidate of distances.slice(1)) {
    if (candidate[0] > best[0]) best = candidate;
  }
  return best[1];
}

/** Which indicator the overlay draws (upstream `indicator_for`). */
export function indicatorFor(
  zone: DropZoneName,
  hasVideo: boolean,
  gridMode: string,
  isReplace: boolean,
  isSameVideo: boolean,
): string {
  if (isReplace) return "replace";
  if (isSameVideo) return "none";
  if (zone === "center") return hasVideo ? "swap" : "dot";
  if (zone === "above") return "arrow_up";
  if (zone === "below") return "arrow_down";
  if (zone === "before") {
    return gridMode === "auto_cols" ? "arrow_up" : "arrow_left";
  }
  return gridMode === "auto_cols" ? "arrow_down" : "arrow_right";
}
