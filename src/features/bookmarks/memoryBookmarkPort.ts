// An in-memory `BookmarkStorePort` for the controller's tests (P2.5, issue
// #20).
//
// It keeps the registry's state in memory, so a test can hand the controller
// exactly the bookmarks and cells it wants and read back what the controller
// asked for — while the **rules** (next/previous inside the loop, the chapter
// stops, the spans, the chapter a time is in) come from the real Rust module,
// so a test never re-implements an oracle rule by hand.
//
// Test support only: the app imports `bookmarkBridge.ts`, never this.

import { Bookmarks } from "player-core";

import type {
  AddBookmarkResult,
  Bookmark,
  BookmarkEntry,
  BookmarkSnapshot,
  BookmarkStorePort,
  CellFileState,
  Chapter,
  ChapterRead,
  PlaylistBookmarkEntry,
  SharePrompt,
} from "./types";

/** What the memory port answered and what it was asked. */
export interface MemoryBookmarkPort {
  port: BookmarkStorePort;
  /** Every call, as `name(args)`. */
  calls: string[];
  /** The entries a `.gpls` save would write. */
  entriesOf(handle: string): PlaylistBookmarkEntry[];
  /** Whether a handle is still open. */
  isOpen(handle: string): boolean;
  /** The files' bookmarks the "global library" holds. */
  library(): Record<string, Bookmark[]>;
}

interface MemoryHandle {
  entries: PlaylistBookmarkEntry[];
  isShared: boolean;
}

const SAME_MS = 500;

function toJson(bookmark: Bookmark): string {
  return JSON.stringify({ time_ms: bookmark.timeMs, name: bookmark.name, color: bookmark.color });
}

function sortTimes(bookmarks: Bookmark[]): Bookmark[] {
  const byTime = new Map<number, Bookmark>();
  for (const bookmark of bookmarks) {
    if (!byTime.has(bookmark.timeMs)) byTime.set(bookmark.timeMs, bookmark);
  }
  return [...byTime.values()].sort((left, right) => left.timeMs - right.timeMs);
}

function sameUri(left: string, right: string): boolean {
  return left === right;
}

/** Create the port; `chapters` is what `readChapters` answers. */
export function createMemoryBookmarkPort(options: {
  chapters?: Chapter[];
  durationMs?: number;
} = {}): MemoryBookmarkPort {
  const handles = new Map<string, MemoryHandle>();
  const libraryByFile = new Map<string, Bookmark[]>();
  const calls: string[] = [];
  let nextHandle = 1;

  const record = (name: string, args: unknown[]): void => {
    calls.push(`${name}(${args.map((arg) => JSON.stringify(arg)).join(", ")})`);
  };

  const handleOf = (handle: string): MemoryHandle => {
    const found = handles.get(handle);
    if (found === undefined) throw new Error(`no bookmarks handle ${handle}`);
    return found;
  };

  const scopeOf = (state: MemoryHandle, cell: string | null): string | null =>
    state.isShared ? null : cell;

  const scope = (state: MemoryHandle, cell: string | null): string | null =>
    scopeOf(state, cell);

  const entryFor = (
    state: MemoryHandle,
    uri: string,
    cell: string | null,
  ): PlaylistBookmarkEntry | undefined =>
    state.entries.find(
      (entry) => sameUri(entry.uri, uri) && entry.cell === scope(state, cell),
    );

  const put = (
    state: MemoryHandle,
    uri: string,
    cell: string | null,
    bookmarks: Bookmark[],
  ): void => {
    const at = state.entries.findIndex((entry) => sameUri(entry.uri, uri) && entry.cell === cell);
    const sorted = sortTimes(bookmarks);

    if (sorted.length === 0) {
      if (at >= 0) state.entries.splice(at, 1);
      return;
    }

    if (at >= 0) {
      state.entries[at] = { uri: state.entries[at].uri, cell, bookmarks: sorted };
      return;
    }

    state.entries.push({ uri, cell, bookmarks: sorted });
  };

  const mergedLists = (lists: Bookmark[][]): Bookmark[] => {
    // The Rust rule, through the stateless module (`merged`).
    const answer = JSON.parse(
      Bookmarks.merged(JSON.stringify(lists.map((list) => list.map((bookmark) => JSON.parse(toJson(bookmark)))))),
    ) as { bookmarks: { time_ms: number; name: string | null; color: string | null }[] };

    return answer.bookmarks.map((bookmark) => ({
      timeMs: bookmark.time_ms,
      name: bookmark.name,
      color: bookmark.color,
    }));
  };

  const remember = (uri: string, bookmarks: Bookmark[]): void => {
    const known = libraryByFile.get(uri) ?? [];
    libraryByFile.set(uri, mergedLists([known, bookmarks]));
  };

  const entriesOfScope = (
    state: MemoryHandle,
    entries: PlaylistBookmarkEntry[],
  ): PlaylistBookmarkEntry[] => entries;

  const port: BookmarkStorePort = {
    create(dataDir) {
      record("create", [dataDir]);
      const handle = `mem-${nextHandle}`;
      nextHandle += 1;
      handles.set(handle, { entries: [], isShared: true });
      return handle;
    },

    destroy(handle) {
      record("destroy", [handle]);
      return handles.delete(handle);
    },

    count() {
      return handles.size;
    },

    snapshot(handle) {
      const state = handleOf(handle);
      const entries: BookmarkEntry[] = state.entries.map((entry) => ({
        uri: entry.uri,
        cell: entry.cell,
        fileKey: entry.uri,
        fileName: entry.uri.split("/").filter((part) => part !== "").pop() ?? entry.uri,
        bookmarks: entry.bookmarks,
      }));

      return {
        isShared: state.isShared,
        warning: null,
        library: [...libraryByFile.entries()].map(([uri, bookmarks]) => ({
          uri,
          fileName: uri.split("/").pop() ?? uri,
          fileKey: uri,
          bookmarks,
        })),
        entries,
      } satisfies BookmarkSnapshot;
    },

    bookmarksFor(handle, uri, cell) {
      record("bookmarksFor", [handle, uri, cell]);
      return entryFor(handleOf(handle), uri, cell)?.bookmarks ?? [];
    },

    libraryFor(handle, uri) {
      record("libraryFor", [handle, uri]);
      handleOf(handle);
      return libraryByFile.get(uri) ?? [];
    },

    add(handle, uri, cell, positionMs, lengthMs, name, color): AddBookmarkResult {
      record("add", [handle, uri, cell, positionMs, lengthMs, name, color]);
      const state = handleOf(handle);
      const scopeCell = scope(state, cell);
      const existing = entryFor(state, uri, cell)?.bookmarks ?? [];

      const timeMs = Math.max(0, Math.min(positionMs, Math.max(lengthMs - 1, 0)));
      if (existing.some((bookmark) => Math.abs(bookmark.timeMs - timeMs) < SAME_MS)) {
        return { added: false, reason: "already-bookmarked", bookmarks: existing };
      }

      const bookmark: Bookmark = { timeMs, name, color };
      put(state, uri, scopeCell, [...existing, bookmark]);
      remember(uri, [bookmark]);

      return {
        added: true,
        reason: null,
        bookmarks: entryFor(state, uri, cell)?.bookmarks ?? [],
      };
    },

    restore(handle, uri, cell, bookmark) {
      record("restore", [handle, uri, cell, bookmark]);
      const state = handleOf(handle);
      const existing = entryFor(state, uri, cell)?.bookmarks ?? [];
      put(state, uri, scope(state, cell), [...existing, bookmark]);
      remember(uri, [bookmark]);
      return entryFor(state, uri, cell)?.bookmarks ?? [];
    },

    rename(handle, uri, cell, timeMs, name) {
      record("rename", [handle, uri, cell, timeMs, name]);
      const state = handleOf(handle);
      const existing = entryFor(state, uri, cell)?.bookmarks ?? [];
      const next = existing.map((bookmark) =>
        bookmark.timeMs === timeMs ? { ...bookmark, name } : bookmark,
      );

      if (JSON.stringify(next) === JSON.stringify(existing)) {
        return { changed: false, bookmarks: existing };
      }

      put(state, uri, scope(state, cell), next);
      remember(uri, next.filter((bookmark) => bookmark.timeMs === timeMs));
      return { changed: true, bookmarks: entryFor(state, uri, cell)?.bookmarks ?? [] };
    },

    setColor(handle, uri, cell, timeMs, color) {
      record("setColor", [handle, uri, cell, timeMs, color]);
      const state = handleOf(handle);
      const existing = entryFor(state, uri, cell)?.bookmarks ?? [];
      const next = existing.map((bookmark) =>
        bookmark.timeMs === timeMs ? { ...bookmark, color } : bookmark,
      );
      put(state, uri, scope(state, cell), next);
      return { changed: true, bookmarks: next };
    },

    remove(handle, uri, cell, timeMs) {
      record("remove", [handle, uri, cell, timeMs]);
      const state = handleOf(handle);
      const existing = entryFor(state, uri, cell)?.bookmarks ?? [];
      const next = existing.filter((bookmark) => bookmark.timeMs !== timeMs);
      put(state, uri, scope(state, cell), next);

      const known = libraryByFile.get(uri) ?? [];
      libraryByFile.set(uri, known.filter((bookmark) => bookmark.timeMs !== timeMs));

      return entryFor(state, uri, cell)?.bookmarks ?? [];
    },

    clearFile(handle, uri, cell) {
      record("clearFile", [handle, uri, cell]);
      const state = handleOf(handle);
      put(state, uri, scope(state, cell), []);
      libraryByFile.set(uri, []);
      return [];
    },

    setBookmarks(handle, uri, cell, bookmarks) {
      record("setBookmarks", [handle, uri, cell, bookmarks]);
      const state = handleOf(handle);
      put(state, uri, scope(state, cell), bookmarks);
      remember(uri, bookmarks);
      return entryFor(state, uri, cell)?.bookmarks ?? [];
    },

    loadPlaylist(handle, entries, openCells) {
      record("loadPlaylist", [handle, entries, openCells]);
      const state = handleOf(handle);
      state.entries = entriesOfScope(
        state,
        entries.map((entry) => ({
          uri: entry.uri,
          cell:
            entry.cell !== null && !openCells.includes(entry.cell) ? null : entry.cell,
          bookmarks: sortTimes(entry.bookmarks),
        })),
      ).filter((entry) => entry.bookmarks.length > 0);
    },

    attachCells(handle, cells) {
      record("attachCells", [handle, cells]);
      const state = handleOf(handle);
      for (const cell of cells) {
        const library = libraryByFile.get(cell.uri) ?? [];
        if (library.length === 0) continue;
        if ((entryFor(state, cell.uri, cell.cell)?.bookmarks ?? []).length > 0) continue;
        put(state, cell.uri, scope(state, cell.cell), library);
      }
    },

    playlistEntries(handle, openCells) {
      record("playlistEntries", [handle, openCells]);
      const state = handleOf(handle);
      return state.entries
        .filter((entry) => entry.cell === null || openCells.includes(entry.cell))
        .map((entry) => ({ ...entry, bookmarks: [...entry.bookmarks] }));
    },

    entries(handle) {
      record("entries", [handle]);
      return port.snapshot(handle).entries;
    },

    forgetCellsGone(handle, openCells) {
      record("forgetCellsGone", [handle, openCells]);
      const state = handleOf(handle);
      const before = state.entries.length;
      state.entries = state.entries.filter(
        (entry) => entry.cell === null || openCells.includes(entry.cell),
      );
      return state.entries.length !== before;
    },

    sharePrompt(handle, isShared, cells) {
      record("sharePrompt", [handle, isShared, cells]);
      const state = handleOf(handle);
      if (isShared === state.isShared || state.entries.length === 0) return null;

      if (!isShared) {
        return {
          kind: "stopSharing",
          title: "Bookmarks",
          text: "Stop sharing bookmarks between cells?",
          info: "Each cell gets its own copy of its file's bookmarks.",
          files: [],
          more: null,
          confirm: "Stop Sharing",
          cancel: "Cancel",
        } satisfies SharePrompt;
      }

      const disagreeing: { name: string; cells: string }[] = [];
      for (const uri of new Set(state.entries.map((entry) => entry.uri))) {
        const lists = state.entries.filter((entry) => entry.uri === uri);
        const distinct = new Set(lists.map((entry) => JSON.stringify(entry.bookmarks)));
        if (distinct.size > 1) {
          disagreeing.push({
            name: uri.split("/").pop() ?? uri,
            cells: `${lists.length} cells`,
          });
        }
      }

      if (disagreeing.length === 0) return null;

      return {
        kind: "merge",
        title: "Bookmarks",
        text: "Merge the bookmarks of each file?",
        info: "Where two are at the same place, the name from the first cell is kept.",
        files: disagreeing.slice(0, 8),
        more: disagreeing.length > 8 ? disagreeing.length - 8 : null,
        confirm: "Merge",
        cancel: "Keep Separate",
      } satisfies SharePrompt;
    },

    setShared(handle, isShared, cells) {
      record("setShared", [handle, isShared, cells]);
      const state = handleOf(handle);
      if (isShared === state.isShared) return false;

      if (!isShared) {
        // `_split`: every cell playing a file gets the shared list.
        const shared = state.entries.filter((entry) => entry.cell === null);
        for (const entry of shared) {
          state.entries = state.entries.filter((known) => known !== entry);
          const playing = cells.filter((cell) => cell.uri === entry.uri);
          for (const cell of playing) {
            state.entries.push({ uri: entry.uri, cell: cell.cell, bookmarks: entry.bookmarks });
          }
        }
      } else {
        // `_share`: one list per file, merged in grid order.
        const byFile = new Map<string, PlaylistBookmarkEntry[]>();
        for (const entry of state.entries) {
          byFile.set(entry.uri, [...(byFile.get(entry.uri) ?? []), entry]);
        }
        state.entries = [];
        for (const [uri, entries] of byFile) {
          entries.sort(
            (left, right) =>
              cells.findIndex((cell) => cell.cell === left.cell) -
              cells.findIndex((cell) => cell.cell === right.cell),
          );
          state.entries.push({
            uri,
            cell: null,
            bookmarks: mergedLists(entries.map((entry) => entry.bookmarks)),
          });
        }
      }

      state.isShared = isShared;
      return true;
    },

    readChapters(sessionId) {
      record("readChapters", [sessionId]);
      const chapters = options.chapters ?? [];
      return {
        chapters,
        index: null,
        mpvIndex: 0,
        durationMs: options.durationMs ?? 100_000,
      } satisfies ChapterRead;
    },

    stepBookmarkIndex(bookmarks, timeMs, startMs, endMs, direction) {
      const answer = JSON.parse(
        Bookmarks.stepBookmarkIndex(
          JSON.stringify(bookmarks.map((bookmark) => JSON.parse(toJson(bookmark)))),
          timeMs,
          startMs,
          endMs,
          direction,
        ),
      ) as { index: number | null };
      return answer.index;
    },

    chapterStop(chapters, timeMs, startMs, endMs, direction) {
      const answer = JSON.parse(
        Bookmarks.chapterStop(
          JSON.stringify(chapters.map((chapter) => ({ start_ms: chapter.startMs, name: chapter.name }))),
          timeMs,
          startMs,
          endMs,
          direction,
        ),
      ) as { stop_ms: number | null };
      return answer.stop_ms;
    },

    spanAt(chapters, timeMs, lengthMs) {
      const answer = JSON.parse(
        Bookmarks.spanAt(
          JSON.stringify(chapters.map((chapter) => ({ start_ms: chapter.startMs, name: chapter.name }))),
          timeMs,
          lengthMs,
        ),
      ) as { start_ms: number; end_ms: number };
      return { startMs: answer.start_ms, endMs: answer.end_ms };
    },

    chapterIndex(chapters, timeMs) {
      const answer = JSON.parse(
        Bookmarks.chapterIndex(
          JSON.stringify(chapters.map((chapter) => ({ start_ms: chapter.startMs, name: chapter.name }))),
          timeMs,
        ),
      ) as { index: number | null };
      return answer.index;
    },
  };

  return {
    port,
    calls,
    entriesOf: (handle) => handleOf(handle).entries.map((entry) => ({ ...entry })),
    isOpen: (handle) => handles.has(handle),
    library: () => Object.fromEntries(libraryByFile.entries()),
  };
}
