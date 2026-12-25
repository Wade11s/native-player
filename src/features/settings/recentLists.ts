// Recent videos and recent playlists (P1.9, issue #15).
//
// Rust owns the ordering and the persistence (`src/settings/recent.rs`:
// upstream's batch order, deduplication by path, the 20-entry cap). This module
// adds what only the app can answer:
//
// - **whether a path is there**, through an injected `fileExists` — a test never
//   stats the real filesystem, and a render never prunes silently;
// - the **display model**: a missing entry stays in the list, dimmed, with the
//   `File missing` tooltip; picking it prunes it and says so instead of trying
//   to play;
// - the **click routes**: a recent playlist goes through the dirty-guarded
//   `openPath`, a recent video through the shell's own injected
//   `openVideoPath`. A video adds a cell rather than replacing the document, so
//   it needs no dirty prompt (ADR `0012` records the difference).

import { signal } from "nsh";

import { recentTexts } from "./i18n";
import type { SettingsController } from "./settingsController";
import type { PlaylistSession } from "./playlistSession";
import type { RecentEntry, RecentEntryView, SettingsNotice } from "./types";

/** Which list a recent entry belongs to. */
export type RecentKind = "videos" | "playlists";

/** The sentences the recent lists show, so their logic carries no English. */
export interface RecentTexts {
  missingFile(path: string): string;
}

/** What the recent lists need. */
export interface RecentListsDeps {
  /** The settings controller (the store port owns the persisted lists). */
  settings: SettingsController;
  /** Whether a path is on disk now (injected: tests never stat). */
  fileExists: (path: string) => boolean;
  /** Show a notice. */
  notify?: (notice: SettingsNotice) => void;
  /** Open a recent media file through the shell's intake. */
  openVideoPath?: (path: string) => void | Promise<void>;
  /** The document session, for the dirty-guarded playlist open. */
  session?: PlaylistSession;
  /** The sentences to show (the default is the translated `notices.*` set). */
  texts?: RecentTexts;
}

/** The recent lists' readable state. */
export interface RecentListsState {
  videos: RecentEntryView[];
  playlists: RecentEntryView[];
}

/** The recent lists. */
export interface RecentLists {
  /** Everything the submenus read (read it in a JSX binding). */
  state: () => RecentListsState;
  /** Re-read the persisted lists and re-check existence. */
  refresh(): void;
  /** Add one path to a list (newest first) and persist it. */
  add(kind: RecentKind, path: string): void;
  /** Add a batch (multi-file open) keeping the batch's order at the front. */
  addBatch(kind: RecentKind, paths: string[]): void;
  /** Drop one path. */
  remove(kind: RecentKind, path: string): void;
  /** Drop every missing entry, answering how many went. */
  pruneMissing(kind: RecentKind): number;
  /**
   * Act on an entry: open it when it is there, else prune it and say so.
   * Playlists go through the dirty guard; videos through `openVideoPath`.
   */
  activate(kind: RecentKind, path: string): Promise<void>;
}

/** Build the recent lists over the settings controller. */
export function createRecentLists(deps: RecentListsDeps): RecentLists {
  const notify = deps.notify ?? (() => {});
  const texts = deps.texts ?? recentTexts();

  const state = signal<RecentListsState>({ videos: [], playlists: [] });

  /** Add the existence answer to the stored entries. */
  function view(entries: RecentEntry[]): RecentEntryView[] {
    return entries.map((entry) => ({ ...entry, exists: deps.fileExists(entry.path) }));
  }

  /** Re-read both lists from the store. */
  function refresh(): void {
    state.set({
      videos: view(deps.settings.recent("videos")),
      playlists: view(deps.settings.recent("playlists")),
    });
  }

  const lists: RecentLists = {
    state,

    refresh,

    add(kind, path) {
      deps.settings.addRecent(kind, [path]);
      refresh();
    },

    addBatch(kind, paths) {
      if (paths.length === 0) return;
      deps.settings.addRecent(kind, paths);
      refresh();
    },

    remove(kind, path) {
      deps.settings.removeRecent(kind, path);
      refresh();
    },

    pruneMissing(kind) {
      const missing = state()[kind].filter((entry) => !entry.exists);
      for (const entry of missing) {
        deps.settings.removeRecent(kind, entry.path);
      }
      refresh();
      return missing.length;
    },

    async activate(kind, path) {
      if (!deps.fileExists(path)) {
        deps.settings.removeRecent(kind, path);
        refresh();
        notify({ kind: "warning", message: texts.missingFile(path) });
        return;
      }

      if (kind === "playlists") {
        if (deps.session !== undefined) {
          await deps.session.openPath(path);
        }
        return;
      }

      await deps.openVideoPath?.(path);
    },
  };

  refresh();

  return lists;
}
