// The action registry's loop/seek adapter (P2.1, issue #16).
//
// The adapter is what makes a **keyboard seek** land where upstream's does: it
// sends `seekRelative` through the precision-aware planner with the viewer's
// `HAND` aim (so `fast`/`exact_marks` may land it on a key frame and the
// default `exact` lands on the frame), and it goes round the loop's segment.
// Its `setLoopRange` has to work with upstream's one-side-at-a-time setters,
// and an invalid pair must change nothing.
//
// Every test runs over the in-memory port: no engine, no session, no video.
import { expect, test } from "nsh/test";

import { createLoopSeekActionEngine } from "./actionEngineAdapter";
import { createMemoryLoopPort } from "./memoryLoopPort";

test("a relative seek forwards the delta with the viewer's aim", () => {
  const port = createMemoryLoopPort(10_000);
  const engine = createLoopSeekActionEngine({ port });

  engine.seekRelative("cell-1", 5_000);
  engine.seekRelative("cell-1", -2_500);

  expect(port.shiftCalls).toEqual([
    { deltaMs: 5_000, aim: "HAND" },
    { deltaMs: -2_500, aim: "HAND" },
  ]);
});

test("the aim can be overridden for a programmatic caller", () => {
  const port = createMemoryLoopPort(10_000);
  const engine = createLoopSeekActionEngine({ port, seekAim: "EXACT" });

  engine.seekRelative("cell-1", 1_000);
  expect(port.shiftCalls).toEqual([{ deltaMs: 1_000, aim: "EXACT" }]);
});

test("setting both loop sides at once lands exactly the requested range", () => {
  const port = createMemoryLoopPort(10_000);
  const engine = createLoopSeekActionEngine({ port });

  // An existing range that would refuse the new start if the end stayed.
  port.bounds.startMs = 1_000;
  port.bounds.endMs = 2_000;

  engine.setLoopRange("cell-1", 6_000, 8_000);

  expect(port.bounds.startMs).toBe(6_000);
  expect(port.bounds.endMs).toBe(8_000);
});

test("a single-sided range clears the other side", () => {
  const port = createMemoryLoopPort(10_000);
  const engine = createLoopSeekActionEngine({ port });
  port.bounds.startMs = 1_000;
  port.bounds.endMs = 2_000;

  engine.setLoopRange("cell-1", null, 5_000);
  expect(port.bounds.startMs).toBeNull();
  expect(port.bounds.endMs).toBe(5_000);

  engine.setLoopRange("cell-1", 3_000, null);
  expect(port.bounds.startMs).toBe(3_000);
  expect(port.bounds.endMs).toBeNull();
});

test("an invalid pair is ignored instead of swapped", () => {
  const port = createMemoryLoopPort(10_000);
  const engine = createLoopSeekActionEngine({ port });
  port.bounds.startMs = 1_000;
  port.bounds.endMs = 2_000;

  engine.setLoopRange("cell-1", 8_000, 6_000);
  expect(port.bounds.startMs).toBe(1_000);
  expect(port.bounds.endMs).toBe(2_000);

  engine.setLoopRange("cell-1", 5_000, 5_000);
  expect(port.bounds.startMs).toBe(1_000);
  expect(port.bounds.endMs).toBe(2_000);
});

test("clearing the loop drops both sides", () => {
  const port = createMemoryLoopPort(10_000);
  const engine = createLoopSeekActionEngine({ port });
  port.bounds.startMs = 1_000;
  port.bounds.endMs = 2_000;

  engine.clearLoop("cell-1");
  expect(port.bounds.startMs).toBeNull();
  expect(port.bounds.endMs).toBeNull();
});
