// The playback canvas's controller (issue #79): the one owner of the root
// shell's cells.
//
// # What it owns
//
// - **The cells**: an ordered list of `c1`, `c2`, … (deterministic ids, so
//   `overlay-play-pause-c1` is a stable selector), each with its own source,
//   its list and its cached status.
// - **A private grid layout**: one `GridEngine` handle per controller, never
//   `src/features/grid/gridStore.ts`'s module handle, so the canvas and the
//   grid spike can never share layout state. It is created on the first cell,
//   so an idle shell mount touches no Rust layout at all.
// - **The bridge calls**: open/close/transport/loop/status, all through
//   `PlaybackBridge` (the real `VideoGrid` in production, a pure simulation in
//   memory).
// - **The active-cell store**: `setCells`/`onCellLoaded`/`onCellClosed`/
//   `setActiveCell`/`setCellActionState` mirror every cell, so the menus, the
//   keymap and the context menus drive real playing cells. The store is only
//   reset when the **last** canvas unmounts (a test host may mount two).
//
// # What it never does
//
// - No JS timer loop for A-B looping: the jump is the Rust worker's exact seek
//   (ADR `0002`); `setLoopRange` only stores bounds.
// - No blocking mpv call: every transport method is async on the Rust side and
//   `statuses()` reads cached atomics.
// - No `gpuView` and no libmpv at all while there are zero cells: the layout
//   handle, `statuses()` and `testMedia()` are only reached once a cell exists
//   (or a startup clip asked for one). `App.test.tsx` and `App.stubs.test.tsx`
//   mount with zero cells exactly as before.
//
// # Opening is batched
//
// A real `openSource` creates an mpv core, its render context and two threads,
// which is tens of milliseconds each. Opens therefore run **one per macrotask**
// through a `setTimeout(0)` chain that a generation counter and `dispose` can
// cancel: `Close All` never opens a source afterwards.

import { type Accessor, signal } from "nsh";
import { GridEngine } from "player-core";

import {
  actionStateSnapshot,
  actionUiState,
  onCellClosed,
  onCellLoaded,
  resetActionStore,
  setActionUiState,
  setActiveCell,
  setCellActionState,
  setCells,
} from "../../runtime/activeCellStore";
import type { ActionEngine, CellPicturePatch } from "../../runtime/actionTypes";
import type {
  GridAction,
  GridApplyResult,
  GridDefaults,
  GridSnapshot,
} from "../grid/types";
import { EMPTY_CELL_STATE } from "../overlay";
import type { CellOverlayActions, CellOverlayState } from "../overlay";
import type { PlaylistOpenResult, PlaylistVideoEntry } from "../settings/types";
import {
  type PlaybackBridge,
  type PlaybackOpenOptions,
  type SourceStatusWire,
  clampedNumber,
  finiteNumber,
  titleFromUri,
  toLocalPath,
} from "./PlaybackBridge";

/** The paragraph a grid with no cells shows. */
export const READY_SUMMARY = "Ready — open videos or a playlist to start watching";

/** How often a live canvas reads the bridges' cached statuses. */
const STATUS_INTERVAL_MS = 500;

/** How long an optimistic transport value wins over a status that lags one
 * tick behind (the Rust observers confirm within one event tick). */
const OPTIMISTIC_WINDOW_MS = 1_200;

/** One cell as the canvas reads it. */
export interface PlaybackCellView {
  /** `c1`, `c2`, … — the cell's stable id and the `testID` suffix. */
  cellId: string;
  /** The file's name, for the overlay's title bar. */
  title: string;
  /** The file being played, as the shell was given it. */
  uri: string;
  /** The bridge's source id, `""` while nothing is open. */
  sourceId: string;
  /** Whether the cell plays one entry of a list. */
  isList: boolean;
  /** How many entries the list has (`0` or `1` for a single file). */
  listLength: number;
  /** Which entry is playing (`0`-based). */
  listIndex: number;
  /** A source open is queued or running. */
  loading: boolean;
  /** Why the cell failed, `null` when healthy. */
  error: string | null;
  positionMs: number;
  durationMs: number;
  paused: boolean;
  muted: boolean;
  volumePercent: number;
  rate: number;
  sourceWidth: number;
  sourceHeight: number;
  framesRendered: number;
  /** Whether the file has loaded (`framesRendered` needs a visible view). */
  loaded: boolean;
  /** Selected audio track id (`null` when disabled or unknown). */
  audioTrack: number | null;
  /** Selected subtitle track id (`null` when disabled or unknown). */
  subtitleTrack: number | null;
}

/** Everything the canvas draws from. */
export interface PlaybackViewState {
  /** The cells, in layout order. */
  cells: PlaybackCellView[];
  /** The private layout's latest snapshot, `null` before the first cell. */
  grid: GridSnapshot | null;
  /**
   * The canvas size in points the controller was last given (`0` before the
   * first `onLayout`). The canvas needs it when it draws a cell the layout has
   * not named yet: without it the only honest fallback was a magic `320×180`
   * placeholder box in the top-left corner (issue #89).
   */
  containerWidth: number;
  containerHeight: number;
  /** A human sentence for the status card (`"4 videos playing"`). */
  summaryText: string;
  /** The one machine-readable line the visual test reads:
   * `sources=<n> loaded=<n> frames=<yes|no> playing=<n>`, `""` with no cells. */
  engineStatus: string;
}

/** The layout port: the real `GridEngine`, or a recording stand-in in a test. */
export interface GridLayoutPort {
  create(gridStateJson: string | null): string;
  /** Apply one action; the new snapshot, or `null` when the layout refused. */
  apply(handle: string, action: GridAction): GridSnapshot | null;
  snapshot(handle: string): GridSnapshot;
  /** The layout's `.gpls` `grid_state` JSON (a Save writes it). */
  stateJson(handle: string): string;
  destroy(handle: string): void;
}

/** One entry the shell asks the canvas to open. */
export interface PlaybackOpenEntry {
  /** A local path or `file://` URL. */
  uri: string;
  /** The title (defaults to the file's name). */
  title?: string;
  /** Every entry of the cell's list (defaults to this entry alone). */
  list?: string[];
  /** Which list entry to start on. */
  listIndex?: number;
  /** Per-entry settings from a `.gpls` (`rate`, `volume`, `muted`,
   * `end_action`). */
  rate?: number;
  volumePercent?: number;
  muted?: boolean;
  /** The entry's `end_action` string (`loop_file` unless the file says
   * otherwise). */
  endAction?: string;
}

/** What the controller is created with. */
export interface PlaybackControllerDeps {
  /** The real bridge or the in-memory one. */
  bridge: PlaybackBridge;
  /** The mount-fixed playback configuration. */
  config?: PlaybackControllerConfig;
  /** The layout port (default: the real Rust `GridEngine`). */
  layout?: GridLayoutPort;
  /** The context menu's opener (production wires `showCellContextMenu`). */
  onContextMenu?: (cellId: string, at: { x: number; y: number }) => void;
  /** The document changed (open/close/list switch): the shell mirrors it into
   * the playlist session so Save writes what is on screen. */
  onDocumentChange?: () => void;
  /** Kept for diagnostics: a bridge refusal or a malformed plan. */
  notify?: (text: string) => void;
  /** Called right before a cell is closed so `closedVideos` can record it. */
  onCellClosedRecord?: (info: { cellId: string; uri: string; title: string }) => void;
}

/** The config `ShellDeps` hands the controller. */
export interface PlaybackControllerConfig {
  /** `ao=null` + `mute=yes` (every automated run). */
  silent?: boolean;
  /** The decode policy (`no` for the software baseline). */
  hwdec?: string;
  /** The decoder's lookahead pool (`0`). */
  hwdecExtraFrames?: string;
  /** The initial volume in percent (default 100). */
  volumePercent?: number;
  /** The volume cap (default 100, clamped to 100–200). */
  volumeMaxPercent?: number;
  /** Whether a new cell starts muted (**the** fallback when no live getter is
   * given; `defaultMuted` wins when the shell passes one). */
  muted?: boolean;
  /**
   * The LIVE initial-mute policy, asked once per new cell (issue #87, review
   * M1). The shell passes `() => settings.value("video_defaults/muted") !==
   * false`, so toggling *Start new videos muted* in Settings affects the videos
   * opened afterwards in the same session instead of only after a restart.
   * A `.gpls` entry that names its own `muted` still wins per cell.
   */
  defaultMuted?: () => boolean;
  /** Live default volume percent getter (queried when opening new cells). */
  defaultVolumePercent?: () => number;
  /** Live default volume cap getter (queried when opening new cells). */
  defaultVolumeMaxPercent?: () => number;
  /**
   * The LIVE decode policy getter, queried once per cell open so switching
   * Hardware/Software decoding in Settings applies to newly opened cells
   * without restarting the app (issue #99).
   */
  getDecodePolicy?: () => { hwdec?: string; hwdecExtraFrames?: string };
}

/** One cell's record (never handed out: `view()` publishes copies). */
interface CellRecord {
  cellId: string;
  title: string;
  uri: string;
  list: string[];
  listIndex: number;
  sourceId: string;
  options: PlaybackOpenOptions;
  rate: number | null;
  loading: boolean;
  error: string | null;
  loaded: boolean;
  loadedReported: boolean;
  eofHandled: boolean;
  positionMs: number;
  durationMs: number;
  paused: boolean;
  muted: boolean;
  volumePercent: number;
  rateNow: number;
  sourceWidth: number;
  sourceHeight: number;
  framesRendered: number;
  audioTrack: number | null;
  subtitleTrack: number | null;
  /** `Date.now()` until which the local transport values win over a status
   * that may still be one event tick old. */
  optimisticUntil: number;
  /** The `w:h` shape already reported to the layout (avoids re-applying it). */
  shapeKey: string;
  /** The end-of-file action the cell opened with, and the one the menu changes.
   * `loop_file` opens the source with `loop-file=inf`; anything else opens it
   * with `loop-file=no` (the canvas runs no automatic list navigation). */
  endAction: string;
  /** The volume cap this cell enforces (`video_defaults/volume_max`, or the
   * value the Maximum Volume menu set), 100–200. */
  volumeMaxPercent: number;
}

/** The end actions a `.gpls` entry may carry (`VideoEndAction`'s strings). */
const END_ACTIONS = new Set([
  "loop_file",
  "next_file",
  "previous_file",
  "shuffle_file",
  "pause",
  "stop",
  "close",
]);

/** How many canvases are mounted: the store is reset only on the last one. */
let liveCanvases = 0;

/** The controller the shell mounts. */
export interface PlaybackController {
  /** Whether a `gpuView` may be mounted for a cell. */
  readonly nativeViews: boolean;
  /** The cells, the layout and the two status lines. */
  readonly view: Accessor<PlaybackViewState>;
  /** The engine half of the action registry, keyed by **cell** id. */
  readonly actionEngine: Partial<ActionEngine>;
  /** The volume cap a cell's overlay slider may reach. */
  readonly volumeMaxPercent: number;

  /** Whether this id names a canvas cell (the action registry's router). */
  hasCell(id: string): boolean;
  /** Make one cell the Active Cell (a press anywhere on it). */
  focusCell(cellId: string): void;
  /** One cell's view, or `undefined` once it closed. */
  cellView(cellId: string): PlaybackCellView | undefined;
  /** The cell's overlay state (the canvas pushes it in on every update). */
  overlayState(cellId: string): CellOverlayState;
  /** The callbacks one cell's overlay runs. */
  overlayActions(cellId: string): CellOverlayActions;
  /** Called after every change that can affect a cell's overlay. */
  onUpdate(listener: () => void): () => void;

  /** From the canvas's `onLayout`, in points. */
  setContainerSize(width: number, height: number): void;
  /** Open plain local paths, one cell each (a drop, a startup clip). */
  openLocalPaths(paths: readonly string[]): void;
  /** Apply an intake plan (`{ placements: [...] }`) defensively. */
  applyIntakePlan(plan: unknown): void;
  /** Open a `.gpls` document's local videos into cells and adopt its layout. */
  loadPlaylist(result: PlaylistOpenResult): void;
  /** Adopt a `.gpls` `grid_state` object. */
  applyGridState(gridState: Record<string, unknown> | null): void;

  /** Start the Active session card's own audio controls on the active cell. */
  setActiveMuted(muted: boolean): void;
  /** And its volume. */
  setActiveVolume(percent: number): void;
  /** Play/pause the active cell (the card has no such control; the menus do). */
  toggleActivePause(): void;
  /** Mute every open cell, or unmute them all when every one is already muted.
   * The canvas's global mute button is the one caller (issue #87): it is a
   * group toggle like GridPlayer's, never a per-cell flip. */
  toggleAllMuted(): void;

  /** The open cells' positions by URI (a Save's `snapshotPositions`). */
  positionByUri(): Record<string, number>;
  /** The layout's `.gpls` `grid_state` as the codec wrote it, `null` before
   * the first cell (a Save writes nothing then). */
  gridStateJson(): string | null;

  /** Open the startup clips / playlist once (never on an idle mount). */
  runStartupAutoOpen(config: {
    testClips: number;
    playlistPath: string | null;
    openPlaylist: (path: string) => void;
  }): void;

  /** Release everything this controller owns. Idempotent. */
  dispose(): void;

  // -- the shell's own hands (Close All, a cell's menu) ------------------
  closeCell(cellId: string): void;
  closeAll(): void;
  seekAbsolute(cellId: string, positionMs: number, exact: boolean): void;
  setLoopRange(cellId: string, startMs: number | null, endMs: number | null): void;
  nextFile(cellId: string): void;
  previousFile(cellId: string): void;
  toggleSingleModeForCell(cellId: string): void;
  applyLayout(actionJson: string): void;
  setPicture(cellId: string, patch: CellPicturePatch): void;
  loadExternalSubtitle(cellId: string, path: string): void;
  setSingleMode(cellId: string | null): void;
}

/**
 * Create the canvas's controller. No native handle is created here: the first
 * cell creates the layout, the first open creates a source.
 */
export function createPlaybackController(deps: PlaybackControllerDeps): PlaybackController {
  const layout = deps.layout ?? defaultGridLayout();
  const config = deps.config ?? {};
  const volumeMaxPercent = Math.round(
    Math.min(Math.max(config.volumeMaxPercent ?? 100, 100), 200),
  );
  const baseOptions: PlaybackOpenOptions = {
    silent: config.silent ?? false,
    loopFile: "inf",
    volumePercent: config.volumePercent ?? 100,
    muted: config.muted ?? false,
    volumeMaxPercent,
    ...(config.hwdec !== undefined ? { hwdec: config.hwdec } : {}),
    ...(config.hwdecExtraFrames !== undefined
      ? { hwdecExtraFrames: config.hwdecExtraFrames }
      : {}),
  };

  /**
   * The default mute for the cell being created (issue #87, review M1). The
   * shell's live getter is asked at every open, so a Settings change takes
   * effect from the next cell on; without one the frozen `config.muted` is the
   * policy, exactly as before.
   */
  function defaultMutedNow(): boolean {
    const live = config.defaultMuted;
    if (live === undefined) return baseOptions.muted === true;
    try {
      return live() === true;
    } catch {
      // A getter that cannot answer must never break opening a cell: fall back
      // to the frozen policy it was meant to refine.
      return baseOptions.muted === true;
    }
  }

  function defaultVolumeMaxPercentNow(): number {
    const live = config.defaultVolumeMaxPercent;
    if (live === undefined) return volumeMaxPercent;
    try {
      const value = live();
      if (!Number.isFinite(value)) return volumeMaxPercent;
      return Math.round(Math.min(Math.max(value, 100), 200));
    } catch {
      return volumeMaxPercent;
    }
  }

  function defaultVolumePercentNow(): number {
    const live = config.defaultVolumePercent;
    const fallback = baseOptions.volumePercent ?? 100;
    if (live === undefined) return fallback;
    try {
      const value = live();
      if (!Number.isFinite(value)) return fallback;
      return Math.max(value, 0);
    } catch {
      return fallback;
    }
  }

  const cells = new Map<string, CellRecord>();
  const order: string[] = [];
  const listeners = new Set<() => void>();
  const state = signal<PlaybackViewState>({
    cells: [],
    grid: null,
    containerWidth: 0,
    containerHeight: 0,
    summaryText: READY_SUMMARY,
    engineStatus: "",
  });

  let nextSerial = 0;
  let layoutHandle: string | null = null;
  let gridSnapshot: GridSnapshot | null = null;
  /** A `.gpls` `grid_state` this controller adopted before it had a layout
   * handle. The next `createLayout` consumes it, so opening a playlist as the
   * **first** action still adopts the file's saved layout (H1). */
  let pendingGridStateJson: string | null = null;
  let containerWidth = 0;
  let containerHeight = 0;
  let statusTimer: number | null = null;
  /** The cell ids whose open is queued, in order. */
  let pendingOpens: string[] = [];
  let openTimer: number | null = null;
  let generation = 0;
  let disposed = false;
  let startupDone = false;
  let lastSignature = "";

  liveCanvases += 1;

  // -- notifications ---------------------------------------------------

  function notify(): void {
    for (const listener of [...listeners]) {
      try {
        listener();
      } catch {
        // A listener that throws must not stop the others.
      }
    }
  }

  function publish(): void {
    const views: PlaybackCellView[] = order
      .map((cellId) => cells.get(cellId))
      .filter((cell): cell is CellRecord => cell !== undefined)
      .map(toView);
    const signature = `${views.length}|${views
      .map(
        (cell) =>
          `${cell.cellId},${cell.uri},${cell.title},${cell.sourceId},${cell.loaded},` +
          `${cell.loading},${cell.error ?? ""},${cell.isList},${cell.listLength},` +
          `${cell.listIndex},${cell.positionMs},${cell.durationMs},${cell.paused},` +
          `${cell.muted},${cell.volumePercent},${cell.rate},` +
          `${cell.sourceWidth}x${cell.sourceHeight},${cell.framesRendered}`,
      )
      .join(";")}|${containerWidth}x${containerHeight}|${gridSignature()}`;
    if (signature === lastSignature) return;
    lastSignature = signature;
    state.set({
      cells: views,
      grid: gridSnapshot,
      containerWidth,
      containerHeight,
      summaryText: summaryFor(views),
      engineStatus: engineStatusFor(views),
    });
  }

  /**
   * The layout's geometry as part of the publish signature (issue #89).
   *
   * The cell COUNT alone was not enough: `setContainerSize` and every other
   * layout action that only moved a rectangle (a resize, a weight, Single Mode's
   * strip) left the count identical, so the signature matched, `state.set`
   * never ran and every `cellStyle` binding kept the previous rectangle — the
   * canvas drew cells in the old size until something else changed.
   */
  function gridSignature(): string {
    if (gridSnapshot === null) return "no-grid";
    const rects = gridSnapshot.cells
      .map(
        (cell) =>
          `${cell.slotKey},${cell.videoId ?? ""},${cell.rect.x},${cell.rect.y},` +
          `${cell.rect.w},${cell.rect.h},${cell.zIndex}`,
      )
      .join(";");
    return `${gridSnapshot.width}x${gridSnapshot.height}:${rects}`;
  }

  /** Publish, then tell every mounted cell to push its overlay state. */
  function refresh(): void {
    publish();
    notify();
  }

  // -- the layout ------------------------------------------------------

  function createLayout(gridStateJson: string | null): string {
    // A saved grid state adopted before the first cell is what the first
    // layout is built from; it is consumed exactly once (the rule ADR 0030 §5
    // records), so a later user layout action starts from the layout in force.
    const initial = gridStateJson ?? pendingGridStateJson;
    pendingGridStateJson = null;
    layoutHandle = layout.create(initial);
    const handle = layoutHandle;
    if (containerWidth > 0 && containerHeight > 0) {
      layout.apply(handle, {
        type: "setContainerSize",
        width: containerWidth,
        height: containerHeight,
      });
    }
    layout.apply(handle, { type: "setVideos", videoIds: [...order] });
    gridSnapshot = layout.snapshot(handle);
    syncSingleMode();
    return handle;
  }

  function applyGrid(action: GridAction): void {
    if (disposed) return;
    const handle = layoutHandle ?? createLayout(null);
    const snapshot = layout.apply(handle, action);
    if (snapshot !== null) gridSnapshot = snapshot;
    syncSingleMode();
  }

  /** Keep the menus' Single Mode checkmark in step with the layout. */
  function syncSingleMode(): void {
    if (gridSnapshot === null) return;
    const next = {
      active: gridSnapshot.singleMode.active,
      videoId: gridSnapshot.singleMode.videoId,
    };
    const current = actionUiState().singleMode;
    if (current.active !== next.active || current.videoId !== next.videoId) {
      setActionUiState({ singleMode: next });
    }
  }

  /**
   * Give the private layout the cells that exist now.
   *
   * It must NOT early-return on a missing handle while there is a cell: that
   * was the first-frame bug this issue fixes (ADR 0035). `addCells` calls this
   * before `publish()`, so the early return left `gridSnapshot` `null` for the
   * first cell and the canvas fell back to its `320×180` placeholder until mpv
   * reported the source's shape ~2.4 s later. `applyGrid` creates the layout
   * (`createLayout`) and that applies the known container size first, so the
   * very first published snapshot already holds the full canvas rectangle.
   */
  function syncVideos(): void {
    if (layoutHandle === null && order.length === 0) return;
    applyGrid({ type: "setVideos", videoIds: [...order] });
  }

  // -- the active-cell store -------------------------------------------

  function syncSlots(): void {
    setCells([...order]);
  }

  function syncStore(): void {
    for (const cell of cells.values()) setCellActionState(cell.cellId, actionStateFor(cell));
    if (gridSnapshot !== null) {
      setActionUiState({
        grid: {
          mode: gridSnapshot.mode,
          resolvedMode: gridSnapshot.resolvedMode,
          isFit: gridSnapshot.isFit,
          isLinked: gridSnapshot.isLinked,
          size: gridSnapshot.size,
          rows: gridSnapshot.rows,
          cols: gridSnapshot.cols,
        },
        singleMode: {
          active: gridSnapshot.singleMode.active,
          videoId: gridSnapshot.singleMode.videoId,
        },
      });
    }
  }

  // -- opening ---------------------------------------------------------

  function drainOpens(): void {
    if (disposed) return;
    const cellId = pendingOpens.shift();
    if (cellId === undefined) {
      openTimer = null;
      const first = order[0];
      if (first !== undefined) setActiveCell(first);
      refresh();
      return;
    }
    const cell = cells.get(cellId);
    if (cell !== undefined) openRecord(cell);
    openTimer = setTimeout(() => {
      openTimer = null;
      drainOpens();
    }, 0);
  }

  function scheduleOpens(cellIds: readonly string[]): void {
    if (disposed || cellIds.length === 0) return;
    pendingOpens.push(...cellIds);
    if (openTimer === null) {
      openTimer = setTimeout(() => {
        openTimer = null;
        drainOpens();
      }, 0);
    }
    refresh();
  }

  function cancelOpens(): void {
    generation += 1;
    pendingOpens = [];
    if (openTimer !== null) {
      clearTimeout(openTimer);
      openTimer = null;
    }
  }

  function openRecord(cell: CellRecord): void {
    if (disposed || !cells.has(cell.cellId)) return;
    // The old source goes first: `SourceRegistry::close` removes it from the
    // registry before it joins the threads, so the renderer's lookup fails
    // safely (the same order `SpikeScreen.closeVideos` uses).
    if (cell.sourceId !== "") {
      try {
        deps.bridge.closeSource(cell.sourceId);
      } catch {
        // A source that is already gone is not an error here.
      }
      cell.sourceId = "";
    }
    // The end action chosen for this cell (or the one it opened with) is what
    // the new source opens with: `loop_file` repeats, everything else stops at
    // the end. This also applies an end action picked before the open.
    let liveDecode: { hwdec?: string; hwdecExtraFrames?: string } = {};
    if (config.getDecodePolicy !== undefined) {
      try {
        liveDecode = config.getDecodePolicy();
      } catch {
        liveDecode = {};
      }
    }
    cell.options = {
      ...cell.options,
      ...(liveDecode.hwdec !== undefined ? { hwdec: liveDecode.hwdec } : {}),
      ...(liveDecode.hwdecExtraFrames !== undefined
        ? { hwdecExtraFrames: liveDecode.hwdecExtraFrames }
        : {}),
      loopFile: cell.endAction === "loop_file" ? "inf" : "no",
    };
    cell.loading = true;
    cell.error = null;
    cell.loaded = false;
    cell.loadedReported = false;
    cell.eofHandled = false;
    cell.positionMs = 0;
    cell.durationMs = 0;
    cell.framesRendered = 0;
    cell.sourceWidth = 0;
    cell.sourceHeight = 0;
    cell.shapeKey = "";

    const local = toLocalPath(cell.uri);
    if (local === null) {
      cell.loading = false;
      cell.error = "Streaming URLs are not supported (local files only)";
      syncStore();
      refresh();
      return;
    }
    try {
      cell.sourceId = deps.bridge.openSource(local, cell.options);
    } catch (error) {
      cell.loading = false;
      cell.error = error instanceof Error ? error.message : String(error);
      syncStore();
      refresh();
      return;
    }

    if (cell.rate !== null) {
      try {
        deps.bridge.setRate(cell.sourceId, cell.rate);
      } catch {
        // Best effort: the cell still plays at the default rate.
      }
    }

    cell.optimisticUntil = Date.now() + OPTIMISTIC_WINDOW_MS;
    if (!cell.loadedReported) {
      onCellLoaded(cell.cellId, false);
      cell.loadedReported = true;
    }
    syncStore();
    startStatusTimer();
    pollStatuses();
    refresh();
  }

  function addCells(
    entries: readonly PlaybackOpenEntry[],
    notifyDocument = true,
  ): string[] {
    const created: string[] = [];
    for (const entry of entries) {
      const local = toLocalPath(entry.uri);
      if (local === null) continue;
      nextSerial += 1;
      const cellId = `c${nextSerial}`;
      const list = listOf(entry, local);
      // The default mute is read for THIS cell (a live getter wins over the
      // frozen `baseOptions.muted`), and a `.gpls` entry's own `muted` wins
      // over both.
      const muted = entry.muted ?? defaultMutedNow();
      const cellVolumeMaxPercent = defaultVolumeMaxPercentNow();
      const rawVolume = entry.volumePercent ?? defaultVolumePercentNow();
      const cellVolumePercent = Math.round(
        Math.min(Math.max(Number.isFinite(rawVolume) ? rawVolume : 100, 0), cellVolumeMaxPercent),
      );
      const record: CellRecord = {
        cellId,
        title: entry.title ?? titleFromUri(local),
        uri: local,
        list,
        listIndex: clampIndex(entry.listIndex ?? 0, list.length),
        sourceId: "",
        options: {
          ...baseOptions,
          loopFile: (entry.endAction ?? "loop_file") === "loop_file" ? "inf" : "no",
          muted,
          volumePercent: cellVolumePercent,
          volumeMaxPercent: cellVolumeMaxPercent,
        },
        rate: entry.rate !== undefined && Number.isFinite(entry.rate) ? entry.rate : null,
        loading: true,
        error: null,
        loaded: false,
        loadedReported: false,
        eofHandled: false,
        positionMs: 0,
        durationMs: 0,
        paused: false,
        muted,
        volumePercent: cellVolumePercent,
        rateNow: entry.rate !== undefined && Number.isFinite(entry.rate) ? entry.rate : 1,
        sourceWidth: 0,
        sourceHeight: 0,
        framesRendered: 0,
        audioTrack: null,
        subtitleTrack: null,
        optimisticUntil: 0,
        shapeKey: "",
        endAction: entry.endAction ?? "loop_file",
        volumeMaxPercent: cellVolumeMaxPercent,
      };
      cells.set(cellId, record);
      order.push(cellId);
      created.push(cellId);
    }
    if (created.length === 0) return created;
    syncSlots();
    syncVideos();
    refresh();
    if (notifyDocument) deps.onDocumentChange?.();
    return created;
  }

  function removeCell(cellId: string): boolean {
    const cell = cells.get(cellId);
    if (cell === undefined) return false;
    deps.onCellClosedRecord?.({ cellId: cell.cellId, uri: cell.uri, title: cell.title });
    if (cell.sourceId !== "") {
      try {
        deps.bridge.closeSource(cell.sourceId);
      } catch {
        // Already closed.
      }
      cell.sourceId = "";
    }
    cells.delete(cellId);
    const index = order.indexOf(cellId);
    if (index >= 0) order.splice(index, 1);
    pendingOpens = pendingOpens.filter((id) => id !== cellId);
    // The slot is reported closed first, so the reducer's fallback runs while
    // the slot still exists; removing it from the layout comes second.
    onCellClosed(cellId);
    syncSlots();
    syncVideos();
    if (order.length === 0) stopStatusTimer();
    refresh();
    deps.onDocumentChange?.();
    return true;
  }

  // -- status polling ---------------------------------------------------

  function startStatusTimer(): void {
    if (statusTimer !== null || disposed) return;
    statusTimer = setInterval(() => {
      pollStatuses();
    }, STATUS_INTERVAL_MS);
  }

  function stopStatusTimer(): void {
    if (statusTimer === null) return;
    clearInterval(statusTimer);
    statusTimer = null;
  }

  function pollStatuses(): void {
    if (disposed) return;
    if (cells.size === 0) {
      stopStatusTimer();
      return;
    }
    let statuses: SourceStatusWire[];
    try {
      statuses = deps.bridge.statuses();
    } catch {
      statuses = [];
    }
    const byId = new Map(statuses.map((status) => [status.id, status]));
    let changed = false;
    for (const cell of cells.values()) {
      if (cell.sourceId === "") continue;
      const status = byId.get(cell.sourceId);
      if (status === undefined) continue;
      if (mergeStatus(cell, status)) changed = true;
    }
    if (!changed) return;
    syncStore();
    refresh();
  }

  /** Merge one status into a cell; `true` when anything the UI draws changed. */
  function mergeStatus(cell: CellRecord, status: SourceStatusWire): boolean {
    const before = [
      cell.loaded,
      cell.loading,
      cell.error,
      cell.positionMs,
      cell.durationMs,
      cell.framesRendered,
      cell.sourceWidth,
      cell.sourceHeight,
      cell.paused,
      cell.muted,
      cell.volumePercent,
      cell.rateNow,
      cell.audioTrack,
      cell.subtitleTrack,
    ].join("|");

    cell.loaded = status.loaded;
    if (status.loaded) cell.loading = false;
    if (status.error !== "") {
      cell.error = status.error;
      cell.loading = false;
    }
    cell.positionMs = status.timePosMs;
    cell.durationMs = status.durationMs;
    cell.framesRendered = status.framesRendered;
    if (status.sourceWidth > 0) cell.sourceWidth = status.sourceWidth;
    if (status.sourceHeight > 0) cell.sourceHeight = status.sourceHeight;
    if (status.audioTrack !== undefined) cell.audioTrack = status.audioTrack;
    if (status.subtitleTrack !== undefined) cell.subtitleTrack = status.subtitleTrack;

    // A value the user just changed wins until the observers confirm: a poll
    // one tick behind the command must never flip a toggle back.
    if (Date.now() >= cell.optimisticUntil) {
      cell.paused = status.paused;
      cell.muted = status.muted;
      cell.volumePercent = status.volumePercent;
      cell.rateNow = status.rate;
    }
    if (!cell.loadedReported && cell.loaded) {
      cell.loadedReported = true;
      onCellLoaded(cell.cellId, false);
    }

    // Dispatch endAction once on each EOF rising edge (issue #99).
    if (!status.eof) {
      cell.eofHandled = false;
    } else if (!cell.eofHandled) {
      cell.eofHandled = true;
      dispatchEndAction(cell);
    }

    // A loaded video's shape feeds the aspect-aware layouts.
    if (cell.sourceWidth > 0 && cell.sourceHeight > 0) {
      const shapeKey = `${cell.sourceWidth}x${cell.sourceHeight}`;
      if (shapeKey !== cell.shapeKey) {
        cell.shapeKey = shapeKey;
        applyGrid({
          type: "setShape",
          videoId: cell.cellId,
          ratio: cell.sourceWidth / cell.sourceHeight,
        });
      }
    }

    const after = [
      cell.loaded,
      cell.loading,
      cell.error,
      cell.positionMs,
      cell.durationMs,
      cell.framesRendered,
      cell.sourceWidth,
      cell.sourceHeight,
      cell.paused,
      cell.muted,
      cell.volumePercent,
      cell.rateNow,
      cell.audioTrack,
      cell.subtitleTrack,
    ].join("|");
    return before !== after;
  }

  function dispatchEndAction(cell: CellRecord): void {
    switch (cell.endAction) {
      case "loop_file":
        return;
      case "next_file":
        if (cell.list.length > 1) stepList(cell.cellId, 1);
        return;
      case "previous_file":
        if (cell.list.length > 1) stepList(cell.cellId, -1);
        return;
      case "shuffle_file":
        if (cell.list.length > 1) {
          let next = Math.floor(Math.random() * cell.list.length);
          if (next === cell.listIndex) next = (next + 1) % cell.list.length;
          stepList(cell.cellId, next - cell.listIndex);
        }
        return;
      case "pause":
        if (cell.sourceId !== "") deps.bridge.pause(cell.sourceId);
        cell.paused = true;
        return;
      case "stop":
        if (cell.sourceId !== "") deps.bridge.stop(cell.sourceId);
        cell.paused = true;
        return;
      case "close":
        removeCell(cell.cellId);
        return;
    }
  }

  // -- transport helpers -------------------------------------------------

  function markOptimistic(cell: CellRecord): void {
    cell.optimisticUntil = Date.now() + OPTIMISTIC_WINDOW_MS;
  }

  function withSource(cellId: string, run: (sourceId: string, cell: CellRecord) => void): void {
    const cell = cells.get(cellId);
    if (cell === undefined || cell.sourceId === "") return;
    run(cell.sourceId, cell);
  }

  function focus(cellId: string): void {
    if (!cells.has(cellId)) return;
    setActiveCell(cellId);
    refresh();
  }

  function togglePause(cellId: string): void {
    withSource(cellId, (sourceId, cell) => {
      deps.bridge.togglePause(sourceId);
      cell.paused = !cell.paused;
      markOptimistic(cell);
      syncStore();
      refresh();
    });
  }

  function setPaused(cellId: string, paused: boolean): void {
    withSource(cellId, (sourceId, cell) => {
      if (paused) deps.bridge.pause(sourceId);
      else deps.bridge.play(sourceId);
      cell.paused = paused;
      markOptimistic(cell);
      syncStore();
      refresh();
    });
  }

  function setVolume(cellId: string, percent: number): void {
    withSource(cellId, (sourceId, cell) => {
      const next = Math.round(Math.min(Math.max(percent, 0), cell.volumeMaxPercent));
      deps.bridge.setVolumePercent(sourceId, next);
      cell.volumePercent = next;
      markOptimistic(cell);
      syncStore();
      refresh();
    });
  }

  function setMuted(cellId: string, muted: boolean): void {
    withSource(cellId, (sourceId, cell) => {
      deps.bridge.setMuted(sourceId, muted);
      cell.muted = muted;
      markOptimistic(cell);
      syncStore();
      refresh();
    });
  }

  function toggleMute(cellId: string): void {
    withSource(cellId, (sourceId, cell) => {
      deps.bridge.toggleMute(sourceId);
      cell.muted = !cell.muted;
      markOptimistic(cell);
      syncStore();
      refresh();
    });
  }

  /** Every open cell muted → unmute all; otherwise mute all (issue #87). */
  function toggleAllMuted(): void {
    if (disposed) return;
    const open = [...cells.values()].filter((cell) => cell.sourceId !== "");
    if (open.length === 0) return;
    const everyMuted = open.every((cell) => cell.muted);
    for (const cell of open) setMuted(cell.cellId, !everyMuted);
  }

  function seekTo(cellId: string, positionMs: number): void {
    withSource(cellId, (sourceId, cell) => {
      const next = Math.max(0, Math.round(positionMs));
      deps.bridge.seekAbsolute(sourceId, next, true);
      cell.positionMs = next;
      cell.optimisticUntil = Date.now() + OPTIMISTIC_WINDOW_MS;
      syncStore();
      refresh();
    });
  }

  function setRate(cellId: string, rate: number): void {
    if (!Number.isFinite(rate)) return;
    withSource(cellId, (sourceId, cell) => {
      const next = Math.min(Math.max(rate, 0.2), 12);
      deps.bridge.setRate(sourceId, next);
      cell.rateNow = next;
      markOptimistic(cell);
      syncStore();
      refresh();
    });
  }

  function stepList(cellId: string, delta: number): void {
    const cell = cells.get(cellId);
    if (cell === undefined || cell.list.length < 2) return;
    const nextIndex = (cell.listIndex + delta + cell.list.length) % cell.list.length;
    cell.listIndex = nextIndex;
    cell.uri = cell.list[nextIndex];
    cell.title = titleFromUri(cell.uri);
    cell.rate = null;
    openRecord(cell);
    deps.onDocumentChange?.();
  }

  function retry(cellId: string): void {
    const cell = cells.get(cellId);
    if (cell === undefined) return;
    cell.uri = cell.list[cell.listIndex] ?? cell.uri;
    openRecord(cell);
  }

  // -- the published view ------------------------------------------------

  function cellView(cellId: string): PlaybackCellView | undefined {
    // Read the published view so a binding that reads a cell through this
    // method subscribes to it: the record lives in a plain `Map`, invisible to
    // NSH's reactivity, while a keyed `Each` row keeps its bindings. Without
    // this read a cell's glyphs, labels, tooltips, title and seek readout
    // never re-ran after mount (issue #81 H1).
    state();
    const cell = cells.get(cellId);
    return cell === undefined ? undefined : toView(cell);
  }

  function overlayState(cellId: string): CellOverlayState {
    const cell = cells.get(cellId);
    if (cell === undefined) return { ...EMPTY_CELL_STATE };
    const mode: CellOverlayState["mode"] = cell.error !== null
      ? "error"
      : cell.sourceId === "" && !cell.loading
        ? "stopped"
        : cell.loaded
          ? "video"
          : "loading";
    return {
      mode,
      title: cell.title,
      isPlaying: !cell.paused,
      isPausable: true,
      isMuted: cell.muted,
      hasAudio: true,
      volume: cell.volumePercent / 100,
      rate: cell.rateNow,
      listPlace: cell.list.length > 1 ? `${cell.listIndex + 1}/${cell.list.length}` : null,
      positionMs: cell.positionMs,
      lengthMs: cell.durationMs,
      isActive: actionStateSnapshot().activeCellId === cellId,
      errorMessage: cell.error,
      canGoPrevious: cell.list.length > 1,
      canGoNext: cell.list.length > 1,
    };
  }

  function overlayActions(cellId: string): CellOverlayActions {
    const actions: CellOverlayActions = {
      onPlayPause: () => {
        focus(cellId);
        togglePause(cellId);
      },
      onClose: () => {
        focus(cellId);
        removeCell(cellId);
      },
      onPrevious: () => {
        focus(cellId);
        stepList(cellId, -1);
      },
      onNext: () => {
        focus(cellId);
        stepList(cellId, 1);
      },
      onSeek: (positionMs) => {
        focus(cellId);
        seekTo(cellId, positionMs);
      },
      onSeekRelative: (deltaMs) => {
        focus(cellId);
        withSource(cellId, (sourceId) => deps.bridge.seekRelative(sourceId, deltaMs, false));
      },
      onVolume: (percent) => {
        focus(cellId);
        setVolume(cellId, percent);
      },
      onMuteToggle: () => {
        focus(cellId);
        toggleMute(cellId);
      },
      onSingleMode: () => {
        focus(cellId);
        toggleSingleModeForCell(cellId);
      },
      onRetry: () => {
        focus(cellId);
        retry(cellId);
      },
      onContextMenu: deps.onContextMenu === undefined
        ? undefined
        : (position) => deps.onContextMenu?.(cellId, position),
    };
    return actions;
  }

  // -- the shell's hands --------------------------------------------------

  function setContainerSize(width: number, height: number): void {
    if (disposed || !Number.isFinite(width) || !Number.isFinite(height)) return;
    const nextWidth = Math.max(1, Math.round(width));
    const nextHeight = Math.max(1, Math.round(height));
    if (nextWidth === containerWidth && nextHeight === containerHeight) return;
    containerWidth = nextWidth;
    containerHeight = nextHeight;
    // A known size with no layout handle used to return here, so the FIRST
    // cell could publish `grid: null` (issue #89). With a cell in the order the
    // layout is created now, at this very size, before anything is published.
    if (layoutHandle === null && order.length === 0) {
      publish();
      return;
    }
    applyGrid({
      type: "setContainerSize",
      width: containerWidth,
      height: containerHeight,
    });
    refresh();
  }

  function toggleSingleModeForCell(cellId: string): void {
    if (!cells.has(cellId)) return;
    const active = gridSnapshot?.singleMode.active === true
      && gridSnapshot.singleMode.videoId === cellId;
    applyGrid(
      active ? { type: "exitSingleMode" } : { type: "enterSingleMode", videoId: cellId },
    );
    refresh();
  }

  function applyLayout(actionJson: string): void {
    let action: GridAction;
    try {
      action = JSON.parse(actionJson) as GridAction;
    } catch {
      return;
    }
    if (typeof action !== "object" || action === null || typeof action.type !== "string") {
      return;
    }
    applyGrid(action);
    refresh();
  }

  function setPicture(cellId: string, patch: CellPicturePatch): void {
    if (!cells.has(cellId)) return;
    setCellActionState(cellId, {
      ...(patch.viewMode !== undefined ? { viewMode: patch.viewMode } : {}),
      ...(patch.aspectRatio !== undefined ? { aspectRatio: patch.aspectRatio } : {}),
      ...(patch.transform !== undefined ? { transform: patch.transform } : {}),
      ...(patch.anchor !== undefined ? { anchor: patch.anchor } : {}),
      ...(patch.scale !== undefined ? { scale: patch.scale } : {}),
    });
    withSource(cellId, (sourceId) => {
      // The three the allowlist carries: the aspect override, the zoom and the
      // 90° rotations. A flip needs a `vf` chain, which this app does not add
      // yet — the menu's state still records it (ADR `0030` §7).
      if (patch.viewMode !== undefined) {
        if (patch.viewMode === "stretch") {
          deps.bridge.setProperty(sourceId, "keepaspect", "no");
          deps.bridge.setProperty(sourceId, "panscan", "0");
        } else if (patch.viewMode === "fill") {
          deps.bridge.setProperty(sourceId, "keepaspect", "yes");
          deps.bridge.setProperty(sourceId, "panscan", "1");
        } else {
          deps.bridge.setProperty(sourceId, "keepaspect", "yes");
          deps.bridge.setProperty(sourceId, "panscan", "0");
        }
      }
      if (patch.anchor !== undefined) {
        const align = anchorAlign(patch.anchor);
        deps.bridge.setProperty(sourceId, "video-align-x", align.x);
        deps.bridge.setProperty(sourceId, "video-align-y", align.y);
      }
      if (patch.aspectRatio !== undefined) {
        deps.bridge.setProperty(sourceId, "video-aspect-override", patch.aspectRatio ?? "no");
      }
      if (patch.scale !== undefined) {
        deps.bridge.setProperty(sourceId, "video-zoom", String(Math.log2(Math.max(patch.scale, 0.1))));
      }
      if (patch.transform !== undefined) {
        const degrees = patch.transform === "rotate_90"
          ? "90"
          : patch.transform === "rotate_180"
            ? "180"
            : patch.transform === "rotate_270"
              ? "270"
              : "0";
        deps.bridge.setProperty(sourceId, "video-rotate", degrees);
        const vf = transformVf(patch.transform);
        deps.bridge.setProperty(sourceId, "vf", vf);
      }
    });
    refresh();
  }

  function loadExternalSubtitle(cellId: string, path: string): void {
    withSource(cellId, (sourceId) => {
      deps.bridge.command(sourceId, JSON.stringify(["sub-add", path]));
    });
  }

  function applyGridState(gridState: Record<string, unknown> | null): void {
    if (disposed) return;
    if (layoutHandle !== null) {
      layout.destroy(layoutHandle);
      layoutHandle = null;
      gridSnapshot = null;
    }
    let json: string | null = null;
    if (gridState !== null) {
      try {
        json = JSON.stringify(gridState);
      } catch {
        json = null;
      }
    }
    // Kept for the layout the first cell creates (a playlist opened on a fresh
    // shell has no handle yet); `null` clears a state adopted earlier.
    pendingGridStateJson = json;
    lastSignature = "";
    if (order.length > 0) createLayout(json);
    refresh();
  }

  function loadPlaylist(result: PlaylistOpenResult): void {
    if (disposed || result.ok !== true) return;
    // The layout first: the `.gpls` grid state is what the cells are laid out
    // by, so the cells arrive into the saved shape.
    applyGridState(isRecord(result.gridState) ? result.gridState : null);
    clearCells();
    const entries: PlaybackOpenEntry[] = [];
    for (const video of result.videos) {
      const entry = playlistEntry(video);
      if (entry !== null) entries.push(entry);
    }
    // Opening a playlist is not a document change: `openPath` resets the
    // session's baseline right after `applyPlaylist` returns, so the file must
    // not open dirty.
    const created = addCells(entries, false);
    if (created.length > 0) scheduleOpens(created);
    refresh();
  }

  function clearCells(): void {
    cancelOpens();
    for (const cell of cells.values()) {
      if (cell.sourceId === "") continue;
      try {
        deps.bridge.closeSource(cell.sourceId);
      } catch {
        // Already closed.
      }
      cell.sourceId = "";
    }
    cells.clear();
    order.length = 0;
    stopStatusTimer();
    syncSlots();
    syncVideos();
    lastSignature = "";
    refresh();
  }

  function closeAll(): void {
    if (disposed) return;
    clearCells();
    // Close All empties the document too: Save must not write videos the stage
    // no longer shows.
    deps.onDocumentChange?.();
  }

  function positionByUri(): Record<string, number> {
    const positions: Record<string, number> = {};
    for (const cell of cells.values()) {
      if (cell.sourceId === "" || cell.durationMs <= 0 || cell.positionMs <= 0) continue;
      positions[cell.uri] = Math.round(cell.positionMs);
    }
    return positions;
  }

  function openLocalPaths(paths: readonly string[]): void {
    const entries: PlaybackOpenEntry[] = [];
    for (const path of paths) {
      if (toLocalPath(path) === null) continue;
      entries.push({ uri: path });
    }
    const created = addCells(entries);
    if (created.length > 0) scheduleOpens(created);
  }

  function runStartupAutoOpen(startup: {
    testClips: number;
    playlistPath: string | null;
    openPlaylist: (path: string) => void;
  }): void {
    if (disposed || startupDone) return;
    if (startup.playlistPath !== null && startup.playlistPath !== "") {
      startupDone = true;
      startup.openPlaylist(startup.playlistPath);
      return;
    }
    const count = Math.floor(startup.testClips);
    // Nothing to do: the idle-mount rule. No `testMedia()` call, no libmpv,
    // and the once-only flag stays unspent (an embedded host may ask later).
    if (!(count > 0)) return;
    startupDone = true;
    let clips: string[] = [];
    try {
      clips = deps.bridge.testMedia();
    } catch (error) {
      deps.notify?.(`Test clips unavailable: ${String(error)}`);
      return;
    }
    const chosen = [...clips].sort(naturalCompare).slice(0, count);
    if (chosen.length === 0) {
      deps.notify?.("Test clips unavailable: run scripts/make_test_media.sh");
      return;
    }
    openLocalPaths(chosen);
  }

  // -- disposal ----------------------------------------------------------

  function dispose(): void {
    if (disposed) return;
    disposed = true;
    cancelOpens();
    stopStatusTimer();
    for (const cell of cells.values()) {
      if (cell.sourceId === "") continue;
      try {
        deps.bridge.closeSource(cell.sourceId);
      } catch {
        // Already closed.
      }
      cell.sourceId = "";
    }
    cells.clear();
    order.length = 0;
    if (layoutHandle !== null) {
      try {
        layout.destroy(layoutHandle);
      } catch {
        // A destroyed handle is not an error at teardown.
      }
      layoutHandle = null;
    }
    gridSnapshot = null;
    listeners.clear();
    liveCanvases -= 1;
    if (liveCanvases <= 0) {
      liveCanvases = 0;
      resetActionStore();
    }
    state.set({
      cells: [],
      grid: null,
      containerWidth,
      containerHeight,
      summaryText: READY_SUMMARY,
      engineStatus: "",
    });
  }

  // -- the action-engine adapter ------------------------------------------

  const actionEngine: Partial<ActionEngine> = {
    play: (id) => setPaused(id, false),
    pause: (id) => setPaused(id, true),
    togglePause: (id) => togglePause(id),
    stop: (id) => {
      withSource(id, (sourceId, cell) => {
        deps.bridge.stop(sourceId);
        cell.paused = true;
        markOptimistic(cell);
        syncStore();
        refresh();
      });
    },
    seekRelative: (id, deltaMs) => {
      withSource(id, (sourceId, cell) => {
        deps.bridge.seekRelative(sourceId, deltaMs, false);
        const next = Math.max(0, cell.positionMs + Math.round(deltaMs));
        cell.positionMs = cell.durationMs > 0 ? Math.min(next, cell.durationMs) : next;
        cell.optimisticUntil = Date.now() + OPTIMISTIC_WINDOW_MS;
        syncStore();
        refresh();
      });
    },
    setVolumePercent: (id, percent) => setVolume(id, percent),
    setMuted: (id, muted) => setMuted(id, muted),
    toggleMute: (id) => toggleMute(id),
    setRate: (id, rate) => setRate(id, rate),
    setLoopRange: (id, startMs, endMs) => {
      withSource(id, (sourceId, cell) => {
        deps.bridge.setLoopRange(sourceId, startMs, endMs);
        setCellActionState(cell.cellId, { loopStartMs: startMs, loopEndMs: endMs });
        refresh();
      });
    },
    clearLoop: (id) => {
      withSource(id, (sourceId, cell) => {
        deps.bridge.clearLoop(sourceId);
        setCellActionState(cell.cellId, { loopStartMs: null, loopEndMs: null });
        refresh();
      });
    },
    setEndAction: (id, action) => {
      const cell = cells.get(id);
      if (cell === undefined) return;
      cell.endAction = END_ACTIONS.has(action) ? action : "loop_file";
      cell.options = {
        ...cell.options,
        loopFile: cell.endAction === "loop_file" ? "inf" : "no",
      };
      // A live source gets the property at once; a cell that has not opened
      // yet carries the choice into its own `openSource` options instead (never
      // an empty source id — the reason this is a `withSource` call).
      withSource(id, (sourceId) => deps.bridge.setEndAction(sourceId, cell.endAction));
      syncStore();
      refresh();
    },
    setVolumeMax: (id, percent) => {
      const cell = cells.get(id);
      if (cell === undefined) return;
      // The cap the shell enforces is this one: mpv's own `volume-max` is an
      // open-time option fixed at 200, and every volume set is clamped to the
      // cell's cap. Lowering it below the current volume brings the volume down
      // with it, so the menu's checkmark and what is heard always agree.
      cell.volumeMaxPercent = Math.round(Math.min(Math.max(percent, 100), 200));
      if (cell.volumePercent > cell.volumeMaxPercent) {
        setVolume(id, cell.volumeMaxPercent);
      } else {
        syncStore();
        refresh();
      }
    },
    selectTrack: (id, kind, trackId) => {
      withSource(id, (sourceId) => deps.bridge.selectTrack(sourceId, kind, trackId));
    },
  };

  const controller: PlaybackController = {
    nativeViews: deps.bridge.nativeViews,
    view: state,
    actionEngine,
    volumeMaxPercent,
    hasCell: (id) => cells.has(id),
    focusCell: (cellId) => {
      focus(cellId);
    },
    cellView,
    overlayState,
    overlayActions,
    onUpdate(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    setContainerSize,
    openLocalPaths,
    applyIntakePlan(plan) {
      const entries = intakeEntries(plan, cells.keys());
      if (entries.length === 0) return;
      // A placement that names an existing cell replaces it in place; the rest
      // become new cells, in placement order. Both kinds are opened by the one
      // batched chain, so a four-file drop opens one source per tick.
      const replaced: string[] = [];
      const fresh: PlaybackOpenEntry[] = [];
      for (const entry of entries) {
        const target = entry.replaceTarget === undefined
          ? undefined
          : cells.get(entry.replaceTarget);
        if (target === undefined) {
          fresh.push(entry.open);
          continue;
        }
        const local = toLocalPath(entry.open.uri);
        if (local === null) continue;
        target.uri = local;
        target.title = entry.open.title ?? titleFromUri(local);
        target.list = listOf(entry.open, local);
        target.listIndex = clampIndex(entry.open.listIndex ?? 0, target.list.length);
        target.rate = entry.open.rate ?? null;
        target.loading = true;
        replaced.push(target.cellId);
      }
      const created = addCells(fresh);
      const toOpen = [...replaced, ...created];
      if (toOpen.length > 0) scheduleOpens(toOpen);
      // A plan that only replaced a target still changed the document.
      if (replaced.length > 0) deps.onDocumentChange?.();
      refresh();
    },
    loadPlaylist,
    applyGridState,
    setActiveMuted(muted) {
      const active = actionStateSnapshot().activeCellId;
      if (active !== null) setMuted(active, muted);
    },
    setActiveVolume(percent) {
      const active = actionStateSnapshot().activeCellId;
      if (active !== null) setVolume(active, percent);
    },
    toggleActivePause() {
      const active = actionStateSnapshot().activeCellId;
      if (active !== null) togglePause(active);
    },
    toggleAllMuted,
    positionByUri,
    gridStateJson() {
      if (layoutHandle === null) return null;
      try {
        return layout.stateJson(layoutHandle);
      } catch {
        return null;
      }
    },
    runStartupAutoOpen,
    dispose,
    closeCell(cellId) {
      removeCell(cellId);
    },
    closeAll,
    seekAbsolute(cellId, positionMs, exact) {
      withSource(cellId, (sourceId, cell) => {
        deps.bridge.seekAbsolute(sourceId, positionMs, exact);
        cell.positionMs = Math.max(0, Math.round(positionMs));
        cell.eofHandled = false;
        markOptimistic(cell);
        syncStore();
        refresh();
      });
    },
    setLoopRange(cellId, startMs, endMs) {
      withSource(cellId, (sourceId) => {
        deps.bridge.setLoopRange(sourceId, startMs, endMs);
      });
    },
    nextFile(cellId) {
      stepList(cellId, 1);
    },
    previousFile(cellId) {
      stepList(cellId, -1);
    },
    toggleSingleModeForCell,
    applyLayout,
    setPicture,
    loadExternalSubtitle,
    setSingleMode(cellId) {
      if (cellId === null) {
        applyGrid({ type: "exitSingleMode" });
        refresh();
        return;
      }
      toggleSingleModeForCell(cellId);
    },
  };

  return controller;
}

function anchorAlign(anchor: string | null): { x: string; y: string } {
  switch (anchor) {
    case "top_left":
      return { x: "-1", y: "-1" };
    case "top":
      return { x: "0", y: "-1" };
    case "top_right":
      return { x: "1", y: "-1" };
    case "left":
      return { x: "-1", y: "0" };
    case "right":
      return { x: "1", y: "0" };
    case "bottom_left":
      return { x: "-1", y: "1" };
    case "bottom":
      return { x: "0", y: "1" };
    case "bottom_right":
      return { x: "1", y: "1" };
    default:
      return { x: "0", y: "0" };
  }
}

function transformVf(transform: string): string {
  switch (transform) {
    case "hflip":
      return "hflip";
    case "vflip":
      return "vflip";
    case "transpose":
      return "transpose=1";
    case "antitranspose":
      return "transpose=2";
    default:
      return "";
  }
}

/** One cell's published copy. */
function toView(cell: CellRecord): PlaybackCellView {
  return {
    cellId: cell.cellId,
    title: cell.title,
    uri: cell.uri,
    sourceId: cell.sourceId,
    isList: cell.list.length > 1,
    listLength: cell.list.length,
    listIndex: cell.listIndex,
    loading: cell.loading,
    error: cell.error,
    positionMs: cell.positionMs,
    durationMs: cell.durationMs,
    paused: cell.paused,
    muted: cell.muted,
    volumePercent: cell.volumePercent,
    rate: cell.rateNow,
    sourceWidth: cell.sourceWidth,
    sourceHeight: cell.sourceHeight,
    framesRendered: cell.framesRendered,
    loaded: cell.loaded,
    audioTrack: cell.audioTrack,
    subtitleTrack: cell.subtitleTrack,
  };
}

/** The per-cell state the action registry mirrors. */
function actionStateFor(cell: CellRecord): Parameters<typeof setCellActionState>[1] {
  return {
    hasVideo: cell.sourceId !== "" && cell.error === null,
    playback: cell.paused ? "paused" : "playing",
    pausable: cell.sourceId !== "",
    seekable: cell.durationMs > 0,
    durationMs: cell.durationMs,
    positionMs: cell.positionMs,
    rate: cell.rateNow,
    volumePercent: cell.volumePercent,
    volumeMaxPercent: cell.volumeMaxPercent,
    muted: cell.muted,
    // The cell really opened with `loop-file=inf` unless its end action says
    // otherwise, so the Loop menu's checkmark is true from the first render.
    endAction: cell.endAction,
    audioTrack: cell.audioTrack,
    subtitleTrack: cell.subtitleTrack,
    error: cell.error,
  };
}

/** The human status sentence. */
function summaryFor(cells: readonly PlaybackCellView[]): string {
  if (cells.length === 0) return READY_SUMMARY;
  const total = cells.length;
  const loaded = cells.filter((cell) => cell.loaded).length;
  if (loaded < total) return `${loaded} of ${total} videos ready`;
  const playing = cells.filter((cell) => !cell.paused).length;
  const paused = total - playing;
  if (playing === 0) return `${total} ${total === 1 ? "video" : "videos"} paused`;
  if (paused === 0) {
    return `${playing} ${playing === 1 ? "video" : "videos"} playing`;
  }
  return `${playing} playing · ${paused} paused`;
}

/** The one machine-readable line (`sources=4 loaded=4 frames=yes playing=4`). */
function engineStatusFor(cells: readonly PlaybackCellView[]): string {
  if (cells.length === 0) return "";
  const open = cells.filter((cell) => cell.sourceId !== "");
  const loaded = open.filter((cell) => cell.loaded).length;
  const frames = open.length > 0 && open.every((cell) => cell.framesRendered > 0);
  const playing = open.filter((cell) => !cell.paused).length;
  return `sources=${open.length} loaded=${loaded} frames=${frames ? "yes" : "no"} playing=${playing}`;
}

/** A cell's list (`[uri]` for a single file). */
function listOf(entry: PlaybackOpenEntry, local: string): string[] {
  const list: string[] = [];
  for (const uri of entry.list ?? []) {
    const mapped = toLocalPath(uri);
    if (mapped !== null) list.push(mapped);
  }
  if (list.length === 0) return [local];
  return list;
}

/** `index` inside `0..length-1`. */
function clampIndex(index: number, length: number): number {
  if (!Number.isFinite(index) || length <= 0) return 0;
  const rounded = Math.floor(index);
  return Math.min(Math.max(rounded, 0), length - 1);
}

/** `isRecord`, for the untrusted `grid_state` of a `.gpls`. */
function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** A `.gpls` entry as the open entry that plays it (remote entries dropped). */
function playlistEntry(video: PlaylistVideoEntry): PlaybackOpenEntry | null {
  const uri = toLocalPath(typeof video.uri === "string" ? video.uri : "");
  if (uri === null) return null;
  const entry: PlaybackOpenEntry = {
    uri,
    ...(typeof video.title === "string" && video.title !== "" ? { title: video.title } : {}),
  };
  const rate = clampedNumber(video["rate"], 0.2, 12);
  if (rate !== null) entry.rate = rate;
  const volume = clampedNumber(video["volume"], 0, 200);
  if (volume !== null) entry.volumePercent = volume;
  if (typeof video["muted"] === "boolean") entry.muted = video["muted"];
  const endAction = video["end_action"];
  if (typeof endAction === "string" && END_ACTIONS.has(endAction)) {
    entry.endAction = endAction;
  }
  return entry;
}

/** One planned replacement from an intake plan. */
interface PlannedEntry {
  /** The existing cell this placement replaces, when it names one. */
  replaceTarget?: string;
  /** The cells to open (a list's entries share one cell). */
  open: PlaybackOpenEntry;
}

/**
 * An intake plan's placements as cells, defensively.
 *
 * The mapping rule (ADR `0030` §5):
 *
 * - A placement with a `cell_id` that names an **existing** cell replaces that
 *   cell in place (whatever `replaces_target` says — a target is a target).
 * - Placements sharing a `group_index` while `is_list` is true become **one**
 *   cell's list, in placement order, starting at their `list_index`.
 * - Every other placement becomes its own new cell, in placement order.
 * - A non-local `uri` (streaming) is dropped here: it never reaches a bridge.
 */
function intakeEntries(plan: unknown, existing: Iterable<string>): PlannedEntry[] {
  if (!isRecord(plan)) return [];
  const placements = plan["placements"];
  if (!Array.isArray(placements)) return [];
  const known = new Set(existing);
  const planned: PlannedEntry[] = [];
  const groups = new Map<string, number>();

  for (const raw of placements) {
    if (!isRecord(raw)) continue;
    const uri = typeof raw["uri"] === "string" ? raw["uri"] : "";
    const local = toLocalPath(uri);
    if (local === null) continue;
    const title = typeof raw["title"] === "string" ? raw["title"] : undefined;
    const cellId = typeof raw["cell_id"] === "string" ? raw["cell_id"] : null;
    const isList = raw["is_list"] === true;
    const groupIndex = finiteNumber(raw["group_index"]);
    const listIndex = finiteNumber(raw["list_index"]);
    const open: PlaybackOpenEntry = { uri: local, ...(title !== undefined ? { title } : {}) };

    if (cellId !== null && known.has(cellId)) {
      planned.push({ replaceTarget: cellId, open });
      continue;
    }

    if (isList && groupIndex !== null) {
      const key = `g:${groupIndex}`;
      const at = groups.get(key);
      if (at !== undefined) {
        // A later entry only adds its file to the list: the cell still opens
        // at the index the first placement asked for.
        const target = planned[at];
        target.open.list = [...(target.open.list ?? [target.open.uri]), local];
        continue;
      }
      groups.set(key, planned.length);
      planned.push({
        open: {
          ...open,
          list: [local],
          ...(listIndex !== null ? { listIndex: Math.floor(listIndex) } : {}),
        },
      });
      continue;
    }

    planned.push({ open });
  }

  return planned;
}

/** `clip-2.mp4` before `clip-10.mp4` (a numeric suffix, not a string order). */
export function naturalCompare(left: string, right: string): number {
  const number = (value: string): number => {
    // The number in the file's name, never a digit in its extension
    // (`clip-2.mp4` and `clip-10.mp4` both end in "4").
    const base = value.split("/").pop() ?? value;
    const stem = base.replace(/\.[^.]*$/, "");
    const match = /(\d+)(?!.*\d)/.exec(stem);
    return match === null ? -1 : Number.parseInt(match[1], 10);
  };
  const leftNumber = number(left);
  const rightNumber = number(right);
  if (leftNumber !== rightNumber && leftNumber >= 0 && rightNumber >= 0) {
    return leftNumber - rightNumber;
  }
  return left < right ? -1 : left > right ? 1 : 0;
}

/**
 * The default layout port: the real Rust `GridEngine`, with the same settings
 * defaults `src/features/grid/gridStore.ts` opens a layout with. Each
 * controller creates its **own** handle, so the canvas and the grid spike never
 * share layout state.
 */
export function defaultGridLayout(): GridLayoutPort {
  const defaults = JSON.parse(GridEngine.defaults()) as GridDefaults;
  const settingsJson = JSON.stringify({
    gridLineSnap: defaults.gridLineSnap,
    showGridLines: defaults.showGridLines,
    dropActionInternal: defaults.dropActionInternal,
    stripMode: defaults.singleModeStrip,
    stripSide: defaults.singleModeStripSide,
    singleModeCrop: defaults.singleModeCrop,
  });
  return {
    create(gridStateJson) {
      return GridEngine.create(gridStateJson, settingsJson);
    },
    apply(handle, action) {
      const answer = JSON.parse(GridEngine.apply(handle, JSON.stringify(action))) as GridApplyResult;
      return answer.snapshot ?? null;
    },
    snapshot(handle) {
      return JSON.parse(GridEngine.snapshot(handle)) as GridSnapshot;
    },
    stateJson(handle) {
      return GridEngine.stateJson(handle);
    },
    destroy(handle) {
      GridEngine.destroy(handle);
    },
  };
}
