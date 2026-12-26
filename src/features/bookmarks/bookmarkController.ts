// The bookmark, chapter and seek-mark controller (P2.5, issue #20).
//
// One owner of the feature's state, with everything it touches injected: the
// Rust port, the open cells, each cell's playback snapshot, the exact-seek
// port, the playlist's settings and the confirmation dialog. A test drives it
// with a memory port or the real one on a temporary data directory, and no test
// opens a window, a panel or a native alert.
//
// The rules it keeps, and where they come from:
//
// - **Add marks where the video is**, clamped to the file's last moment
//   (upstream `bookmarker.add` + `time_to_add`), and refuses a place already
//   marked within 500 ms — the answer the menu shows as "Already bookmarked".
// - **A bookmark's identity is its time**, so a rename, a delete and an undo
//   all name a `(file, cell, timeMs)` and never a label: two bookmarks may be
//   called the same thing.
// - **Every jump is an exact seek** (`exact: true`, upstream `SeekAim.MARK`):
//   bookmark and chapter jumps are places the viewer named, and landing on the
//   nearest key frame is the wrong place (SPEC §7.5).
// - **Next/Previous respect the loop**, through the Rust rules
//   (`next_bookmark_index` / `next_stop` take the loop's stretch), so a jump
//   never leaves what is being played.
// - **Changing how bookmarks are kept is asked first** and only then applied,
//   with the question coming from the registry (`sharePrompt`), so the dialog is
//   a view of registry state and the change is one step.
// - **Deleting offers Undo**, which puts the exact bookmark back (time, name and
//   colour), in the store as well as on screen.

import { signal, type Accessor } from "nsh";

import type {
  Bookmark,
  BookmarkEntry,
  BookmarkFormat,
  BookmarkRow,
  BookmarkSettings,
  BookmarkStorePort,
  CellFileState,
  CellPlayback,
  Chapter,
  OpenFileAndSeek,
  PlaylistBookmarkEntry,
  SharePrompt,
  ShareKind,
} from "./types";

/** What the controller needs from the shell. */
export interface BookmarkControllerDeps {
  /** The Rust module, or a test's stand-in. */
  port: BookmarkStorePort;
  /** The time labels (the one Rust implementation in production). */
  format: BookmarkFormat;
  /** The data directory the library lives in (`<dataDir>/bookmarks.json`). */
  dataDir: string;
  /** The open cells, files and ids, first to last in the grid. */
  cells: () => CellFileState[];
  /** One cell's playback snapshot, `null` when it has no file. */
  playback: (cellId: string) => CellPlayback | null;
  /** Exact seeks for bookmark and chapter jumps. */
  seek: { seekAbsolute(cellId: string, positionMs: number, exact: boolean): void };
  /** Open a file no cell plays and seek it once it is loaded. */
  openFileAndSeek?: OpenFileAndSeek;
  /** The playlist's bookmark settings (injected: no real key is written). */
  settings: BookmarkSettings;
  /** Persist `playlist/bookmarks_shared` in the playlist document, never the
   * global settings (where the key is not in the schema). */
  persistShared?: (isShared: boolean) => void;
  /** Ask the viewer the registry's question; absent means "go ahead". */
  confirmShare?: (prompt: SharePrompt) => boolean;
  /** Set the loop to a chapter's stretch (P2.1's controller in production). */
  onSetLoopRange?: (startMs: number, endMs: number | null) => void;
  /** The active cell, for the menu actions with no cell given. */
  activeCell?: () => string | null;
  /** A playlist's bookmarks, when one was opened before the controller. */
  initialEntries?: PlaylistBookmarkEntry[];
  /** Every open cell's session id, for the chapters read. */
  sessionFor?: (cellId: string) => string | null;
  /** What `Next Chapter` does at the last chapter (upstream
   * `loop_end_action`); absent means nothing. */
  onChaptersEnd?: (cellId: string) => void;
  /** A notice for the transport ("Already bookmarked", "Bookmark added"). */
  notify?: (message: string) => void;
}

/** The manager's and the menus' view of the feature. */
export interface BookmarkViewState {
  /** Whether every cell playing a file shares its bookmarks. */
  isShared: boolean;
  /** Every bookmark the playlist holds, by file then time. */
  rows: BookmarkRow[];
  /** What the library said when it was opened (a corrupt file). */
  warning: string | null;
  /** The last thing the controller did, for a non-blocking notice. */
  lastAction: BookmarkActionNotice | null;
  /** A deleted bookmark Undo would put back. */
  undo: UndoEntry | null;
  /** Every open cell's chapters, by cell id. */
  chapters: Record<string, Chapter[]>;
  /** Which chapter each cell is in, by cell id. */
  currentChapter: Record<string, number | null>;
}

/** What the last action was, for the notice line. */
export interface BookmarkActionNotice {
  kind: "added" | "already" | "renamed" | "removed" | "undone" | "cleared" | "impossible";
  message: string;
}

/** A deleted bookmark, with everything Undo needs. */
export interface UndoEntry {
  uri: string;
  cell: string | null;
  bookmark: Bookmark;
}

/** The controller's public surface. */
export interface BookmarkController {
  /** The feature's one state signal. */
  state: Accessor<BookmarkViewState>;
  /** The open library handle, once attached. */
  handle(): string | null;
  /** Open the library and attach the open cells (idempotent). */
  attach(): void;
  /** Close the library handle. */
  dispose(): void;
  /** Re-read the registry and the chapters into the state. */
  refresh(): void;
  /** Every row for one file and scope. */
  rowsFor(uri: string, cell: string | null): BookmarkRow[];
  /** `bookmarker.add` at the cell's position, unnamed. */
  addBookmark(cellId?: string): void;
  /** The same, with a name the viewer typed (the dialog's Add path). */
  addBookmarkNamed(cellId: string, name: string | null): void;
  /** Rename the bookmark at a row's time; an empty name takes its name away. */
  renameBookmark(row: BookmarkRow, name: string | null): void;
  /** Colour a bookmark; `null` gives it back the bookmarks' own colour. */
  setBookmarkColor(row: BookmarkRow, color: string | null): void;
  /** Delete the bookmark a row names, offering Undo. */
  deleteBookmark(row: BookmarkRow): void;
  /** Put the last deleted bookmark back, exactly. */
  undoDelete(): void;
  /** Remove every bookmark of a file, in a cell's scope. */
  clearFile(uri: string, cell: string | null): void;
  /** Go to a bookmark: the cell playing the file, or a new one. */
  goTo(row: BookmarkRow): void;
  /** `bookmarker.next`: the next bookmark inside the loop. */
  nextBookmark(cellId?: string): void;
  /** `bookmarker.previous`: the previous bookmark inside the loop. */
  previousBookmark(cellId?: string): void;
  /** Read a session's chapters into the state (file load, poll tick). */
  refreshChapters(cellId: string, sessionId: string): void;
  /** The chapter a cell is in, `null` before the first. */
  currentChapter(cellId: string): number | null;
  /** `chapters.seek`: jump exactly to a chapter's start. */
  seekChapter(cellId: string, index: number): void;
  /** `chapters.next`; at the last chapter, `onChaptersEnd`. */
  nextChapter(cellId: string): void;
  /** `chapters.previous`. */
  previousChapter(cellId: string): void;
  /** `chapters.loop`: loop the chapter the video is in. */
  loopChapter(cellId: string): void;
  /** What asking for `isShared` would ask, or `null` where nothing would. */
  sharePrompt(isShared: boolean): SharePrompt | null;
  /** Change how bookmarks are kept, asking first where there is a question. */
  requestShare(isShared: boolean): boolean;
  /** The playlist entries to save (the cells still open). */
  playlistEntries(openCells?: string[]): PlaylistBookmarkEntry[];
  /** Drop the entries of cells gone, answering whether any went. */
  forgetCellsGone(openCells?: string[]): boolean;
  /** Forget a deleted bookmark without undoing it (a second delete, a close). */
  clearUndo(): void;
}

/** The initial state: nothing read yet. */
export const EMPTY_BOOKMARK_STATE: BookmarkViewState = {
  isShared: true,
  rows: [],
  warning: null,
  lastAction: null,
  undo: null,
  chapters: {},
  currentChapter: {},
};

/**
 * One cell's effective scope: `null` where the playlist shares a file's
 * bookmarks between its cells, the cell's id where each keeps its own.
 */
export function scopeCell(cell: string, isShared: boolean): string | null {
  return isShared ? null : cell;
}

/** Every row of one file and scope, named and sorted, from the registry's
 * entries. */
function rowsOf(
  entries: BookmarkEntry[],
  format: BookmarkFormat,
): BookmarkRow[] {
  const rows: BookmarkRow[] = [];
  const seenByFile = new Map<string, number>();

  for (const entry of entries) {
    const sorted = [...entry.bookmarks].sort((left, right) => left.timeMs - right.timeMs);

    for (const bookmark of sorted) {
      const index = seenByFile.get(entry.fileKey) ?? 0;
      seenByFile.set(entry.fileKey, index + 1);

      rows.push({
        id: `${entry.fileKey}:${bookmark.timeMs}`,
        uri: entry.uri,
        fileKey: entry.fileKey,
        fileName: entry.fileName,
        cell: entry.cell,
        timeMs: bookmark.timeMs,
        name: bookmark.name,
        // Upstream: `name or default_bookmark_name(index)`, the index being
        // the bookmark's place among its file's.
        label: bookmark.name ?? format.defaultBookmarkName(index),
        color: bookmark.color,
      });
    }
  }

  rows.sort((left, right) => {
    if (left.fileKey !== right.fileKey) return left.fileKey < right.fileKey ? -1 : 1;
    return left.timeMs - right.timeMs;
  });

  return rows;
}

/** The row a `(file, cell, time)` names, if it is there. */
function rowAt(rows: BookmarkRow[], uri: string, cell: string | null, timeMs: number): BookmarkRow | undefined {
  return rows.find(
    (row) => row.uri === uri && row.cell === cell && row.timeMs === timeMs,
  );
}

/** Create the controller. */
export function createBookmarkController(deps: BookmarkControllerDeps): BookmarkController {
  const state = signal<BookmarkViewState>({ ...EMPTY_BOOKMARK_STATE });
  let handle: string | null = null;
  let lastDeleted: UndoEntry | null = null;

  const activeCell = (): string | null => deps.activeCell?.() ?? null;

  const cellOf = (cellId?: string | null): string | null => {
    const id =
      cellId === undefined || cellId === null || cellId === "" ? activeCell() : cellId;
    if (id === null) return null;
    return deps.cells().some((cell) => cell.cell === id) ? id : null;
  };

  const cellFile = (cellId: string | null): CellFileState | null =>
    deps.cells().find((cell) => cell.cell === cellId) ?? null;

  const isShared = (): boolean => state().isShared;

  const notice = (kind: BookmarkActionNotice["kind"], message: string): void => {
    state.set({ ...state(), lastAction: { kind, message } });
    deps.notify?.(message);
  };

  /** Re-read everything the state shows. */
  const refresh = (): void => {
    if (handle === null) return;

    const snapshot = deps.port.snapshot(handle);
    const rows = rowsOf(deps.port.entries(handle), deps.format);

    state.set({
      ...state(),
      isShared: snapshot.isShared,
      rows,
      warning: snapshot.warning,
      undo: lastDeleted,
    });
  };

  /** The rows of one file and scope, read fresh (the delete's own list). */
  const rowsFor = (uri: string, cell: string | null): BookmarkRow[] => {
    if (handle === null) return [];
    return rowsOf(deps.port.entries(handle), deps.format).filter(
      (row) => row.uri === uri && row.cell === cell,
    );
  };

  const seekExact = (cellId: string, timeMs: number): void => {
    deps.seek.seekAbsolute(cellId, timeMs, true);
  };

  const bookmarksFor = (uri: string, cell: string | null): Bookmark[] =>
    handle === null ? [] : deps.port.bookmarksFor(handle, uri, cell);

  const playbackOf = (cellId: string): CellPlayback | null => deps.playback(cellId);

  const jumpToBookmarkIndex = (cellId: string, index: number | null): void => {
    if (index === null) return;

    const cell = cellFile(cellId);
    if (cell === null) return;

    const bookmarks = bookmarksFor(cell.uri, scopeCell(cell.cell, isShared()));
    const bookmark = bookmarks[index];
    if (bookmark === undefined) return;

    seekExact(cellId, bookmark.timeMs);
  };

  const step = (cellId: string | null, direction: 1 | -1): void => {
    const id = cellOf(cellId);
    if (id === null || handle === null) return;

    const cell = cellFile(id);
    const playback = playbackOf(id);
    if (cell === null || playback === null) return;

    const bookmarks = bookmarksFor(cell.uri, scopeCell(cell.cell, isShared()));
    const index = deps.port.stepBookmarkIndex(
      bookmarks,
      playback.positionMs,
      playback.loopStartMs,
      playback.loopEndMs,
      direction,
    );

    if (index === null) {
      notice(
        "impossible",
        direction > 0 ? "No next bookmark" : "No previous bookmark",
      );
      return;
    }

    jumpToBookmarkIndex(id, index);
  };

  const controller: BookmarkController = {
    state,

    handle: () => handle,

    attach() {
      if (handle !== null) return;

      handle = deps.port.create(deps.dataDir);

      const open = deps.cells();
      if (deps.initialEntries !== undefined && deps.initialEntries.length > 0) {
        deps.port.loadPlaylist(handle, deps.initialEntries, open.map((cell) => cell.cell));
      }

      // The playlist says whether its cells share a file's bookmarks
      // (`playlist/bookmarks_shared`); the registry starts shared, so an
      // unshared playlist is told so before any cell claims a file.
      if (deps.settings.bookmarksShared !== deps.port.snapshot(handle).isShared) {
        deps.port.setShared(handle, deps.settings.bookmarksShared, open);
      }

      // A file the playlist knows nothing about takes the bookmarks the
      // viewer left on it outside the playlist (`<dataDir>/bookmarks.json`).
      deps.port.attachCells(handle, open);

      state.set({ ...state(), isShared: deps.settings.bookmarksShared });
      refresh();
    },

    dispose() {
      if (handle === null) return;
      deps.port.destroy(handle);
      handle = null;
      lastDeleted = null;
      state.set({ ...EMPTY_BOOKMARK_STATE });
    },

    refresh,

    rowsFor,

    addBookmark(cellId) {
      controller.addBookmarkNamed(cellOf(cellId) ?? "", null);
    },

    addBookmarkNamed(cellId, name) {
      const id = cellOf(cellId);
      if (id === null || handle === null) {
        notice("impossible", "No video to bookmark");
        return;
      }

      const cell = cellFile(id);
      const playback = playbackOf(id);
      if (cell === null || playback === null) {
        notice("impossible", "No video to bookmark");
        return;
      }

      const result = deps.port.add(
        handle,
        cell.uri,
        scopeCell(cell.cell, isShared()),
        playback.positionMs,
        playback.durationMs,
        name,
        null,
      );

      refresh();

      if (!result.added) {
        notice("already", "Already bookmarked");
        return;
      }

      notice("added", "Bookmark added");
    },

    renameBookmark(row, name) {
      if (handle === null) return;

      // Upstream's `name.strip() or None`: a name of spaces is no name.
      const trimmed = name === null ? null : name.trim();
      const result = deps.port.rename(
        handle,
        row.uri,
        row.cell,
        row.timeMs,
        trimmed === "" ? null : trimmed,
      );
      refresh();
      if (result.changed) notice("renamed", "Bookmark renamed");
    },

    setBookmarkColor(row, color) {
      if (handle === null) return;
      deps.port.setColor(handle, row.uri, row.cell, row.timeMs, color);
      refresh();
    },

    deleteBookmark(row) {
      if (handle === null) return;

      const bookmark: Bookmark = { timeMs: row.timeMs, name: row.name, color: row.color };
      deps.port.remove(handle, row.uri, row.cell, row.timeMs);
      lastDeleted = { uri: row.uri, cell: row.cell, bookmark };

      refresh();
      notice("removed", "Bookmark removed");
    },

    undoDelete() {
      if (handle === null || lastDeleted === null) return;

      deps.port.restore(handle, lastDeleted.uri, lastDeleted.cell, lastDeleted.bookmark);
      lastDeleted = null;

      refresh();
      notice("undone", "Bookmark restored");
    },

    clearFile(uri, cell) {
      if (handle === null) return;
      deps.port.clearFile(handle, uri, cell);
      refresh();
      notice("cleared", "Bookmarks cleared");
    },

    goTo(row) {
      const open = deps.cells().find((cell) => sameFile(cell.uri, row.uri));

      if (open !== undefined) {
        seekExact(open.cell, row.timeMs);
        return;
      }

      deps.openFileAndSeek?.(row.uri, row.timeMs);
    },

    nextBookmark(cellId) {
      step(cellId ?? null, 1);
    },

    previousBookmark(cellId) {
      step(cellId ?? null, -1);
    },

    refreshChapters(cellId, sessionId) {
      let read;
      try {
        read = deps.port.readChapters(sessionId);
      } catch {
        // A session that closed between the load and the read is not an error
        // the viewer needs: the cell keeps its last chapters.
        return;
      }

      const index = read.index ?? deps.port.chapterIndex(read.chapters, playbackOf(cellId)?.positionMs ?? 0);

      state.set({
        ...state(),
        chapters: { ...state().chapters, [cellId]: read.chapters },
        currentChapter: { ...state().currentChapter, [cellId]: index },
      });
    },

    currentChapter(cellId) {
      const chapters = state().chapters[cellId] ?? [];
      const playback = playbackOf(cellId);
      if (chapters.length === 0 || playback === null) return null;
      return deps.port.chapterIndex(chapters, playback.positionMs);
    },

    seekChapter(cellId, index) {
      const chapters = state().chapters[cellId] ?? [];
      const chapter = chapters[index];
      const playback = playbackOf(cellId);
      if (chapter === undefined || playback === null) return;

      // A chapter the loop starts part way into is joined where it does.
      seekExact(cellId, Math.max(chapter.startMs, playback.loopStartMs));
      state.set({
        ...state(),
        currentChapter: { ...state().currentChapter, [cellId]: index },
      });
    },

    nextChapter(cellId) {
      const chapters = state().chapters[cellId] ?? [];
      const playback = playbackOf(cellId);
      if (chapters.length === 0 || playback === null) return;

      const stop = deps.port.chapterStop(
        chapters,
        playback.positionMs,
        playback.loopStartMs,
        playback.loopEndMs,
        1,
      );

      if (stop === null) {
        deps.onChaptersEnd?.(cellId);
        return;
      }

      seekExact(cellId, stop);
    },

    previousChapter(cellId) {
      const chapters = state().chapters[cellId] ?? [];
      const playback = playbackOf(cellId);
      if (chapters.length === 0 || playback === null) return;

      const stop = deps.port.chapterStop(
        chapters,
        playback.positionMs,
        playback.loopStartMs,
        playback.loopEndMs,
        -1,
      );

      if (stop !== null) seekExact(cellId, stop);
    },

    loopChapter(cellId) {
      const chapters = state().chapters[cellId] ?? [];
      const playback = playbackOf(cellId);
      if (chapters.length === 0 || playback === null) return;

      const span = deps.port.spanAt(chapters, playback.positionMs, playback.durationMs);

      // The last chapter runs to the end of the file, which is where an unset
      // end already is (upstream `chapters.loop`).
      deps.onSetLoopRange?.(
        span.startMs,
        span.endMs < playback.durationMs ? span.endMs : null,
      );
    },

    sharePrompt(target) {
      if (handle === null) return null;
      if (target === isShared()) return null;
      return deps.port.sharePrompt(handle, target, deps.cells());
    },

    requestShare(target) {
      if (handle === null) return false;

      const prompt = controller.sharePrompt(target);
      if (prompt !== null && deps.confirmShare?.(prompt) === false) {
        return false;
      }

      const changed = deps.port.setShared(handle, target, deps.cells());
      if (changed) deps.persistShared?.(target);

      refresh();
      return changed;
    },

    playlistEntries(openCells) {
      if (handle === null) return [];
      const open = openCells ?? deps.cells().map((cell) => cell.cell);
      return deps.port.playlistEntries(handle, open);
    },

    forgetCellsGone(openCells) {
      if (handle === null) return false;
      const open = openCells ?? deps.cells().map((cell) => cell.cell);
      const changed = deps.port.forgetCellsGone(handle, open);
      if (changed) refresh();
      return changed;
    },

    clearUndo() {
      lastDeleted = null;
      state.set({ ...state(), undo: null });
    },
  };

  return controller;
}

/** Whether two URIs name the same file, by their last path component and their
 * normalized spelling (the registry's own `file_key` rule is in Rust; this is
 * only for "is this file open somewhere"). */
function sameFile(left: string, right: string): boolean {
  const normalize = (uri: string): string =>
    uri
      .split("/")
      .filter((part) => part !== "" && part !== ".")
      .reduce((parts: string[], part) => {
        if (part === "..") parts.pop();
        else parts.push(part);
        return parts;
      }, [])
      .join("/");

  return normalize(left) === normalize(right);
}

/** The kind of question a prompt asks, for a caller that branches on it. */
export function shareKindOfPrompt(prompt: SharePrompt): ShareKind {
  return prompt.kind;
}

/** One row's place among its file's rows (for `default_bookmark_name`). */
export function bookmarkIndexInFile(rows: BookmarkRow[], row: BookmarkRow): number {
  return rows.filter((other) => other.fileKey === row.fileKey).findIndex((other) => other.id === row.id);
}

/** The row a manager's row id names. */
export function findRow(rows: BookmarkRow[], id: string): BookmarkRow | undefined {
  return rows.find((row) => row.id === id);
}

/** The row a `(file, cell, time)` names. */
export function findRowAt(
  rows: BookmarkRow[],
  uri: string,
  cell: string | null,
  timeMs: number,
): BookmarkRow | undefined {
  return rowAt(rows, uri, cell, timeMs);
}
