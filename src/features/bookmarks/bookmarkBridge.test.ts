// The production port over `player-core`'s `Bookmarks` (P2.5, issue #20).
//
// The module is passed in, so this proves the JSON translation and the exact
// call sequence without opening a handle: every field name (`time_ms` →
// `timeMs`), every refusal (`{ok:false}` → an `Error`), and the two stateless
// helpers a menu leans on.
import { expect, test } from "nsh/test";

import { createRustBookmarkFormat, createRustBookmarkPort, type BookmarksModule } from "./bookmarkBridge";
import type { CellFileState } from "./types";

/** A recording module: answers the given strings and keeps the calls. */
function moduleOf(answers: Partial<Record<keyof BookmarksModule, string>> = {}): {
  module: BookmarksModule;
  calls: string[];
} {
  const calls: string[] = [];

  const record = (name: string, fallback = JSON.stringify({ ok: true })) =>
    (...args: unknown[]): string => {
      calls.push(`${name}(${args.map((arg) => JSON.stringify(arg)).join(", ")})`);
      return answers[name as keyof BookmarksModule] ?? fallback;
    };

  const module: BookmarksModule = {
    create: record("create", "bm-store-1") as BookmarksModule["create"],
    count: () => 0,
    destroy: record("destroy", "true") as unknown as BookmarksModule["destroy"],
    snapshot: record("snapshot"),
    bookmarksFor: record("bookmarksFor"),
    libraryFor: record("libraryFor"),
    add: record("add"),
    restore: record("restore"),
    rename: record("rename"),
    setColor: record("setColor"),
    remove: record("remove"),
    clearFile: record("clearFile"),
    setBookmarks: record("setBookmarks"),
    loadPlaylist: record("loadPlaylist"),
    attachCells: record("attachCells"),
    playlistEntries: record("playlistEntries"),
    entries: record("entries"),
    forgetCellsGone: record("forgetCellsGone"),
    sharePrompt: record("sharePrompt"),
    setShared: record("setShared"),
    readChapters: record("readChapters"),
    msTimeTxt: (timeMs) => `ms:${timeMs}`,
    timestampTxt: (timeMs) => `ts:${timeMs}`,
    timedTitle: (name, startMs) => `${name}@${startMs}`,
    defaultBookmarkName: (index) => `Bookmark ${index + 1}`,
    bookmarkAt: record("bookmarkAt"),
    stepBookmarkIndex: record("stepBookmarkIndex"),
    nextBookmarkRound: record("nextBookmarkRound"),
    merged: record("merged"),
    cleanChapters: record("cleanChapters"),
    chapterIndex: record("chapterIndex"),
    chapterSpan: record("chapterSpan"),
    spanAt: record("spanAt"),
    chapterStop: record("chapterStop"),
    chapterMarks: record("chapterMarks"),
    parseChapterList: record("parseChapterList"),
  };

  return { module, calls };
}

test("a snapshot's fields are translated once, from the JSON spelling", () => {
  const { module } = moduleOf({
    snapshot: JSON.stringify({
      ok: true,
      isShared: false,
      warning: "bookmarks.json is not JSON",
      library: [
        {
          uri: "/media/movie.mkv",
          fileName: "movie.mkv",
          fileKey: "/media/movie.mkv",
          bookmarks: [{ time_ms: 1_000, name: "Intro", color: "#aabbcc" }],
        },
      ],
      entries: [
        {
          uri: "/media/movie.mkv",
          cell: "cell-1",
          fileKey: "/media/movie.mkv",
          fileName: "movie.mkv",
          bookmarks: [{ time_ms: 1_000, name: null, color: null }],
        },
      ],
    }),
  });

  const port = createRustBookmarkPort(module);
  const snapshot = port.snapshot("bm-store-1");

  expect(snapshot.isShared).toBe(false);
  expect(snapshot.warning).toBe("bookmarks.json is not JSON");
  expect(snapshot.library[0].bookmarks).toEqual([
    { timeMs: 1_000, name: "Intro", color: "#aabbcc" },
  ]);
  expect(snapshot.entries[0]).toMatchObject({ cell: "cell-1", fileName: "movie.mkv" });
  expect(snapshot.entries[0].bookmarks[0]).toEqual({ timeMs: 1_000, name: null, color: null });
});

test("add answers what happened, and writes only upstream's three fields", () => {
  const { module, calls } = moduleOf({
    add: JSON.stringify({
      ok: true,
      added: true,
      time_ms: 10_000,
      bookmarks: [{ time_ms: 10_000, name: null, color: null }],
    }),
  });

  const port = createRustBookmarkPort(module);
  const result = port.add("bm-store-1", "/media/movie.mkv", null, 10_000, 100_000, null, null);

  expect(result.added).toBe(true);
  expect(result.reason).toBeNull();
  expect(result.bookmarks).toEqual([{ timeMs: 10_000, name: null, color: null }]);
  expect(calls[0]).toBe(
    'add("bm-store-1", "/media/movie.mkv", null, 10000, 100000, null, null)',
  );
});

test("a refusal becomes an Error a caller can show", () => {
  const { module } = moduleOf({
    add: JSON.stringify({ ok: false, error: "unknown session" }),
    snapshot: "not json at all",
  });

  const port = createRustBookmarkPort(module);
  expect(() => port.add("bm-store-1", "/a.mkv", null, 0, 1_000, null, null)).toThrow(
    "add: unknown session",
  );
  expect(() => port.snapshot("bm-store-1")).toThrow("unreadable JSON");
});

test("a bookmark list round-trips its field names through the module", () => {
  const { module, calls } = moduleOf({
    setBookmarks: JSON.stringify({
      ok: true,
      bookmarks: [
        { time_ms: 1_000, name: "Intro", color: null },
        { time_ms: 2_000, name: null, color: "#00ff00" },
      ],
    }),
  });

  const port = createRustBookmarkPort(module);
  const bookmarks = port.setBookmarks("bm-store-1", "/a.mkv", "cell-1", [
    { timeMs: 1_000, name: "Intro", color: null },
    { timeMs: 2_000, name: null, color: "#00ff00" },
  ]);

  expect(bookmarks).toHaveLength(2);
  // The module is handed the JSON spelling, never the TypeScript fields.
  expect(calls[0]).toContain('time_ms');
  expect(calls[0]).toContain('#00ff00');
  expect(calls[0]).not.toContain("timeMs");
});

test("the share question is a query: no question, no prompt", () => {
  const { module } = moduleOf({ sharePrompt: JSON.stringify({ ok: true, needed: false }) });
  const port = createRustBookmarkPort(module);
  const cells: CellFileState[] = [{ cell: "cell-1", uri: "/a.mkv" }];

  expect(port.sharePrompt("bm-store-1", false, cells)).toBeNull();
});

test("the share question carries its rows and buttons", () => {
  const { module } = createModuleWith(
    "sharePrompt",
    JSON.stringify({
      ok: true,
      needed: true,
      kind: "merge",
      prompt: {
        title: "Bookmarks",
        text: "Merge the bookmarks of each file?",
        info: "Where two are at the same place, the name from the first cell is kept.",
        files: [{ name: "movie.mkv", cells: "2 cells" }],
        more: 1,
        confirm: "Merge",
        cancel: "Keep Separate",
      },
    }),
  );

  const port = createRustBookmarkPort(module);
  const prompt = port.sharePrompt("bm-store-1", true, [{ cell: "cell-1", uri: "/a.mkv" }]);

  expect(prompt).toMatchObject({ kind: "merge", confirm: "Merge", cancel: "Keep Separate" });
  expect(prompt?.files).toEqual([{ name: "movie.mkv", cells: "2 cells" }]);
  expect(prompt?.more).toBe(1);
});

/** A module whose one answer is set (the rest answer `{ok:true}`). */
function createModuleWith(
  name: keyof BookmarksModule,
  answer: string,
): { module: BookmarksModule } {
  const { module } = moduleOf({ [name]: answer });
  return { module };
}

test("the chapters read keeps a `null` index null", () => {
  const { module } = createModuleWith(
    "readChapters",
    JSON.stringify({
      ok: true,
      chapters: [{ start_ms: 0, name: "Intro" }, { start_ms: 40_000, name: null }],
      index: null,
      mpvIndex: 0,
      durationMs: 100_000,
    }),
  );

  const port = createRustBookmarkPort(module);
  const read = port.readChapters("session-1");

  expect(read.chapters).toEqual([
    { startMs: 0, name: "Intro" },
    { startMs: 40_000, name: null },
  ]);
  expect(read.index).toBeNull();
  expect(read.mpvIndex).toBe(0);
});

test("an index answer of null is no index, not zero", () => {
  const { module } = createModuleWith(
    "stepBookmarkIndex",
    JSON.stringify({ ok: true, index: null }),
  );

  const port = createRustBookmarkPort(module);
  expect(port.stepBookmarkIndex([{ timeMs: 0, name: null, color: null }], 0, 0, 10_000, -1)).toBeNull();
});

test("the labels come straight from the module", () => {
  const { module } = moduleOf();
  const format = createRustBookmarkFormat(module);

  expect(format.defaultBookmarkName(2)).toBe("Bookmark 3");
  expect(format.timedTitle("Intro", 65_000, 0)).toBe("Intro@65000");
});
