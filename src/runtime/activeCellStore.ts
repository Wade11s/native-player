// The active-cell and action-state store (P1.7, issue #13).
//
// Two things live here:
//
// 1. **The Active Cell** (upstream `player/managers/active_block.py`). The
//    transitions themselves are the pure Rust reducer in
//    `ext/player-core/src/actions/active_cell.rs` — pressed, loaded, closed,
//    slots synced — reached through `ActionCommands.activeCellReduce`. Keeping
//    one canonical reducer is what makes the fallback rule (previously active
//    → first non-empty → `null`) identical in `cargo test` and in the app.
// 2. **The action snapshot** the menus, keymap and dispatcher read: the
//    per-cell state the shell mirrors from the roster plus the small pieces
//    TSX owns (view mode, aspect ratio, transform, zoom, loop points, sync
//    toggles, window state). `actionStateSnapshot()` assembles the typed
//    `ActionContextState`; the menu effect reads this function, so every
//    signal it touches re-runs the menu bar's checkmarks and disabled states.
//
// Nothing here touches `src/runtime/engineStore.ts`: the shell keeps that
// store as the single place that talks to `PlayerEngine`, and mirrors what
// this registry needs into `setCellActionState` / `setCells`.

import { signal } from "nsh";
import { ActionCommands } from "player-core";
import {
  type ActionContextState,
  type CellActionState,
  type SeekSyncMode,
  defaultCellActionState,
  emptyActionContextState,
} from "./actionTypes";

/** The slot state the Rust reducer keeps (the wire shape). */
interface ActiveCellWire {
  activeId: string | null;
  previousId: string | null;
  order: string[];
  hasVideo: Record<string, boolean>;
}

/** The empty wire state. */
function emptyWire(): ActiveCellWire {
  return { activeId: null, previousId: null, order: [], hasVideo: {} };
}

/** Everything the snapshot carries that is not per cell. */
export interface ActionUiState {
  playlistLoaded: boolean;
  playlistChanged: boolean;
  grid: ActionContextState["grid"];
  singleMode: ActionContextState["singleMode"];
  showOverlayBorder: boolean;
  showGridLines: boolean;
  overlayShow: "pointer" | "always" | "never";
  pauseSync: boolean;
  rateSync: boolean;
  viewSync: boolean;
  seekSyncMode: SeekSyncMode;
  fullscreen: boolean;
  alwaysOnTop: boolean;
}

/** The default UI state (the app's documented defaults). */
export function defaultActionUiState(): ActionUiState {
  const empty = emptyActionContextState();
  return {
    playlistLoaded: empty.playlistLoaded,
    playlistChanged: empty.playlistChanged,
    grid: empty.grid,
    singleMode: empty.singleMode,
    showOverlayBorder: empty.showOverlayBorder,
    showGridLines: empty.showGridLines,
    overlayShow: empty.overlayShow,
    pauseSync: empty.pauseSync,
    rateSync: empty.rateSync,
    viewSync: empty.viewSync,
    seekSyncMode: empty.seekSyncMode,
    fullscreen: empty.fullscreen,
    alwaysOnTop: empty.alwaysOnTop,
  };
}

/** The wire state the Rust reducer answered last. */
const wire = signal<ActiveCellWire>(emptyWire());
/** The per-slot state the shell mirrors from the roster. */
const cells = signal<Record<string, CellActionState | undefined>>({});
/** The non-cell state the menus read. */
const ui = signal<ActionUiState>(defaultActionUiState());

/** The Active Cell's id, `null` on an empty grid. */
export function activeCellId(): string | null {
  return wire().activeId;
}

/** The cell that was active before the current one. */
export function previousActiveCellId(): string | null {
  return wire().previousId;
}

/** Every slot id, in layout order. */
export function activeCellOrder(): string[] {
  return wire().order;
}

/** The current UI state (a tracked read). */
export function actionUiState(): ActionUiState {
  return ui();
}

/** One slot's state as the registry sees it. */
export function cellActionState(id: string): CellActionState {
  return cells()[id] ?? defaultCellActionState(id);
}

/**
 * Applies one reducer event through the Rust module and stores its answer.
 * The module runs in-process in pure headless `nsh test` and inside the app
 * under `--target`; only a test file cannot call it, which is why the
 * active-cell tests live in the headless suite.
 */
function applyActiveEvent(event: Record<string, unknown>): void {
  const answer = JSON.parse(
    ActionCommands.activeCellReduce(JSON.stringify(wire()), JSON.stringify(event)),
  ) as { ok?: boolean; state?: ActiveCellWire; error?: string };

  if (answer.ok !== true || answer.state === undefined) {
    throw new Error(`activeCellReduce refused the event: ${answer.error ?? "no state"}`);
  }

  wire.set(answer.state);
}

/**
 * Registers the grid's slots, in layout order. The slots' video presence is
 * taken from the per-cell state already mirrored; a slot that vanished drops
 * the active cell per the reducer's fallback.
 */
export function setCells(order: readonly string[]): void {
  const current = cells();
  const next: Record<string, CellActionState | undefined> = {};
  for (const id of order) next[id] = current[id] ?? defaultCellActionState(id);
  cells.set(next);

  applyActiveEvent({
    type: "setCells",
    order: [...order],
    videos: order.filter((id) => next[id]?.hasVideo === true),
  });
}

/** A pointer press inside a cell (`onPress`): it becomes the Active Cell. */
export function setActiveCell(id: string | null): void {
  if (id === null) {
    // Clearing the pointer: the reducer keeps the active cell, which is what
    // upstream's `_update_active_block(None)` does for a grid (only a
    // single-video view keeps one unmarked).
    return;
  }
  applyActiveEvent({ type: "press", id });
}

/** Merges a patch into one slot's state (the shell mirrors the roster). */
export function setCellActionState(id: string, patch: Partial<CellActionState>): void {
  const current = cells();
  const base = current[id] ?? defaultCellActionState(id);
  cells.set({ ...current, [id]: { ...base, ...patch, id } });
}

/** Mirrors a whole roster snapshot into the slots (one signal write). */
export function replaceCellActionStates(states: readonly CellActionState[]): void {
  const next: Record<string, CellActionState | undefined> = {};
  for (const state of states) next[state.id] = state;
  cells.set(next);
}

/**
 * A video finished loading into a cell. `hadVideo` is whether the cell
 * already held one: only an empty cell's load changes the video count and
 * therefore makes that cell active (upstream `player.py:162` and
 * `active_block.py:1323-1350`).
 */
export function onCellLoaded(id: string, hadVideo: boolean): void {
  setCellActionState(id, { hasVideo: true });
  applyActiveEvent({ type: "loaded", id, hadVideo });
}

/**
 * A cell's video closed. The slot stays (an empty cell); the active cell
 * falls back through the Rust reducer.
 */
export function onCellClosed(id: string): void {
  setCellActionState(id, {
    hasVideo: false,
    playback: "stopped",
    pausable: false,
    seekable: false,
    durationMs: 0,
    positionMs: 0,
    audioTracks: [],
    audioTrack: null,
    subtitleTracks: [],
    subtitleTrack: null,
    loopStartMs: null,
    loopEndMs: null,
  });
  applyActiveEvent({ type: "closed", id });
}

/** Merges non-cell state (window, grid, sync toggles). */
export function setActionUiState(patch: Partial<ActionUiState>): void {
  ui.set({ ...ui(), ...patch });
}

/**
 * Writes one of the menu-owned settings — the shell's
 * `ActionIntents.setViewSetting` implementation calls this, so a menu toggle
 * and the state agree at once.
 */
export function setViewSetting(setting: string, value: boolean | string): void {
  const current = ui();
  switch (setting) {
    case "showOverlayBorder":
      setActionUiState({ showOverlayBorder: value === true });
      break;
    case "showGridLines":
      setActionUiState({ showGridLines: value === true });
      break;
    case "overlayShow":
      setActionUiState({ overlayShow: value as "pointer" | "always" | "never" });
      break;
    case "pauseSync":
      setActionUiState({ pauseSync: value === true });
      break;
    case "rateSync":
      setActionUiState({ rateSync: value === true });
      break;
    case "viewSync":
      setActionUiState({ viewSync: value === true });
      break;
    case "seekSyncMode":
      setActionUiState({ seekSyncMode: value as SeekSyncMode });
      break;
    default:
      // Unknown settings are ignored, never guessed into a field.
      void current;
      break;
  }
}

/**
 * The typed snapshot every menu build and dispatch reads.
 *
 * It reads the three signals, so an `effect` that calls it re-runs when the
 * active cell, a cell's state or a UI toggle changes — the menu bar's
 * checkmarks and disabled items follow automatically.
 */
export function actionStateSnapshot(): ActionContextState {
  const state = wire();
  const cellMap = cells();
  const uiState = ui();

  const assembled: Record<string, CellActionState | undefined> = {};
  for (const id of state.order) {
    const base = cellMap[id] ?? defaultCellActionState(id);
    assembled[id] = { ...base, hasVideo: state.hasVideo[id] ?? base.hasVideo };
  }

  return {
    activeCellId: state.activeId,
    order: [...state.order],
    cells: assembled,
    ...uiState,
  };
}

/** Clears everything (a new playlist, Close All, test teardown). */
export function resetActionStore(): void {
  wire.set(emptyWire());
  cells.set({});
  ui.set(defaultActionUiState());
}
