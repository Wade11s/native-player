// The seek bar's mark arithmetic (P2.5, issue #20).
//
// Pure TS, tested directly: the layer draws what this answers, and the numbers
// here are the ones the bar's geometry needs. The clamp/edge rules are
// upstream's drawing rules (`widgets/video_overlay_elements.py:1670-1787`).
import { expect, test } from "nsh/test";

import { isAtBarEnd, loopBand, markPositions, percentAt, progressPercent } from "./markPositions";
import type { SeekMark } from "./types";

function mark(partial: Partial<SeekMark> & { timeMs: number; kind: SeekMark["kind"] }): SeekMark {
  return { label: `${partial.kind} ${partial.timeMs}`, endMs: null, color: null, ...partial };
}

test("a time is a clamped share of the bar", () => {
  expect(percentAt(0, 100_000)).toBe(0);
  expect(percentAt(20_000, 100_000)).toBe(20);
  expect(percentAt(100_000, 100_000)).toBe(100);
  expect(percentAt(-5_000, 100_000)).toBe(0);
  expect(percentAt(150_000, 100_000)).toBe(100);
  expect(percentAt(0, 0)).toBe(0);
  expect(percentAt(0, -10)).toBe(0);
  expect(progressPercent(25_000, 100_000)).toBe(25);
});

test("no length, no marks", () => {
  expect(markPositions([mark({ timeMs: 0, kind: "BOOKMARK" })], 0)).toEqual([]);
  expect(markPositions([mark({ timeMs: 0, kind: "BOOKMARK" })], -1)).toEqual([]);
});

test("a bookmark tick stands where it is and has no width", () => {
  const [tick] = markPositions([mark({ timeMs: 25_000, kind: "BOOKMARK" })], 100_000);

  expect(tick.leftPercent).toBe(25);
  expect(tick.widthPercent).toBe(0);
  expect(tick.id).toBe("bookmark-25000");
  expect(tick.timeMs).toBe(25_000);
});

test("a segment is as wide as its stretch, up to the bar's end", () => {
  const [wide] = markPositions(
    [mark({ timeMs: 20_000, kind: "SEGMENT", endMs: 40_000, color: "#ff0000" })],
    100_000,
  );
  expect(wide.leftPercent).toBe(20);
  expect(wide.widthPercent).toBe(20);
  expect(wide.color).toBe("#ff0000");

  // An end past the file stops at the bar's end.
  const [clamped] = markPositions(
    [mark({ timeMs: 90_000, kind: "SEGMENT", endMs: 150_000 })],
    100_000,
  );
  expect(clamped.leftPercent).toBe(90);
  expect(clamped.widthPercent).toBe(10);

  // An end before the start is no width at all, never a negative one.
  const [inverted] = markPositions(
    [mark({ timeMs: 50_000, kind: "SEGMENT", endMs: 40_000 })],
    100_000,
  );
  expect(inverted.widthPercent).toBe(0);
});

test("a chapter's notch is not drawn at the bar's very ends", () => {
  const positions = markPositions(
    [
      mark({ timeMs: 0, kind: "CHAPTER" }),
      mark({ timeMs: 10_000, kind: "CHAPTER" }),
      mark({ timeMs: 100_000, kind: "CHAPTER" }),
      mark({ timeMs: 0, kind: "BOOKMARK" }),
      mark({ timeMs: 100_000, kind: "HIGHLIGHT" }),
    ],
    100_000,
  );

  expect(positions.map((position) => position.id)).toEqual([
    "chapter-10000",
    "bookmark-0",
    "highlight-100000",
  ]);
  expect(isAtBarEnd(0)).toBe(true);
  expect(isAtBarEnd(100)).toBe(true);
  expect(isAtBarEnd(50)).toBe(false);
});

test("the loop's band is the stretch between its sides", () => {
  expect(loopBand(20_000, 40_000, 100_000)).toEqual({ leftPercent: 20, widthPercent: 20 });
  expect(loopBand(null, null, 100_000)).toBeNull();
  // An unset side is the file's own edge.
  expect(loopBand(20_000, null, 100_000)).toEqual({ leftPercent: 20, widthPercent: 80 });
  expect(loopBand(null, 40_000, 100_000)).toEqual({ leftPercent: 0, widthPercent: 40 });
  // No stretch, no band; unknown length, no band.
  expect(loopBand(50_000, 50_000, 100_000)).toBeNull();
  expect(loopBand(20_000, 40_000, 0)).toBeNull();
});

test("overlapping bands are independent: each is its own stretch", () => {
  const positions = markPositions(
    [
      mark({ timeMs: 0, kind: "SEGMENT", endMs: 30_000 }),
      mark({ timeMs: 20_000, kind: "SEGMENT", endMs: 50_000 }),
    ],
    100_000,
  );

  expect(positions.map((position) => [position.leftPercent, position.widthPercent])).toEqual([
    [0, 30],
    [20, 30],
  ]);
});
