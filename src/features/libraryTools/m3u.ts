// Local `.m3u` / `.m3u8` import and export (P3.5, issue #29).
//
// The controller the shell drives from the File menu, an Open panel, a Save
// panel and a Finder drop. Everything it touches is a port:
//
// - `panel` asks for a path (the real `Panel` in the app, a fake in a test:
//   no test ever opens a native panel);
// - `files` reads and writes the text (the real bridge in the app, a memory
//   filesystem in a test);
// - `lists` is the Rust `.m3u` reader/writer (`MediaLists.parse_m3u_local` /
//   `.export_m3u`), so the parsing and writing rules are upstream's and are
//   pinned by the oracle, not re-implemented here.
//
// The scope is local, exactly as Issue #29 says: a link entry is left out and
// counted, with the notice `"<N> network URLs skipped"`; a local entry whose
// file is missing is **kept** and flagged, never stripped (a list must survive
// an unplugged drive).
//
// Export is not a `.gpls`: the labels here say plainly that a `.m3u` keeps
// paths and order only, and that the playlist format keeps everything else.

import { signal, type Accessor } from "nsh";

/** The `.m3u` extensions, in the order the panel offers them. */
export const M3U_EXTENSIONS = [".m3u", ".m3u8"] as const;

/** The panel's default extension, as the acceptance criterion words it. */
export const M3U_DEFAULT_EXTENSION = ".m3u";

/** The button that imports a list. */
export const M3U_IMPORT_LABEL = "Import .m3u…";

/** The button that exports one. */
export const M3U_EXPORT_LABEL = "Export .m3u…";

/** What a `.m3u` keeps, and what it does not — shown beside the export. */
export const M3U_EXPORT_NOTE =
  "Export .m3u (paths & order only — loops, volume, layout and bookmarks are not saved)";

/** What the playlist format keeps — the other half of the same choice. */
export const GPLS_EXPORT_NOTE =
  "Save .gpls (full fidelity: layout, loops, volume, aspect and bookmarks)";

/** What an HLS playlist is told as, rather than imported as a list. */
export const HLS_NOT_A_LIST_NOTICE =
  "This is an HLS stream playlist, not a list of videos.";

/** One entry, as the Rust reader answers it. */
export interface M3uItemView {
  uri: string;
  uriIsPath: boolean;
  /** The local file is not on disk right now (kept, never stripped). */
  isMissing: boolean;
  title: string | null;
  durationMs: number | null;
  group: string | null;
  aspectRatio: string | null;
  cropRatio: string | null;
  displayName: string;
}

/** What reading a list gives. */
export interface M3uParseAnswer {
  ok: boolean;
  error: string | null;
  name: string | null;
  items: M3uItemView[];
  networkSkipped: number;
  notice: string;
}

/** The Rust module (or a test's stand-in), JSON in and out as the nshm is. */
export interface MediaListsModule {
  parseM3uLocal(text: string, baseDir: string | null, checkExists: boolean): string;
  exportM3u(name: string, itemsJson: string, baseDir: string | null): string;
  sortListItems(itemsJson: string, sort: string, baseDir: string | null, isReversed: boolean): string;
}

/** A path asked for, `null` when the user cancelled. */
export interface PanelPort {
  openM3uPath(): Promise<string | null>;
  saveM3uPath(defaultName: string): Promise<string | null>;
}

/** Reading and writing a list's text. */
export interface FileTextPort {
  readTextFile(path: string): Promise<string>;
  writeTextFile(path: string, text: string): Promise<void>;
}

/** What the import left on screen. */
export interface M3uImportState {
  /** The list's own `#PLAYLIST:` name. */
  name: string | null;
  /** The local entries, in the list's order. */
  items: M3uItemView[];
  /** How many link entries were left out. */
  networkSkipped: number;
  /** The non-blocking notice (`"2 network URLs skipped"`, or `""`). */
  notice: string;
  /** Local entries that are not on disk right now. */
  missingCount: number;
  /** Where the list came from. */
  sourcePath: string | null;
  /** The last error, if the import failed. */
  error: string | null;
}

/** The state before anything is imported. */
export const EMPTY_IMPORT_STATE: M3uImportState = {
  name: null,
  items: [],
  networkSkipped: 0,
  notice: "",
  missingCount: 0,
  sourcePath: null,
  error: null,
};

/** Whether a path names an `.m3u` or `.m3u8` file. */
export function isM3uPath(path: string): boolean {
  const lower = path.toLowerCase();
  return M3U_EXTENSIONS.some((extension) => lower.endsWith(extension));
}

/** The dropped paths this feature takes, and the rest (which stay with the
 * existing intake: they are videos, folders or playlists). */
export function importM3uDroppedPaths(paths: readonly string[]): {
  m3uPaths: string[];
  otherPaths: string[];
} {
  const m3uPaths: string[] = [];
  const otherPaths: string[] = [];

  for (const path of paths) {
    if (isM3uPath(path)) {
      m3uPaths.push(path);
    } else {
      otherPaths.push(path);
    }
  }

  return { m3uPaths, otherPaths };
}

/** The folder a path is in (for resolving a list's relative entries). */
export function pathDirname(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  const index = trimmed.lastIndexOf("/");

  if (index < 0) return ".";
  if (index === 0) return "/";

  return trimmed.slice(0, index);
}

/** The name the save panel starts with, always ending in `.m3u`. */
export function defaultM3uName(listName: string | null): string {
  const cleaned = (listName ?? "").trim().replace(/[\\/:*?"<>|]/g, "-");

  return `${cleaned === "" ? "Playlist" : cleaned}${M3U_DEFAULT_EXTENSION}`;
}

/** The list reader and writer the controller uses. */
export interface M3uListPort {
  parse(text: string, baseDir: string | null, checkExists: boolean): M3uParseAnswer;
  /** The `.m3u` text for these items, written against `baseDir`. */
  exportText(
    name: string,
    items: { uri: string; title?: string | null; durationMs?: number | null; group?: string | null }[],
    baseDir: string | null,
  ): string;
  /** The places the items take in the chosen order: upstream's `list_order`
   * rules in Rust (`MediaLists.sort_list_items`), `"original"` or `""` for the
   * order they already have. */
  orderIndices(
    items: { uri: string; title?: string | null; durationMs?: number | null; group?: string | null }[],
    sort: string,
    isReversed: boolean,
  ): number[];
}

/** The production port: the real Rust `MediaLists` module. */
export function createRustM3uListPort(module: MediaListsModule): M3uListPort {
  return {
    parse: (text, baseDir, checkExists) =>
      parseAnswer(module.parseM3uLocal(text, baseDir, checkExists)),
    exportText: (name, items, baseDir) => {
      const payload = items.map((item) => ({
        uri: item.uri,
        uri_is_path: !item.uri.includes("://"),
        title: item.title ?? null,
        duration_ms: item.durationMs ?? null,
        group: item.group ?? null,
      }));

      const answer = JSON.parse(module.exportM3u(name, JSON.stringify(payload), baseDir)) as {
        ok: boolean;
        text?: string;
        error?: string;
      };

      if (answer.ok !== true || typeof answer.text !== "string") {
        throw new Error(answer.error ?? "the list could not be written");
      }

      return answer.text;
    },
    orderIndices: (items, sort, isReversed) => {
      const payload = items.map((item) => ({
        uri: item.uri,
        uri_is_path: !item.uri.includes("://"),
        title: item.title ?? null,
        duration_ms: item.durationMs ?? null,
        group: item.group ?? null,
      }));

      const listSort = sort === "original" ? "" : sort;
      const answer = JSON.parse(
        module.sortListItems(JSON.stringify(payload), listSort, null, isReversed),
      ) as { ok: boolean; indices?: number[]; error?: string };

      if (answer.ok !== true || !Array.isArray(answer.indices)) {
        throw new Error(answer.error ?? "the list order could not be computed");
      }

      return answer.indices;
    },
  };
}

/** The Rust reader's JSON envelope as the typed answer. */
export function parseAnswer(text: string): M3uParseAnswer {
  const value = JSON.parse(text) as Record<string, unknown>;

  if (value.ok !== true) {
    return {
      ok: false,
      error: String(value.error ?? "the list could not be read"),
      name: null,
      items: [],
      networkSkipped: 0,
      notice: "",
    };
  }

  const items = ((value.items as Record<string, unknown>[] | undefined) ?? []).map((item) => ({
    uri: String(item.uri ?? ""),
    uriIsPath: item.uri_is_path === true,
    isMissing: item.is_missing === true,
    title: (item.title as string | null | undefined) ?? null,
    durationMs: (item.duration_ms as number | null | undefined) ?? null,
    group: (item.group as string | null | undefined) ?? null,
    aspectRatio: (item.aspect_ratio as string | null | undefined) ?? null,
    cropRatio: (item.crop_ratio as string | null | undefined) ?? null,
    displayName: String(item.display_name ?? item.uri ?? ""),
  }));

  return {
    ok: true,
    error: null,
    name: (value.name as string | null | undefined) ?? null,
    items,
    networkSkipped: Number(value.network_skipped ?? 0),
    notice: String(value.notice ?? ""),
  };
}

/** What the controller needs from the shell. */
export interface M3uControllerDeps {
  panel: PanelPort;
  files: FileTextPort;
  /** The Rust reader/writer. */
  lists: M3uListPort;
  /** The list a `.m3u` export is written from. */
  itemsFor: () => { uri: string; title?: string | null; durationMs?: number | null; group?: string | null }[];
  listName: () => string | null;
  /** The entries an import hands the cell/playlist. */
  onImport: (state: M3uImportState) => void;
  /** A non-blocking notice line. */
  notify?: (message: string) => void;
}

/** The import/export controller. */
export interface M3uController {
  state: Accessor<M3uImportState>;
  importWithPanel(): Promise<M3uImportState>;
  importFromPath(path: string): Promise<M3uImportState>;
  importDropped(paths: readonly string[]): Promise<M3uImportState>;
  exportWithPanel(scope: "cell" | "open_videos"): Promise<{ saved: boolean; path: string | null }>;
  reset(): void;
}

/** Open the controller. */
export function createM3uController(deps: M3uControllerDeps): M3uController {
  const state = signal<M3uImportState>({ ...EMPTY_IMPORT_STATE });

  const readOne = async (path: string): Promise<M3uImportState> => {
    let text: string;

    try {
      text = await deps.files.readTextFile(path);
    } catch (error) {
      const failed: M3uImportState = {
        ...EMPTY_IMPORT_STATE,
        sourcePath: path,
        error: String(error),
      };
      state.set(failed);
      deps.notify?.(`Couldn't read the list: ${String(error)}`);
      return failed;
    }

    const answer = deps.lists.parse(text, pathDirname(path), true);

    if (!answer.ok) {
      const notice = answer.error === "NotAListError" ? HLS_NOT_A_LIST_NOTICE : String(answer.error);
      const failed: M3uImportState = {
        ...EMPTY_IMPORT_STATE,
        sourcePath: path,
        error: notice,
      };
      state.set(failed);
      deps.notify?.(notice);
      return failed;
    }

    const next: M3uImportState = {
      name: answer.name,
      items: answer.items,
      networkSkipped: answer.networkSkipped,
      notice: answer.notice,
      missingCount: answer.items.filter((item) => item.isMissing).length,
      sourcePath: path,
      error: null,
    };

    state.set(next);
    if (answer.notice !== "") deps.notify?.(answer.notice);
    deps.onImport(next);

    return next;
  };

  return {
    state,

    async importWithPanel() {
      const path = await deps.panel.openM3uPath();

      if (path === null) return state();

      return readOne(path);
    },

    async importFromPath(path) {
      return readOne(path);
    },

    async importDropped(paths) {
      const { m3uPaths } = importM3uDroppedPaths(paths);
      let last = state();

      for (const path of m3uPaths) {
        last = await readOne(path);
      }

      return last;
    },

    async exportWithPanel(scope) {
      const name = deps.listName();
      const defaultName = defaultM3uName(name);
      const path = await deps.panel.saveM3uPath(defaultName);

      if (path === null) return { saved: false, path: null };

      let written: string;

      try {
        written = deps.lists.exportText(name ?? "", deps.itemsFor(), pathDirname(path));
      } catch (error) {
        deps.notify?.(`Couldn't write the list: ${String(error)}`);
        return { saved: false, path: null };
      }

      await deps.files.writeTextFile(path, written);

      deps.notify?.(`Saved ${scope === "cell" ? "the cell's" : "the open videos'"} list to ${path}`);

      return { saved: true, path };
    },

    reset() {
      state.set({ ...EMPTY_IMPORT_STATE });
    },
  };
}
