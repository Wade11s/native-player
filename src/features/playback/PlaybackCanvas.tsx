// The root shell's multi-video playback canvas (issue #79).
//
// Layering per cell (the arrangement `docs/spike/p0.4-input-and-overlay.md`
// measured):
//
// ```text
// cell (absolute, rounded, overflow-hidden)
// ├── gpuView("nativeplayer/video")   absolute inset-0  (real bridge only)
// ├── hit layer                        absolute inset-0  (focus, context menu)
// └── cell overlay bars                absolute, pointerEvents: "auto", zIndex 50
// ```
//
// The control bars sit in explicit `pointerEvents: "auto"` boxes above the hit
// layer and `gpuView` (the arrangement proven by `SpikeScreen`'s `CellControls`
// on native targets), using `src/ui` controls only and semantic tokens only.
// A pure-headless run renders a plain surface instead of the `gpuView`: the view
// factory is reached only when `nativeViews` is true.
//
// The root window has a HIDDEN title bar (ADR 0036), so the canvas fills the
// window up to its top edge and the system's traffic lights float over its
// top-left corner: a cell that touches that corner starts its title pill after
// them (`topBarLeft`), and an explicit `desktop={{ windowDrag }}` strip
// (`canvas-window-drag-strip`) keeps the top band draggable as a title bar.

import {
  cleanup,
  computed,
  gpuView,
  linkedSignal,
  signal,
  Text,
  token,
  View,
  type MouseEvent,
} from "nsh";

import { titleBar } from "nsh/desktop";

import { Button, Icon, Slider, type SliderValue } from "../../ui";
import { actionStateSnapshot } from "../../runtime/activeCellStore";
import type { PlaybackController } from "./PlaybackController";

/**
 * How far below the canvas's top edge the pointer reveals the global controls,
 * in points (issue #89). The capsule itself sits at `top: 10` and is ~36 pt
 * tall, so the pointer over it or over any of its buttons is always well inside
 * this band: pressing a control can never hide the bar under the pointer.
 */
const TOP_CONTROLS_REVEAL_BAND_PT = 80;
/**
 * The hysteresis above the reveal band: a pointer between 80 and 84 pt keeps
 * whatever state the bar is in, so a pointer resting on the boundary never
 * flickers it.
 */
const TOP_CONTROLS_HYSTERESIS_PT = 4;
/**
 * How long the bar stays up after the pointer leaves the top band (issue #89).
 * Instant hiding on the first move out would flash the capsule away while the
 * pointer travels from the top edge toward a control; a short grace keeps it
 * stable and still reads as instant.
 */
const TOP_CONTROLS_HIDE_GRACE_MS = 250;
/** The top hover anchor's height, in points (its middle is at y = 36). */
const TOP_HOVER_ZONE_HEIGHT_PT = 72;
/** The clear gap between the traffic lights and a corner cell's title pill. */
const TRAFFIC_LIGHTS_GAP_PT = 10;
/** A cell bar's own inset from its cell's edges (`left-1`/`right-1`), in points. */
const CELL_BAR_INSET_PT = 4;



type VideoGpuProps = {
  sourceId: string;
  cells: { id: string; x: number; y: number; w: number; h: number }[];
  visible: boolean;
};

/** The view factory, created at most once for the app's life (lazy). */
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
  /**
   * Open Settings from the empty state's one gear (issue #87). The shell passes
   * it so a fresh window can reach Settings with the pointer as well as `⌘,`;
   * a standalone mount that omits it renders no gear at all, so no host gets a
   * control it did not ask for.
   */
  onOpenSettings?: () => void;
  /** Toggle play/pause for EVERY cell (the group action `Space` dispatches). */
  onToggleAllPause?: () => void;
  /** Toggle mute for EVERY cell (muted → unmute all, otherwise mute all). */
  onToggleAllMute?: () => void;
  /**
   * Hidden title bar height in points when the host `<Window>` has one
   * (`App.tsx` passes 28). `0` / omitted on system-titlebar preview hosts:
   * then no window-drag strip is mounted over the cells (issue #91 review L1).
   */
  windowDragStripPt?: number;
}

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
  const count = Math.max(view.cells.length, 1);
  const index = Math.max(view.cells.findIndex((cell) => cell.cellId === cellId), 0);
  const columns = Math.max(1, Math.ceil(Math.sqrt(count)));
  const rows = Math.max(1, Math.ceil(count / columns));
  // Never a magic `320×180` in the corner when the canvas is really 1440×900
  // (the whole window since issue #91 hid the title bar, ADR 0036):
  // the controller publishes the container size it was last given, so an
  // unnamed cell still gets the canvas's own geometry (issue #89, ADR 0035).
  const knownWidth = view.containerWidth > 0 ? view.containerWidth : columns * 320;
  const knownHeight = view.containerHeight > 0 ? view.containerHeight : rows * 180;
  const width = view.grid?.width ?? knownWidth;
  const height = view.grid?.height ?? knownHeight;
  return {
    x: (width / columns) * (index % columns),
    y: (height / rows) * Math.floor(index / columns),
    w: width / columns,
    h: height / rows,
    zIndex: 0,
  };
}

/**
 * How far from its cell's left edge a cell's top bar starts, in points.
 *
 * With the hidden title bar the macOS traffic lights (`titleBar().left` wide)
 * float over the canvas's top-left corner, so the ONE cell that touches that
 * corner starts its title pill after them with a clean gap; every other cell
 * keeps the `left-1` inset it always had (ADR 0036). `titleBar()` subscribes,
 * so entering and leaving full screen moves the pill aside and back.
 */
function topBarLeft(controller: PlaybackController, cellId: string): number {
  const rect = cellRect(controller, cellId);
  const bar = titleBar();
  if (rect.x <= 1 && rect.y <= 1 && bar.left > 0) {
    return Math.round(bar.left) + TRAFFIC_LIGHTS_GAP_PT;
  }
  return CELL_BAR_INSET_PT;
}

const SEEK_SLIDER_MAX = 1000;
const TOP_BAR_CLEAR_CAPSULE_PT = 46;

function isTopRowCell(controller: PlaybackController, cellId: string): boolean {
  return cellRect(controller, cellId).y <= 1;
}

function dragStripLeft(controller: PlaybackController, cellId: string): number {
  const rect = cellRect(controller, cellId);
  const bar = titleBar();
  if (rect.x <= 1 && rect.y <= 1 && bar.left > 0) {
    return Math.round(bar.left);
  }
  return 0;
}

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
  const state = actionStateSnapshot();
  const active = state.activeCellId === cellId && state.showOverlayBorder;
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

function formatClock(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

function Surface(props: { testID: string; title: string; note: string }) {
  return (
    <View testID={props.testID} class="absolute inset-0 items-center justify-center gap-1 bg-video-bg p-2">
      <Text class="line-clamp-1 text-xs text-overlay-text">{props.title}</Text>
      <Text class="text-[10px] text-overlay-text">{props.note}</Text>
    </View>
  );
}

function cellErrorNote(controller: PlaybackController, cellId: string): string {
  const cell = controller.cellView(cellId);
  if (cell === undefined) return "";
  if (cell.error !== null) return cell.error;
  if (cell.loading || !cell.loaded) return "Loading…";
  return `${cell.sourceWidth}×${cell.sourceHeight}`;
}

/** One cell: picture, hit layer and always-live overlay controls (no hide timers). */
function CanvasCell(props: {
  controller: PlaybackController;
  cellId: string;
  nativeViews: boolean;
  windowDragStripPt: number;
  topControlsVisible: () => boolean;
}) {
  const cellNow = () => props.controller.cellView(props.cellId);
  // Reuse the controller's already unit-tested per-cell action callbacks.
  const actions = props.controller.overlayActions(props.cellId);
  const scrubbingValue = signal<number | null>(null);
  const gpuError = signal<{ sourceId: string; message: string } | null>(null);

  const activeGpuError = (): string | null => {
    const err = gpuError();
    const currentId = cellNow()?.sourceId ?? "";
    return err !== null && err.sourceId === currentId ? err.message : null;
  };

  const displayedSliderValue = (): number => {
    const pending = scrubbingValue();
    if (pending !== null) return pending;
    const cell = cellNow();
    if (!cell || cell.durationMs <= 0) return 0;
    return Math.min(SEEK_SLIDER_MAX, Math.max(0, Math.round((cell.positionMs / cell.durationMs) * SEEK_SLIDER_MAX)));
  };

  const displayedTimeMs = (): number => {
    const pending = scrubbingValue();
    const cell = cellNow();
    if (!cell) return 0;
    if (pending !== null && cell.durationMs > 0) {
      return (pending / SEEK_SLIDER_MAX) * cell.durationMs;
    }
    return cell.positionMs;
  };

  const sliderChanged = (value: SliderValue): void => {
    const v = typeof value === "number" ? value : value[0];
    scrubbingValue.set(Math.min(SEEK_SLIDER_MAX, Math.max(0, v)));
  };

  const sliderCommitted = (value: SliderValue): void => {
    const v = typeof value === "number" ? value : value[0];
    scrubbingValue.set(null);
    const cell = cellNow();
    if (!cell || cell.durationMs <= 0) return;
    actions.onSeek((Math.min(SEEK_SLIDER_MAX, Math.max(0, v)) / SEEK_SLIDER_MAX) * cell.durationMs);
  };

  const topRow = () => isTopRowCell(props.controller, props.cellId);
  const topBarTop = () => (topRow() && props.topControlsVisible() ? TOP_BAR_CLEAR_CAPSULE_PT : CELL_BAR_INSET_PT);

  return (
    <View
      testID={`canvas-cell-${props.cellId}`}
      class="absolute overflow-hidden bg-video-bg"
      style={cellStyle(props.controller, props.cellId)}
    >
      <If
        when={props.nativeViews && (cellNow()?.sourceId ?? "") !== "" && activeGpuError() === null}
        else={
          <Surface
            testID={`canvas-surface-${props.cellId}`}
            title={cellNow()?.title ?? ""}
            note={activeGpuError() ?? cellErrorNote(props.controller, props.cellId)}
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
              onError={({ message }) => {
                gpuError.set({ sourceId: cellNow()?.sourceId ?? "", message });
              }}
            />
          );
        }}
      </If>

      {/* Hit layer: selects the active cell and opens its context menu. */}
      <View
        testID={`canvas-hit-${props.cellId}`}
        class="absolute inset-0"
        onPress={() => {
          props.controller.focusCell(props.cellId);
        }}
        onContextMenu={(event) => {
          props.controller.focusCell(props.cellId);
          actions.onContextMenu?.({ x: event.pagePosition.x, y: event.pagePosition.y });
        }}
      />

      {/* This cell's share of the window's drag band (ADR 0036): the hidden
          title bar has no system bar to grab, and `canvas-hit-<cell>`'s own
          `onPress` stops the implicit hidden-bar drag. Below this cell's bars
          (50), so the title pill, Prev/Next, Mute and Close keep their presses;
          above the hit layer, so the empty band drags the window. */}
      <If when={props.windowDragStripPt > 0 && topRow()}>
        <View
          testID={`canvas-window-drag-strip-${props.cellId}`}
          desktop={{ windowDrag: true }}
          style={{
            position: "absolute",
            top: 0,
            left: dragStripLeft(props.controller, props.cellId),
            right: 0,
            height: Math.round(props.windowDragStripPt),
            zIndex: 40,
            pointerEvents: "auto",
          }}
        />
      </If>

      {/* Top bar: title / list position + Prev/Next, Mute and Close. Its left
          edge is computed (`topBarLeft`): the hidden title bar's traffic lights
          own the canvas's top-left corner (ADR 0036). Top-row bars shift down
          when the global hover capsule is visible so nothing overlaps. */}
      <View
        class="absolute flex-row items-center justify-between gap-2"
        style={{
          top: topBarTop(),
          left: topBarLeft(props.controller, props.cellId),
          right: CELL_BAR_INSET_PT,
          pointerEvents: "box-none",
          zIndex: 50,
        }}
      >
        <View
          testID={`canvas-title-pill-${props.cellId}`}
          class="flex-row items-center gap-1.5 rounded-(--radius) bg-overlay-surface px-2 py-0.5"
          style={{ pointerEvents: "auto", zIndex: 50 }}
        >
          <Text class="line-clamp-1 max-w-36 text-xs text-overlay-text">
            {cellNow()?.title ?? ""}
          </Text>
          <If when={(cellNow()?.listLength ?? 1) > 1}>
            <Button
              variant="secondary"
              size="icon"
              class="size-6"
              accessibilityLabel="Previous file"
              tooltip="Previous file"
              testID={`overlay-previous-${props.cellId}`}
              onPress={() => actions.onPrevious()}
            >
              <Icon name="skip-back" size={14} testID={`icon-overlay-previous-${props.cellId}`} />
            </Button>
            <Button
              variant="secondary"
              size="icon"
              class="size-6"
              accessibilityLabel="Next file"
              tooltip="Next file"
              testID={`overlay-next-${props.cellId}`}
              onPress={() => actions.onNext()}
            >
              <Icon name="skip-forward" size={14} testID={`icon-overlay-next-${props.cellId}`} />
            </Button>
          </If>
        </View>

        <View
          class="flex-row items-center gap-1.5 rounded-(--radius) bg-overlay-surface px-1.5 py-0.5"
          style={{ pointerEvents: "auto", zIndex: 50 }}
        >
          <Button
            variant="secondary"
            size="icon"
            class="size-6"
            accessibilityLabel="Mute or unmute cell"
            tooltip={cellNow()?.muted ? "Unmute" : "Mute"}
            testID={`overlay-mute-${props.cellId}`}
            onPress={() => actions.onMuteToggle()}
          >
            <Icon
              name={cellNow()?.muted ? "volume-x" : "volume-2"}
              size={14}
              testID={`icon-overlay-mute-${props.cellId}`}
            />
          </Button>
          <Button
            variant="secondary"
            size="icon"
            class="size-6"
            accessibilityLabel="Close cell"
            tooltip="Close"
            testID={`overlay-close-${props.cellId}`}
            onPress={() => actions.onClose()}
          >
            <Icon name="close" size={14} testID={`icon-overlay-close-${props.cellId}`} />
          </Button>
        </View>
      </View>

      {/* Bottom bar: Play/Pause, seek bar, time and Single Mode. */}
      <View
        class="absolute right-1 bottom-1 left-1 flex-row items-center gap-2 rounded-(--radius) bg-overlay-surface px-2 py-1"
        style={{ pointerEvents: "auto", zIndex: 50 }}
      >
        <Button
          variant="secondary"
          size="icon"
          class="size-6"
          accessibilityLabel={cellNow()?.paused ? "Play" : "Pause"}
          tooltip={cellNow()?.paused ? "Play" : "Pause"}
          testID={`overlay-play-pause-${props.cellId}`}
          onPress={() => actions.onPlayPause()}
        >
          <Icon
            name={cellNow()?.paused ? "play" : "pause"}
            size={14}
            testID={`icon-overlay-play-pause-${props.cellId}`}
          />
        </Button>
        <View class="min-w-24 flex-1">
          <Slider
            value={displayedSliderValue()}
            min={0}
            max={SEEK_SLIDER_MAX}
            step={1}
            accessibilityLabel="Seek cell position"
            testID={`overlay-seek-${props.cellId}`}
            onChange={({ value }) => sliderChanged(value)}
            onChangeEnd={({ value }) => sliderCommitted(value)}
          />
        </View>
        <Text testID={`overlay-time-${props.cellId}`} class="text-[10px] text-overlay-text">
          {`${formatClock(displayedTimeMs())}/${formatClock(cellNow()?.durationMs ?? 0)}`}
        </Text>
        <Button
          variant="secondary"
          size="icon"
          class="size-6"
          accessibilityLabel="Toggle single mode for cell"
          tooltip="Single mode"
          testID={`overlay-single-${props.cellId}`}
          onPress={() => actions.onSingleMode()}
        >
          <Icon name="maximize" size={14} testID={`icon-overlay-single-${props.cellId}`} />
        </Button>
      </View>
    </View>
  );
}

/**
 * The stage body rendered inside `AppShell`'s own `flex-1` wrapper `View` (a
 * direct JSX child of the root column so `flex-1` stretches it cleanly).
 */
export function PlaybackCanvasStage(props: PlaybackCanvasProps) {
  const cells = () => props.controller.view().cells;
  /**
   * Whether the global control capsule is on screen (issue #89). It starts
   * hidden: the shipped window is the videos, and the one bar that controls
   * them all only comes down when the pointer reaches the top of the player.
   *
   * A `linkedSignal` over the cell COUNT: the reveal state belongs to one set
   * of videos, so any change to how many cells are on the stage (a drop, a
   * close, Close All) starts it hidden again, while the `set`s from the pointer
   * handlers hold between those changes.
   */
  const stageCellCount = computed(() => props.controller.view().cells.length);
  const topControlsVisible = linkedSignal(() => {
    stageCellCount();
    return false;
  });
  /** The pending hide grace, `null` when none is running. */
  let hideTimer: number | null = null;

  const cancelHide = (): void => {
    if (hideTimer === null) return;
    clearTimeout(hideTimer);
    hideTimer = null;
  };

  const scheduleHide = (): void => {
    cancelHide();
    hideTimer = setTimeout(() => {
      hideTimer = null;
      topControlsVisible.set(false);
    }, TOP_CONTROLS_HIDE_GRACE_MS);
  };

  /**
   * Show the bar, and keep it up while the pointer is near it.
   *
   * The bar is rendered only inside `<If when={cells().length > 0 &&
   * topControlsVisible()}>`, so hiding it UNMOUNTS it: no invisible layer is
   * left over the videos to swallow a press, a drag or a tooltip (issue #89).
   */
  const revealTopControls = (): void => {
    cancelHide();
    if (cells().length === 0) return;
    topControlsVisible.set(true);
  };

  /**
   * The canvas's own pointer position, in points from its top-left corner
   * (`event.position`, already relative to this stage, which covers it exactly).
   * Inside the top band reveals; below the hysteresis it schedules the hide.
   */
  const trackPointer = (event: MouseEvent): void => {
    if (cells().length === 0) return;
    if (event.position.y >= 0 && event.position.y <= TOP_CONTROLS_REVEAL_BAND_PT) {
      revealTopControls();
      return;
    }
    if (event.position.y > TOP_CONTROLS_REVEAL_BAND_PT + TOP_CONTROLS_HYSTERESIS_PT) {
      scheduleHide();
    }
  };

  // The hide grace must never outlive this stage.
  cleanup(() => cancelHide());

  /**
   * At least one healthy cell is unpaused — the group toggle then pauses
   * everything. The predicate matches what `playback.playPauseAll` actually
   * targets (`hasVideo`: a source that opened AND did not fail), so a cell left
   * unpaused by a load error can never make the button say "Pause all" while
   * the action plays the healthy cells (review L1).
   */
  const anyCellPlaying = (): boolean =>
    props.controller
      .view()
      .cells.some((cell) => cell.sourceId !== "" && cell.error === null && !cell.paused);
  /** Every open cell is muted (the initial state, `video_defaults/muted`). */
  const everyCellMuted = (): boolean => {
    const open = props.controller.view().cells.filter((cell) => cell.sourceId !== "");
    return open.length > 0 && open.every((cell) => cell.muted);
  };

  return (
    <View
      class="absolute inset-0 bg-video-bg"
      onMouseMove={(event) => trackPointer(event)}
      onMouseLeave={() => {
        if (cells().length > 0) scheduleHide();
      }}
    >
      {/* The window's own drag band (ADR 0036): a hidden title bar leaves no
          system title bar to grab, and a press on `canvas-hit-c1` (which has an
          `onPress`) would otherwise stop the implicit hidden-bar drag. It sits
          BELOW the revealed top bar (60), so the bar's controls still take
          their own press; pressing the band drags the window, as the system
          title bar would. File drops still reach the canvas: this View has no
          `onFileDrop`, so the nearest handler above it (`playback-canvas`)
          takes them.

          It is also a SIBLING-level claim, so with cells open the band lives
          inside each cell (`canvas-window-drag-strip-<cell>`, below that
          cell's own bars at 50) — a stage-level band here would cover every
          cell's top bar buttons, which is exactly what it must not do. This one
          covers the empty canvas, where there is no cell to carry it. */}
      <If when={cells().length === 0 && (props.windowDragStripPt ?? 0) > 0}>
        <View
          testID="canvas-window-drag-strip"
          desktop={{ windowDrag: true }}
          style={{
            position: "absolute",
            top: 0,
            left: 0,
            right: 0,
            height: Math.round(props.windowDragStripPt ?? 0),
            zIndex: 40,
            pointerEvents: "auto",
          }}
        />
      </If>

      <Each of={cells()} key={(cell) => cell.cellId}>
        {(cell) => (
          <CanvasCell
            controller={props.controller}
            cellId={cell().cellId}
            nativeViews={props.nativeViews}
            windowDragStripPt={props.windowDragStripPt ?? 0}
            topControlsVisible={topControlsVisible}
          />
        )}
      </Each>

      {/* The top hover anchor (issue #89): a pure geometry probe. It is
          `pointerEvents: "none"`, so it takes no press and never blocks a
          cell's own top bar; `app.hover("id:canvas-top-hover-zone")` puts the
          pointer at the canvas's horizontal centre 36 pt down, inside the
          80 pt reveal band. */}
      <View
        testID="canvas-top-hover-zone"
        class="absolute top-0 right-0 left-0"
        style={{ height: TOP_HOVER_ZONE_HEIGHT_PT, pointerEvents: "none", zIndex: 1 }}
      />

      <If when={cells().length === 0}>
        {/* GridPlayer's `EmptyCell` (ADR 0032): a dashed frame on the dark
            canvas, a large centred `+` and one line of guidance. No card: the
            canvas itself is the surface. */}
        <View class="absolute inset-0 items-center justify-center bg-video-bg p-8">
          <View
            class="relative w-[520px] max-w-full items-center justify-center gap-5 rounded-(--radius) border border-dashed border-border p-10"
            style={{ pointerEvents: "auto", zIndex: 50 }}
          >
            {/* The empty state's one Settings entrance (issue #87): the shipped
                window carries no persistent chrome over playing videos, so a
                fresh window offers the gear here and `⌘,` everywhere else. */}
            <If when={props.onOpenSettings !== undefined}>
              <View class="absolute top-2 right-2">
                <Button
                  variant="outline"
                  size="icon"
                  class="size-8"
                  testID="shell-open-settings"
                  accessibilityLabel="Open Settings"
                  tooltip="Settings… (⌘,)"
                  onPress={() => props.onOpenSettings?.()}
                >
                  <Icon name="settings" size={16} testID="icon-shell-open-settings" />
                </Button>
              </View>
            </If>
            <Button
              variant="outline"
              size="icon"
              class="size-16 rounded-full"
              testID="canvas-open-files"
              accessibilityLabel="Open Videos"
              tooltip="Open video files…"
              onPress={() => props.onOpenFiles()}
            >
              <Icon name="plus" size={32} />
            </Button>
            <View class="items-center gap-2">
              <Text class="text-center text-sm text-overlay-text">
                Click + to open videos, or add a folder or playlist
              </Text>
              <Text class="rounded-(--radius) bg-overlay-surface px-3 py-1 text-center text-xs text-overlay-text">
                Local files only — GridPlayer .gpls playlists open here too
              </Text>
            </View>
            <View class="flex-row flex-wrap items-center justify-center gap-2">
              <Button
                variant="outline"
                size="sm"
                testID="canvas-open-folder"
                accessibilityLabel="Open Video Folder"
                onPress={() => props.onOpenFolder()}
              >
                <Icon name="folder-open" size={14} />
                <Text>Open Folder…</Text>
              </Button>
              <Button
                variant="outline"
                size="sm"
                testID="canvas-open-playlist"
                accessibilityLabel="Open Playlist"
                onPress={() => props.onOpenPlaylist()}
              >
                <Icon name="list-video" size={14} />
                <Text>Open Playlist…</Text>
              </Button>
            </View>
          </View>
        </View>
      </If>

      <If when={cells().length > 0 && topControlsVisible()}>
        {/* The global player controls (issue #89): one centered floating bar at
            the TOP edge of the canvas, holding the two group toggles, the
            summary sentence and Close All. Hidden — unmounted — until the
            pointer reaches the top band (ADR 0035), so at rest the videos have
            the whole canvas: no capsule pinned to a corner, no invisible layer
            over a cell's bars. The outer wrapper takes no press (and, being
            `pointerEvents: "none"`, no hover either); only the capsule inside
            it does. */}
        <View
          style={{
            position: "absolute",
            top: 10,
            left: 0,
            right: 0,
            alignItems: "center",
            zIndex: 60,
            pointerEvents: "none",
          }}
        >
          <View
            testID="playback-summary-pill"
            class="flex-row items-center gap-2 rounded-(--radius) bg-overlay-surface px-2 py-1"
            style={{ pointerEvents: "auto", zIndex: 60 }}
            onMouseMove={() => revealTopControls()}
          >
            <Button
              variant="secondary"
              size="icon"
              class="size-6"
              testID="canvas-toggle-all-playback"
              accessibilityLabel={anyCellPlaying() ? "Pause all videos" : "Play all videos"}
              tooltip={anyCellPlaying() ? "Pause all videos" : "Play all videos"}
              onPress={() => props.onToggleAllPause?.()}
            >
              <Icon
                name={anyCellPlaying() ? "pause" : "play"}
                size={14}
                testID="icon-canvas-toggle-all-playback"
              />
            </Button>
            <Button
              variant="secondary"
              size="icon"
              class="size-6"
              testID="canvas-toggle-all-mute"
              accessibilityLabel={everyCellMuted() ? "Unmute all videos" : "Mute all videos"}
              tooltip={everyCellMuted() ? "Unmute all videos" : "Mute all videos"}
              onPress={() => props.onToggleAllMute?.()}
            >
              <Icon
                name={everyCellMuted() ? "volume-x" : "volume-2"}
                size={14}
                testID="icon-canvas-toggle-all-mute"
              />
            </Button>
            <Text testID="playback-canvas-summary" class="text-xs text-overlay-text">
              {props.controller.view().summaryText}
            </Text>
            <Button
              variant="secondary"
              size="sm"
              class="h-6 px-1.5"
              testID="shell-close-all"
              accessibilityLabel="Close All Videos"
              onPress={() => props.controller.closeAll()}
            >
              <Icon name="circle-x" size={13} testID="icon-shell-close-all" />
              <Text class="text-xs">Close All</Text>
            </Button>
          </View>
        </View>
      </If>
    </View>
  );
}

/** Standalone wrapper when a host mounts `PlaybackCanvas` directly. */
export function PlaybackCanvas(props: PlaybackCanvasProps) {
  return (
    <View
      testID="playback-canvas"
      class="relative flex-1 overflow-hidden rounded-(--radius) border border-border bg-video-bg"
      onLayout={(event) =>
        props.controller.setContainerSize(event.bounds.size.width, event.bounds.size.height)
      }
    >
      <PlaybackCanvasStage
        controller={props.controller}
        nativeViews={props.nativeViews}
        onOpenFiles={props.onOpenFiles}
        onOpenFolder={props.onOpenFolder}
        onOpenPlaylist={props.onOpenPlaylist}
        {...(props.onOpenSettings !== undefined ? { onOpenSettings: props.onOpenSettings } : {})}
        {...(props.onToggleAllPause !== undefined ? { onToggleAllPause: props.onToggleAllPause } : {})}
        {...(props.onToggleAllMute !== undefined ? { onToggleAllMute: props.onToggleAllMute } : {})}
      />
    </View>
  );
}
