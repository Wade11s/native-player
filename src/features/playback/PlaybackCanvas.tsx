// The root shell's multi-video playback canvas (issue #79).
//
// It draws the cells `PlaybackController` owns and nothing else: the video
// surface, the hit layer and the real `CellOverlay` every cell has had since
// P1.6. The layout rectangles come from the controller's private Rust grid, so
// a Single Mode zoom or a mode change moves the cells without restarting a
// single source.
//
// Layering per cell (the arrangement `docs/spike/p0.4-input-and-overlay.md`
// measured, and `CellOverlay`'s own header documents):
//
// ```text
// cell (absolute, rounded, overflow-hidden)
// ├── gpuView("nativeplayer/video")   absolute inset-0  (real bridge only)
// ├── hit layer                        absolute inset-0  (input)
// └── <CellOverlay>                    absolute inset-0  (the controls)
// ```
//
// A pure-headless run renders a plain surface instead of the `gpuView`: the
// view factory is reached only when `nativeViews` is true, so no native view is
// ever created there.

import { cleanup, gpuView, signal, Text, token, View } from "nsh";

import { Button } from "../../ui";
import { actionStateSnapshot } from "../../runtime/activeCellStore";
import {
  CellOverlay,
  createCellOverlayController,
  DEFAULT_SETTINGS,
  type CellOverlayState,
} from "../overlay";
import type { PlaybackController } from "./PlaybackController";

/** The `gpuView` renderer `player-core` registers (`RENDERER_NAME`). */
type VideoGpuProps = {
  sourceId: string;
  cells: { id: string; x: number; y: number; w: number; h: number }[];
  visible: boolean;
};

/**
 * The view factory, created at most once for the app's life.
 *
 * `gpuView` registers a native component: calling it per render (or per cell)
 * would create a new component type every time, so it is cached here and
 * reached only when `nativeViews` is true.
 */
let cachedVideoView: ReturnType<typeof gpuView<VideoGpuProps, {}>> | undefined;

function videoView(): ReturnType<typeof gpuView<VideoGpuProps, {}>> {
  cachedVideoView ??= gpuView<VideoGpuProps, {}>("nativeplayer/video", {
    props: ["sourceId", "cells", "visible"],
  });
  return cachedVideoView;
}

export interface PlaybackCanvasProps {
  controller: PlaybackController;
  /** `controller.nativeViews`: whether a real `gpuView` may be mounted. */
  nativeViews: boolean;
  onOpenFiles: () => void;
  onOpenFolder: () => void;
  onOpenPlaylist: () => void;
}

/** The modifiers a pan needs (NSH's `PanEvent` carries none). */
let lastModifiers = { control: false, alt: false, shift: false, meta: false };

/** NSH's `Modifiers` as the overlay controller's held-modifier shape. */
function heldModifiers(modifiers: {
  control: boolean;
  alt: boolean;
  shift: boolean;
  platform: boolean;
}): typeof lastModifiers {
  return {
    control: modifiers.control,
    alt: modifiers.alt,
    shift: modifiers.shift,
    meta: modifiers.platform,
  };
}

/** A cell's rectangle and stacking, from the layout snapshot. */
function cellRect(
  controller: PlaybackController,
  cellId: string,
): { x: number; y: number; w: number; h: number; zIndex: number } {
  const view = controller.view();
  const match = view.grid?.cells.find((cell) => cell.videoId === cellId);
  if (match !== undefined) {
    return {
      x: match.rect.x,
      y: match.rect.y,
      w: match.rect.w,
      h: match.rect.h,
      zIndex: match.zIndex,
    };
  }
  // The layout has not produced this cell yet (the first draw after a drop):
  // place it proportionally so nothing stacks at the origin.
  const count = Math.max(view.cells.length, 1);
  const index = Math.max(
    view.cells.findIndex((cell) => cell.cellId === cellId),
    0,
  );
  const columns = Math.max(1, Math.ceil(Math.sqrt(count)));
  const rows = Math.max(1, Math.ceil(count / columns));
  const width = view.grid?.width ?? 0;
  const height = view.grid?.height ?? 0;
  return {
    x: ((width > 0 ? width : columns * 320) / columns) * (index % columns),
    y: ((height > 0 ? height : rows * 180) / rows) * Math.floor(index / columns),
    w: (width > 0 ? width : columns * 320) / columns,
    h: (height > 0 ? height : rows * 180) / rows,
    zIndex: 0,
  };
}

/** A cell's absolute frame, with the active cell's border. */
function cellStyle(controller: PlaybackController, cellId: string): {
  position: "absolute";
  left: number;
  top: number;
  width: number;
  height: number;
  zIndex: number;
  borderWidth: number;
  borderColor: string;
} {
  const rect = cellRect(controller, cellId);
  const active = actionStateSnapshot().activeCellId === cellId;
  return {
    position: "absolute",
    left: rect.x,
    top: rect.y,
    width: Math.max(1, rect.w),
    height: Math.max(1, rect.h),
    zIndex: rect.zIndex,
    borderWidth: active ? 2 : 0,
    borderColor: token("primary"),
  };
}

/** The surface a cell draws when there is no real video view to mount. */
function Surface(props: { testID: string; title: string; note: string }) {
  return (
    <View testID={props.testID} class="absolute inset-0 items-center justify-center gap-1 bg-video-bg p-2">
      <Text class="line-clamp-1 text-xs text-overlay-text">{props.title}</Text>
      <Text class="text-[10px] text-overlay-text">{props.note}</Text>
    </View>
  );
}

/**
 * One cell: its frame, its picture, its hit layer and its overlay.
 *
 * The overlay controller is created once, per mount, and disposed when the
 * cell goes away (`cleanup`). Its state is pushed from the playback
 * controller's own change callbacks — never written inside a reactive `effect`
 * that would re-fire on its own write.
 */
function CanvasCell(props: {
  controller: PlaybackController;
  cellId: string;
  nativeViews: boolean;
}) {
  const cellNow = () => props.controller.cellView(props.cellId);

  const overlayCell = signal<CellOverlayState>(props.controller.overlayState(props.cellId));
  const overlay = createCellOverlayController({
    settings: { ...DEFAULT_SETTINGS },
    actions: props.controller.overlayActions(props.cellId),
    input: { volumeMax: props.controller.volumeMaxPercent, zoomToCursor: false },
    onBridgeError: () => {
      // The overlay's Rust reducer is the same module the rest of the app
      // uses; a refusal here would be a defect, not a user-facing condition.
    },
  });

  const push = (): void => {
    const state = props.controller.overlayState(props.cellId);
    overlayCell.set(state);
    overlay.setCell(state);
  };
  push();
  const unsubscribe = props.controller.onUpdate(push);

  cleanup(() => {
    unsubscribe();
    overlay.dispose();
  });

  return (
    <View
      testID={`canvas-cell-${props.cellId}`}
      class="absolute overflow-hidden rounded-(--radius) bg-video-bg"
      style={cellStyle(props.controller, props.cellId)}
      onLayout={(event) => overlay.setSize(event.bounds.size.width, event.bounds.size.height)}
    >
      <If
        when={props.nativeViews && (cellNow()?.sourceId ?? "") !== ""}
        else={
          <Surface
            testID={`canvas-surface-${props.cellId}`}
            title={cellNow()?.title ?? ""}
            note={cellErrorNote(props.controller, props.cellId)}
          />
        }
      >
        {() => {
          const VideoView = videoView();
          return (
            <VideoView
              testID={`canvas-video-${props.cellId}`}
              sourceId={cellNow()?.sourceId ?? ""}
              cells={[]}
              visible={true}
              class="absolute inset-0 w-full h-full"
            />
          );
        }}
      </If>

      {/* The hit layer: one interactive surface, exactly as P0.4 measured it
          over a `gpuView`. */}
      <View
        testID={`canvas-hit-${props.cellId}`}
        class="absolute inset-0"
        onMouseEnter={(event) => {
          lastModifiers = heldModifiers(event.modifiers);
          overlay.pointerEnter(event.pagePosition);
        }}
        onMouseMove={(event) => {
          lastModifiers = heldModifiers(event.modifiers);
          overlay.pointerMove(event.pagePosition);
        }}
        onMouseLeave={() => overlay.pointerLeave()}
        onPress={(event) => {
          lastModifiers = heldModifiers(event.modifiers);
          props.controller.focusCell(props.cellId);
          overlay.press(event.clickCount);
        }}
        onWheel={(event) => {
          lastModifiers = heldModifiers(event.modifiers);
          overlay.wheel({
            delta: event.delta,
            deltaMode: event.deltaMode,
            modifiers: event.modifiers,
            position: event.position,
          });
        }}
        onPinch={(event) =>
          overlay.pinch({ delta: event.delta, position: event.position })
        }
        onPanStart={(event) =>
          overlay.panStart({ origin: event.origin, modifiers: lastModifiers })
        }
        onPanEnd={(event) =>
          overlay.panEnd({ cancelled: event.cancelled, translation: event.translation })
        }
        onContextMenu={(event) => overlay.contextMenu({ position: event.pagePosition })}
        onAuxClick={(event) =>
          overlay.aux({ button: event.button, position: event.position })
        }
      />

      <CellOverlay controller={overlay} cell={() => overlayCell()} testID={props.cellId} />
    </View>
  );
}

/** The small note a non-native surface shows (loading, error or the size). */
function cellErrorNote(controller: PlaybackController, cellId: string): string {
  const cell = controller.cellView(cellId);
  if (cell === undefined) return "";
  if (cell.error !== null) return cell.error;
  if (cell.loading || !cell.loaded) return "Loading…";
  return `${cell.sourceWidth}×${cell.sourceHeight}`;
}

/**
 * The canvas itself: the video stage, the empty state, and the summary pill
 * with `Close All`.
 */
export function PlaybackCanvas(props: PlaybackCanvasProps) {
  const cells = () => props.controller.view().cells;
  return (
    <View
      testID="playback-canvas"
      class="relative flex-1 overflow-hidden rounded-(--radius) border border-border bg-video-bg transition-colors duration-[180ms] ease-out motion-reduce:transition-none"
      onLayout={(event) =>
        props.controller.setContainerSize(event.bounds.size.width, event.bounds.size.height)
      }
    >
      <Each of={cells()} key={(cell) => cell.cellId}>
        {(cell) => (
          <CanvasCell
            controller={props.controller}
            cellId={cell().cellId}
            nativeViews={props.nativeViews}
          />
        )}
      </Each>

      <If when={cells().length === 0}>
        <View class="absolute inset-0 items-center justify-center p-6">
          <View class="w-96 max-w-full gap-3 rounded-(--radius) border border-border bg-card p-6">
            <Text role="header" class="text-base font-semibold text-foreground">
              Watch local videos
            </Text>
            <Text class="text-sm text-muted-foreground">
              Open files, a folder or a .gpls playlist to start a multi-video grid.
            </Text>
            <View class="flex-row flex-wrap gap-2">
              <Button
                variant="primary"
                size="sm"
                testID="canvas-open-files"
                accessibilityLabel="Open Videos"
                onPress={() => props.onOpenFiles()}
              >
                <Text>Open Videos…</Text>
              </Button>
              <Button
                variant="outline"
                size="sm"
                testID="canvas-open-folder"
                accessibilityLabel="Open Video Folder"
                onPress={() => props.onOpenFolder()}
              >
                <Text>Open Folder…</Text>
              </Button>
              <Button
                variant="outline"
                size="sm"
                testID="canvas-open-playlist"
                accessibilityLabel="Open Playlist"
                onPress={() => props.onOpenPlaylist()}
              >
                <Text>Open Playlist…</Text>
              </Button>
            </View>
          </View>
        </View>
      </If>

      <If when={cells().length > 0}>
        <View class="absolute top-2 left-2 flex-row items-center gap-2 rounded-(--radius) border border-border bg-card px-2 py-1.5">
          <Text testID="playback-canvas-summary" class="text-xs text-foreground">
            {props.controller.view().summaryText}
          </Text>
          <Button
            variant="outline"
            size="sm"
            testID="shell-close-all"
            accessibilityLabel="Close All Videos"
            onPress={() => props.controller.closeAll()}
          >
            <Text>Close All</Text>
          </Button>
        </View>
      </If>
    </View>
  );
}
