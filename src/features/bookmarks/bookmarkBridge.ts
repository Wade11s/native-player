// The bridge to `player-core`'s `Bookmarks` module (P2.5, issue #20).
//
// [`createRustBookmarkPort`] translates the module's JSON envelopes into the
// typed [`BookmarkStorePort`] the controller uses, and [`createRustBookmarkFormat`]
// the four stateless labels a menu needs. The module is a parameter
// (defaulting to the real `player-core` export), so a test passes a recording
// object and proves the envelope parsing without opening a handle — the shape
// issue #15's and #16's bridges use.
//
// The field names are the one place the two spellings meet: `.gpls`, the Rust
// oracle and a saved `bookmarks.json` say `time_ms`/`start_ms`, TypeScript says
// `timeMs`/`startMs`. Nothing else translates them.

import { Bookmarks } from "player-core";

import type {
  AddBookmarkResult,
  Bookmark,
  BookmarkEntry,
  BookmarkFormat,
  BookmarkSnapshot,
  BookmarkStorePort,
  CellFileState,
  Chapter,
  ChapterRead,
  PlaylistBookmarkEntry,
  ShareKind,
  SharePrompt,
} from "./types";

/** The `player-core` `Bookmarks` members this bridge uses, as plain signatures. */
export interface BookmarksModule {
  create(dataDir: string): string;
  count(): number;
  destroy(handle: string): boolean;
  snapshot(handle: string): string;
  bookmarksFor(handle: string, uri: string, cell: string | null): string;
  libraryFor(handle: string, uri: string): string;
  add(
    handle: string,
    uri: string,
    cell: string | null,
    positionMs: number,
    lengthMs: number,
    name: string | null,
    color: string | null,
  ): string;
  restore(handle: string, uri: string, cell: string | null, bookmarkJson: string): string;
  rename(
    handle: string,
    uri: string,
    cell: string | null,
    timeMs: number,
    name: string | null,
  ): string;
  setColor(
    handle: string,
    uri: string,
    cell: string | null,
    timeMs: number,
    color: string | null,
  ): string;
  remove(handle: string, uri: string, cell: string | null, timeMs: number): string;
  clearFile(handle: string, uri: string, cell: string | null): string;
  setBookmarks(
    handle: string,
    uri: string,
    cell: string | null,
    bookmarksJson: string,
  ): string;
  loadPlaylist(handle: string, entriesJson: string, openCellsJson: string): string;
  attachCells(handle: string, cellsJson: string): string;
  playlistEntries(handle: string, openCellsJson: string): string;
  entries(handle: string): string;
  forgetCellsGone(handle: string, openCellsJson: string): string;
  sharePrompt(handle: string, isShared: boolean, cellsJson: string): string;
  setShared(handle: string, isShared: boolean, cellsJson: string): string;
  readChapters(sessionId: string): string;
  msTimeTxt(timeMs: number, lengthMs: number | null, strip: boolean, digits: number): string;
  timestampTxt(timeMs: number, lengthMs: number, isPrecise: boolean): string;
  timedTitle(name: string, startMs: number, lengthMs: number): string;
  defaultBookmarkName(index: number): string;
  bookmarkAt(bookmarksJson: string, timeMs: number): string;
  stepBookmarkIndex(
    bookmarksJson: string,
    timeMs: number,
    startMs: number,
    endMs: number,
    direction: number,
  ): string;
  nextBookmarkRound(bookmarksJson: string, timeMs: number): string;
  merged(listsJson: string): string;
  cleanChapters(chaptersJson: string, lengthMs: number): string;
  chapterIndex(chaptersJson: string, timeMs: number): string;
  chapterSpan(chaptersJson: string, index: number, lengthMs: number): string;
  spanAt(chaptersJson: string, timeMs: number, lengthMs: number): string;
  chapterStop(
    chaptersJson: string,
    timeMs: number,
    startMs: number,
    endMs: number,
    direction: number,
  ): string;
  chapterMarks(chaptersJson: string): string;
  parseChapterList(json: string): string;
}

/** One parsed envelope. */
type Envelope = { ok: true; [key: string]: unknown } | { ok: false; error?: unknown };

/** Parse an envelope, throwing the bridge's own message on a refusal. */
function parse(answer: string, what: string): Extract<Envelope, { ok: true }> {
  let envelope: Envelope;
  try {
    envelope = JSON.parse(answer) as Envelope;
  } catch (error) {
    throw new Error(`the bookmarks bridge answered unreadable JSON to ${what}: ${String(error)}`);
  }
  if (envelope.ok !== true) {
    const message =
      typeof envelope.error === "string"
        ? envelope.error
        : "the bookmarks bridge refused the call";
    throw new Error(`${what}: ${message}`);
  }
  return envelope;
}

/** One bookmark from its JSON shape (`time_ms`, `name`, `color`). */
function bookmarkFromJson(value: unknown): Bookmark {
  const object = (value ?? {}) as Record<string, unknown>;
  return {
    timeMs: typeof object.time_ms === "number" ? object.time_ms : 0,
    name: typeof object.name === "string" ? object.name : null,
    color: typeof object.color === "string" ? object.color : null,
  };
}

/** One bookmark to its JSON shape, with no keys this build invented. */
function bookmarkToJson(bookmark: Bookmark): Record<string, unknown> {
  return { time_ms: bookmark.timeMs, name: bookmark.name, color: bookmark.color };
}

function bookmarksFrom(value: unknown): Bookmark[] {
  return Array.isArray(value) ? value.map(bookmarkFromJson) : [];
}

function chapterFrom(obj: Record<string, unknown>): Chapter {
  return {
    startMs: typeof obj.start_ms === "number" ? obj.start_ms : 0,
    name: typeof obj.name === "string" ? obj.name : null,
  };
}

function chaptersFrom(value: unknown): Chapter[] {
  return Array.isArray(value)
    ? value.map((chapter) => chapterFrom((chapter ?? {}) as Record<string, unknown>))
    : [];
}

function chaptersToJson(chapters: Chapter[]): string {
  return JSON.stringify(chapters.map((chapter) => ({ start_ms: chapter.startMs, name: chapter.name })));
}

function entryFrom(obj: Record<string, unknown>): BookmarkEntry {
  return {
    uri: typeof obj.uri === "string" ? obj.uri : "",
    cell: typeof obj.cell === "string" ? obj.cell : null,
    fileKey: typeof obj.fileKey === "string" ? obj.fileKey : "",
    fileName: typeof obj.fileName === "string" ? obj.fileName : "",
    bookmarks: bookmarksFrom(obj.bookmarks),
  };
}

function sharePromptFrom(obj: Record<string, unknown>): SharePrompt {
  const files = Array.isArray(obj.files)
    ? obj.files.map((file) => {
        const row = (file ?? {}) as Record<string, unknown>;
        return {
          name: typeof row.name === "string" ? row.name : "",
          cells: typeof row.cells === "string" ? row.cells : "",
        };
      })
    : [];

  return {
    kind: obj.kind === "merge" ? "merge" : "stopSharing",
    title: typeof obj.title === "string" ? obj.title : "Bookmarks",
    text: typeof obj.text === "string" ? obj.text : "",
    info: typeof obj.info === "string" ? obj.info : "",
    files,
    more: typeof obj.more === "number" ? obj.more : null,
    confirm: typeof obj.confirm === "string" ? obj.confirm : "OK",
    cancel: typeof obj.cancel === "string" ? obj.cancel : "Cancel",
  };
}

/** The stateless labels, straight from Rust (one implementation, one oracle). */
export function createRustBookmarkFormat(module: BookmarksModule = Bookmarks): BookmarkFormat {
  return {
    msTimeTxt: (timeMs, lengthMs, strip, digits) =>
      module.msTimeTxt(timeMs, lengthMs, strip, digits),
    timestampTxt: (timeMs, lengthMs, isPrecise) =>
      module.timestampTxt(timeMs, lengthMs, isPrecise),
    timedTitle: (name, startMs, lengthMs) => module.timedTitle(name, startMs, lengthMs),
    defaultBookmarkName: (index) => module.defaultBookmarkName(index),
  };
}

/** The production port: the real Rust module. */
export function createRustBookmarkPort(
  module: BookmarksModule = Bookmarks,
): BookmarkStorePort {
  const cellsJson = (cells: CellFileState[]): string => JSON.stringify(cells);
  const openCellsJson = (cells: string[]): string => JSON.stringify(cells);
  const toJson = (bookmarks: Bookmark[]): string => JSON.stringify(bookmarks.map(bookmarkToJson));
  const entryToJson = (entry: PlaylistBookmarkEntry): Record<string, unknown> => ({
    uri: entry.uri,
    cell: entry.cell,
    bookmarks: entry.bookmarks.map(bookmarkToJson),
  });

  return {
    create: (dataDir) => module.create(dataDir),
    count: () => module.count(),
    destroy: (handle) => module.destroy(handle),

    snapshot(handle) {
      const answer = parse(module.snapshot(handle), "snapshot");
      const library = Array.isArray(answer.library)
        ? answer.library.map((file) => {
            const obj = (file ?? {}) as Record<string, unknown>;
            return {
              uri: typeof obj.uri === "string" ? obj.uri : "",
              fileName: typeof obj.fileName === "string" ? obj.fileName : "",
              fileKey: typeof obj.fileKey === "string" ? obj.fileKey : "",
              bookmarks: bookmarksFrom(obj.bookmarks),
            };
          })
        : [];
      const entries = Array.isArray(answer.entries)
        ? answer.entries.map((entry) => entryFrom((entry ?? {}) as Record<string, unknown>))
        : [];

      return {
        isShared: answer.isShared === true,
        warning: typeof answer.warning === "string" ? answer.warning : null,
        library,
        entries,
      } satisfies BookmarkSnapshot;
    },

    bookmarksFor(handle, uri, cell) {
      return bookmarksFrom(parse(module.bookmarksFor(handle, uri, cell), "bookmarksFor").bookmarks);
    },

    libraryFor(handle, uri) {
      return bookmarksFrom(parse(module.libraryFor(handle, uri), "libraryFor").bookmarks);
    },

    add(handle, uri, cell, positionMs, lengthMs, name, color) {
      const answer = parse(
        module.add(handle, uri, cell, positionMs, lengthMs, name, color),
        "add",
      );
      return {
        added: answer.added === true,
        reason: typeof answer.reason === "string" ? answer.reason : null,
        bookmarks: bookmarksFrom(answer.bookmarks),
      } satisfies AddBookmarkResult;
    },

    restore(handle, uri, cell, bookmark) {
      return bookmarksFrom(
        parse(
          module.restore(handle, uri, cell, JSON.stringify(bookmarkToJson(bookmark))),
          "restore",
        ).bookmarks,
      );
    },

    rename(handle, uri, cell, timeMs, name) {
      const answer = parse(module.rename(handle, uri, cell, timeMs, name), "rename");
      return { changed: answer.changed === true, bookmarks: bookmarksFrom(answer.bookmarks) };
    },

    setColor(handle, uri, cell, timeMs, color) {
      const answer = parse(module.setColor(handle, uri, cell, timeMs, color), "setColor");
      return { changed: answer.changed === true, bookmarks: bookmarksFrom(answer.bookmarks) };
    },

    remove(handle, uri, cell, timeMs) {
      return bookmarksFrom(
        parse(module.remove(handle, uri, cell, timeMs), "remove").bookmarks,
      );
    },

    clearFile(handle, uri, cell) {
      return bookmarksFrom(parse(module.clearFile(handle, uri, cell), "clearFile").bookmarks);
    },

    setBookmarks(handle, uri, cell, bookmarks) {
      return bookmarksFrom(
        parse(module.setBookmarks(handle, uri, cell, toJson(bookmarks)), "setBookmarks")
          .bookmarks,
      );
    },

    loadPlaylist(handle, entries, openCells) {
      parse(
        module.loadPlaylist(handle, JSON.stringify(entries.map(entryToJson)), openCellsJson(openCells)),
        "loadPlaylist",
      );
    },

    attachCells(handle, cells) {
      parse(module.attachCells(handle, cellsJson(cells)), "attachCells");
    },

    playlistEntries(handle, openCells) {
      const answer = parse(module.playlistEntries(handle, openCellsJson(openCells)), "playlistEntries");
      return Array.isArray(answer.entries)
        ? answer.entries.map((entry) => {
            const obj = (entry ?? {}) as Record<string, unknown>;
            return {
              uri: typeof obj.uri === "string" ? obj.uri : "",
              cell: typeof obj.cell === "string" ? obj.cell : null,
              bookmarks: bookmarksFrom(obj.bookmarks),
            };
          })
        : [];
    },

    entries(handle) {
      const answer = parse(module.entries(handle), "entries");
      return Array.isArray(answer.entries)
        ? answer.entries.map((entry) => entryFrom((entry ?? {}) as Record<string, unknown>))
        : [];
    },

    forgetCellsGone(handle, openCells) {
      return (
        parse(module.forgetCellsGone(handle, openCellsJson(openCells)), "forgetCellsGone")
          .changed === true
      );
    },

    sharePrompt(handle, isShared, cells) {
      const answer = parse(module.sharePrompt(handle, isShared, cellsJson(cells)), "sharePrompt");
      if (answer.needed !== true) return null;
      const prompt = sharePromptFrom((answer.prompt ?? {}) as Record<string, unknown>);
      // The kind is the envelope's (the Rust query answers it beside the
      // question it builds), so a caller can branch without reading the text.
      return { ...prompt, kind: answer.kind === "merge" ? "merge" : "stopSharing" };
    },

    setShared(handle, isShared, cells) {
      return (
        parse(module.setShared(handle, isShared, cellsJson(cells)), "setShared").changed === true
      );
    },

    readChapters(sessionId) {
      const answer = parse(module.readChapters(sessionId), "readChapters");
      return {
        chapters: chaptersFrom(answer.chapters),
        index: typeof answer.index === "number" ? answer.index : null,
        mpvIndex: typeof answer.mpvIndex === "number" ? answer.mpvIndex : null,
        durationMs: typeof answer.durationMs === "number" ? answer.durationMs : 0,
      } satisfies ChapterRead;
    },

    stepBookmarkIndex(bookmarks, timeMs, startMs, endMs, direction) {
      const answer = parse(
        module.stepBookmarkIndex(toJson(bookmarks), timeMs, startMs, endMs, direction),
        "stepBookmarkIndex",
      );
      return typeof answer.index === "number" ? answer.index : null;
    },

    chapterStop(chapters, timeMs, startMs, endMs, direction) {
      const answer = parse(
        module.chapterStop(chaptersToJson(chapters), timeMs, startMs, endMs, direction),
        "chapterStop",
      );
      return typeof answer.stop_ms === "number" ? answer.stop_ms : null;
    },

    spanAt(chapters, timeMs, lengthMs) {
      const answer = parse(
        module.spanAt(chaptersToJson(chapters), timeMs, lengthMs),
        "spanAt",
      );
      return {
        startMs: typeof answer.start_ms === "number" ? answer.start_ms : 0,
        endMs: typeof answer.end_ms === "number" ? answer.end_ms : lengthMs,
      };
    },

    chapterIndex(chapters, timeMs) {
      const answer = parse(module.chapterIndex(chaptersToJson(chapters), timeMs), "chapterIndex");
      return typeof answer.index === "number" ? answer.index : null;
    },
  };
}

/** The `ShareKind` a prompt names, for a caller that only wants the shape. */
export function shareKindOf(prompt: SharePrompt): ShareKind {
  return prompt.kind;
}
