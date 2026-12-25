// The production port over `player-core`'s `LoopSeek` (P2.1, issue #16).
//
// The module is passed in, so this proves the JSON translation and the exact
// call sequence with no native module, no session and no libmpv: the same shape
// issue #15's settings bridge uses. Every envelope the Rust module can answer is
// exercised, including the two refusals it has (an unknown session, a
// malformed precision), which must become an `Error` a caller can show.
import { expect, test } from "nsh/test";

import { createRustLoopSeekPort, type LoopSeekModule } from "./bridge";
import { INITIAL_LOOP_STATE } from "./loopController";

/** A recording module: answers the given strings, and keeps the calls. */
function moduleOf(
  answers: Partial<Record<keyof LoopSeekModule, string>>,
): { module: LoopSeekModule; calls: string[] } {
  const calls: string[] = [];
  const state = JSON.stringify({ ok: true, loop: { ...INITIAL_LOOP_STATE, durationMs: 10_000 } });
  const record =
    (name: keyof LoopSeekModule, answer: string | undefined, fallback = state) =>
    (...args: unknown[]): string => {
      calls.push(`${String(name)}(${args.map((arg) => JSON.stringify(arg)).join(", ")})`);
      return answer ?? fallback;
    };

  const module: LoopSeekModule = {
    attach: record("attach", answers.attach),
    detach: () => true,
    detachAll: () => 0,
    count: () => 1,
    precision: record("precision", answers.precision),
    setPrecision: record("setPrecision", answers.setPrecision),
    loopState: record("loopState", answers.loopState),
    setLoopStart: record("setLoopStart", answers.setLoopStart),
    setLoopEnd: record("setLoopEnd", answers.setLoopEnd),
    setLoopStartTime: record("setLoopStartTime", answers.setLoopStartTime),
    setLoopEndTime: record("setLoopEndTime", answers.setLoopEndTime),
    resetLoop: record("resetLoop", answers.resetLoop),
    setStartRandom: record("setStartRandom", answers.setStartRandom),
    toggleStartRandom: record("toggleStartRandom", answers.toggleStartRandom),
    seekToLoopStart: record("seekToLoopStart", answers.seekToLoopStart),
    seekAbsoluteFor: record("seekAbsoluteFor", answers.seekAbsoluteFor, JSON.stringify({ ok: true })),
    seekShift: record("seekShift", answers.seekShift),
    frameStep: record("frameStep", answers.frameStep),
    stepLanded: record("stepLanded", answers.stepLanded),
    dropSteps: record("dropSteps", JSON.stringify({ ok: true })),
    observe: record("observe", answers.observe),
    loopJumps: record("loopJumps", answers.loopJumps),
  };
  return { module, calls };
}

const loopAnswer = JSON.stringify({
  ok: true,
  loop: {
    loopStartMs: 500,
    loopEndMs: 1_500,
    isStartRandom: false,
    effectiveStartMs: 500,
    effectiveEndMs: 1_500,
    durationMs: 10_000,
    startFraction: 0.05,
    widthFraction: 0.1,
    isEndALoop: true,
    precision: "fast",
  },
});

test("a loop state envelope becomes the typed state", () => {
  const { module, calls } = moduleOf({ attach: loopAnswer, loopState: loopAnswer });
  const port = createRustLoopSeekPort(module);

  const attached = port.attach("cell-1");
  expect(attached.loopStartMs).toBe(500);
  expect(attached.loopEndMs).toBe(1_500);
  expect(Math.abs(attached.widthFraction - 0.1)).toBeLessThan(1e-9);
  expect(attached.precision).toBe("fast");

  const state = port.loopState("cell-1");
  expect(state.effectiveEndMs).toBe(1_500);
  expect(calls).toEqual(['attach("cell-1")', 'loopState("cell-1")']);
});

test("a setter's event is read from the state answer", () => {
  const { module, calls } = moduleOf({
    setLoopStartTime: JSON.stringify({
      ok: true,
      loop: JSON.parse(loopAnswer).loop,
      event: {
        loopStartMs: 500,
        loopEndMs: null,
        isStartRandom: false,
        shareStart: 0.05,
        shareEnd: null,
      },
    }),
  });
  const port = createRustLoopSeekPort(module);

  const event = port.setLoopStartTime("cell-1", 500);
  expect(event.loopStartMs).toBe(500);
  expect(Math.abs((event.shareStart ?? 0) - 0.05)).toBeLessThan(1e-9);
  expect(calls).toEqual(['setLoopStartTime("cell-1", 500)']);
});

test("a relative seek answers where it went", () => {
  const { module } = moduleOf({
    seekShift: JSON.stringify({ ok: true, targetMs: 500, aim: "HAND", endAction: false }),
  });
  const port = createRustLoopSeekPort(module);
  expect(port.seekShift("cell-1", 200, "HAND")).toEqual({
    targetMs: 500,
    aim: "HAND",
    endAction: false,
  });
});

test("a frame step answers its queue and its command", () => {
  const { module } = moduleOf({
    frameStep: JSON.stringify({
      ok: true,
      paused: false,
      sent: true,
      queued: 2,
      command: ["seek", "0.006", "relative+exact"],
    }),
  });
  const port = createRustLoopSeekPort(module);
  const outcome = port.frameStep("cell-1", 1);
  expect(outcome.sent).toBe(true);
  expect(outcome.queued).toBe(2);
  expect(outcome.command).toEqual(["seek", "0.006", "relative+exact"]);
});

test("an observe answer carries the action and the jump", () => {
  const { module } = moduleOf({
    observe: JSON.stringify({
      ok: true,
      action: "looped",
      dueMs: 1_001,
      jumpTargetMs: 500,
      positionMs: 1_100,
      playing: true,
      loopJumps: 3,
    }),
  });
  const port = createRustLoopSeekPort(module);
  const result = port.observe("cell-1");
  expect(result.action).toBe("looped");
  expect(result.jumpTargetMs).toBe(500);
  expect(result.loopJumps).toBe(3);
});

test("a refusal becomes an Error with the bridge's own message", () => {
  const { module } = moduleOf({
    loopState: JSON.stringify({ ok: false, error: "no loop runtime for session cell-9" }),
  });
  const port = createRustLoopSeekPort(module);
  expect(() => port.loopState("cell-9")).toThrow("no loop runtime for session cell-9");
});

test("an unreadable answer is refused, not guessed", () => {
  const { module } = moduleOf({ loopState: "not json at all" });
  const port = createRustLoopSeekPort(module);
  expect(() => port.loopState("cell-1")).toThrow("unreadable JSON");
});

test("a malformed precision is refused", () => {
  const { module } = moduleOf({
    precision: JSON.stringify({ ok: true, precision: "keyframe" }),
  });
  const port = createRustLoopSeekPort(module);
  expect(() => port.precision()).toThrow("not a seek precision");
});
