// The bookmark library manager's data rules (P3.5, issue #29).
//
// Upstream's `dialogs/bookmarks.py` scope filters and sort orders, the selection
// rules, and the `FileBookmarks` backup shape, as pure functions over the rows
// P2.5's controller already produces (`BookmarkRow`). Keeping them pure is what
// lets a headless test prove the whole manager without a store, and what keeps
// the Rust backup reader (`MediaLists.import_bookmarks`) and this one agreeing.
//
// The backup shape is upstream's, field for field:
//
// ```json
// [{"uri": "/media/film.mkv", "cell": null,
//   "bookmarks": [{"time_ms": 12000, "name": "Intro", "color": "#ff0000"}]}]
// ```
//
// with `time_ms` a non-negative whole number, `color` only ever `#rrggbb`
// (anything else degrades to `null`, keeping the bookmark), and one bookmark per
// place with the **first** at a place winning (upstream
// `utils/bookmarks.py::in_order`).

import type { BookmarkRow } from "../bookmarks";

/** Which bookmarks the manager is looking at. */
export type LibraryScope = "current_file" | "open_videos" | "all_library" | "playlist";

/** Every scope, in the order the selector shows them. */
export const LIBRARY_SCOPES: { value: LibraryScope; title: string }[] = [
  { value: "current_file", title: "Current File" },
  { value: "open_videos", title: "All Open Videos" },
  { value: "all_library", title: "All Bookmarks Library" },
  { value: "playlist", title: "Saved in Playlist" },
];

/** The scope's label, exactly as the manager shows it. */
export function scopeTitle(scope: LibraryScope): string {
  return LIBRARY_SCOPES.find((entry) => entry.value === scope)?.title ?? "All Bookmarks Library";
}

/** How the manager orders its rows. */
export type LibrarySort = "time" | "label" | "file";

/** Every sort, in the order the selector shows it. */
export const LIBRARY_SORTS: { value: LibrarySort; title: string }[] = [
  { value: "time", title: "Sort by Time" },
  { value: "label", title: "Sort by Label" },
  { value: "file", title: "Sort by File" },
];

/** Which way round the chosen sort reads. */
export type SortDirection = "asc" | "desc";

/** What the scopes are told about the app around the manager. */
export interface ScopeContext {
  /** The active cell's file (its URI), `null` when no cell has one. */
  currentUri: string | null;
  /** Every open cell's file, first to last. */
  openCells: { cell: string; uri: string }[];
  /** The files the playlist already holds (its videos' URIs). */
  playlistUris: string[];
}

/** Python's `posixpath.normpath`, the path half of upstream's `file_key`
 * (macOS `normcase` is the identity, so it is the whole of it). */
export function posixNormpath(path: string): string {
  if (path === "") return ".";

  const initialSlashes = path.startsWith("//") && !path.startsWith("///") ? 2 : path.startsWith("/") ? 1 : 0;

  const parts: string[] = [];

  for (const part of path.split("/")) {
    if (part === "" || part === ".") continue;

    if (part === "..") {
      if (parts.length > 0 && parts[parts.length - 1] !== "..") {
        parts.pop();
      } else if (initialSlashes === 0) {
        parts.push(part);
      }
      continue;
    }

    parts.push(part);
  }

  const joined = parts.join("/");

  if (initialSlashes === 0) return joined === "" ? "." : joined;

  return joined === "" ? "/".repeat(initialSlashes) : "/".repeat(initialSlashes) + joined;
}

/** What tells one file's bookmarks from another's. */
export function fileKeyOf(uri: string): string {
  return posixNormpath(uri);
}

/** A row's stable identity: the file and the place, never the label. */
export function rowKey(row: BookmarkRow): string {
  return `${row.fileKey}:${row.timeMs}`;
}

/** A row's selector-safe test id (a path's `/` cannot be one). */
export function rowTestId(row: BookmarkRow): string {
  return rowKey(row).replace(/[^A-Za-z0-9._-]/g, "_");
}

/** The rows one scope holds: which files it is about. */
export function rowsForScope(
  rows: readonly BookmarkRow[],
  scope: LibraryScope,
  context: ScopeContext,
): BookmarkRow[] {
  if (scope === "all_library") return [...rows];

  const wantedFileKeys = new Set<string>();

  if (scope === "current_file") {
    if (context.currentUri !== null) wantedFileKeys.add(fileKeyOf(context.currentUri));
  } else if (scope === "open_videos") {
    for (const cell of context.openCells) wantedFileKeys.add(fileKeyOf(cell.uri));
  } else {
    for (const uri of context.playlistUris) wantedFileKeys.add(fileKeyOf(uri));
  }

  return rows.filter((row) => wantedFileKeys.has(row.fileKey));
}

/** The rows a search keeps: the label or the file name, case-insensitively. */
export function filterLibraryRows(rows: readonly BookmarkRow[], query: string): BookmarkRow[] {
  const needle = query.trim().toLowerCase();

  if (needle === "") return [...rows];

  return rows.filter(
    (row) =>
      row.label.toLowerCase().includes(needle) ||
      row.fileName.toLowerCase().includes(needle) ||
      row.uri.toLowerCase().includes(needle),
  );
}

function compareText(left: string, right: string): number {
  const one = left.toLowerCase();
  const other = right.toLowerCase();

  if (one === other) return left < right ? -1 : left > right ? 1 : 0;

  return one < other ? -1 : 1;
}

/** The rows in the chosen order (`#20`'s `sortRows`, extended with the label
 * sort and the direction). */
export function sortLibraryRows(
  rows: readonly BookmarkRow[],
  sort: LibrarySort,
  direction: SortDirection = "asc",
): BookmarkRow[] {
  const sorted = [...rows];

  const byFile = (left: BookmarkRow, right: BookmarkRow): number =>
    compareText(left.fileName, right.fileName) ||
    left.timeMs - right.timeMs ||
    compareText(left.fileKey, right.fileKey);

  if (sort === "file") {
    sorted.sort(byFile);
  } else if (sort === "label") {
    sorted.sort((left, right) => compareText(left.label, right.label) || byFile(left, right));
  } else {
    sorted.sort((left, right) => left.timeMs - right.timeMs || byFile(left, right));
  }

  return direction === "desc" ? sorted.reverse() : sorted;
}

/** The rows the manager shows: scoped, searched, then sorted. */
export function visibleLibraryRows(
  rows: readonly BookmarkRow[],
  scope: LibraryScope,
  context: ScopeContext,
  query: string,
  sort: LibrarySort,
  direction: SortDirection,
): BookmarkRow[] {
  return sortLibraryRows(filterLibraryRows(rowsForScope(rows, scope, context), query), sort, direction);
}

/** The rows a delete acts on: the checked ones, or the whole scope when
 * nothing is checked ("bulk/scoped delete", Issue #29). */
export function deleteTargets(
  scopedRows: readonly BookmarkRow[],
  selectedKeys: ReadonlySet<string>,
): BookmarkRow[] {
  if (selectedKeys.size === 0) return [...scopedRows];

  return scopedRows.filter((row) => selectedKeys.has(rowKey(row)));
}

/** The delete confirmation's request, with the scope and its count named. */
export interface DeleteConfirmRequest {
  title: string;
  description: string;
  confirm: string;
  destructive: boolean;
  cancel: string;
}

/** What the delete dialog says: the exact count and the scope it is about. */
export function deleteConfirmRequest(count: number, scope: LibraryScope): DeleteConfirmRequest {
  const plural = count === 1 ? "bookmark" : "bookmarks";

  return {
    title: "Delete Bookmarks",
    description: `Delete ${count} ${plural} from ${scopeTitle(scope)}? This cannot be undone.`,
    confirm: "Delete Bookmarks",
    destructive: true,
    cancel: "Cancel",
  };
}

// ---------------------------------------------------------------------------
// The `FileBookmarks` backup shape (upstream `models/file_bookmarks.py`)
// ---------------------------------------------------------------------------

/** One bookmark as a backup writes it. */
export interface BackupBookmark {
  time_ms: number;
  name: string | null;
  color: string | null;
}

/** One file's bookmarks as a backup writes them. */
export interface BackupFile {
  uri: string;
  cell: string | null;
  bookmarks: BackupBookmark[];
}

/** A colour as upstream's `bookmark_color` keeps it: `#rrggbb` lowercased,
 * anything else `null` (the bookmark stays). */
export function normalizeBackupColor(color: string | null): string | null {
  if (color === null) return null;

  const text = color.trim().toLowerCase();

  return /^#[0-9a-f]{6}$/.test(text) ? text : null;
}

/** First to last with one per place, the **first** at a place winning
 * (upstream `in_order`, which fills a dict from the reversed list). */
export function bookmarksInOrder(bookmarks: readonly BackupBookmark[]): BackupBookmark[] {
  const firstAtTime = new Map<number, BackupBookmark>();

  for (const bookmark of bookmarks) {
    if (!firstAtTime.has(bookmark.time_ms)) firstAtTime.set(bookmark.time_ms, bookmark);
  }

  return [...firstAtTime.values()].sort((left, right) => left.time_ms - right.time_ms);
}

/** The manager's rows as a backup: grouped by file (and cell), each file's
 * bookmarks first to last, every colour normalized. */
export function rowsToBackup(rows: readonly BookmarkRow[]): BackupFile[] {
  const byFile = new Map<string, BackupFile>();

  for (const row of rows) {
    const key = `${row.fileKey}\u0000${row.cell ?? ""}`;
    let file = byFile.get(key);

    if (file === undefined) {
      file = { uri: row.uri, cell: row.cell, bookmarks: [] };
      byFile.set(key, file);
    }

    file.bookmarks.push({
      time_ms: row.timeMs,
      name: row.name,
      color: normalizeBackupColor(row.color),
    });
  }

  return [...byFile.values()].map((file) => ({
    ...file,
    bookmarks: bookmarksInOrder(file.bookmarks),
  }));
}

/** What reading a backup gives. */
export type BackupImport =
  | { ok: true; entries: BackupFile[]; rejectedFiles: number; droppedBookmarks: number }
  | { ok: false; error: string };

const UUID_PATTERN = /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/;

function backupBookmark(value: unknown): BackupBookmark | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;

  const record = value as Record<string, unknown>;
  const time = record.time_ms;

  if (typeof time !== "number" || !Number.isInteger(time) || time < 0) return null;

  const name = record.name;
  if (name !== undefined && name !== null && typeof name !== "string") return null;

  const color = record.color;
  if (color !== undefined && color !== null && typeof color !== "string") return null;

  return {
    time_ms: time,
    name: (name as string | null | undefined) ?? null,
    color: normalizeBackupColor((color as string | null | undefined) ?? null),
  };
}

/** Read a backup with upstream's tolerance: a top-level value that is not an
 * array is a clean error; a non-file entry is counted; a broken bookmark costs
 * itself only. */
export function parseBackup(text: string): BackupImport {
  let value: unknown;

  try {
    value = JSON.parse(text);
  } catch (error) {
    return { ok: false, error: `this is not a bookmark backup: ${String(error)}` };
  }

  if (!Array.isArray(value)) {
    return { ok: false, error: "a bookmark backup is a JSON array of files" };
  }

  const entries: BackupFile[] = [];
  let rejectedFiles = 0;
  let droppedBookmarks = 0;

  for (const item of value) {
    if (typeof item !== "object" || item === null || Array.isArray(item)) {
      rejectedFiles += 1;
      continue;
    }

    const record = item as Record<string, unknown>;
    const uri = record.uri;

    if (typeof uri !== "string") {
      rejectedFiles += 1;
      continue;
    }

    const cell = record.cell ?? null;

    if (cell !== null && (typeof cell !== "string" || !UUID_PATTERN.test(cell))) {
      rejectedFiles += 1;
      continue;
    }

    const rawBookmarks = record.bookmarks ?? [];

    if (!Array.isArray(rawBookmarks)) {
      rejectedFiles += 1;
      continue;
    }

    const bookmarks: BackupBookmark[] = [];

    for (const raw of rawBookmarks) {
      const bookmark = backupBookmark(raw);

      if (bookmark === null) {
        droppedBookmarks += 1;
      } else {
        bookmarks.push(bookmark);
      }
    }

    entries.push({ uri, cell, bookmarks: bookmarksInOrder(bookmarks) });
  }

  return { ok: true, entries, rejectedFiles, droppedBookmarks };
}

/** The backup text for a set of rows: the file with pretty printing so a
 * person can edit it, as upstream's own backups are. */
export function backupText(rows: readonly BookmarkRow[]): string {
  return `${JSON.stringify(rowsToBackup(rows), null, 2)}\n`;
}
