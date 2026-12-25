// The loop and seek feature's public types (P2.1, issue #16).
//
// The Rust side (`player-core`'s `LoopSeek` nshm) answers JSON envelopes; this
// file is the one place their shapes are named, so the controller, the action
// adapter, the seek bar and every test share exactly one description of them.
//
// Two vocabularies are upstream's and are used verbatim:
//
// - `SeekPrecision`'s setting strings (`exact`, `exact_marks`, `fast`) — a
//   **global** setting (`player/mpv_seek_precision`), not a `playlist/` one;
// - `SeekAim`'s enum names (`EXACT`, `MARK`, `HAND`, `NEXT_FRAME`,
//   `PREVIOUS_FRAME`) — an internal enum upstream never persists in a `.gpls`
//   (`params/static.py:713`). Which one a command gets comes from upstream's
//   `_MANUAL_SEEK_AIMS`: the bar, the seek keys and a random place are `HAND`,
//   a typed-in time is a `MARK`, and a loop or a sync is `EXACT`.

/** Which seeks may land on a key frame (`SeekPrecision`). */
export type SeekPrecisionName = "exact" | "exact_marks" | "fast";

/** What a seek is for (`SeekAim`), by upstream's enum name. */
export type SeekAimName = "EXACT" | "MARK" | "HAND" | "NEXT_FRAME" | "PREVIOUS_FRAME";

/** The loop as the bar draws it (Rust `LoopSnapshot`). */
export interface LoopState {
  /** The video's own loop start, `null` when it has none. */
  loopStartMs: number | null;
  /** The video's own loop end, `null` when it has none. */
  loopEndMs: number | null;
  /** Whether each pass starts somewhere at random. */
  isStartRandom: boolean;
  /** `loop_start`'s effective value (`0` when unset). */
  effectiveStartMs: number;
  /** `loop_end`'s effective value (the duration when unset). */
  effectiveEndMs: number;
  /** The duration the fractions were taken against. */
  durationMs: number;
  /** The highlight's left edge, `0..=1`. */
  startFraction: number;
  /** The highlight's width, `0..=1`. */
  widthFraction: number;
  /** Whether reaching the end only starts the video over. */
  isEndALoop: boolean;
  /** The seek precision in force. */
  precision: SeekPrecisionName;
}

/** The loop after a change, with the shares upstream's signals emit. */
export interface LoopEvent {
  /** The video's own loop start after the change. */
  loopStartMs: number | null;
  /** The video's own loop end after the change. */
  loopEndMs: number | null;
  /** Whether each pass starts somewhere at random. */
  isStartRandom: boolean;
  /** The share `loop_start_change` emitted (`0` when cleared), if it did. */
  shareStart: number | null;
  /** The share `loop_end_change` emitted (`100` when cleared), if it did. */
  shareEnd: number | null;
}

/** What one frame-step press did (Rust `FrameStepOutcome`). */
export interface StepOutcome {
  /** The press only paused (upstream's first press while playing). */
  paused: boolean;
  /** A step command went to the player. */
  sent: boolean;
  /** How many presses still wait behind the step in flight. */
  queued: number;
  /** The command sent, as mpv's argv (`["seek", "0.006", "relative+exact"]`). */
  command: string[] | null;
}

/** Where a relative seek went. */
export interface SeekShiftResult {
  /** The position it landed on, in milliseconds. */
  targetMs: number;
  /** The aim it used. */
  aim: SeekAimName;
  /** The shift crossed an end that does not loop: the end action runs, no seek. */
  endAction: boolean;
}

/** What a position report did. */
export interface ObserveResult {
  /** `armed`, `seeking`, `paused`, `looped` or `idle`. */
  action: "armed" | "seeking" | "paused" | "looped" | "idle";
  /** The mark the loop timer is aimed at, if it is. */
  dueMs: number | null;
  /** Where a loop jump went, if one ran. */
  jumpTargetMs: number | null;
  /** The position the report carried. */
  positionMs: number;
  /** Whether the session is playing. */
  playing: boolean;
  /** How many loop jumps the timer has made. */
  loopJumps: number;
}

/**
 * The port the controller and the action adapter use: one method per
 * `LoopSeek` bridge call, already parsed.
 *
 * The production adapter is [`./bridge`]'s `createRustLoopSeekPort`; tests pass
 * an in-memory fake, so no test touches the native module, a session or libmpv.
 * A refusal throws an `Error` with the bridge's message (an unknown session, a
 * malformed precision), which is the one failure a caller can act on.
 */
export interface LoopSeekPort {
  /** Attach a loop runtime to `sessionId` (idempotent) and answer its loop. */
  attach(sessionId: string): LoopState;
  /** Detach it (its timer worker stops before this returns). */
  detach(sessionId: string): boolean;
  /** Detach every runtime (the quit path). */
  detachAll(): number;
  /** How many runtimes are attached (the leak test). */
  count(): number;
  /** The seek precision in force. */
  precision(): SeekPrecisionName;
  /** Set the seek precision (a global setting upstream). */
  setPrecision(precision: SeekPrecisionName): SeekPrecisionName;
  /** The loop's parameters, effective bounds and highlight fractions. */
  loopState(sessionId: string): LoopState;
  /** `loop.set_start`: the loop starts where the video is now. */
  setLoopStart(sessionId: string): LoopEvent;
  /** `loop.set_end`: the loop ends where the video is now. */
  setLoopEnd(sessionId: string): LoopEvent;
  /** An explicit loop start (upstream ignores an invalid one). */
  setLoopStartTime(sessionId: string, ms: number | null): LoopEvent;
  /** An explicit loop end. */
  setLoopEndTime(sessionId: string, ms: number | null): LoopEvent;
  /** `loop.reset`: clear both sides. */
  resetLoop(sessionId: string): LoopEvent;
  /** `loop.set_random`. */
  setStartRandom(sessionId: string, isStartRandom: boolean): LoopEvent;
  /** `loop.toggle_random`. */
  toggleStartRandom(sessionId: string): LoopEvent;
  /** Go exactly to where a pass starts. */
  seekToLoopStart(sessionId: string): number;
  /** A precision-aware absolute seek. */
  seekAbsoluteFor(
    sessionId: string,
    targetMs: number,
    aim: SeekAimName,
    fps: number | null,
  ): void;
  /** A manual relative seek, going round the loop's segment. */
  seekShift(sessionId: string, deltaMs: number, aim: SeekAimName): SeekShiftResult;
  /** One frame-step press: `1` forward, `-1` back. */
  frameStep(sessionId: string, direction: 1 | -1): StepOutcome;
  /** The landing hook: the next queued step goes, or the burst is over. */
  stepLanded(sessionId: string): StepOutcome;
  /** Drop every queued step (an ordinary seek, a reload, a pause). */
  dropSteps(sessionId: string): void;
  /** Report the position: note it, jump if past the loop's end, aim the timer. */
  observe(sessionId: string): ObserveResult;
  /** How many loop jumps the timer made. */
  loopJumps(sessionId: string): number;
}

/**
 * Which aim a manually dispatched seek command gets, from upstream's
 * `_MANUAL_SEEK_AIMS` (`video_block.py:160`).
 *
 * `null` means "not a manual seek": a loop, a sync, a place put back or a frame
 * step passes its own aim.
 */
export function seekAimForCommand(command: string): SeekAimName | null {
  switch (command) {
    case "seek_percent":
    case "seek_shift_percent":
    case "seek_step":
    case "seek_random":
      return "HAND";
    case "seek":
      return "MARK";
    default:
      return null;
  }
}

/** [`seekAimForCommand`] with upstream's `EXACT` fallback. */
export function seekAimForCommandOrExact(command: string): SeekAimName {
  return seekAimForCommand(command) ?? "EXACT";
}

/** This app's `ActionEngine` seek action ids (P1.7, issue #13), and upstream's
 * command name for each: the keymap dispatches the command, the id is ours. */
const ACTION_COMMANDS: Record<string, string> = {
  "playback.seekForwardShort": "seek_step",
  "playback.seekBackwardShort": "seek_step",
  "playback.seekForwardMedium": "seek_step",
  "playback.seekBackwardMedium": "seek_step",
  "playback.seekForwardLong": "seek_step",
  "playback.seekBackwardLong": "seek_step",
  // Loops and a place put back are exact, never a viewer's fast seek.
  "playback.setLoopStart": "loop.set_start",
  "playback.setLoopEnd": "loop.set_end",
  "playback.loopReset": "loop.reset",
};

/**
 * The aim an **action id** gets, resolving the id to upstream's command name
 * first (`null` for an id that is not a seek).
 *
 * The shell uses this so a keyboard seek key is the viewer's own (`HAND`, and
 * therefore a fast key-frame seek under `exact_marks`/`fast`, exact under
 * `exact`), while a loop or a bookmark stays exact.
 */
export function seekAimForActionId(actionId: string): SeekAimName | null {
  const command = ACTION_COMMANDS[actionId];
  return command === undefined ? null : seekAimForCommand(command);
}

/**
 * The loop's segment as fractions of the full bar, clamped to `0..=1` and safe
 * on a zero duration (an unknown length draws no highlight).
 */
export function loopRangeFractions(
  loopStartMs: number | null,
  loopEndMs: number | null,
  durationMs: number,
): { startFraction: number; widthFraction: number } {
  if (!Number.isFinite(durationMs) || durationMs <= 0) {
    return { startFraction: 0, widthFraction: 0 };
  }
  const start = clamp01(Math.max(0, loopStartMs ?? 0) / durationMs);
  const end = clamp01(Math.max(0, loopEndMs ?? durationMs) / durationMs);
  return { startFraction: start, widthFraction: Math.max(0, end - start) };
}

function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(1, Math.max(0, value));
}

/**
 * Whether a loop range a caller asked for is one upstream's setters accept: a
 * segment needs `start < end`, and either side may be missing.
 *
 * Upstream validates each side against the other at the moment it is set
 * (`set_start_time` ignores `newTime >= loopEnd`, `set_end_time` ignores
 * `newTime <= loopStart`); asking for both at once is only meaningful in that
 * order.
 */
export function isLoopRangeValid(
  startMs: number | null,
  endMs: number | null,
): boolean {
  if (startMs === null || endMs === null) return true;
  return Number.isFinite(startMs) && Number.isFinite(endMs) && startMs < endMs;
}

/** A loop bound as the bar's label shows it (`1:02.500`), and `--` when unset. */
export function formatLoopTime(ms: number | null): string {
  if (ms === null || !Number.isFinite(ms)) return "--";
  const safe = Math.max(0, Math.round(ms));
  const minutes = Math.floor(safe / 60_000);
  const seconds = Math.floor((safe % 60_000) / 1000);
  const millis = safe % 1000;
  return `${minutes}:${String(seconds).padStart(2, "0")}.${String(millis).padStart(3, "0")}`;
}

/** The duration a state's fractions should be read against (never `0`). */
export function durationFor(state: LoopState): number {
  return state.durationMs > 0 ? state.durationMs : 1;
}
