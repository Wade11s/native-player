// The loop/seek controller's rules (P2.1, issue #16), with no native module, no
// session and no video.
//
// What each test proves:
//
// - the loop's two sides follow upstream's set-point rules (through the fake
//   port, which mirrors them) and the controller shows what the port answered;
// - **a drag is never fought by the engine**: fifty position reports arrive
//   while the user holds the bar and the displayed position does not move;
// - the release seeks **once**, exactly where the user dropped it, with the
//   viewer's `HAND` aim, and calling it again seeks nothing;
// - a refused bridge call becomes the notice, never an exception from an event
//   handler, and the state stays as it was;
// - the aim a command or an action id gets is upstream's `_MANUAL_SEEK_AIMS`;
// - `dispose()` detaches exactly once.
import { expect, test } from "nsh/test";

import { createLoopController } from "./loopController";
import { createMemoryLoopPort } from "./memoryLoopPort";
import {
  formatLoopTime,
  isLoopRangeValid,
  loopRangeFractions,
  seekAimForActionId,
  seekAimForCommand,
  seekAimForCommandOrExact,
} from "./types";

test("the highlight fractions are clamped and safe on an unknown duration", () => {
  expect(loopRangeFractions(null, null, 10_000)).toEqual({
    startFraction: 0,
    widthFraction: 1,
  });
  const segment = loopRangeFractions(2_000, 6_000, 10_000);
  expect(Math.abs(segment.startFraction - 0.2)).toBeLessThan(1e-9);
  expect(Math.abs(segment.widthFraction - 0.4)).toBeLessThan(1e-9);
  // A hand-edited range past the file is clamped, never negative.
  const past = loopRangeFractions(12_000, null, 10_000);
  expect(past.startFraction).toBe(1);
  expect(past.widthFraction).toBe(0);
  const reversed = loopRangeFractions(6_000, 2_000, 10_000);
  expect(Math.abs(reversed.startFraction - 0.6)).toBeLessThan(1e-9);
  expect(reversed.widthFraction).toBe(0);
  // No duration yet: nothing to draw, and no division by zero.
  expect(loopRangeFractions(1_000, 2_000, 0)).toEqual({
    startFraction: 0,
    widthFraction: 0,
  });
});

test("a loop bound is formatted the way the bar's label reads it", () => {
  expect(formatLoopTime(null)).toBe("--");
  expect(formatLoopTime(0)).toBe("0:00.000");
  expect(formatLoopTime(62_500)).toBe("1:02.500");
  expect(formatLoopTime(-5)).toBe("0:00.000");
});

test("the aim of a command and of an action id follow upstream's table", () => {
  // `_MANUAL_SEEK_AIMS`: the bar, the seek keys and a random place are the
  // viewer's own; a typed-in time is a mark.
  expect(seekAimForCommand("seek_percent")).toBe("HAND");
  expect(seekAimForCommand("seek_shift_percent")).toBe("HAND");
  expect(seekAimForCommand("seek_step")).toBe("HAND");
  expect(seekAimForCommand("seek_random")).toBe("HAND");
  expect(seekAimForCommand("seek")).toBe("MARK");
  // Everything else is exact (a loop, a sync, a place put back).
  expect(seekAimForCommand("loop.reset")).toBeNull();
  expect(seekAimForCommandOrExact("loop.reset")).toBe("EXACT");

  expect(seekAimForActionId("playback.seekForwardShort")).toBe("HAND");
  expect(seekAimForActionId("playback.seekBackwardLong")).toBe("HAND");
  // A loop is exact, never a fast seek.
  expect(seekAimForActionId("playback.setLoopStart")).toBeNull();
  expect(seekAimForActionId("playback.loopReset")).toBeNull();
  expect(seekAimForActionId("playback.playPause")).toBeNull();
});

test("a range asked for at once is only valid when its sides agree", () => {
  expect(isLoopRangeValid(null, null)).toBe(true);
  expect(isLoopRangeValid(500, null)).toBe(true);
  expect(isLoopRangeValid(null, 500)).toBe(true);
  expect(isLoopRangeValid(500, 1_000)).toBe(true);
  expect(isLoopRangeValid(1_000, 500)).toBe(false);
  expect(isLoopRangeValid(500, 500)).toBe(false);
});

test("the controller attaches, adopts the loop and detaches exactly once", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell" });

  controller.attach();
  expect(port.attachCount).toBe(1);
  expect(controller.loop().durationMs).toBe(10_000);

  // Set A, Set B: the port's bounds, and the state the bar draws.
  controller.setLoopStart();
  controller.setLoopEnd();
  expect(controller.loop().loopStartMs).toBe(0);
  expect(controller.loop().loopEndMs).toBe(5_000);
  expect(controller.loop().widthFraction).toBe(0.5);
  expect(controller.loop().isEndALoop).toBe(true);

  // An invalid start is ignored: the loop keeps the sides it had.
  controller.setLoopStartTime(9_000);
  expect(controller.loop().loopStartMs).toBe(0);

  // Clearing shows upstream's sentinels through the port's answer.
  controller.clearLoop();
  expect(controller.loop().loopStartMs).toBeNull();
  expect(controller.loop().loopEndMs).toBeNull();
  expect(controller.loop().widthFraction).toBe(1);

  controller.dispose();
  controller.dispose();
  expect(port.detachCount).toBe(1);
});

test("the random flag toggles through the port", () => {
  const port = createMemoryLoopPort();
  const controller = createLoopController({ port, sessionId: "cell" });
  controller.attach();

  expect(controller.loop().isStartRandom).toBe(false);
  controller.toggleStartRandom();
  expect(controller.loop().isStartRandom).toBe(true);
  controller.setStartRandom(false);
  expect(controller.loop().isStartRandom).toBe(false);
});

test("fifty engine reports during a drag never move the thumb, and the release seeks once", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell", fps: 25 });
  controller.attach();

  controller.reportPosition(1_000);
  expect(controller.displayPositionMs()).toBe(1_000);

  controller.beginScrub();
  controller.dragTo(3_000);
  expect(controller.isScrubbing()).toBe(true);
  expect(controller.displayPositionMs()).toBe(3_000);

  // The engine keeps publishing while the user holds the bar: the display is
  // the drag's own, the recorded position still follows the engine.
  for (let index = 0; index < 50; index += 1) {
    controller.reportPosition(1_000 + index * 20);
  }
  expect(controller.displayPositionMs()).toBe(3_000);
  expect(controller.isScrubbing()).toBe(true);
  expect(port.seekCalls).toEqual([]);

  controller.endScrub();
  expect(controller.isScrubbing()).toBe(false);
  expect(controller.displayPositionMs()).toBe(3_000);
  expect(port.seekCalls).toEqual([{ targetMs: 3_000, aim: "HAND", fps: 25 }]);

  // A second call (a stray release event) seeks nothing.
  controller.endScrub();
  expect(port.seekCalls.length).toBe(1);
});

test("a drag that starts without a press still takes over the bar", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell" });

  controller.reportPosition(500);
  controller.dragTo(2_000);
  expect(controller.isScrubbing()).toBe(true);
  expect(controller.displayPositionMs()).toBe(2_000);

  controller.endScrub();
  expect(port.seekCalls).toEqual([{ targetMs: 2_000, aim: "HAND", fps: null }]);
});

test("a refused bridge call becomes the notice and leaves the state alone", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell" });
  controller.attach();
  controller.setLoopEndTime(5_000);
  expect(controller.loop().loopEndMs).toBe(5_000);

  port.failNext("no loop runtime for session cell");
  controller.setLoopEndTime(8_000);
  expect(controller.notice()).toBe("no loop runtime for session cell");
  expect(controller.loop().loopEndMs).toBe(5_000);

  // The next successful call clears the notice.
  controller.setLoopEndTime(8_000);
  expect(controller.notice()).toBeNull();
  expect(controller.loop().loopEndMs).toBe(8_000);
});

test("a frame-step press reports its queue and a landing drains it", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell" });
  controller.attach();

  const first = controller.frameStep(1);
  expect(first?.paused).toBe(true);
  expect(controller.stepsQueued()).toBe(0);

  controller.frameStep(1);
  expect(port.stepCalls.length).toBe(2);
  expect(controller.stepsQueued()).toBe(1);

  controller.stepLanded();
  expect(port.stepCalls.length).toBe(3);
});

test("a relative seek goes through the port with the viewer's aim", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell" });
  controller.attach();

  controller.seekShift(5_000);
  expect(port.shiftCalls).toEqual([{ deltaMs: 5_000, aim: "HAND" }]);

  // A programmatic seek can ask for an exact aim.
  controller.seekShift(-5_000, "EXACT");
  expect(port.shiftCalls[1]).toEqual({ deltaMs: -5_000, aim: "EXACT" });
});

test("an absolute seek is exact when the caller asks for it", () => {
  const port = createMemoryLoopPort(10_000);
  const controller = createLoopController({ port, sessionId: "cell" });
  controller.attach();

  controller.seekTo(4_000, "EXACT");
  controller.seekTo(4_500);
  expect(port.seekCalls).toEqual([
    { targetMs: 4_000, aim: "EXACT", fps: null },
    { targetMs: 4_500, aim: "HAND", fps: null },
  ]);
  expect(controller.displayPositionMs()).toBe(4_500);
});
