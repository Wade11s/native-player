// The bridge to `player-core`'s `Sync` module (P2.4, issue #19).
//
// [`rustSyncPort`] translates the module's JSON envelopes into the typed
// [`SyncBridgePort`] the controller and the dialog use. It takes the module as
// an argument (defaulting to the real `player-core` export), so a test passes a
// recording object and proves the exact call sequence and envelope parsing
// without the native module — the shape issue #15's settings bridge and issue
// #16's loop bridge use.
//
// A refusal (`{"ok": false, "error": …}`) throws an `Error` with the bridge's
// own message: an unknown handle or malformed action must be seen by the
// controller (it becomes a Toast), never swallowed.
//
// The module import never touches libmpv (the nshm is a plain module), and
// nothing here runs at import time.

import { Sync } from "player-core";

import type {
  CellDescriptor,
  CellObservation,
  SeekSlotName,
  SeekSteps,
  SyncAction,
  SyncCellState,
  SyncCommand,
  SyncConfig,
  SyncNote,
  SyncOutcome,
  SyncState,
  ViewPatch,
} from "./types";

/** The `player-core` `Sync` members this bridge uses, as plain signatures. */
export interface SyncModule {
  create(): string;
  destroy(handle: string): boolean;
  count(): number;
  snapshot(handle: string): string;
  registerCell(handle: string, cellJson: string): string;
  unregisterCell(handle: string, cell: string): string;
  observe(handle: string, observationJson: string): string;
  setActive(handle: string, cell: string): string;
  execute(handle: string, actionJson: string): string;
  onSessionState(handle: string, cell: string, paused: boolean, token: number | null): string;
  followClock(handle: string, cell: string, timeMs: number, nowMs: number): string;
  tick(handle: string, nowMs: number): string;
  noteEndReached(handle: string, cell: string, nowMs: number): string;
  configFromPlaylist(playlistText: string): string;
  offsetsFromPlaylist(playlistText: string): string;
  offsetText(offsetMs: number): string;
  seekStepMs(seconds: number): string;
  sharedTime(handle: string, cell: string, timeMs: number): string;
  goTo(handle: string, cell: string, sharedMs: number): string;
  cellState(handle: string, cell: string): string;
  stepForSlot(configJson: string, slot: string): string;
}

/** The port the controller and the dialog depend on. */
export interface SyncBridgePort {
  create(): string;
  destroy(handle: string): boolean;
  count(): number;
  snapshot(handle: string): SyncState;
  registerCell(handle: string, descriptor: CellDescriptor): void;
  unregisterCell(handle: string, cell: string): boolean;
  observe(handle: string, observation: CellObservation): void;
  setActive(handle: string, cell: string): void;
  execute(handle: string, action: SyncAction): SyncOutcome;
  onSessionState(
    handle: string,
    cell: string,
    paused: boolean,
    token: number | null,
  ): SyncOutcome;
  /** A position report, with the caller's monotonic clock in milliseconds. */
  followClock(handle: string, cell: string, timeMs: number, nowMs: number): SyncOutcome;
  /** The periodic tick: every start timer, hold check and catch-up that is due. */
  tick(handle: string, nowMs: number): SyncOutcome;
  /** A cell played to its end (the loop wrap / end-of-file seam). */
  noteEndReached(handle: string, cell: string, nowMs: number): SyncOutcome;
  configFromPlaylist(playlistText: string): SyncConfig;
  offsetsFromPlaylist(playlistText: string): { uri: string; syncOffsetMs: number }[];
  offsetText(offsetMs: number): string;
  seekStepMs(seconds: number): number;
  sharedTime(handle: string, cell: string, timeMs: number): number;
  /** The `go_to` rule applied: its seek **and** its notes. */
  goTo(handle: string, cell: string, sharedMs: number): SyncGoToOutcome;
  cellState(handle: string, cell: string): SyncCellState;
  stepForSlot(config: SyncConfig, slot: SeekSlotName): number;
}

/** What `Sync.goTo` answers: the seek it planned and the notes it made. */
export interface SyncGoToOutcome {
  commands: SyncCommand[];
  notes: SyncNote[];
}

/** One parsed envelope: `ok` and the object's own fields. */
type Envelope = { ok: true; [key: string]: unknown } | { ok: false; error?: unknown };

/** Parse an envelope, throwing the bridge's message on a refusal. */
function parse(answer: string): Extract<Envelope, { ok: true }> {
  let envelope: Envelope;
  try {
    envelope = JSON.parse(answer) as Envelope;
  } catch (error) {
    throw new Error(`the sync bridge answered unreadable JSON: ${String(error)}`);
  }
  if (envelope.ok !== true) {
    const message =
      typeof envelope.error === "string" ? envelope.error : "the sync bridge refused the call";
    throw new Error(message);
  }
  return envelope;
}

function asNumber(value: unknown, what: string): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${what} is not a number: ${String(value)}`);
  }
  return value;
}

function asBoolean(value: unknown, what: string): boolean {
  if (typeof value !== "boolean") {
    throw new Error(`${what} is not a boolean: ${String(value)}`);
  }
  return value;
}

function asString(value: unknown, what: string): string {
  if (typeof value !== "string") {
    throw new Error(`${what} is not a string: ${String(value)}`);
  }
  return value;
}

function asObject(value: unknown, what: string): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error(`${what} is not an object`);
  }
  return value as Record<string, unknown>;
}

const MODES = ["disabled", "percent", "timecode"] as const;

/** A seek mode from the wire, refusing anything else. */
export function asSeekSyncMode(value: unknown): SyncConfig["seekSyncMode"] {
  if (typeof value === "string" && (MODES as readonly string[]).includes(value)) {
    return value as SyncConfig["seekSyncMode"];
  }
  throw new Error(`\`${String(value)}\` is not a seek sync mode`);
}

/** A configuration from the wire. */
function asConfig(value: unknown): SyncConfig {
  const config = asObject(value, "the sync config");
  const steps = asObject(config.seekSteps, "the seek steps");
  return {
    seekSyncMode: asSeekSyncMode(config.seekSyncMode),
    viewSync: asBoolean(config.viewSync, "viewSync"),
    pauseSync: asBoolean(config.pauseSync, "pauseSync"),
    rateSync: asBoolean(config.rateSync, "rateSync"),
    seekSteps: {
      shortS: asNumber(steps.shortS, "shortS"),
      mediumS: asNumber(steps.mediumS, "mediumS"),
      longS: asNumber(steps.longS, "longS"),
    },
  };
}

/** A cell's state from the wire. */
function asCellState(value: unknown): SyncCellState {
  const cell = asObject(value, "the cell state");
  const hold = cell.hold;
  return {
    cell: asString(cell.cell, "cell"),
    sessionId: typeof cell.sessionId === "string" ? cell.sessionId : asString(cell.cell, "cell"),
    syncOffsetMs: asNumber(cell.syncOffsetMs, "syncOffsetMs"),
    offsetTxt: asString(cell.offsetTxt, "offsetTxt"),
    hold: hold === null ? null : (asString(hold, "hold") as SyncCellState["hold"]),
    isHeld: asBoolean(cell.isHeld, "isHeld"),
    isPausedAfter: asBoolean(cell.isPausedAfter, "isPausedAfter"),
    isPaused: asBoolean(cell.isPaused, "isPaused"),
    isInitialized: asBoolean(cell.isInitialized, "isInitialized"),
    durationMs: asNumber(cell.durationMs, "durationMs"),
    positionMs: asNumber(cell.positionMs, "positionMs"),
    rate: asNumber(cell.rate, "rate"),
  };
}

/** A whole state from the wire. */
function asState(value: unknown): SyncState {
  const state = asObject(value, "the sync state");
  const cells = state.cells;
  if (!Array.isArray(cells)) throw new Error("the sync state's cells are not a list");
  return {
    config: asConfig(state.config),
    lastToken: asNumber(state.lastToken, "lastToken"),
    cells: cells.map(asCellState),
    hasOffsets: asBoolean(state.hasOffsets, "hasOffsets"),
    isLinedUpOnPlay: asBoolean(state.isLinedUpOnPlay, "isLinedUpOnPlay"),
  };
}

/** A command from the wire. */
function asCommand(value: unknown): SyncCommand {
  const command = asObject(value, "a command");
  const kind = asString(command.kind, "a command's kind");
  const cell = asString(command.cell, "a command's cell");
  switch (kind) {
    case "play":
      return { kind, cell };
    case "pause":
      return { kind, cell };
    case "setRate":
      return { kind, cell, rate: asNumber(command.rate, "rate") };
    case "seek":
      return { kind, cell, positionMs: asNumber(command.positionMs, "positionMs") };
    case "seekPercent":
      return { kind, cell, fraction: asNumber(command.fraction, "fraction") };
    case "view":
      return { kind, cell, patch: asObject(command.patch, "patch") as ViewPatch };
    default:
      throw new Error(`unknown sync command \`${kind}\``);
  }
}

/** A note from the wire: the status line's text or the offset's tag. */
function asNote(value: unknown): SyncNote {
  const entry = asObject(value, "a note");
  const kind = asString(entry.kind, "a note's kind");
  if (kind !== "info" && kind !== "offsetNote") {
    throw new Error(`unknown sync note \`${kind}\``);
  }
  return {
    kind,
    cell: asString(entry.cell, "a note's cell"),
    text: asString(entry.text, "a note's text"),
  };
}

/** An outcome from the wire. */
function asOutcome(value: unknown): SyncOutcome {
  const outcome = asObject(value, "the outcome");
  const commands = outcome.commands;
  const notes = outcome.notes;
  const writes = outcome.playlistWrites;
  if (!Array.isArray(commands)) throw new Error("the outcome's commands are not a list");
  if (!Array.isArray(notes)) throw new Error("the outcome's notes are not a list");
  if (!Array.isArray(writes)) throw new Error("the outcome's writes are not a list");
  return {
    commands: commands.map(asCommand),
    notes: notes.map(asNote),
    playlistWrites: writes.map((write) => {
      if (!Array.isArray(write) || write.length !== 2) {
        throw new Error("a playlist write is not a [key, value] pair");
      }
      return [asString(write[0], "a write's key"), write[1]] as [string, unknown];
    }),
    token: outcome.token === null || outcome.token === undefined ? null : asNumber(outcome.token, "token"),
    source:
      typeof outcome.source === "string"
        ? outcome.source
        : outcome.source === null || outcome.source === undefined
          ? null
          : asString(outcome.source, "source"),
    suppressed: asBoolean(outcome.suppressed, "suppressed"),
  };
}

/** The production port over the real module. */
export function rustSyncPort(module: SyncModule = Sync as unknown as SyncModule): SyncBridgePort {
  return {
    create: () => module.create(),
    destroy: (handle) => module.destroy(handle),
    count: () => module.count(),
    snapshot(handle) {
      const answer = parse(module.snapshot(handle));
      return asState(answer.state);
    },
    registerCell(handle, descriptor) {
      parse(module.registerCell(handle, JSON.stringify(descriptor)));
    },
    unregisterCell(handle, cell) {
      return asBoolean(parse(module.unregisterCell(handle, cell)).removed, "removed");
    },
    observe(handle, observation) {
      parse(module.observe(handle, JSON.stringify(observation)));
    },
    setActive(handle, cell) {
      parse(module.setActive(handle, cell));
    },
    execute(handle, action) {
      const answer = parse(module.execute(handle, JSON.stringify(action)));
      return asOutcome(answer.outcome);
    },
    onSessionState(handle, cell, paused, token) {
      const answer = parse(module.onSessionState(handle, cell, paused, token));
      return asOutcome(answer.outcome);
    },
    followClock(handle, cell, timeMs, nowMs) {
      const answer = parse(module.followClock(handle, cell, timeMs, nowMs));
      return asOutcome(answer.outcome);
    },
    tick(handle, nowMs) {
      const answer = parse(module.tick(handle, nowMs));
      return asOutcome(answer.outcome);
    },
    noteEndReached(handle, cell, nowMs) {
      const answer = parse(module.noteEndReached(handle, cell, nowMs));
      return asOutcome(answer.outcome);
    },
    configFromPlaylist(playlistText) {
      const answer = parse(module.configFromPlaylist(playlistText));
      return asConfig(answer.config);
    },
    offsetsFromPlaylist(playlistText) {
      const answer = parse(module.offsetsFromPlaylist(playlistText));
      const offsets = answer.offsets;
      if (!Array.isArray(offsets)) throw new Error("the offsets are not a list");
      return offsets.map((entry) => {
        const offset = asObject(entry, "an offset");
        return {
          uri: asString(offset.uri, "uri"),
          syncOffsetMs: asNumber(offset.syncOffsetMs, "syncOffsetMs"),
        };
      });
    },
    offsetText(offsetMs) {
      return asString(parse(module.offsetText(offsetMs)).text, "text");
    },
    seekStepMs(seconds) {
      return asNumber(parse(module.seekStepMs(seconds)).ms, "ms");
    },
    sharedTime(handle, cell, timeMs) {
      return asNumber(parse(module.sharedTime(handle, cell, timeMs)).sharedMs, "sharedMs");
    },
    goTo(handle, cell, sharedMs) {
      const answer = parse(module.goTo(handle, cell, sharedMs));
      const commands = answer.commands;
      if (!Array.isArray(commands)) throw new Error("the go-to commands are not a list");
      const notes = answer.notes;
      if (!Array.isArray(notes)) throw new Error("the go-to notes are not a list");
      return {
        commands: commands.map(asCommand),
        notes: notes.map(asNote),
      };
    },
    cellState(handle, cell) {
      return asCellState(parse(module.cellState(handle, cell)));
    },
    stepForSlot(config, slot) {
      return asNumber(parse(module.stepForSlot(JSON.stringify(config), slot)).ms, "ms");
    },
  };
}

/** The default steps a configuration carries, for a test's convenience. */
export function stepsOf(config: SyncConfig): SeekSteps {
  return config.seekSteps;
}
