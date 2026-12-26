// The pending seek for an unopened bookmark file (P3.5, issue #29).
//
// The two races Issue #29 names are driven line by line here: a quick second
// file load cancels the first seek, and a stale load event is ignored rather
// than seeking the wrong file.
import { expect, test } from "nsh/test";

import { fileKeyOf } from "./libraryRows";
import { PendingSeekController } from "./pendingSeek";

const A = "/tmp/np-i29/a.mkv";
const B = "/tmp/np-i29/b.mkv";

function controller(): PendingSeekController {
  return new PendingSeekController(fileKeyOf);
}

test("a bookmark on an unopened file seeks exactly once, when it loads", () => {
  const pending = controller();

  const generation = pending.loadStarted("cell-1");
  expect(generation).toBe(1);

  pending.expect("cell-1", A, 12_345);
  expect(pending.pendingFor("cell-1")?.generation).toBe(1);

  const decision = pending.fileLoaded("cell-1", A);

  expect(decision).toEqual({ kind: "seek", timeMs: 12_345, fileKey: fileKeyOf(A) });
  expect(pending.pendingFor("cell-1")).toBeNull();
  expect(pending.isEmpty()).toBe(true);
});

test("loading a different file right after cancels the first seek", () => {
  const pending = controller();
  const seeks: number[] = [];

  pending.loadStarted("cell-1");
  pending.expect("cell-1", A, 12_345);

  // The viewer picks another file before A finishes loading: the generation
  // moves on, so A's late load event cannot seek A's bookmark.
  expect(pending.loadStarted("cell-1")).toBe(2);

  expect(pending.fileLoaded("cell-1", A)).toEqual({ kind: "ignored", reason: "stale_generation" });
  expect(pending.pendingFor("cell-1")).toBeNull();

  // B's own load event still seeks B's bookmark.
  pending.expect("cell-1", B, 7_000);
  const fresh = pending.fileLoaded("cell-1", B);

  if (fresh.kind === "seek") seeks.push(fresh.timeMs);

  expect(seeks).toEqual([7_000]);
});

test("a load event for another file is ignored by the file's key", () => {
  const pending = controller();

  pending.loadStarted("cell-1");
  pending.expect("cell-1", B, 7_000);

  expect(pending.fileLoaded("cell-1", A)).toEqual({ kind: "ignored", reason: "wrong_file" });
  expect(pending.pendingFor("cell-1")).toBeNull();
});

test("a second bookmark open replaces the first pending seek", () => {
  const pending = controller();

  pending.loadStarted("cell-1");
  pending.expect("cell-1", A, 1_000);
  pending.expect("cell-1", A, 2_000);

  const decision = pending.fileLoaded("cell-1", A);

  expect(decision.kind).toBe("seek");
  if (decision.kind === "seek") expect(decision.timeMs).toBe(2_000);
});

test("a load failure clears the seek, and a load with nothing pending does nothing", () => {
  const pending = controller();

  pending.loadStarted("cell-1");
  pending.expect("cell-1", A, 1_000);
  pending.loadFailed("cell-1");

  expect(pending.fileLoaded("cell-1", A)).toEqual({ kind: "ignored", reason: "none_pending" });
});

test("a seek records the generation it was made for", () => {
  const pending = controller();

  pending.loadStarted("cell-1");
  const waiting = pending.expect("cell-1", A, 1_000);

  expect(waiting.generation).toBe(1);
  expect(pending.generationOf("cell-1")).toBe(1);

  pending.loadStarted("cell-1");
  expect(pending.generationOf("cell-1")).toBe(2);
});

test("two cells keep their own seeks", () => {
  const pending = controller();

  pending.loadStarted("cell-1");
  pending.loadStarted("cell-2");
  pending.expect("cell-1", A, 1_000);
  pending.expect("cell-2", B, 2_000);

  expect(pending.fileLoaded("cell-2", B)).toEqual({ kind: "seek", timeMs: 2_000, fileKey: fileKeyOf(B) });
  expect(pending.fileLoaded("cell-1", A)).toEqual({ kind: "seek", timeMs: 1_000, fileKey: fileKeyOf(A) });
});
