// The in-memory loop/seek port: a fake `LoopSeekPort` for the preview and for
// every test (issue #16).
//
// It behaves like the Rust side where the *rules* matter — an invalid set point
// is ignored rather than swapped, a cleared side emits upstream's `0`/`100`
// share, an attached session's loop state is the one that was set — and records
// every call so a test can assert the exact sequence. It never touches the
// native module, a session, a file or libmpv.
//
// Fractions come from the same pure helper the bar uses
// (`loopRangeFractions`), not from a copy of the arithmetic.

import {
  isLoopRangeValid,
  loopRangeFractions,
  type LoopEvent,
  type LoopSeekPort,
  type LoopState,
  type ObserveResult,
  type SeekAimName,
  type SeekPrecisionName,
  type SeekShiftResult,
  type StepOutcome,
} from "./types";

/** One recorded seek. */
export interface RecordedSeek {
  /** Where it aimed, in milliseconds. */
  targetMs: number;
  /** What it was for. */
  aim: SeekAimName;
  /** The frame rate the half-frame offset used, when one was given. */
  fps: number | null;
}

/** One recorded relative seek. */
export interface RecordedShift {
  /** The delta in milliseconds. */
  deltaMs: number;
  /** What it was for. */
  aim: SeekAimName;
}

/** The fake's own state and everything it recorded. */
export interface MemoryLoopPort extends LoopSeekPort {
  /** Every seek, in order. */
  seekCalls: RecordedSeek[];
  /** Every relative seek, in order. */
  shiftCalls: RecordedShift[];
  /** Every frame-step press and landing, in order. */
  stepCalls: { direction: number | null; sent: boolean; queued: number }[];
  /** How many times `attach` was called. */
  attachCount: number;
  /** How many times `detach` was called. */
  detachCount: number;
  /** How many position reports `observe` was called with. */
  observeCount: number;
  /** The loop bounds the fake holds (mutable, so a test can pre-seed them). */
  bounds: { startMs: number | null; endMs: number | null; isStartRandom: boolean };
  /** The file's duration the fractions are taken against. */
  durationMs: number;
  /** The precision in force. */
  precisionName: SeekPrecisionName;
  /** Make the next call throw this message (to test the notice path). */
  failNext(message: string): void;
}

/** A fake port with `durationMs`-long media and no loop yet. */
export function createMemoryLoopPort(durationMs = 10_000): MemoryLoopPort {
  const port: MemoryLoopPort = {
    bounds: { startMs: null, endMs: null, isStartRandom: false },
    durationMs,
    precisionName: "exact",
    seekCalls: [],
    shiftCalls: [],
    stepCalls: [],
    attachCount: 0,
    detachCount: 0,
    observeCount: 0,

    failNext(message: string) {
      failure = message;
    },

    attach(_sessionId: string) {
      port.attachCount += 1;
      return stateOf();
    },
    detach(_sessionId: string) {
      port.detachCount += 1;
      return true;
    },
    detachAll() {
      return 0;
    },
    count() {
      return port.attachCount - port.detachCount;
    },
    precision() {
      return port.precisionName;
    },
    setPrecision(precision: SeekPrecisionName) {
      port.precisionName = precision;
      return port.precisionName;
    },
    loopState(_sessionId: string) {
      return stateOf();
    },
    setLoopStart(_sessionId: string) {
      return setStart(port.bounds.startMs === null ? 0 : port.bounds.startMs + 500);
    },
    setLoopEnd(_sessionId: string) {
      return setEnd(port.bounds.endMs === null ? 5_000 : port.bounds.endMs + 500);
    },
    setLoopStartTime(_sessionId: string, ms: number | null) {
      return setStart(ms);
    },
    setLoopEndTime(_sessionId: string, ms: number | null) {
      return setEnd(ms);
    },
    resetLoop(_sessionId: string) {
      const start = setStart(null);
      const end = setEnd(null);
      return { ...end, shareStart: start.shareStart, shareEnd: end.shareEnd };
    },
    // (a reset emits both shares: 0 for the start, 100 for the end)
    setStartRandom(_sessionId: string, isStartRandom: boolean) {
      port.bounds.isStartRandom = isStartRandom;
      return eventOf();
    },
    toggleStartRandom(_sessionId: string) {
      port.bounds.isStartRandom = !port.bounds.isStartRandom;
      return eventOf();
    },
    seekToLoopStart(_sessionId: string) {
      const target = port.bounds.startMs ?? 0;
      port.seekCalls.push({ targetMs: target, aim: "EXACT", fps: null });
      return target;
    },
    seekAbsoluteFor(_sessionId: string, targetMs: number, aim: SeekAimName, fps: number | null) {
      throwIfFailing();
      port.seekCalls.push({ targetMs, aim, fps });
    },
    seekShift(_sessionId: string, deltaMs: number, aim: SeekAimName): SeekShiftResult {
      throwIfFailing();
      port.shiftCalls.push({ deltaMs, aim });
      const start = port.bounds.startMs ?? 0;
      const end = port.bounds.endMs ?? port.durationMs;
      const target = Math.min(end, Math.max(start, start + Math.abs(deltaMs)));
      return { targetMs: target, aim, endAction: false };
    },
    frameStep(_sessionId: string, direction: 1 | -1): StepOutcome {
      throwIfFailing();
      // The first press pauses, the rest are sent or queued in order: a burst
      // of presses while one is in flight queues behind it.
      const inFlight = port.stepCalls.filter((call) => call.sent).length;
      const sent = inFlight === 0;
      const queued = sent ? 0 : inFlight;
      port.stepCalls.push({ direction, sent, queued });
      return {
        paused: port.stepCalls.length === 1,
        sent,
        queued,
        command: ["seek", "0.006", "relative+exact"],
      };
    },
    stepLanded(_sessionId: string) {
      port.stepCalls.push({ direction: null, sent: false, queued: 0 });
      return { paused: false, sent: false, queued: 0, command: null };
    },
    dropSteps(_sessionId: string) {
      throwIfFailing();
    },
    observe(_sessionId: string): ObserveResult {
      throwIfFailing();
      port.observeCount += 1;
      const positionMs = port.bounds.endMs ?? 0;
      return {
        action: "idle",
        dueMs: null,
        jumpTargetMs: null,
        positionMs,
        playing: true,
        loopJumps: 0,
      };
    },
    loopJumps(_sessionId: string) {
      return 0;
    },
  };

  let failure: string | null = null;

  function throwIfFailing(): void {
    if (failure !== null) {
      const message = failure;
      failure = null;
      throw new Error(message);
    }
  }

  function stateOf(): LoopState {
    const fractions = loopRangeFractions(
      port.bounds.startMs,
      port.bounds.endMs,
      port.durationMs > 0 ? port.durationMs : 1,
    );
    return {
      loopStartMs: port.bounds.startMs,
      loopEndMs: port.bounds.endMs,
      isStartRandom: port.bounds.isStartRandom,
      effectiveStartMs: port.bounds.startMs ?? 0,
      effectiveEndMs: port.bounds.endMs ?? port.durationMs,
      durationMs: port.durationMs,
      startFraction: fractions.startFraction,
      widthFraction: fractions.widthFraction,
      isEndALoop: port.bounds.startMs !== null || port.bounds.endMs !== null,
      precision: port.precisionName,
    };
  }

  function eventOf(): LoopEvent {
    return {
      loopStartMs: port.bounds.startMs,
      loopEndMs: port.bounds.endMs,
      isStartRandom: port.bounds.isStartRandom,
      shareStart: null,
      shareEnd: null,
    };
  }

  /** Upstream's `set_start_time`: an invalid order is ignored, not swapped. */
  function setStart(ms: number | null): LoopEvent {
    throwIfFailing();
    if (!isLoopRangeValid(ms, port.bounds.endMs)) return { ...eventOf(), shareStart: null };
    port.bounds.startMs = ms;
    return {
      ...eventOf(),
      shareStart: ms === null ? 0 : ms / port.durationMs,
    };
  }

  /** Upstream's `set_end_time`. */
  function setEnd(ms: number | null): LoopEvent {
    throwIfFailing();
    if (!isLoopRangeValid(port.bounds.startMs, ms)) return { ...eventOf(), shareEnd: null };
    port.bounds.endMs = ms;
    return {
      ...eventOf(),
      shareEnd: ms === null ? 100 : ms / port.durationMs,
    };
  }

  return port;
}
