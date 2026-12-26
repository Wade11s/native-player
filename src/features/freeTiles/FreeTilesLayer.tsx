// The Free Tiles / Mosaic surface (P3.1, issue #25): the tiles at the rects
// Rust computes, their handles, the guides, the lock badges, the selection and
// the toolbar.
//
// **The drag gesture is NSH's** (`dragValue` on a tile's body or one of its
// handles, `onDragOver` / `onDrop` on the surface), exactly as P1.4's grid
// surface does: NSH 0.10.1 delivers no mouse-move events while a button is
// held, so a hand-written pointer state machine cannot see a drag at all.
// Every position the gesture reports is the pointer's **absolute** place on
// the page, and `controller.updateDrag(x, y)` hands it to the press snapshot
// the engine keeps, so a drag that leaves the tile's original bounds — or the
// page — keeps tracking, and coming back to a point gives the very same rect
// (no accumulated drift: proved by `freeTilesController.test.ts`).
//
// Nothing here computes a rectangle: the styles only place what the snapshot
// says. Tiles are drawn in the snapshot's stable order and moved only by their
// `left`/`top`, so the same views move instead of being remade. A move
// animates through `LayoutAnimation` on the app's `base` motion token when
// `shouldAnimateTiles` says so (the `tile_animate` setting **and** the system's
// reduced-motion preference), and lands instantly otherwise.

import {
  effect,
  LayoutAnimation,
  signal,
  Text,
  token,
  untracked,
  View,
  type PressEvent,
  type ViewStyle,
} from "nsh";

import { Button } from "../../ui/Button";
import { TILE_MOVE_MS, type FreeTilesController } from "./freeTilesController";
import type { GridMode } from "./gridModes";
import { GridModeSelect } from "./GridModeSelect";
import type { Guide, Rect } from "./types";

/** What a tile's drag carries. */
export type FreeTilesDragValue =
  | { kind: "freeTile"; id: string }
  | { kind: "freeTileHandle"; id: string; handle: string };

function isFreeTilesDragValue(value: unknown): value is FreeTilesDragValue {
  if (typeof value !== "object" || value === null) return false;
  const kind = (value as { kind?: unknown }).kind;
  return kind === "freeTile" || kind === "freeTileHandle";
}

/** The handles a selected tile shows: the eight edges and corners. */
export const TILE_HANDLES: { name: string; side: [number, number]; cursor: ViewStyle["cursor"] }[] =
  [
    { name: "TL", side: [-1, -1], cursor: "nwse-resize" },
    { name: "TOP", side: [0, -1], cursor: "ns-resize" },
    { name: "TR", side: [1, -1], cursor: "nesw-resize" },
    { name: "LEFT", side: [-1, 0], cursor: "ew-resize" },
    { name: "RIGHT", side: [1, 0], cursor: "ew-resize" },
    { name: "BL", side: [-1, 1], cursor: "nesw-resize" },
    { name: "BOTTOM", side: [0, 1], cursor: "ns-resize" },
    { name: "BR", side: [1, 1], cursor: "nwse-resize" },
  ];

/** How big a handle's hit target is, in points. */
export const HANDLE_SIZE = 10;

function tileStyle(rect: Rect, isSelected: boolean): ViewStyle {
  return {
    position: "absolute",
    left: rect[0],
    top: rect[1],
    width: rect[2] - rect[0],
    height: rect[3] - rect[1],
    borderWidth: isSelected ? 2 : 1,
    borderColor: isSelected ? token("primary") : token("border"),
    borderRadius: 6,
    backgroundColor: token("muted"),
    overflow: "hidden",
  };
}

function handleStyle(rect: Rect, side: [number, number], cursor: ViewStyle["cursor"]): ViewStyle {
  const [sideX, sideY] = side;
  const x = sideX < 0 ? rect[0] : sideX > 0 ? rect[2] : (rect[0] + rect[2]) / 2;
  const y = sideY < 0 ? rect[1] : sideY > 0 ? rect[3] : (rect[1] + rect[3]) / 2;
  return {
    position: "absolute",
    left: x - HANDLE_SIZE / 2,
    top: y - HANDLE_SIZE / 2,
    width: HANDLE_SIZE,
    height: HANDLE_SIZE,
    borderRadius: 2,
    backgroundColor: token("primary"),
    cursor,
  };
}

function guideStyle(guide: Guide): ViewStyle {
  return {
    position: "absolute",
    left: guide.isColumn ? guide.position : guide.start,
    top: guide.isColumn ? guide.start : guide.position,
    width: guide.isColumn ? 1 : guide.end - guide.start,
    height: guide.isColumn ? guide.end - guide.start : 1,
    backgroundColor: token("primary"),
    opacity: 0.8,
  };
}

/** What `FreeTilesLayer` takes. */
export interface FreeTilesLayerProps {
  /** The controller (see `createFreeTilesController`). */
  controller: FreeTilesController;
  /** A tile was clicked: a plain click, never a drag. */
  onCellClick?: (id: string) => void;
  /** A stable id for the surface (default `free-tiles-surface`). */
  testID?: string;
  /** Hide the toolbar (the surface is then only the tiles). */
  hideToolbar?: boolean;
}

/** The tiles, their handles, the guides and the toolbar. */
export function FreeTilesLayer(props: FreeTilesLayerProps) {
  const controller = props.controller;
  // The platform drag under way. A component runs once, so these signals are
  // this instance's.
  const dragging = signal<string | null>(null);
  const draggingHandle = signal<string>("MOVE");

  // A mode switch cancels the drag under way (the engine does the same), so
  // this surface's own `dragging` signal must never stay pointing at a drag
  // the new mode no longer has: a stale id would swallow the next press.
  effect(() => {
    controller.mode();
    const isDraggingNow = controller.isDragging();
    if (!isDraggingNow) {
      untracked(() => {
        if (dragging() !== null) dragging.set(null);
      });
    }
  });

  const animateIntoPlace = (): void => {
    if (!controller.animates()) return;
    LayoutAnimation.configureNext(LayoutAnimation.create(TILE_MOVE_MS, "easeInEaseOut"));
  };

  const begin = (value: FreeTilesDragValue, x: number, y: number): void => {
    if (dragging() === value.id) return;
    const handle = value.kind === "freeTileHandle" ? value.handle : "MOVE";
    dragging.set(value.id);
    draggingHandle.set(handle);
    controller.beginDrag(value.id, handle, x, y);
  };

  const moveTo = (x: number, y: number): void => {
    if (dragging() === null) return;
    controller.updateDrag(x, y, { isSnapping: true, keepsShape: true });
  };

  const finish = (): void => {
    if (dragging() === null) return;
    animateIntoPlace();
    controller.endDrag();
    dragging.set(null);
  };

  const cancel = (): void => {
    if (dragging() === null) return;
    controller.cancelDrag();
    dragging.set(null);
  };

  const rectOf = (id: string): Rect => {
    const entry = controller.view()?.rects.find(([rectId]) => rectId === id);
    return entry === undefined ? [0, 0, 0, 0] : entry[1];
  };

  return (
    <View class="flex-1 flex-col overflow-hidden bg-background">
      <If when={!props.hideToolbar}>
        <View
          testID="free-tiles-toolbar"
          class="flex-row items-center gap-2 border-b border-border px-2 py-1.5"
        >
          <GridModeSelect
            value={controller.mode()}
            onSelect={(mode: GridMode) => {
              animateIntoPlace();
              controller.setMode(mode);
            }}
          />
          <Button
            testID="free-tiles-arrange"
            size="sm"
            variant="outline"
            onPress={() => {
              animateIntoPlace();
              controller.arrange();
            }}
          >
            <Text>Arrange</Text>
          </Button>
          <Button
            testID="free-tiles-undo"
            size="sm"
            variant="ghost"
            disabled={(controller.view()?.undoCount ?? 0) === 0}
            onPress={() => {
              animateIntoPlace();
              controller.undo();
            }}
          >
            <Text>Undo</Text>
          </Button>
          <Button
            testID="free-tiles-lock-selected"
            size="sm"
            variant="ghost"
            disabled={controller.selected() === null}
            onPress={() => {
              const id = controller.selected();
              if (id === null) return;
              const isLocked = controller.view()?.lockedIds.includes(id) ?? false;
              controller.setLocked(id, !isLocked);
            }}
          >
            <Text>Lock</Text>
          </Button>
          <Button
            testID="free-tiles-reset-placed"
            size="sm"
            variant="ghost"
            onPress={() => {
              animateIntoPlace();
              controller.unlockAll();
            }}
          >
            <Text>Unlock All</Text>
          </Button>
          <Text testID="free-tiles-diagnostic" class="ml-auto text-[10px] text-muted-foreground">
            {diagnostic(controller)}
          </Text>
        </View>
      </If>

      <View
        testID={props.testID ?? "free-tiles-surface"}
        accessibilityLabel="Free tiles"
        class="relative flex-1 overflow-hidden bg-video-bg"
        onLayout={(event) => {
          const width = event.bounds.size.width;
          const height = event.bounds.size.height;
          if (width > 0 && height > 0) controller.setArea(width, height);
        }}
        canDrop={(value) => isFreeTilesDragValue(value)}
        onDragEnter={(event) => {
          const value = event.value;
          if (!isFreeTilesDragValue(value)) return;
          // The enter's own point is not reported; the first `onDragOver`
          // carries the pointer's absolute place and starts the session there.
          if (dragging() === null) draggingHandle.set("MOVE");
        }}
        onDragOver={(event) => {
          const value = event.value;
          if (!isFreeTilesDragValue(value)) return;
          if (dragging() !== value.id) {
            begin(value, event.x, event.y);
            return;
          }
          moveTo(event.x, event.y);
        }}
        onDragLeave={() => cancel()}
        onDrop={(event) => {
          const value = event.value;
          if (!isFreeTilesDragValue(value)) return;
          if (dragging() !== value.id) begin(value, event.x, event.y);
          moveTo(event.x, event.y);
          finish();
        }}
      >
        <Each of={controller.view()?.rects ?? []} key={(entry) => entry[0]}>
          {(entry) => {
            const id = entry()[0];
            const isSelected = () => controller.selected() === id;
            const isLocked = () => controller.view()?.lockedIds.includes(id) ?? false;
            return (
              <View
                testID={`free-tile-${id}`}
                accessibilityLabel={`Tile ${id}${isLocked() ? ", locked" : ""}`}
                class="absolute"
                style={tileStyle(rectOf(id), isSelected())}
                dragValue={{ kind: "freeTile", id } as FreeTilesDragValue}
                onPress={(event: PressEvent) => {
                  controller.select(id);
                  if (event.clickCount === 1) props.onCellClick?.(id);
                }}
              >
                <View class="absolute left-1 top-1 flex-row items-center gap-1">
                  <Text class="rounded-sm bg-overlay-surface px-1 text-[10px] text-overlay-text">
                    {id}
                  </Text>
                  <If when={isLocked()}>
                    <Text
                      testID={`free-tile-lock-${id}`}
                      class="rounded-sm bg-primary px-1 text-[10px] text-primary-foreground"
                    >
                      Locked
                    </Text>
                  </If>
                </View>

                <If when={isSelected()}>
                  <Each of={TILE_HANDLES} key={(handle) => handle.name}>
                    {(handle) => (
                      <View
                        testID={`free-tile-handle-${id}-${handle().name}`}
                        accessibilityLabel={`Resize tile ${id}, ${handle().name}`}
                        class="absolute"
                        style={handleStyle(rectOf(id), handle().side, handle().cursor)}
                        dragValue={
                          {
                            kind: "freeTileHandle",
                            id,
                            handle: handle().name,
                          } as FreeTilesDragValue
                        }
                      />
                    )}
                  </Each>
                </If>
              </View>
            );
          }}
        </Each>

        <Each
          of={controller.view()?.guides ?? []}
          key={(guide) => `${guide.isColumn}${guide.kind}${guide.position}`}
        >
          {(guide) => (
            <View
              testID={`free-tile-guide-${guide().kind}-${Math.round(guide().position)}`}
              class="absolute"
              style={guideStyle(guide())}
            />
          )}
        </Each>

        <Each of={controller.view()?.pushed ?? []} key={(entry) => entry[0]}>
          {(entry) => {
            const rect = entry()[1];
            return (
              <View
                testID={`free-tile-pushed-${entry()[0]}`}
                class="absolute"
                style={{
                  position: "absolute",
                  left: rect[0],
                  top: rect[1],
                  width: rect[2] - rect[0],
                  height: rect[3] - rect[1],
                  borderWidth: 1,
                  borderColor: token("primary"),
                  opacity: 0.4,
                }}
              />
            );
          }}
        </Each>

        <If when={controller.notice() !== null}>
          <View
            testID="free-tiles-notice"
            class="absolute bottom-2 left-2 rounded-(--radius) bg-overlay-surface px-2 py-1"
          >
            <Text class="text-xs text-overlay-text">{controller.notice() ?? ""}</Text>
          </View>
        </If>
      </View>
    </View>
  );
}

/** A short line a test reads: the mode, the tiles, the locks and Undo. */
function diagnostic(controller: FreeTilesController): string {
  const snapshot = controller.view();
  if (snapshot === null) return "free-tiles=none";
  return [
    `mode=${snapshot.mode}`,
    `tiles=${snapshot.zOrder.length}`,
    `locked=${snapshot.lockedIds.length}`,
    `undo=${snapshot.undoCount}`,
    `drag=${snapshot.drag === null ? "none" : snapshot.drag.id}`,
    `guides=${snapshot.guides.length}`,
  ].join(" ");
}
