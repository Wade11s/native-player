// The bookmarks, chapters and seek-bar marks feature's types (P2.5, issue
// #20).
//
// The Rust `Bookmarks` nshm answers JSON envelopes; this file names their
// shapes once, so the bridge, the controller, the dialogs, the menus and every
// test share one description. Three vocabularies are upstream's and are used
// verbatim:
//
// - a **bookmark** is `time_ms`, `name`, `color` — nothing else is ever written
//   into a `.gpls` (`gridplayer/models/bookmark.py`);
// - a **chapter** is `start_ms`, `name` (`gridplayer/models/chapter.py`);
// - a **seek mark** is a `SeekMarkKind` (`CHAPTER`, `SEGMENT`, `HIGHLIGHT`,
//   `BOOKMARK`), which is *not* an `OverlayMark` badge — see ADR `0020`.
//
// In TypeScript the fields are camelCase (`timeMs`), and `bookmarkBridge.ts` is
// the one place that translates them to and from the Rust/JSON spelling.

/** One bookmark, as this app holds it in memory. */
export interface Bookmark {
  /** Where it is; its identity within the file. */
  timeMs: number;
  /** What the viewer called it. */
  name: string | null;
  /** `#rrggbb` lowercased, or `null` for the bookmarks' own colour. */
  color: string | null;
}

/** One open cell: the file it plays and its id, in grid order. */
export interface CellFileState {
  cell: string;
  uri: string;
}

/** One file's bookmarks in one scope (upstream `FileBookmarks`). */
export interface PlaylistBookmarkEntry {
  uri: string;
  /** The cell whose own bookmarks these are; `null` for the file's shared. */
  cell: string | null;
  bookmarks: Bookmark[];
}

/** One registry entry as the manager shows it. */
export interface BookmarkEntry {
  uri: string;
  cell: string | null;
  fileKey: string;
  fileName: string;
  bookmarks: Bookmark[];
}

/** One row of the manager's table. */
export interface BookmarkRow {
  /** `fileKey:timeMs` — unique, and stable across a rename. */
  id: string;
  uri: string;
  fileKey: string;
  fileName: string;
  cell: string | null;
  timeMs: number;
  name: string | null;
  /** What the manager shows: the name, or `Bookmark N` for its place. */
  label: string;
  color: string | null;
}

/** What a library read says (`{ok, warning?, library}`). */
export interface BookmarkSnapshot {
  isShared: boolean;
  warning: string | null;
  library: { uri: string; fileName: string; fileKey: string; bookmarks: Bookmark[] }[];
  entries: BookmarkEntry[];
}

/** What `add` answered. */
export interface AddBookmarkResult {
  added: boolean;
  /** `"already-bookmarked"` where the place was taken. */
  reason: string | null;
  bookmarks: Bookmark[];
}

/** One row of the merge question: a file whose cells disagree. */
export interface MergeFileRow {
  name: string;
  /** `2 cells`. */
  cells: string;
}

/** Which way the viewer is about to change how bookmarks are kept. */
export type ShareKind = "stopSharing" | "merge";

/** The question to ask before changing how bookmarks are kept. */
export interface SharePrompt {
  kind: ShareKind;
  title: string;
  text: string;
  info: string;
  files: MergeFileRow[];
  /** How many more files there are past the ones listed. */
  more: number | null;
  confirm: string;
  cancel: string;
}

/** One chapter, as mpv's `chapter-list` gives it. */
export interface Chapter {
  startMs: number;
  name: string | null;
}

/** A session's chapters and the chapter it is in (`read_chapters`). */
export interface ChapterRead {
  chapters: Chapter[];
  /** Which chapter the video is in, `null` before the first. */
  index: number | null;
  /** mpv's own `chapter` property, beside the rule's answer. */
  mpvIndex: number | null;
  durationMs: number;
}

/** What a cell is playing, as the bookmark actions need it. */
export interface CellPlayback {
  positionMs: number;
  durationMs: number;
  /** The loop's effective start (`0` when unset). */
  loopStartMs: number;
  loopEndMs: number;
}

/** Where a bookmark jump goes. */
export interface BookmarkSeekPort {
  /**
   * Seek one cell exactly. Bookmark and chapter jumps are always `exact`:
   * upstream's `SeekAim.MARK` is a place the viewer named, and a jump that
   * lands on the nearest key frame is the wrong place (SPEC §7.5).
   */
  seekAbsolute(cellId: string, positionMs: number, exact: boolean): void;
}

/** A file opened from the manager, when no cell plays it. */
export type OpenFileAndSeek = (uri: string, timeMs: number) => void;

/** The stateless time labels, from the one Rust implementation. */
export interface BookmarkFormat {
  /** `ms_time_txt`: `03:27.412`, or to `digits` places. */
  msTimeTxt(timeMs: number, lengthMs: number | null, strip: boolean, digits: number): string;
  /** `timestamp_txt`: `3:27`, or `1:02:03` in an hour-long video. */
  timestampTxt(timeMs: number, lengthMs: number, isPrecise: boolean): string;
  /** `timed_title`: a name with where it is after a tab, for a menu. */
  timedTitle(name: string, startMs: number, lengthMs: number): string;
  /** `default_bookmark_name`: `Bookmark 3` for index 2. */
  defaultBookmarkName(index: number): string;
}

/**
 * Everything the controller needs from Rust.
 *
 * One interface for the real module (`createRustBookmarkPort`) and the tests'
 * in-memory stand-in, so the controller, the menus and the dialogs cannot tell
 * them apart — and no test opens a handle it does not close.
 */
export interface BookmarkStorePort {
  create(dataDir: string): string;
  destroy(handle: string): boolean;
  /** Open handles, for the leak baseline. */
  count(): number;
  snapshot(handle: string): BookmarkSnapshot;
  bookmarksFor(handle: string, uri: string, cell: string | null): Bookmark[];
  libraryFor(handle: string, uri: string): Bookmark[];
  add(
    handle: string,
    uri: string,
    cell: string | null,
    positionMs: number,
    lengthMs: number,
    name: string | null,
    color: string | null,
  ): AddBookmarkResult;
  restore(handle: string, uri: string, cell: string | null, bookmark: Bookmark): Bookmark[];
  rename(
    handle: string,
    uri: string,
    cell: string | null,
    timeMs: number,
    name: string | null,
  ): { changed: boolean; bookmarks: Bookmark[] };
  setColor(
    handle: string,
    uri: string,
    cell: string | null,
    timeMs: number,
    color: string | null,
  ): { changed: boolean; bookmarks: Bookmark[] };
  remove(handle: string, uri: string, cell: string | null, timeMs: number): Bookmark[];
  clearFile(handle: string, uri: string, cell: string | null): Bookmark[];
  setBookmarks(
    handle: string,
    uri: string,
    cell: string | null,
    bookmarks: Bookmark[],
  ): Bookmark[];
  /** Take a playlist's bookmarks, in place of any there were. */
  loadPlaylist(handle: string, entries: PlaylistBookmarkEntry[], openCells: string[]): void;
  /** Every open cell's file claimed/seeded from the global library. */
  attachCells(handle: string, cells: CellFileState[]): void;
  /** The entries a `.gpls` save writes. */
  playlistEntries(handle: string, openCells: string[]): PlaylistBookmarkEntry[];
  entries(handle: string): BookmarkEntry[];
  forgetCellsGone(handle: string, openCells: string[]): boolean;
  sharePrompt(handle: string, isShared: boolean, cells: CellFileState[]): SharePrompt | null;
  setShared(handle: string, isShared: boolean, cells: CellFileState[]): boolean;
  /** A session's chapters and current chapter. */
  readChapters(sessionId: string): ChapterRead;
  /** `next_bookmark_index` / `previous_bookmark_index` inside a loop stretch. */
  stepBookmarkIndex(
    bookmarks: Bookmark[],
    timeMs: number,
    startMs: number,
    endMs: number,
    direction: 1 | -1,
  ): number | null;
  /** `next_stop` / `previous_stop` inside a loop stretch. */
  chapterStop(
    chapters: Chapter[],
    timeMs: number,
    startMs: number,
    endMs: number,
    direction: 1 | -1,
  ): number | null;
  /** `span_at`: the stretch between chapter starts a time is in. */
  spanAt(chapters: Chapter[], timeMs: number, lengthMs: number): { startMs: number; endMs: number };
  /** `chapter_index_at`: which chapter a time is in. */
  chapterIndex(chapters: Chapter[], timeMs: number): number | null;
}

/** One seek-bar mark, as the bar draws it. */
export type SeekMarkKindName = "CHAPTER" | "SEGMENT" | "HIGHLIGHT" | "BOOKMARK";

/** One place or stretch worth marking on the bar (Rust `SeekMark`). */
export interface SeekMark {
  timeMs: number;
  label: string;
  kind: SeekMarkKindName;
  /** Where a segment ends. */
  endMs: number | null;
  color: string | null;
}

/** Where a mark stands on the bar, in percent. */
export interface MarkPosition {
  id: string;
  kind: SeekMarkKindName;
  label: string;
  /** Where the mark is, in milliseconds (its identity on the bar). */
  timeMs: number;
  /** `0..100`. */
  leftPercent: number;
  /** `0..100`; `0` for a mark that is a place. */
  widthPercent: number;
  color: string | null;
}

/** The loop's band on the bar. */
export interface LoopBand {
  leftPercent: number;
  widthPercent: number;
}

/** The settings the feature reads, injected so no test writes a real key. */
export interface BookmarkSettings {
  /** `playlist/bookmarks_shared` (default `true`). */
  bookmarksShared: boolean;
  /** `playlist/overlay_line`: the always-visible progress line. */
  overlayLine: boolean;
  /** `playlist/overlay_marks`: the overlay's **badges**, not the bar's ticks. */
  overlayMarks: boolean;
}
