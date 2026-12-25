// The seek bar and loop controller (P2.1, issue #16): the one TSX owner of the
// position **displayed under the pointer** and of the loop's state.
//
// Two problems this controller exists to solve, both visible without a video:
//
// 1. **A drag must not fight the engine.** The engine publishes its position
//    ≤ 5 times a second while playing; a slider bound straight to it would jump
//    back under the user's finger between paints. While `isScrubbing` is true
//    the display is the drag's own, engine reports are recorded but never
//    shown, and the seek is issued **once** on release (`endScrub` is
//    idempotent, so a stray second call cannot double-seek).
// 2. **A loop's two sides are set one at a time.** Upstream's setters reject an
//    order that contradicts the other side (`set_start_time` ignores a start at
//    or past the end), and that rule lives in Rust
//    (`player-core::looping::LoopControl`). This controller does not duplicate
//    it: it sends the set point and shows the state Rust answers.
//
// Every port call is guarded: a refusal becomes the controller's `notice`
// (a Toast in the shell) instead of an exception thrown from an event handler,
// and the displayed state stays what it was.
//
// No signal is created per render, no `setTimeout` is used, and nothing here
// touches libmpv: the bar reads `displayPositionMs()` inside its JSX, so only
// that binding re-runs — the reactivity rule this repo holds to.

import { type Accessor, signal } from "nsh";

import type {
  LoopSeekPort,
  LoopState,
  ObserveResult,
  SeekAimName,
  SeekShiftResult,
  StepOutcome,
} from "./types";

/** The loop state before anything is attached (an empty, unknown video). */
export const INITIAL_LOOP_STATE: LoopState = {
  loopStartMs: null,
  loopEndMs: null,
  isStartRandom: false,
  effectiveStartMs: 0,
  effectiveEndMs: 0,
  durationMs: 0,
  startFraction: 0,
  widthFraction: 0,
  isEndALoop: false,
  precision: "exact",
};

/** What the shell must give a controller. */
export interface LoopControllerDeps {
  /** The bridge port (Rust in production, in memory in tests). */
  port: LoopSeekPort;
  /** The session this bar shows. */
  sessionId: string;
  /** The track's frame rate, when known: the half-frame offset needs it. */
  fps?: number | null;
}

/** The controller's read-only surface for components and tests. */
export interface LoopController {
  /** The loop's parameters, effective bounds and highlight fractions. */
  loop: Accessor<LoopState>;
  /** The last position, the drag's own while scrubbing. */
  positionMs: Accessor<number>;
  /** What the bar's thumb shows: never overridden by an engine report mid-drag. */
  displayPositionMs: Accessor<number>;
  /** Whether the user is dragging. */
  isScrubbing: Accessor<boolean>;
  /** The last refusal, for a Toast; cleared on the next successful call. */
  notice: Accessor<string | null>;
  /** How many frame-step presses wait behind the one in flight. */
  stepsQueued: Accessor<number>;
  /** Attach the runtime and adopt its loop state. */
  attach(): void;
  /** Detach the runtime (`LoopSeek.detach`), stopping its timer worker. */
  dispose(): void;
  /** Re-read the loop state from Rust (after a playlist load, for instance). */
  refresh(): void;
  /** `loop.set_start` at the current position. */
  setLoopStart(): void;
  /** `loop.set_end` at the current position. */
  setLoopEnd(): void;
  /** An explicit loop start (upstream ignores an invalid one). */
  setLoopStartTime(ms: number | null): void;
  /** An explicit loop end. */
  setLoopEndTime(ms: number | null): void;
  /** `loop.reset`. */
  clearLoop(): void;
  /** `loop.set_random`. */
  setStartRandom(isStartRandom: boolean): void;
  /** `loop.toggle_random`. */
  toggleStartRandom(): void;
  /** Go exactly to where a pass starts. */
  seekToLoopStart(): void;
  /** A precision-aware absolute seek (the bar's release, a typed time). */
  seekTo(targetMs: number, aim?: SeekAimName): void;
  /** A manual relative seek, going round the loop's segment. */
  seekShift(deltaMs: number, aim?: SeekAimName): SeekShiftResult | null;
  /** One frame-step press: `1` forward, `-1` back. */
  frameStep(direction: 1 | -1): StepOutcome | null;
  /** The landing hook: the next queued step goes. */
  stepLanded(): void;
  /** A report from the engine's progress channel. */
  reportPosition(positionMs: number): void;
  /** The loop timer's report hook for this session. */
  observe(): ObserveResult | null;
  /** The user pressed down on the bar. */
  beginScrub(): void;
  /** The user dragged to `positionMs`: the display follows, the engine waits. */
  dragTo(positionMs: number): void;
  /** The user let go: clear the drag and seek once, where they dropped it. */
  endScrub(): void;
}

/**
 * Create a controller for one session.
 *
 * Create it once per cell and `dispose()` it when the cell goes away, so its
 * Rust runtime is detached and no timer survives the session.
 */
export function createLoopController(deps: LoopControllerDeps): LoopController {
  const loop = signal<LoopState>(INITIAL_LOOP_STATE);
  const positionMs = signal(0);
  const displayPositionMs = signal(0);
  const isScrubbing = signal(false);
  const notice = signal<string | null>(null);
  const stepsQueued = signal(0);

  let attached = false;
  let draggedMs: number | null = null;

  /** Run a port call, turning a refusal into the notice. */
  function guarded<T>(call: () => T, fallback: T): T {
    try {
      return call();
    } catch (error) {
      notice.set(error instanceof Error ? error.message : String(error));
      return fallback;
    }
  }

  /** Adopt the state Rust answered, which is the only writer of the loop. */
  function adoptState(): void {
    const state = guarded(() => deps.port.loopState(deps.sessionId), null);
    if (state !== null) loop.set(state);
  }

  /** Send a set point, then adopt the answer. */
  function change(call: () => void): void {
    notice.set(null);
    guarded(() => {
      call();
      return true;
    }, false);
    adoptState();
  }

  const controller: LoopController = {
    loop,
    positionMs,
    displayPositionMs,
    isScrubbing,
    notice,
    stepsQueued,

    attach() {
      notice.set(null);
      const state = guarded(() => deps.port.attach(deps.sessionId), null);
      if (state !== null) loop.set(state);
      attached = true;
    },

    dispose() {
      if (!attached) return;
      attached = false;
      guarded(() => deps.port.detach(deps.sessionId), false);
    },

    refresh() {
      notice.set(null);
      adoptState();
    },

    setLoopStart() {
      change(() => deps.port.setLoopStart(deps.sessionId));
    },
    setLoopEnd() {
      change(() => deps.port.setLoopEnd(deps.sessionId));
    },
    setLoopStartTime(ms) {
      change(() => deps.port.setLoopStartTime(deps.sessionId, ms));
    },
    setLoopEndTime(ms) {
      change(() => deps.port.setLoopEndTime(deps.sessionId, ms));
    },
    clearLoop() {
      change(() => deps.port.resetLoop(deps.sessionId));
    },
    setStartRandom(isStartRandom) {
      change(() => deps.port.setStartRandom(deps.sessionId, isStartRandom));
    },
    toggleStartRandom() {
      change(() => deps.port.toggleStartRandom(deps.sessionId));
    },

    seekToLoopStart() {
      notice.set(null);
      guarded(() => deps.port.seekToLoopStart(deps.sessionId), 0);
    },

    seekTo(targetMs, aim = "HAND") {
      notice.set(null);
      guarded(() => {
        deps.port.seekAbsoluteFor(deps.sessionId, Math.round(targetMs), aim, deps.fps ?? null);
        return true;
      }, false);
      positionMs.set(targetMs);
      if (!isScrubbing()) displayPositionMs.set(targetMs);
    },

    seekShift(deltaMs, aim = "HAND") {
      notice.set(null);
      return guarded(
        () => deps.port.seekShift(deps.sessionId, Math.round(deltaMs), aim),
        null,
      );
    },

    frameStep(direction) {
      notice.set(null);
      const outcome = guarded(() => deps.port.frameStep(deps.sessionId, direction), null);
      if (outcome !== null) stepsQueued.set(outcome.queued);
      return outcome;
    },

    stepLanded() {
      notice.set(null);
      const outcome = guarded(() => deps.port.stepLanded(deps.sessionId), null);
      if (outcome !== null) stepsQueued.set(outcome.queued);
    },

    reportPosition(nextMs) {
      positionMs.set(nextMs);
      // The engine never moves the thumb under the user's finger.
      if (!isScrubbing()) displayPositionMs.set(nextMs);
    },

    observe() {
      const result = guarded(() => deps.port.observe(deps.sessionId), null);
      if (result !== null && result.action === "looped") {
        adoptState();
        const at = result.jumpTargetMs ?? result.positionMs;
        positionMs.set(at);
        displayPositionMs.set(at);
      }
      return result;
    },

    beginScrub() {
      isScrubbing.set(true);
      draggedMs = displayPositionMs();
    },

    dragTo(nextMs) {
      if (!isScrubbing()) controller.beginScrub();
      draggedMs = nextMs;
      displayPositionMs.set(nextMs);
      positionMs.set(nextMs);
    },

    endScrub() {
      if (!isScrubbing()) return;
      const target = draggedMs;
      isScrubbing.set(false);
      draggedMs = null;
      if (target === null) return;
      // One seek, on release, where the user dropped it: the bar's own seek is
      // the viewer's (`HAND`), so `fast`/`exact_marks` may land it on a key
      // frame while `exact` (the default) lands on the frame.
      displayPositionMs.set(target);
      controller.seekTo(target, "HAND");
    },
  };

  return controller;
}
