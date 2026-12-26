// The bookmark library manager's pure rules (P3.5, issue #29).
//
// No app is opened: these are the scope filters, the search, the three sorts
// and their direction, the selection/delete rules, and the `FileBookmarks`
// backup shape (upstream `models/file_bookmarks.py`), checked value by value.
import { expect, test } from "nsh/test";

import type { BookmarkRow } from "../bookmarks";
import {
  backupText,
  bookmarksInOrder,
  deleteConfirmRequest,
  deleteTargets,
  fileKeyOf,
  filterLibraryRows,
  normalizeBackupColor,
  parseBackup,
  posixNormpath,
  rowsForScope,
  rowsToBackup,
  rowKey,
  sortLibraryRows,
  visibleLibraryRows,
} from "./libraryRows";

const MOVIE = "/tmp/np-i29/movie.mkv";
const OTHER = "/tmp/np-i29/other.mkv";
const CLOSED = "/tmp/np-i29/closed.mkv";
const PLAYLIST_ONLY = "/tmp/np-i29/playlist.mkv";

function row(uri: string, timeMs: number, name: string | null, color: string | null = null): BookmarkRow {
  const fileName = uri.split("/").pop() ?? uri;

  return {
    id: `${fileKeyOf(uri)}:${timeMs}`,
    uri,
    fileKey: fileKeyOf(uri),
    fileName,
    cell: null,
    timeMs,
    name,
    label: name ?? `Bookmark ${timeMs}`,
    color,
  };
}

const ROWS: BookmarkRow[] = [
  row(MOVIE, 30_000, "End"),
  row(MOVIE, 10_000, "Intro"),
  row(OTHER, 5_000, "Later"),
  row(CLOSED, 42_000, null),
  row(PLAYLIST_ONLY, 7_000, "Saved"),
];

const CONTEXT = {
  currentUri: MOVIE,
  openCells: [
    { cell: "cell-1", uri: MOVIE },
    { cell: "cell-2", uri: OTHER },
  ],
  playlistUris: [MOVIE, PLAYLIST_ONLY],
};

test("posix normpath matches Python's on the shapes a path takes", () => {
  expect(posixNormpath("")).toBe(".");
  expect(posixNormpath("a/b")).toBe("a/b");
  expect(posixNormpath("/a//b/")).toBe("/a/b");
  expect(posixNormpath("/a/./b")).toBe("/a/b");
  expect(posixNormpath("/a/b/../c")).toBe("/a/c");
  expect(posixNormpath("/a/../../c")).toBe("/c");
  expect(posixNormpath("../x")).toBe("../x");
  expect(posixNormpath("//server/share")).toBe("//server/share");
  expect(posixNormpath("///x")).toBe("/x");
  expect(fileKeyOf("/tmp//a.mp4")).toBe("/tmp/a.mp4");
});

test("the four scopes pick their files", () => {
  const files = (scope: "current_file" | "open_videos" | "all_library" | "playlist") =>
    rowsForScope(ROWS, scope, CONTEXT)
      .map((entry) => entry.label)
      .sort();

  expect(files("current_file")).toEqual(["End", "Intro"]);
  expect(files("open_videos")).toEqual(["End", "Intro", "Later"]);
  expect(files("all_library")).toEqual(["Bookmark 42000", "End", "Intro", "Later", "Saved"]);
  expect(files("playlist")).toEqual(["End", "Intro", "Saved"]);
});

test("a scope with no file open holds nothing", () => {
  expect(rowsForScope(ROWS, "current_file", { ...CONTEXT, currentUri: null })).toEqual([]);
  expect(rowsForScope(ROWS, "open_videos", { ...CONTEXT, openCells: [] })).toEqual([]);
});

test("the search finds a label or a file name, case-insensitively", () => {
  expect(filterLibraryRows(ROWS, "intro").map((entry) => entry.label)).toEqual(["Intro"]);
  expect(filterLibraryRows(ROWS, "MOVIE").map((entry) => entry.label)).toEqual(["End", "Intro"]);
  expect(filterLibraryRows(ROWS, "other").map((entry) => entry.label)).toEqual(["Later"]);
  expect(filterLibraryRows(ROWS, "nothing at all")).toEqual([]);
  expect(filterLibraryRows(ROWS, "   ").length).toBe(ROWS.length);
});

test("the three sorts and the direction order the rows", () => {
  const labels = (sorted: BookmarkRow[]) => sorted.map((entry) => entry.label);

  expect(labels(sortLibraryRows(ROWS, "time"))).toEqual([
    "Later",
    "Saved",
    "Intro",
    "End",
    "Bookmark 42000",
  ]);
  expect(labels(sortLibraryRows(ROWS, "time", "desc"))).toEqual([
    "Bookmark 42000",
    "End",
    "Intro",
    "Saved",
    "Later",
  ]);
  expect(labels(sortLibraryRows(ROWS, "label"))).toEqual([
    "Bookmark 42000",
    "End",
    "Intro",
    "Later",
    "Saved",
  ]);
  // By file name first: closed.mkv, then movie.mkv by time.
  expect(labels(sortLibraryRows(ROWS, "file")).slice(0, 2)).toEqual(["Bookmark 42000", "Intro"]);
  expect(visibleLibraryRows(ROWS, "current_file", CONTEXT, "", "time", "asc").map((entry) => entry.timeMs)).toEqual([
    10_000, 30_000,
  ]);
});

test("a delete acts on the checked rows, or on the whole scope", () => {
  const scoped = rowsForScope(ROWS, "current_file", CONTEXT);

  expect(deleteTargets(scoped, new Set()).length).toBe(2);
  expect(deleteTargets(scoped, new Set([rowKey(scoped[0])])).map((entry) => entry.timeMs)).toEqual([30_000]);

  const request = deleteConfirmRequest(2, "current_file");

  expect(request.title).toBe("Delete Bookmarks");
  expect(request.description).toBe("Delete 2 bookmarks from Current File? This cannot be undone.");
  expect(request.confirm).toBe("Delete Bookmarks");
  expect(request.destructive).toBe(true);
  expect(request.cancel).toBe("Cancel");
  expect(deleteConfirmRequest(1, "all_library").description).toContain("Delete 1 bookmark from All Bookmarks Library?");
});

test("a colour is kept only as #rrggbb, lowercased", () => {
  expect(normalizeBackupColor("#FF0000")).toBe("#ff0000");
  expect(normalizeBackupColor("  #00ff00 ")).toBe("#00ff00");
  expect(normalizeBackupColor("#abc")).toBeNull();
  expect(normalizeBackupColor("red")).toBeNull();
  expect(normalizeBackupColor("#rrggbb")).toBeNull();
  expect(normalizeBackupColor(null)).toBeNull();
});

test("one bookmark to a place, the first winning, sorted by time", () => {
  const ordered = bookmarksInOrder([
    { time_ms: 5_000, name: "First", color: null },
    { time_ms: 1_000, name: "Only", color: null },
    { time_ms: 5_000, name: "Second", color: null },
  ]);

  expect(ordered.map((bookmark) => bookmark.time_ms)).toEqual([1_000, 5_000]);
  expect(ordered[1].name).toBe("First");
});

test("the export has upstream's exact fields, grouped by file", () => {
  const backup = rowsToBackup([...ROWS, row(MOVIE, 40_000, "Credits", "#FF0000")]);
  const movie = backup.find((file) => file.uri === MOVIE);

  expect(movie).toBeDefined();
  expect(Object.keys(movie ?? {})).toEqual(["uri", "cell", "bookmarks"]);
  expect(movie?.bookmarks.map((bookmark) => bookmark.time_ms)).toEqual([10_000, 30_000, 40_000]);
  expect(movie?.bookmarks[2].color).toBe("#ff0000");

  const text = backupText([ROWS[1]]);
  expect(text.startsWith("[\n")).toBe(true);
  expect(text).toContain("\"time_ms\": 10000");
});

test("a backup is read with upstream's tolerance", () => {
  const parsed = parseBackup(
    JSON.stringify([
      {
        uri: "/tmp/np-i29/film.mkv",
        cell: null,
        bookmarks: [
          { time_ms: 1_000, name: "Kept", color: "nope" },
          { time_ms: -1, name: "Broken" },
          { time_ms: 2_000, name: "Kept too", color: "#00FF00" },
          { time_ms: "abc", name: "Broken too" },
        ],
      },
      "not a file",
      { uri: "/tmp/np-i29/other.mkv", bookmarks: [{ time_ms: 500 }] },
    ]),
  );

  expect(parsed.ok).toBe(true);

  if (!parsed.ok) return;

  expect(parsed.entries.length).toBe(2);
  expect(parsed.rejectedFiles).toBe(1);
  expect(parsed.droppedBookmarks).toBe(2);
  expect(parsed.entries[0].bookmarks.length).toBe(2);
  expect(parsed.entries[0].bookmarks[0].color).toBeNull();
  expect(parsed.entries[0].bookmarks[1].color).toBe("#00ff00");
  expect(parsed.entries[1].cell).toBeNull();
});

test("a backup that is not an array is a clean error", () => {
  for (const text of ["{}", "not json", "", "null"]) {
    const parsed = parseBackup(text);
    expect(parsed.ok).toBe(false);
    if (!parsed.ok) expect(parsed.error.length).toBeGreaterThan(0);
  }
});

test("a malformed cell costs its file entry, not the whole backup", () => {
  const parsed = parseBackup(
    JSON.stringify([
      { uri: "/tmp/a.mkv", cell: "not-a-uuid", bookmarks: [] },
      { uri: "/tmp/b.mkv", cell: "b7f9f6b0-5a3e-4e3e-9f43-0d9f7f1c2b11", bookmarks: [] },
    ]),
  );

  expect(parsed.ok).toBe(true);
  if (!parsed.ok) return;

  expect(parsed.rejectedFiles).toBe(1);
  expect(parsed.entries.length).toBe(1);
  expect(parsed.entries[0].cell).toBe("b7f9f6b0-5a3e-4e3e-9f43-0d9f7f1c2b11");
});
