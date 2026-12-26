// The sync controller (P2.4, issue #19): the one TSX owner of the
// synchronization state the shell draws.
//
// The Rust `SyncCoordinator` is the only decision maker. This controller
// forwards every viewer action to it, adopts the state it answers, and hands
// the **commands** it planned to the shell through `lastOutcome` — the shell's
// adapter applies them to `PlayerSession`s (`play`, `pause`, `set_rate`,
// `seek_absolute_ms`) and calls `reportApplied` with the broadcast token, which
// goes back to Rust as `onSessionState`. Sessions never call each other; the
// controller never decides what a broadcast reaches.
//
// Every port call is guarded: a refusal becomes `notice` (a Toast in the shell)
// and the displayed state stays what it was. No signal is created per render and
// no timer is created here: the shell owns the timer and calls `tick(nowMs)`
// with its own monotonic clock, so the sync rules stay deterministic.

import { type Accessor, signal } from "nsh";

import { SYNC_NOTICE_PREFIX } from "./labels";
import type { SyncBridgePort } from "./syncBridge";
import {
  DEFAULT_SYNC_CONFIG,
  seekStepMs,
  stepMsFor,
  type CellDescriptor,
  type CellObservation,
  type SeekSlotName,
  type SeekSyncModeName,
  type SyncAction,
  type SyncCellState,
  type SyncConfig,
  type SyncOutcome,
  type SyncState,
  type ViewPatch,
} from "./types";

/** The state before a coordinator is attached. */
export const INITIAL_SYNC_STATE: SyncState = {
  config: DEFAULT_SYNC_CONFIG,
  lastToken: 0,
  cells: [],
  hasOffsets: false,
  isLinedUpOnPlay: false,
};

/** What the shell must give a controller. */
export interface SyncControllerDeps {
  /** The bridge port (Rust in production, in memory in tests). */
  port: SyncBridgePort;
  /** The cells to register as soon as the coordinator exists. */
  cells?: CellDescriptor[];
}

/** The controller's surface for components, the shell and tests. */
export interface SyncController {
  /** The coordinator's whole state. */
  state: Accessor<SyncState>;
  /** What the last action planned, for the shell to apply. */
  lastOutcome: Accessor<SyncOutcome | null>;
  /** The last refusal, for a Toast; cleared on the next successful call. */
  notice: Accessor<string | null>;
  /** The cell the Sync Offset dialog is open for, or `null`. */
  dialogCell: Accessor<string | null>;
  /** Whether the dialog is open. */
  isDialogOpen: Accessor<boolean>;
  /** The coordinator handle (empty until `attach`). */
  handle(): string;

  /** Create the coordinator and register the cells. */
  attach(): void;
  /** Destroy the coordinator (the cell grid closed). */
  dispose(): void;
  /** Re-read the state (after a playlist load, for instance). */
  refresh(): void;

  /** Register one cell (idempotent). */
  registerCell(descriptor: CellDescriptor): void;
  /** Remove one cell. */
  unregisterCell(cell: string): boolean;
  /** Feed one engine report. */
  report(observation: CellObservation): void;
  /** Mark the viewer's active cell (the line-up's kept one). */
  setActive(cell: string): void;

  /** Open the Sync Offset dialog for `cell`. */
  openOffsetDialog(cell: string): void;
  /** Close it (Escape or the dialog's own close). */
  closeOffsetDialog(): void;

  /** What the dialog draws for a cell, if it is registered. */
  cell(cell: string): SyncCellState | null;

  // The playback commands the shell issues on the viewer's behalf.
  playPause(cell: string, paused: boolean): void;
  seekTo(cell: string, positionMs: number): void;
  scrubTo(cell: string, positionMs: number): void;
  seekPercent(cell: string, fraction: number): void;
  seekStep(cell: string, slot: SeekSlotName, direction: number): void;
  /**
   * "Seek Others (Percent)" (`params/actions.py:1479`): every cell, the leader
   * included, at the same share of its own duration (`all_seek_percent`).
   * `fraction` omitted means the cell's own share of its duration.
   */
  seekOthersPercent(cell: string, fraction?: number | null): void;
  /**
   * "Seek Others (Timecode)" (`params/actions.py:1486`): the others to this
   * cell's moment, each by its offset where seeks go by the time. The leader is
   * not moved. `positionMs` omitted means the cell's own moment.
   */
  seekOthersTimecode(cell: string, positionMs?: number | null): void;
  setRate(cell: string, rate: number): void;
  setView(cell: string, patch: ViewPatch): void;
  viewOnce(cell: string, patch: ViewPatch): void;
  frameStep(cell: string): void;

  // The sync settings.
  setMode(mode: SeekSyncModeName): void;
  setPauseSync(enabled: boolean): void;
  setRateSync(enabled: boolean): void;
  setViewSync(enabled: boolean): void;
  setSeekSteps(shortS: number, mediumS: number, longS: number): void;

  // The offsets.
  setOffset(cell: string, offsetMs: number): void;
  shiftOffset(cell: string, stepMs: number): void;
  shiftOffsetFrames(cell: string, frames: number): void;
  resetOffset(cell: string): void;
  resetAllOffsets(): void;
  lineUpHere(): void;

  // Loading and files.
  fileChanged(
    cell: string,
    change: {
      uri: string;
      sameFile: boolean;
      durationMs?: number | null;
      rate?: number | null;
      syncOffsetMs?: number | null;
    },
  ): void;
  /** A `.gpls`'s settings and offsets apply silently. */
  applyPlaylist(config: SyncConfig, offsets: [string, number][]): void;

  /** A sink applied the commands: the state goes back with the token. */
  reportApplied(cell: string, paused: boolean, token: number | null): void;

  // The continuous-clock drivers (upstream `VideoBlocksManager.follow_clock`,
  // `SyncControl`'s three timers and `hold_at_end`).
  /**
   * A position report from `cell`, now. Call it on **every** report: it is
   * upstream's `follow_clock` pass — held cells go back into the shared time,
   * the countdown refreshes and the start timer is set, and cells just put into
   * the shared time are measured for a catch-up.
   */
  followClock(cell: string, timeMs: number, nowMs: number): void;
  /**
   * The periodic tick, `nowMs` from the shell's monotonic clock. Every start
   * timer, hold check and catch-up seek that is due fires; 400 ms
   * (`HOLD_CHECK_MS`, upstream's shortest period) is the natural cadence.
   */
  tick(nowMs: number): void;
  /**
   * `cell` played to its end: the loop-wrap / end-of-file seam. Held on its last
   * frame in place of starting over out of step, while another cell plays on.
   */
  noteEndReached(cell: string, nowMs: number): void;

  /** The offset's bar text, from Rust (the formatting authority). */
  offsetText(offsetMs: number): string;
  /** One step's milliseconds, from the configuration. */
  stepMs(slot: SeekSlotName): number;
  /** Seconds to milliseconds, for a typed step. */
  stepMsOf(seconds: number): number;
}

/**
 * Create a controller. Create it once per grid and `dispose()` it when the
 * grid closes; it owns the coordinator handle.
 */
export function createSyncController(deps: SyncControllerDeps): SyncController {
  const state = signal<SyncState>(INITIAL_SYNC_STATE);
  const lastOutcome = signal<SyncOutcome | null>(null);
  const notice = signal<string | null>(null);
  const dialogCell = signal<string | null>(null);

  let handle = "";

  /** Run a port call, turning a refusal into the notice. */
  function guarded<T>(call: () => T, fallback: T): T {
    try {
      return call();
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      notice.set(`${SYNC_NOTICE_PREFIX}${message}`);
      return fallback;
    }
  }

  function adopt(): void {
    if (handle === "") return;
    const answer = guarded(() => deps.port.snapshot(handle), null);
    if (answer !== null) state.set(answer);
  }

  function run(action: SyncAction): SyncOutcome | null {
    notice.set(null);
    const outcome = guarded(() => deps.port.execute(handle, action), null);
    lastOutcome.set(outcome);
    adopt();
    return outcome;
  }

  /** Run one of the drivers, whose answer is an outcome like an action's. */
  function drive(call: (handle: string) => SyncOutcome): SyncOutcome | null {
    notice.set(null);
    const outcome = guarded(() => call(handle), null);
    lastOutcome.set(outcome);
    adopt();
    return outcome;
  }

  const controller: SyncController = {
    state,
    lastOutcome,
    notice,
    dialogCell,
    isDialogOpen: () => dialogCell() !== null,
    handle: () => handle,

    attach() {
      notice.set(null);
      if (handle !== "") return;
      const created = guarded(() => deps.port.create(), "");
      if (created === "") return;
      handle = created;
      for (const descriptor of deps.cells ?? []) {
        guarded(() => {
          deps.port.registerCell(handle, descriptor);
          return true;
        }, false);
      }
      adopt();
    },

    dispose() {
      if (handle === "") return;
      const current = handle;
      handle = "";
      guarded(() => deps.port.destroy(current), false);
      state.set(INITIAL_SYNC_STATE);
      lastOutcome.set(null);
      dialogCell.set(null);
    },

    refresh() {
      adopt();
    },

    registerCell(descriptor) {
      if (handle === "") return;
      guarded(() => {
        deps.port.registerCell(handle, descriptor);
        return true;
      }, false);
      adopt();
    },

    unregisterCell(cell) {
      if (handle === "") return false;
      const removed = guarded(() => deps.port.unregisterCell(handle, cell), false);
      if (cell === dialogCell()) dialogCell.set(null);
      adopt();
      return removed;
    },

    report(observation) {
      if (handle === "") return;
      guarded(() => {
        deps.port.observe(handle, observation);
        return true;
      }, false);
      adopt();
    },

    setActive(cell) {
      if (handle === "") return;
      guarded(() => {
        deps.port.setActive(handle, cell);
        return true;
      }, false);
    },

    openOffsetDialog(cell) {
      if (handle === "") return;
      if (controller.cell(cell) === null) return;
      guarded(() => {
        deps.port.setActive(handle, cell);
        return true;
      }, false);
      dialogCell.set(cell);
    },

    closeOffsetDialog() {
      dialogCell.set(null);
    },

    cell(cell) {
      return state().cells.find((entry) => entry.cell === cell) ?? null;
    },

    playPause(cell, paused) {
      if (handle === "") return;
      run({ kind: "userPause", cell, paused });
    },
    seekTo(cell, positionMs) {
      if (handle === "") return;
      run({ kind: "userSeek", cell, positionMs });
    },
    scrubTo(cell, positionMs) {
      if (handle === "") return;
      run({ kind: "userScrub", cell, positionMs });
    },
    seekPercent(cell, fraction) {
      if (handle === "") return;
      run({ kind: "userSeekPercent", cell, fraction });
    },
    seekStep(cell, slot, direction) {
      if (handle === "") return;
      run({ kind: "userSeekStep", cell, slot, direction });
    },
    seekOthersPercent(cell, fraction) {
      if (handle === "") return;
      run({ kind: "userSeekOthersPercent", cell, fraction: fraction ?? null });
    },
    seekOthersTimecode(cell, positionMs) {
      if (handle === "") return;
      run({ kind: "userSeekOthersTimecode", cell, positionMs: positionMs ?? null });
    },
    setRate(cell, rate) {
      if (handle === "") return;
      run({ kind: "userRate", cell, rate });
    },
    setView(cell, patch) {
      if (handle === "") return;
      run({ kind: "userView", cell, patch });
    },
    viewOnce(cell, patch) {
      if (handle === "") return;
      run({ kind: "userViewOnce", cell, patch });
    },
    frameStep(cell) {
      if (handle === "") return;
      run({ kind: "frameStep", cell });
    },

    setMode(mode) {
      if (handle === "") return;
      run({ kind: "setSeekSyncMode", mode });
    },
    setPauseSync(enabled) {
      if (handle === "") return;
      run({ kind: "setPauseSync", enabled });
    },
    setRateSync(enabled) {
      if (handle === "") return;
      run({ kind: "setRateSync", enabled });
    },
    setViewSync(enabled) {
      if (handle === "") return;
      run({ kind: "setViewSync", enabled });
    },
    setSeekSteps(shortS, mediumS, longS) {
      if (handle === "") return;
      run({ kind: "setSeekSteps", steps: { shortS, mediumS, longS } });
    },

    setOffset(cell, offsetMs) {
      if (handle === "") return;
      run({ kind: "setOffset", cell, offsetMs });
    },
    shiftOffset(cell, stepMs) {
      if (handle === "") return;
      run({ kind: "shiftOffset", cell, stepMs });
    },
    shiftOffsetFrames(cell, frames) {
      if (handle === "") return;
      run({ kind: "shiftOffsetFrames", cell, frames });
    },
    resetOffset(cell) {
      if (handle === "") return;
      run({ kind: "resetOffset", cell });
    },
    resetAllOffsets() {
      if (handle === "") return;
      run({ kind: "resetAllOffsets" });
    },
    lineUpHere() {
      if (handle === "") return;
      run({ kind: "lineUpHere" });
    },

    fileChanged(cell, change) {
      if (handle === "") return;
      run({ kind: "fileChanged", cell, ...change });
    },
    applyPlaylist(config, offsets) {
      if (handle === "") return;
      run({ kind: "applyLoadedPlaylist", config, offsetsMs: offsets });
    },

    reportApplied(cell, paused, token) {
      if (handle === "") return;
      const outcome = guarded(
        () => deps.port.onSessionState(handle, cell, paused, token),
        null,
      );
      if (outcome !== null) lastOutcome.set(outcome);
      adopt();
    },

    followClock(cell, timeMs, nowMs) {
      if (handle === "") return;
      drive((current) => deps.port.followClock(current, cell, timeMs, nowMs));
    },
    tick(nowMs) {
      if (handle === "") return;
      drive((current) => deps.port.tick(current, nowMs));
    },
    noteEndReached(cell, nowMs) {
      if (handle === "") return;
      drive((current) => deps.port.noteEndReached(current, cell, nowMs));
    },

    offsetText(offsetMs) {
      return guarded(() => deps.port.offsetText(offsetMs), "");
    },
    stepMs(slot) {
      return guarded(() => stepMsFor(state().config, slot), seekStepMs(0));
    },
    stepMsOf(seconds) {
      return guarded(() => deps.port.seekStepMs(seconds), seekStepMs(seconds));
    },
  };

  return controller;
}
