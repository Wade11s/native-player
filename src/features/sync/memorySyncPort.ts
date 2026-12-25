// The in-memory sync port: a fake `SyncBridgePort` for the preview and every
// headless test (issue #19).
//
// It behaves like the Rust coordinator where the *surfaces* matter — an offset
// is clamped, a timecode seek moves the others by their offsets, a percent seek
// moves them by the fraction, a pause or a speed follows only when its switch is
// on, opening a playlist makes no command, and a **viewer's own seek is
// unclamped** exactly as `user_seek_absolute` is — and records every call so a
// test can assert the exact sequence. Only a *shared-time* seek (`goTo`) lands
// on `length - END_HOLD_MS`, because only there does Rust's `go_to` hold.
//
// It never touches the native module, a session, a file or libmpv. The rules
// themselves are Rust's and are proved by `cargo test`; this is the UI's double.

import {
  clampOffset,
  DEFAULT_SEEK_STEPS,
  MAX_OFFSET_MS,
  offsetText,
  seekStepMs,
  stepMsFor,
  timeText,
  type CellDescriptor,
  type CellObservation,
  type SeekSlotName,
  type SyncAction,
  type SyncCellState,
  type SyncCommand,
  type SyncConfig,
  type SyncNote,
  type SyncOutcome,
  type SyncState,
} from "./types";
import type { SyncBridgePort, SyncGoToOutcome } from "./syncBridge";

/** A cell as the fake holds it. */
interface FakeCell {
  descriptor: CellDescriptor;
  syncOffsetMs: number;
  positionMs: number;
  isPaused: boolean;
  rate: number;
  isHeld: boolean;
  hold: "WAITING" | "ENDED" | null;
  isPausedAfter: boolean;
}

/** The fake's own state for one handle. */
interface FakeHandle {
  cells: Map<string, FakeCell>;
  config: SyncConfig;
  lastToken: number;
  executed: SyncAction[];
  playlistWrites: [string, unknown][];
  /** Every position report the shell drove through `followClock`. */
  follows: { cell: string; timeMs: number; nowMs: number }[];
  /** Every tick's clock. */
  ticks: number[];
  /** Every end-of-media seam the shell reported. */
  ends: { cell: string; nowMs: number }[];
}

/** The memory port, with the calls it recorded. */
export interface MemorySyncPort extends SyncBridgePort {
  /** Every action executed, in order. */
  executed: SyncAction[];
  /** Every action executed, in order. */
  executedFor(handle: string): SyncAction[];
  /** Every playlist write the fake was asked for. */
  writesFor(handle: string): [string, unknown][];
  /** The fake's configuration for a handle. */
  configFor(handle: string): SyncConfig;
  /** The state the fake holds for a cell. */
  cell(handle: string, cell: string): FakeCell;
  /** Every position report driven through `followClock`, in order. */
  followsFor(handle: string): { cell: string; timeMs: number; nowMs: number }[];
  /** Every tick's clock, in order. */
  ticksFor(handle: string): number[];
  /** Every end-of-media seam reported, in order. */
  endsFor(handle: string): { cell: string; nowMs: number }[];
  /** How many handles were created. */
  created: number;
  /** How many were destroyed. */
  destroyed: number;
}

const START = "memory-sync-";

/** The hold boundary Rust's `go_to` uses (`END_HOLD_MS`). */
const END_HOLD_MS = 250;

/** Create the fake. */
export function createMemorySyncPort(): MemorySyncPort {
  const handles = new Map<string, FakeHandle>();
  let next = 1;
  let created = 0;
  let destroyed = 0;
  const executed: SyncAction[] = [];

  function handleOf(handle: string): FakeHandle {
    const state = handles.get(handle);
    if (state === undefined) throw new Error(`no sync coordinator for handle ${handle}`);
    return state;
  }

  function outcome(
    commands: SyncCommand[] = [],
    notes: SyncNote[] = [],
    token: number | null = null,
    source: string | null = null,
  ): SyncOutcome {
    return { commands, notes, playlistWrites: [], token, source, suppressed: false };
  }

  function noteOffset(of: FakeHandle, cell: FakeCell): SyncNote {
    const shown = of.config.seekSyncMode === "timecode" && cell.syncOffsetMs !== 0;
    return { kind: "offsetNote", cell: cell.descriptor.cell, text: shown ? offsetText(cell.syncOffsetMs) : "" };
  }

  function offsetCell(of: FakeHandle, cell: FakeCell, offsetMs: number): SyncOutcome {
    const wasByTime = of.config.seekSyncMode === "timecode";
    const shared = cell.positionMs - cell.syncOffsetMs;
    cell.syncOffsetMs = clampOffset(offsetMs);
    const commands: SyncCommand[] = [];
    if (wasByTime && cell.descriptor.isInitialized && cell.descriptor.isSeekable && !cell.isHeld) {
      const target = Math.max(0, shared + cell.syncOffsetMs);
      cell.positionMs = target;
      commands.push({ kind: "seek", cell: cell.descriptor.cell, positionMs: target });
    }
    return outcome(
      commands,
      [noteOffset(of, cell), { kind: "info", cell: cell.descriptor.cell, text: `Sync offset: ${offsetText(cell.syncOffsetMs)}` }],
    );
  }

  function others(of: FakeHandle, cell: string): FakeCell[] {
    return [...of.cells.values()].filter((entry) => entry.descriptor.cell !== cell);
  }

  /**
   * A viewer's own seek: **unclamped**, as Rust's `user_seek_absolute` is
   * (`coordinator.rs`: the cell's own seek is the shell's, not the shared
   * time's). Only `goTo` below holds at `length - END_HOLD_MS`.
   */
  function seekCommand(cell: FakeCell, positionMs: number): SyncCommand {
    cell.positionMs = positionMs;
    return { kind: "seek", cell: cell.descriptor.cell, positionMs };
  }

  /** A **shared-time** seek: Rust's `go_to` holds at `length - END_HOLD_MS`. */
  function goToCommand(cell: FakeCell, sharedMs: number): SyncCommand {
    const length = cell.descriptor.durationMs;
    const target = sharedMs + cell.syncOffsetMs;
    const landed =
      length > 0
        ? Math.min(Math.max(0, length - END_HOLD_MS), Math.max(0, target))
        : Math.max(0, target);
    cell.positionMs = landed;
    return { kind: "seek", cell: cell.descriptor.cell, positionMs: landed };
  }

  const port: MemorySyncPort = {
    executed,
    created: 0,
    destroyed: 0,

    executedFor(handle) {
      return handleOf(handle).executed;
    },
    writesFor(handle) {
      return handleOf(handle).playlistWrites;
    },
    configFor(handle) {
      return handleOf(handle).config;
    },
    cell(handle, cell) {
      const found = handleOf(handle).cells.get(cell);
      if (found === undefined) throw new Error(`no sync cell ${cell}`);
      return found;
    },
    followsFor(handle) {
      return handleOf(handle).follows;
    },
    ticksFor(handle) {
      return handleOf(handle).ticks;
    },
    endsFor(handle) {
      return handleOf(handle).ends;
    },

    create() {
      const handle = `${START}${next}`;
      next += 1;
      created += 1;
      port.created = created;
      handles.set(handle, {
        cells: new Map(),
        config: {
          seekSyncMode: "disabled",
          viewSync: false,
          pauseSync: false,
          rateSync: false,
          seekSteps: { ...DEFAULT_SEEK_STEPS },
        },
        lastToken: 0,
        executed: [],
        playlistWrites: [],
        follows: [],
        ticks: [],
        ends: [],
      });
      return handle;
    },
    destroy(handle) {
      const removed = handles.delete(handle);
      if (removed) {
        destroyed += 1;
        port.destroyed = destroyed;
      }
      return removed;
    },
    count: () => handles.size,
    snapshot(handle) {
      const of = handleOf(handle);
      const cells: SyncCellState[] = [...of.cells.values()].map((cell) => ({
        cell: cell.descriptor.cell,
        sessionId: cell.descriptor.sessionId ?? cell.descriptor.cell,
        syncOffsetMs: cell.syncOffsetMs,
        offsetTxt: offsetText(cell.syncOffsetMs),
        hold: cell.hold,
        isHeld: cell.isHeld,
        isPausedAfter: cell.isPausedAfter,
        isPaused: cell.isPaused,
        isInitialized: cell.descriptor.isInitialized,
        durationMs: cell.descriptor.durationMs,
        positionMs: cell.positionMs,
        rate: cell.rate,
      }));
      return {
        config: { ...of.config, seekSteps: { ...of.config.seekSteps } },
        lastToken: of.lastToken,
        cells,
        hasOffsets: cells.some((cell) => cell.syncOffsetMs !== 0),
        isLinedUpOnPlay: of.config.seekSyncMode === "timecode" && cells.some((cell) => cell.syncOffsetMs !== 0),
      };
    },
    registerCell(handle, descriptor) {
      const of = handleOf(handle);
      of.cells.set(descriptor.cell, {
        descriptor,
        syncOffsetMs: descriptor.syncOffsetMs,
        positionMs: descriptor.positionMs,
        isPaused: descriptor.isPaused,
        rate: descriptor.rate,
        isHeld: false,
        hold: null,
        isPausedAfter: descriptor.isPaused,
      });
    },
    unregisterCell(handle, cell) {
      return handleOf(handle).cells.delete(cell);
    },
    observe(handle, observation) {
      const of = handleOf(handle);
      const cell = of.cells.get(observation.cell);
      if (cell === undefined) throw new Error(`no sync cell ${observation.cell}`);
      cell.positionMs = observation.positionMs;
      if (typeof observation.durationMs === "number") cell.descriptor.durationMs = observation.durationMs;
      if (typeof observation.isPaused === "boolean") cell.isPaused = observation.isPaused;
      if (typeof observation.rate === "number") cell.rate = observation.rate;
      if (typeof observation.msPerFrame === "number") cell.descriptor.msPerFrame = observation.msPerFrame;
    },
    setActive(handle, cell) {
      if (!handleOf(handle).cells.has(cell)) throw new Error(`no sync cell ${cell}`);
    },
    execute(handle, action) {
      const of = handleOf(handle);
      of.executed.push(action);
      executed.push(action);

      switch (action.kind) {
        case "setSeekSyncMode": {
          of.config.seekSyncMode = action.mode;
          of.playlistWrites.push(["playlist/seek_sync_mode", action.mode]);
          const notes = [...of.cells.values()].map((cell) => noteOffset(of, cell));
          return outcome([], notes);
        }
        case "setPauseSync":
          of.config.pauseSync = action.enabled;
          of.playlistWrites.push(["playlist/pause_sync", action.enabled]);
          return outcome();
        case "setRateSync":
          of.config.rateSync = action.enabled;
          of.playlistWrites.push(["playlist/rate_sync", action.enabled]);
          return outcome();
        case "setViewSync":
          of.config.viewSync = action.enabled;
          of.playlistWrites.push(["playlist/view_sync", action.enabled]);
          return outcome();
        case "setSeekSteps":
          of.config.seekSteps = { ...action.steps };
          return outcome();
        case "setOffset": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          return offsetCell(of, cell, action.offsetMs);
        }
        case "shiftOffset": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          return offsetCell(of, cell, cell.syncOffsetMs + action.stepMs);
        }
        case "shiftOffsetFrames": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          return offsetCell(of, cell, cell.syncOffsetMs + seekStepMs((action.frames * cell.descriptor.msPerFrame) / 1000));
        }
        case "resetOffset": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          return offsetCell(of, cell, 0);
        }
        case "resetAllOffsets": {
          const notes: SyncNote[] = [];
          for (const cell of of.cells.values()) {
            if (cell.syncOffsetMs !== 0) {
              cell.syncOffsetMs = 0;
              notes.push(noteOffset(of, cell));
            }
          }
          return outcome([], notes);
        }
        case "lineUpHere": {
          const cells = [...of.cells.values()];
          if (cells.length < 2) return outcome();
          const first = cells[0];
          const shared = first.positionMs - first.syncOffsetMs;
          const notes: SyncNote[] = [];
          for (const cell of cells) {
            cell.syncOffsetMs = clampOffset(cell.positionMs - shared);
            notes.push(noteOffset(of, cell));
          }
          of.config.seekSyncMode = "timecode";
          of.playlistWrites.push(["playlist/seek_sync_mode", "timecode"]);
          return outcome([], notes);
        }
        case "userSeek":
        case "userScrub": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const commands: SyncCommand[] = [seekCommand(cell, action.positionMs)];
          if (of.config.seekSyncMode === "percent" && cell.descriptor.durationMs > 0) {
            const fraction = cell.positionMs / cell.descriptor.durationMs;
            for (const other of others(of, action.cell)) {
              other.positionMs = Math.trunc(fraction * other.descriptor.durationMs);
              commands.push({ kind: "seekPercent", cell: other.descriptor.cell, fraction });
            }
          } else if (of.config.seekSyncMode === "timecode") {
            const shared = cell.positionMs - cell.syncOffsetMs;
            for (const other of others(of, action.cell)) {
              commands.push(goToCommand(other, shared));
            }
          }
          return outcome(commands);
        }
        case "userSeekOthersPercent": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          // Every cell, the leader included (`all_seek_percent`).
          const fraction =
            typeof action.fraction === "number"
              ? Math.min(1, Math.max(0, action.fraction))
              : cell.descriptor.durationMs > 0
                ? cell.positionMs / cell.descriptor.durationMs
                : null;
          if (fraction === null) return outcome();
          const commands: SyncCommand[] = [];
          for (const target of of.cells.values()) {
            target.positionMs = Math.trunc(fraction * target.descriptor.durationMs);
            commands.push({
              kind: "seekPercent",
              cell: target.descriptor.cell,
              fraction,
            });
          }
          return outcome(commands, [], null, action.cell);
        }
        case "userSeekOthersTimecode": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const timeMs =
            typeof action.positionMs === "number" ? action.positionMs : cell.positionMs;
          const commands: SyncCommand[] = [];
          if (of.config.seekSyncMode === "timecode") {
            const shared = timeMs - cell.syncOffsetMs;
            for (const other of others(of, action.cell)) {
              commands.push(goToCommand(other, shared));
            }
          } else {
            for (const other of others(of, action.cell)) {
              commands.push(seekCommand(other, timeMs));
            }
          }
          return outcome(commands, [], null, action.cell);
        }
        case "userSeekPercent": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const target = Math.trunc(action.fraction * cell.descriptor.durationMs);
          const commands = [seekCommand(cell, target)];
          if (of.config.seekSyncMode === "percent") {
            for (const other of others(of, action.cell)) {
              other.positionMs = Math.trunc(action.fraction * other.descriptor.durationMs);
              commands.push({ kind: "seekPercent", cell: other.descriptor.cell, fraction: action.fraction });
            }
          }
          return outcome(commands);
        }
        case "userSeekStep": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const delta = stepMsFor(of.config, action.slot) * Math.sign(action.direction);
          // Rust's `user_seek_step` clamps the step to `[0, length]`; the seek it
          // then makes is a plain viewer seek.
          const length = cell.descriptor.durationMs;
          const at = cell.positionMs + delta;
          const positionMs =
            length > 0 ? Math.min(length, Math.max(0, at)) : Math.max(0, at);
          return port.execute(handle, { kind: "userSeek", cell: action.cell, positionMs });
        }
        case "userPause": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const commands: SyncCommand[] = [];
          if (cell.isPaused !== action.paused) {
            cell.isPaused = action.paused;
            commands.push({ kind: action.paused ? "pause" : "play", cell: action.cell });
          }
          if (of.config.pauseSync) {
            const token = ++of.lastToken;
            for (const other of others(of, action.cell)) {
              if (other.isPaused !== action.paused) {
                other.isPaused = action.paused;
                commands.push({ kind: action.paused ? "pause" : "play", cell: other.descriptor.cell });
              }
            }
            return { ...outcome(commands), token };
          }
          return outcome(commands);
        }
        case "userRate": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const commands: SyncCommand[] = [{ kind: "setRate", cell: action.cell, rate: action.rate }];
          cell.rate = action.rate;
          if (of.config.rateSync) {
            const token = ++of.lastToken;
            for (const other of others(of, action.cell)) {
              other.rate = action.rate;
              commands.push({ kind: "setRate", cell: other.descriptor.cell, rate: action.rate });
            }
            return { ...outcome(commands), token };
          }
          return outcome(commands);
        }
        case "userView":
        case "userViewOnce": {
          if (!of.config.viewSync && action.kind === "userView") return outcome();
          const token = of.config.viewSync ? ++of.lastToken : null;
          const commands = others(of, action.cell).map((other) => ({
            kind: "view" as const,
            cell: other.descriptor.cell,
            patch: action.patch,
          }));
          return { ...outcome(commands), token };
        }
        case "frameStep": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          const commands: SyncCommand[] = [];
          // `manual_seek` emits the step's pause only `if self.video_tracks`.
          const hasVideo = cell.descriptor.hasVideo !== false;
          if (hasVideo && (of.config.pauseSync || of.config.seekSyncMode !== "disabled")) {
            for (const other of others(of, action.cell)) {
              other.isPaused = true;
              commands.push({ kind: "pause", cell: other.descriptor.cell });
            }
          }
          if (of.config.seekSyncMode === "timecode") {
            const shared = cell.positionMs - cell.syncOffsetMs;
            for (const other of others(of, action.cell)) {
              commands.push(goToCommand(other, shared));
            }
          } else if (of.config.seekSyncMode === "percent" && cell.descriptor.durationMs > 0) {
            const fraction = cell.positionMs / cell.descriptor.durationMs;
            for (const other of others(of, action.cell)) {
              other.positionMs = Math.trunc(fraction * other.descriptor.durationMs);
              commands.push({ kind: "seekPercent", cell: other.descriptor.cell, fraction });
            }
          }
          return outcome(commands);
        }
        case "fileChanged": {
          const cell = of.cells.get(action.cell);
          if (cell === undefined) throw new Error(`no sync cell ${action.cell}`);
          cell.descriptor.uri = action.uri;
          if (action.sameFile) {
            if (typeof action.syncOffsetMs === "number") cell.syncOffsetMs = clampOffset(action.syncOffsetMs);
          } else {
            cell.syncOffsetMs = 0;
            cell.positionMs = 0;
            if (typeof action.durationMs === "number") cell.descriptor.durationMs = action.durationMs;
            if (typeof action.rate === "number") cell.rate = action.rate;
            const commands: SyncCommand[] = [];
            if (of.config.rateSync && of.cells.size > 1) {
              const groupRate = [...of.cells.values()].find((entry) => entry !== cell)?.rate ?? cell.rate;
              cell.rate = groupRate;
              commands.push({ kind: "setRate", cell: action.cell, rate: groupRate });
            }
            return outcome(commands, [], null);
          }
          return outcome();
        }
        case "applyLoadedPlaylist": {
          of.config = { ...action.config, seekSteps: { ...action.config.seekSteps } };
          for (const [cellId, offsetMs] of action.offsetsMs) {
            const cell = of.cells.get(cellId);
            if (cell !== undefined) cell.syncOffsetMs = clampOffset(offsetMs);
          }
          return outcome();
        }
        default:
          throw new Error(`unknown sync action \`${(action as { kind: string }).kind}\``);
      }
    },
    onSessionState(handle, cell, paused) {
      // Scoped to the handle that reported, as Rust's is: two controllers on one
      // port never see each other's pause state.
      const found = handleOf(handle).cells.get(cell);
      if (found !== undefined) found.isPaused = paused;
      return outcome();
    },
    followClock(handle, cell, timeMs, nowMs) {
      const of = handleOf(handle);
      if (!of.cells.has(cell)) throw new Error(`no sync cell ${cell}`);
      of.follows.push({ cell, timeMs, nowMs });
      return outcome();
    },
    tick(handle, nowMs) {
      handleOf(handle).ticks.push(nowMs);
      return outcome();
    },
    noteEndReached(handle, cell, nowMs) {
      const of = handleOf(handle);
      const target = of.cells.get(cell);
      if (target === undefined) throw new Error(`no sync cell ${cell}`);
      of.ends.push({ cell, nowMs });

      // Rust's `hold_at_end`: held on its last frame while another cell plays on.
      const isByTime = of.config.seekSyncMode === "timecode";
      const hasClock = others(of, cell).some(
        (other) => other.descriptor.isInitialized && other.descriptor.isSeekable && !other.isHeld && !other.isPaused,
      );
      const length = target.descriptor.durationMs;
      if (!isByTime || target.isHeld || target.descriptor.isLive || length <= 0 || !hasClock) {
        return outcome();
      }

      target.isHeld = true;
      target.hold = "ENDED";
      target.isPausedAfter = target.isPaused;
      target.isPaused = true;
      target.positionMs = Math.max(0, length - END_HOLD_MS);
      return outcome(
        [
          { kind: "pause", cell },
          { kind: "seek", cell, positionMs: target.positionMs },
        ],
        [{ kind: "info", cell, text: "Ended" }],
        null,
        cell,
      );
    },
    configFromPlaylist(playlistText) {
      const parsed = JSON.parse(playlistText) as { settings?: Partial<SyncConfig> & Record<string, unknown> };
      const settings = parsed.settings ?? {};
      return {
        seekSyncMode: (settings.seekSyncMode as SyncConfig["seekSyncMode"] | undefined) ?? "disabled",
        viewSync: settings.viewSync ?? false,
        pauseSync: settings.pauseSync ?? false,
        rateSync: settings.rateSync ?? false,
        seekSteps: { ...DEFAULT_SEEK_STEPS },
      };
    },
    offsetsFromPlaylist() {
      return [];
    },
    offsetText,
    seekStepMs,
    sharedTime(handle, cell, timeMs) {
      return timeMs - port.cell(handle, cell).syncOffsetMs;
    },
    goTo(handle, cell, sharedMs): SyncGoToOutcome {
      const found = port.cell(handle, cell);
      const target = sharedMs + found.syncOffsetMs;
      const length = found.descriptor.durationMs;
      const held = length > 0 && (target < 0 || target > length - END_HOLD_MS);
      const noted: SyncNote[] = [];
      if (held) {
        found.isHeld = true;
        found.hold = target < 0 ? "WAITING" : "ENDED";
        found.isPausedAfter = found.isPaused;
        found.isPaused = true;
        found.positionMs = target < 0 ? 0 : Math.max(0, length - END_HOLD_MS);
        noted.push(
          target < 0
            ? { kind: "info", cell, text: `Starts in ${timeText(Math.ceil(-target / 1000) * 1000)}` }
            : { kind: "info", cell, text: "Ended" },
        );
      } else {
        found.isHeld = false;
        found.hold = null;
        found.positionMs = target;
      }
      return {
        commands: [{ kind: "seek", cell, positionMs: found.positionMs }],
        notes: noted,
      };
    },
    cellState(handle, cell) {
      const found = port.cell(handle, cell);
      return {
        cell: found.descriptor.cell,
        sessionId: found.descriptor.sessionId ?? found.descriptor.cell,
        syncOffsetMs: found.syncOffsetMs,
        offsetTxt: offsetText(found.syncOffsetMs),
        hold: found.hold,
        isHeld: found.isHeld,
        isPausedAfter: found.isPausedAfter,
        isPaused: found.isPaused,
        isInitialized: found.descriptor.isInitialized,
        durationMs: found.descriptor.durationMs,
        positionMs: found.positionMs,
        rate: found.rate,
      };
    },
    stepForSlot(config, slot: SeekSlotName) {
      return stepMsFor(config, slot);
    },
  };

  return port;
}

/** The largest offset a test can type, exported for the boundary cases. */
export const MEMORY_MAX_OFFSET_MS = MAX_OFFSET_MS;
