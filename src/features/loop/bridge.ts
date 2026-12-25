// The bridge to `player-core`'s `LoopSeek` module (P2.1, issue #16).
//
// [`createRustLoopSeekPort`] translates the module's JSON envelopes into the
// typed [`LoopSeekPort`] the controller and the action adapter use. It takes
// the module as an argument (defaulting to the real `player-core` export), so a
// test passes a recording object and proves the exact call sequence and the
// envelope parsing without the native module — the same shape issue #15's
// settings bridge uses.
//
// The module is imported at the top level, as the settings bridge does: the
// import itself never touches libmpv (the nshm is a plain module), and nothing
// here runs at import time.
//
// A refusal (`{"ok": false, "error": …}`) throws an `Error` with the bridge's
// own message: the only refusals are an unknown session and a malformed
// precision, both of which a caller must see rather than swallow.

import { LoopSeek } from "player-core";

import type {
  LoopEvent,
  LoopSeekPort,
  LoopState,
  ObserveResult,
  SeekAimName,
  SeekPrecisionName,
  SeekShiftResult,
  StepOutcome,
} from "./types";

/** The `player-core` `LoopSeek` members this bridge uses, as plain signatures. */
export interface LoopSeekModule {
  attach(id: string): string;
  detach(id: string): boolean;
  detachAll(): number;
  count(): number;
  precision(): string;
  setPrecision(precision: string): string;
  loopState(id: string): string;
  setLoopStart(id: string): string;
  setLoopEnd(id: string): string;
  setLoopStartTime(id: string, ms?: number | null): string;
  setLoopEndTime(id: string, ms?: number | null): string;
  resetLoop(id: string): string;
  setStartRandom(id: string, isStartRandom: boolean): string;
  toggleStartRandom(id: string): string;
  seekToLoopStart(id: string): string;
  seekAbsoluteFor(id: string, targetMs: number, aim?: string | null, fps?: number | null): string;
  seekShift(id: string, deltaMs: number, aim?: string | null): string;
  frameStep(id: string, direction: number): string;
  stepLanded(id: string): string;
  dropSteps(id: string): string;
  observe(id: string): string;
  loopJumps(id: string): string;
}

/** One parsed envelope: `ok` and the object's own fields. */
type Envelope = { ok: true; [key: string]: unknown } | { ok: false; error?: unknown };

/** Parse an envelope, throwing the bridge's message on a refusal. */
function parse(answer: string): Extract<Envelope, { ok: true }> {
  let envelope: Envelope;
  try {
    envelope = JSON.parse(answer) as Envelope;
  } catch (error) {
    throw new Error(`the loop bridge answered unreadable JSON: ${String(error)}`);
  }
  if (envelope.ok !== true) {
    const message =
      typeof envelope.error === "string" ? envelope.error : "the loop bridge refused the call";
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

function asNumberOrNull(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function asBoolean(value: unknown, what: string): boolean {
  if (typeof value !== "boolean") {
    throw new Error(`${what} is not a boolean: ${String(value)}`);
  }
  return value;
}

const PRECISIONS: SeekPrecisionName[] = ["exact", "exact_marks", "fast"];

function asPrecision(value: unknown): SeekPrecisionName {
  if (typeof value === "string" && (PRECISIONS as string[]).includes(value)) {
    return value as SeekPrecisionName;
  }
  throw new Error(`\`${String(value)}\` is not a seek precision`);
}

function asLoopState(value: unknown): LoopState {
  if (typeof value !== "object" || value === null) {
    throw new Error("the loop state is not an object");
  }
  const state = value as Record<string, unknown>;
  return {
    loopStartMs: asNumberOrNull(state.loopStartMs),
    loopEndMs: asNumberOrNull(state.loopEndMs),
    isStartRandom: asBoolean(state.isStartRandom, "isStartRandom"),
    effectiveStartMs: asNumber(state.effectiveStartMs, "effectiveStartMs"),
    effectiveEndMs: asNumber(state.effectiveEndMs, "effectiveEndMs"),
    durationMs: asNumber(state.durationMs, "durationMs"),
    startFraction: asNumber(state.startFraction, "startFraction"),
    widthFraction: asNumber(state.widthFraction, "widthFraction"),
    isEndALoop: asBoolean(state.isEndALoop, "isEndALoop"),
    precision: asPrecision(state.precision),
  };
}

function asLoopEvent(value: unknown): LoopEvent {
  if (typeof value !== "object" || value === null) {
    throw new Error("the loop event is not an object");
  }
  const event = value as Record<string, unknown>;
  return {
    loopStartMs: asNumberOrNull(event.loopStartMs),
    loopEndMs: asNumberOrNull(event.loopEndMs),
    isStartRandom: asBoolean(event.isStartRandom, "isStartRandom"),
    shareStart: asNumberOrNull(event.shareStart),
    shareEnd: asNumberOrNull(event.shareEnd),
  };
}

/** The loop event out of a state answer's `event` (the setter's own answer). */
function eventOf(envelope: Extract<Envelope, { ok: true }>): LoopEvent {
  return asLoopEvent(envelope.event);
}

function asStepOutcome(value: unknown): StepOutcome {
  if (typeof value !== "object" || value === null) {
    throw new Error("the step outcome is not an object");
  }
  const outcome = value as Record<string, unknown>;
  const command = Array.isArray(outcome.command)
    ? outcome.command.map((part) => String(part))
    : null;
  return {
    paused: asBoolean(outcome.paused, "paused"),
    sent: asBoolean(outcome.sent, "sent"),
    queued: asNumber(outcome.queued, "queued"),
    command,
  };
}

function asObserveResult(value: unknown): ObserveResult {
  if (typeof value !== "object" || value === null) {
    throw new Error("the observe result is not an object");
  }
  const result = value as Record<string, unknown>;
  const action = result.action;
  if (
    action !== "armed" &&
    action !== "seeking" &&
    action !== "paused" &&
    action !== "looped" &&
    action !== "idle"
  ) {
    throw new Error(`\`${String(action)}\` is not a loop report action`);
  }
  return {
    action,
    dueMs: asNumberOrNull(result.dueMs),
    jumpTargetMs: asNumberOrNull(result.jumpTargetMs),
    positionMs: asNumber(result.positionMs, "positionMs"),
    playing: asBoolean(result.playing, "playing"),
    loopJumps: asNumber(result.loopJumps, "loopJumps"),
  };
}

/**
 * The production port over `player-core`'s `LoopSeek`.
 *
 * `module` defaults to the real export; a test passes its own object, which is
 * how the JSON translation and the call order are proved.
 */
export function createRustLoopSeekPort(module: LoopSeekModule = LoopSeek): LoopSeekPort {
  return {
    attach(sessionId) {
      return asLoopState(parse(module.attach(sessionId)).loop);
    },
    detach(sessionId) {
      return module.detach(sessionId);
    },
    detachAll() {
      return module.detachAll();
    },
    count() {
      return module.count();
    },
    precision() {
      return asPrecision(parse(module.precision()).precision);
    },
    setPrecision(precision) {
      return asPrecision(parse(module.setPrecision(precision)).precision);
    },
    loopState(sessionId) {
      return asLoopState(parse(module.loopState(sessionId)).loop);
    },
    setLoopStart(sessionId) {
      return eventOf(parse(module.setLoopStart(sessionId)));
    },
    setLoopEnd(sessionId) {
      return eventOf(parse(module.setLoopEnd(sessionId)));
    },
    setLoopStartTime(sessionId, ms) {
      return eventOf(parse(module.setLoopStartTime(sessionId, ms)));
    },
    setLoopEndTime(sessionId, ms) {
      return eventOf(parse(module.setLoopEndTime(sessionId, ms)));
    },
    resetLoop(sessionId) {
      return eventOf(parse(module.resetLoop(sessionId)));
    },
    setStartRandom(sessionId, isStartRandom) {
      return eventOf(parse(module.setStartRandom(sessionId, isStartRandom)));
    },
    toggleStartRandom(sessionId) {
      return eventOf(parse(module.toggleStartRandom(sessionId)));
    },
    seekToLoopStart(sessionId) {
      return asNumber(parse(module.seekToLoopStart(sessionId)).targetMs, "targetMs");
    },
    seekAbsoluteFor(sessionId, targetMs, aim: SeekAimName, fps) {
      parse(module.seekAbsoluteFor(sessionId, targetMs, aim, fps));
    },
    seekShift(sessionId, deltaMs, aim) {
      const envelope = parse(module.seekShift(sessionId, deltaMs, aim));
      return {
        targetMs: asNumber(envelope.targetMs, "targetMs"),
        aim: String(envelope.aim ?? aim) as SeekAimName,
        endAction: asBoolean(envelope.endAction, "endAction"),
      } satisfies SeekShiftResult;
    },
    frameStep(sessionId, direction) {
      return asStepOutcome(parse(module.frameStep(sessionId, direction)));
    },
    stepLanded(sessionId) {
      return asStepOutcome(parse(module.stepLanded(sessionId)));
    },
    dropSteps(sessionId) {
      parse(module.dropSteps(sessionId));
    },
    observe(sessionId) {
      return asObserveResult(parse(module.observe(sessionId)));
    },
    loopJumps(sessionId) {
      return asNumber(parse(module.loopJumps(sessionId)).loopJumps, "loopJumps");
    },
  };
}
