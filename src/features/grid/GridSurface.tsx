// The grid surface (P1.4, issue #10): cells at the rectangles Rust computes,
// the dividers between them, tile drag-and-drop and Single Mode.
//
// Layout never happens here. Every rectangle, divider position, weight and
// drop result comes from `player-core`'s `GridEngine` (the oracle-tested port
// of upstream GridPlayer's layout modules); this file only draws the snapshot
// and forwards pointer intent to it. `src/features/grid/dragController.ts`
// holds the pure rules: when a press is a drag, what a drop would do, and the
// zones.
//
// **The drag gesture is NSH's own** (`dragValue` on the source, `onDragOver` /
// `onDrop` on the destination; SPEC §9.3 asks for exactly that, and NSH core
// handles Escape). NSH 0.10.1 delivers no `onMouseMove` while a mouse button
// is held (verified with a probe: the surface hears nothing between a press
// and its release), so a hand-written pointer state machine cannot see a
// drag at all; the platform's drag is the only path, and its threshold is 4
// points where upstream's is 10 (`drag_n_drop.py:197-203`) — recorded in
// `docs/decisions/0007-grid-layout-and-drag.md`. A press that never moves is
// still a click, so double-click Single Mode works.
//
// Two rules shape the drawing:
//
// 1. **Cells are drawn in the snapshot's stable order**, which Rust sorts by
//    slot (never by layout position), and each cell's place is only its
//    `style`'s `left`/`top`. A layout swap therefore moves the same views
//    instead of remaking them, so a `gpuView`'s renderer (and its IOSurface)
//    survives the swap — proven by `GridGpuView.test.tsx`.
// 2. **The divider is a drag source too**: dragging its 8 pt hit target moves
//    the line live, snapping when the layout's `grid_line_snap` says so, and
//    Escape restores the weights it had (the drag's `onDragLeave`).
//
// Accessibility: a divider is a focusable, labelled adjuster (`col-divider-0`)
// that also moves with the arrow keys by 8 pt, so the layout is usable without
// a pointer at all.

import {
  signal,
  Text,
  token,
  View,
  type JSX,
  type KeyEvent,
  type PressEvent,
  type ViewStyle,
} from "nsh";
import {
  commitOf,
  hoverFor,
  idleDragState,
  type DragHit,
  type DragOptions,
  type DragState,
  type DropHover,
} from "./dragController";
import {
  applyGridAction,
  gridActions,
  gridDefaults,
  gridView,
  setGridContainer,
} from "./gridStore";
import type { GridCellView, GridDividerView } from "./types";

/** How far an arrow key moves a focused divider, in points. */
export const DIVIDER_KEY_STEP = 8;

/** What a tile drag carries (NSH's `dragValue`), and what a divider drag
 * carries. One shape, so `canDrop` is one check. */
export type GridDragValue =
  | { kind: "tile"; videoId: string; slotKey: string }
  | {
      kind: "divider";
      label: string;
      isColumn: boolean;
      index: number;
      own: number | null;
      isStrip: boolean;
    };

/** What `GridSurface` takes. */
export interface GridSurfaceProps {
  /** What to draw inside a cell that has a video: the production app passes
   * a `gpuView` bound to the session; tests pass a labelled placeholder. It
   * is called in the cell's binding, so the element it returns keeps its
   * place when only the cell's rectangle moves. */
  renderCell?: (cell: GridCellView) => JSX.Element;
  /** A stable id for the surface (tests use `id:grid-surface`). */
  testID?: string;
}

/** The drag under way, as the overlay draws it. */
const drag = signal<DragState>(idleDragState());

/** The drag state, for the overlay and for tests that need to see whether a
 * drag is under way (read it in JSX, like any signal). */
export const gridDragView = drag;

/** Which divider the pointer is over (for the hover highlight). */
const hoveredDivider = signal<string | null>(null);

/** The divider being dragged, if any: its geometry stays in Rust. A signal,
 * not a plain module variable, so the active highlight re-renders when a drag
 * starts or ends even if Rust refused the action (and wrote no snapshot). */
const dividerDrag = signal<{
  label: string;
  isStrip: boolean;
  isColumn: boolean;
} | null>(null);

function isGridDragValue(value: unknown): value is GridDragValue {
  if (typeof value !== "object" || value === null) return false;
  const kind = (value as { kind?: unknown }).kind;
  return kind === "tile" || kind === "divider";
}

function dragOptions(): DragOptions {
  const snapshot = gridView();
  const mode = snapshot?.resolvedMode ?? "auto_rows";
  const gridMode =
    mode === "auto_shapes"
      ? snapshot?.isColumns === true
        ? "auto_cols"
        : "auto_rows"
      : mode;
  return {
    gridMode,
    dropAction: snapshot?.dropAction ?? gridDefaults().dropActionInternal,
    isSingleMode: snapshot?.singleMode.active === true,
  };
}

/** The cell under a surface point (the snapshot's rectangles, in order). */
function hitAt(x: number, y: number): DragHit | null {
  const snapshot = gridView();
  if (snapshot === null) return null;
  for (const cell of snapshot.cells) {
    const rect = cell.rect;
    if (x >= rect.x && x <= rect.x + rect.w && y >= rect.y && y <= rect.y + rect.h) {
      return {
        slotKey: cell.slotKey,
        videoId: cell.videoId,
        row: cell.row,
        col: cell.col,
        local: { x: x - rect.x, y: y - rect.y },
        rect: { x: rect.x, y: rect.y, w: rect.w, h: rect.h },
        width: rect.w,
        height: rect.h,
      };
    }
  }
  return null;
}

/** What the dragged tile would do at this point. */
function hoverAt(x: number, y: number, srcId: string): DropHover | null {
  const hit = hitAt(x, y);
  if (hit === null) return null;
  return hoverFor(hit, srcId, dragOptions(), {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    altGraph: false,
  });
}

function onTileOver(value: { videoId: string; slotKey: string }, x: number, y: number): void {
  if (dragOptions().isSingleMode) return;
  drag.set({
    ...idleDragState(),
    phase: "dragging",
    srcId: value.videoId,
    srcSlotKey: value.slotKey,
    start: { x, y },
    point: { x, y },
    hover: hoverAt(x, y, value.videoId),
  });
}

function onTileDrop(x: number, y: number): void {
  const state = drag();
  if (state.phase !== "dragging") return;
  const hover = hoverAt(x, y, state.srcId);
  drag.set(idleDragState());
  if (hover === null || hover.slotKey === state.srcSlotKey) return;
  const commit = commitOf(state.srcId, hover, {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    altGraph: false,
  }, dragOptions());
  applyGridAction({
    type: "dropTile",
    srcId: commit.srcId,
    dstId: commit.dstId,
    row: commit.row,
    col: commit.col,
    zone: commit.zone,
    isReplace: commit.isReplace,
  });
}

function startDividerDrag(divider: GridDividerView): void {
  const isStrip = divider.label.startsWith("strip-divider");
  const current = dividerDrag();
  if (current !== null && current.label === divider.label) return;
  if (current !== null) {
    cancelDividerDrag();
  }
  applyGridAction(
    isStrip
      ? { type: "startStripDrag" }
      : {
          type: "startDividerDrag",
          isColumn: divider.isColumn,
          index: divider.index,
          own: divider.own,
        },
  );
  dividerDrag.set({ label: divider.label, isStrip, isColumn: divider.isColumn });
}

function moveDividerTo(position: number): void {
  const current = dividerDrag();
  if (current === null) return;
  applyGridAction(
    current.isStrip
      ? { type: "moveStripDivider", positionPx: position, isSnapping: true }
      : { type: "moveDivider", positionPx: position, isSnapping: true },
  );
}

function endDividerDrag(): void {
  const current = dividerDrag();
  if (current === null) return;
  applyGridAction(current.isStrip ? { type: "endStripDrag" } : { type: "endDividerDrag" });
  dividerDrag.set(null);
}

/** Escape, or a drag that left: the weights go back to what they were. */
export function cancelDividerDrag(): void {
  const current = dividerDrag();
  if (current === null) return;
  applyGridAction(current.isStrip ? { type: "cancelStripDrag" } : { type: "cancelDividerDrag" });
  dividerDrag.set(null);
}

/** Anything still being dragged goes back where it was. */
export function cancelAllDrags(): void {
  cancelDividerDrag();
  drag.set(idleDragState());
}

/** A drag came over the surface: start the overlay (and a divider's drag),
 * with the position `onDragOver` brings a moment later. */
function onSurfaceDragEnter(value: unknown): void {
  if (!isGridDragValue(value)) return;
  if (value.kind === "tile") {
    if (dragOptions().isSingleMode) return;
    drag.set({
      ...idleDragState(),
      phase: "dragging",
      srcId: value.videoId,
      srcSlotKey: value.slotKey,
    });
    return;
  }
  const divider = dividerFromValue(value);
  if (divider !== null) startDividerDrag(divider);
}

function onSurfaceDragOver(
  value: unknown,
  x: number,
  y: number,
): void {
  if (!isGridDragValue(value)) return;
  if (value.kind === "tile") {
    onTileOver(value, x, y);
    return;
  }
  const divider = dividerFromValue(value);
  if (divider === null) return;
  startDividerDrag(divider);
  moveDividerTo(value.isColumn ? x : y);
}

function dividerFromValue(value: {
  label: string;
  isColumn: boolean;
  index: number;
  own: number | null;
}): GridDividerView | null {
  const snapshot = gridView();
  if (snapshot === null) return null;
  return (
    snapshot.dividers.find((divider) => divider.label === value.label) ?? null
  );
}

function onSurfaceDrop(value: unknown, x: number, y: number): void {
  if (!isGridDragValue(value)) return;
  if (value.kind === "tile") {
    onTileDrop(x, y);
    return;
  }
  if (dividerDrag() !== null && dividerFromValue(value) !== null) {
    moveDividerTo(value.isColumn ? x : y);
    endDividerDrag();
  }
}

function onSurfaceDragLeave(): void {
  drag.set(idleDragState());
  cancelDividerDrag();
}

function onSurfaceLayout(event: {
  bounds: { size: { width: number; height: number } };
}): void {
  if (event.bounds.size.width <= 0 || event.bounds.size.height <= 0) return;
  setGridContainer(event.bounds.size.width, event.bounds.size.height);
}

function onCellPress(cell: GridCellView, event: PressEvent): void {
  if (cell.videoId === null) return;
  // A double click shows the video big (upstream's default). In Single Mode,
  // a double click on one of the strip's videos shows *that* one big, and one
  // on the big video leaves (`single_mode.py` `_show_big` / `single_mode_off`);
  // a single click is selection's, which P1.5 brings.
  if (event.clickCount !== 2) return;
  const single = gridView()?.singleMode;
  if (single !== undefined && single.active) {
    if (cell.isMain) {
      gridActions.exitSingleMode();
    } else {
      gridActions.showBig(cell.videoId);
    }
    return;
  }
  gridActions.toggleSingleMode(cell.videoId);
}

/** A focused divider moves with the arrow keys, 8 pt a step. */
function onDividerKeyDown(divider: GridDividerView, event: KeyEvent): void {
  const back = divider.isColumn ? "ArrowLeft" : "ArrowUp";
  const forward = divider.isColumn ? "ArrowRight" : "ArrowDown";
  const step =
    event.key === back ? -DIVIDER_KEY_STEP : event.key === forward ? DIVIDER_KEY_STEP : 0;
  if (step === 0) return;
  const isStrip = divider.label.startsWith("strip-divider");
  applyGridAction(
    isStrip
      ? { type: "startStripDrag" }
      : {
          type: "startDividerDrag",
          isColumn: divider.isColumn,
          index: divider.index,
          own: divider.own,
        },
  );
  applyGridAction(
    isStrip
      ? { type: "moveStripDivider", positionPx: divider.positionPx + step, isSnapping: false }
      : { type: "moveDivider", positionPx: divider.positionPx + step, isSnapping: false },
  );
  applyGridAction(isStrip ? { type: "endStripDrag" } : { type: "endDividerDrag" });
}

/** An accessibility "increment"/"decrement" on a divider, as a key step. */
function onDividerAccessibilityAction(
  divider: GridDividerView,
  event: { actionName: string },
): void {
  const direction =
    event.actionName === "increment" ? 1 : event.actionName === "decrement" ? -1 : 0;
  if (direction === 0) return;
  const key = divider.isColumn
    ? direction > 0
      ? "ArrowRight"
      : "ArrowLeft"
    : direction > 0
      ? "ArrowDown"
      : "ArrowUp";
  onDividerKeyDown(divider, {
    key,
    code: "",
    modifiers: {
      shift: false,
      alt: false,
      control: false,
      platform: false,
      altGraph: false,
    },
    repeat: false,
    defaultPrevented: false,
    timestamp: 0,
    cancelled: false,
    isComposing: false,
  });
}

/** A cell's absolute style, from its snapshot rectangle. */
function cellStyle(cell: GridCellView): ViewStyle {
  return {
    position: "absolute",
    left: cell.rect.x,
    top: cell.rect.y,
    width: cell.rect.w,
    height: cell.rect.h,
    zIndex: cell.zIndex,
  };
}

/** A divider's hit target: at least 8 pt thick, centered on the line. */
function dividerStyle(divider: GridDividerView, isActive: boolean): ViewStyle {
  const hit = divider.hitRect;
  return {
    position: "absolute",
    left: hit.x,
    top: hit.y,
    width: hit.w,
    height: hit.h,
    backgroundColor: token("primary"),
    opacity: isActive ? 0.9 : 0.22,
    cursor: divider.isColumn ? "col-resize" : "row-resize",
  };
}

/** The outline of the cell a dragged tile would go to. */
function previewStyle(preview: { x: number; y: number; w: number; h: number }): ViewStyle {
  return {
    position: "absolute",
    left: preview.x,
    top: preview.y,
    width: preview.w,
    height: preview.h,
    borderWidth: 2,
    borderColor: token("primary"),
    borderStyle: "solid",
    backgroundColor: token("primary"),
    opacity: 0.18,
  };
}

/** The value a cell's drag carries. */
function tileDragValue(cell: GridCellView): GridDragValue {
  return { kind: "tile", videoId: cell.videoId ?? "", slotKey: cell.slotKey };
}

/** The value a divider's drag carries. */
function dividerDragValue(divider: GridDividerView): GridDragValue {
  return {
    kind: "divider",
    label: divider.label,
    isColumn: divider.isColumn,
    index: divider.index,
    own: divider.own,
    isStrip: divider.label.startsWith("strip-divider"),
  };
}

/**
 * The grid: absolutely positioned cells at Rust's rectangles, the dividers
 * between them, the drag preview and the layout's notices.
 *
 * Mount it inside a sized container; it reports its own size through
 * `onLayout` and asks the engine to lay the cells out for it.
 */
export function GridSurface(props: GridSurfaceProps) {
  return (
    <View
      testID={props.testID ?? "grid-surface"}
      accessibilityLabel="Video grid"
      class="relative flex-1 overflow-hidden bg-video-bg data-drag-over:ring-2 data-drag-over:ring-primary"
      onLayout={(event) => onSurfaceLayout(event)}
      canDrop={(value) => isGridDragValue(value)}
      onDragEnter={(event) => onSurfaceDragEnter(event.value)}
      onDragOver={(event) => onSurfaceDragOver(event.value, event.x, event.y)}
      onDragLeave={() => onSurfaceDragLeave()}
      onDrop={(event) => onSurfaceDrop(event.value, event.x, event.y)}
    >
      <Each of={gridView()?.cells ?? []} key={(cell) => cell.slotKey}>
        {(cell) => (
          <View
            testID={`cell-${cell().slotKey}`}
            accessibilityLabel={
              cell().videoId === null ? "Empty cell" : `Video ${cell().videoId}`
            }
            class="overflow-hidden bg-video-bg"
            style={cellStyle(cell())}
            dragValue={cell().videoId === null ? undefined : tileDragValue(cell())}
            onPress={(event) => onCellPress(cell(), event)}
          >
            <If
              when={cell().isPlaceholder}
              else={
                props.renderCell === undefined ? (
                  <View class="w-full h-full items-center justify-center bg-video-bg">
                    <Text class="text-xs text-overlay-text">{cell().videoId ?? ""}</Text>
                  </View>
                ) : (
                  props.renderCell(cell())
                )
              }
            >
              <View
                testID={`placeholder-${cell().slotKey}`}
                accessibilityLabel="Empty cell"
                class="w-full h-full items-center justify-center bg-muted/30"
                style={{
                  borderWidth: 2,
                  borderColor: token("border"),
                  borderStyle: "dashed",
                }}
              >
                <Text class="text-xs text-muted-foreground">Drop video here</Text>
              </View>
            </If>
          </View>
        )}
      </Each>

      <Each of={gridView()?.dividers ?? []} key={(divider) => divider.label}>
        {(divider) => (
          <View
            testID={`divider-${divider().label}`}
            accessibilityLabel={divider().label}
            accessibilityHint="Drag or use the arrow keys to resize the cells"
            accessibilityActions={[
              { name: "increment", label: "Grow the cell after the line" },
              { name: "decrement", label: "Grow the cell before the line" },
            ]}
            focusable={true}
            style={dividerStyle(
              divider(),
              hoveredDivider() === divider().label ||
                dividerDrag()?.label === divider().label,
            )}
            dragValue={dividerDragValue(divider())}
            onMouseEnter={() => hoveredDivider.set(divider().label)}
            onMouseLeave={() => hoveredDivider.set(null)}
            onKeyDown={(event) => onDividerKeyDown(divider(), event)}
            onAccessibilityAction={(event) =>
              onDividerAccessibilityAction(divider(), event)
            }
          />
        )}
      </Each>

      <If when={drag().phase === "dragging" && drag().hover !== null}>
        <View
          testID="drag-preview"
          style={previewStyle(drag().hover?.preview ?? { x: 0, y: 0, w: 0, h: 0 })}
        >
          <Text class="absolute rounded-sm bg-overlay-surface px-1 text-xs text-overlay-text">
            {drag().hover?.indicator ?? "none"}
          </Text>
        </View>
      </If>

      <Each of={gridView()?.notices ?? []} key={(notice) => notice.code}>
        {(notice) => (
          <View
            testID={`notice-${notice().code}`}
            class="absolute bottom-2 left-2 max-w-lg rounded-(--radius) bg-overlay-surface px-2 py-1"
          >
            <Text class="text-xs text-overlay-text">{notice().message}</Text>
          </View>
        )}
      </Each>
    </View>
  );
}
