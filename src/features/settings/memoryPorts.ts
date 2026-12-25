// In-memory ports for the settings tests (issue #15).
//
// The controller, the document session and the pure flows are tested against
// these instead of the native module: no test writes a `settings.json`, opens a
// panel, asks Rust for a playlist or stats the user's disk. They implement the
// same interfaces as `settingsBridge.ts`'s production adapters, so the code
// under test cannot tell the difference.
//
// Test support only: the app never imports this module.

import { SYSTEM_LANGUAGE } from "./i18n";
import type { PlaylistPort, SettingsPort } from "./settingsBridge";
import type {
  PlaylistOpenResult,
  PlaylistSaveResult,
  PlaylistSaveSession,
  RecentEntry,
  SettingsMutation,
  SettingsPatch,
  SettingsSnapshot,
} from "./types";

/** The defaults a fake store resolves (the P1 subset the dialog shows). */
export const FAKE_DEFAULTS: SettingsPatch = {
  "player/language": "en_US",
  "player/color_scheme": "system",
  "player/inhibit_screensaver": true,
  "player/keymap": {},
  "player/recent_list_enabled": true,
  "player/recent_list_max_size": 10,
  "misc/mouse_hide": true,
  "misc/mouse_hide_timeout": 5,
  "screenshots/dir": "",
  "screenshots/format": "png",
  "playlist/unsaved_changes": "ask",
  "playlist/pause_minimized": true,
  "playlist/overlay_show": "pointer",
  "playlist/overlay_delay": 0.3,
  "playlist/overlay_timeout": 3,
  "playlist/overlay_opacity": 70,
  "playlist/overlay_on_load": false,
  "playlist/disable_mouse_click_events": false,
  "playlist/drop_action_internal": "insert",
  "playlist/drop_action_external": "insert",
  "playlist/folder_skip_hidden": true,
  "playlist/seek_step_short": 5,
  "playlist/seek_step_medium": 15,
  "playlist/seek_step_long": 30,
  "playlist/grid_mode": "auto_rows",
  "playlist/grid_fit": true,
  "playlist/single_mode_strip": "off",
  "playlist/save_position": false,
  "playlist/save_state": false,
  "playlist/save_window": false,
  "playlist/save_paths_relative": false,
  "playlist/save_all_settings": false,
  "video_defaults/rate": 1,
  "video_defaults/volume": 1,
  "video_defaults/volume_max": 100,
  "video_defaults/cell_view_mode": "fill",
  "video_defaults/end_action": "loop_file",
  "video_defaults/muted": true,
  "recent_list_videos": [],
  "recent_list_playlists": [],
};

/** The persisted state a memory store keeps (shared across "restarts"). */
export interface MemorySettingsState {
  dataDir: string;
  settings: SettingsPatch;
  recent: { videos: RecentEntry[]; playlists: RecentEntry[] };
  /** The handles currently open (a leak check). */
  open: Set<string>;
  /** Every write attempted, for assertions (`{key, value}` or a batch). */
  writes: { patch: SettingsPatch; ok: boolean }[];
}

/** The memory settings store. */
export interface MemorySettingsStore {
  port: SettingsPort;
  state: MemorySettingsState;
}

/** A value the store refuses, or `null`. */
function refusal(key: string, value: unknown): string | null {
  if (key === "video_defaults/rate" && (typeof value !== "number" || value < 0.2 || value > 12)) {
    return "video_defaults/rate must be a number between 0.2 and 12";
  }
  if (key === "video_defaults/volume_max" && ![100, 150, 200].includes(value as number)) {
    return "video_defaults/volume_max must be one of 100, 150, 200";
  }
  return null;
}

/** Build a memory settings store; pass an existing state to simulate a restart. */
export function createMemorySettingsPort(
  initial?: MemorySettingsState,
): MemorySettingsStore {
  const state: MemorySettingsState = initial ?? {
    dataDir: "/memory/settings",
    settings: {},
    recent: { videos: [], playlists: [] },
    open: new Set(),
    writes: [],
  };

  let next = 1;

  const snapshot = (): SettingsSnapshot => ({
    dataDir: state.dataDir,
    path: `${state.dataDir}/settings.json`,
    settings: { ...FAKE_DEFAULTS, ...state.settings },
    warning: null,
    recoveredFromCorrupt: false,
    corruptBackup: null,
  });

  const apply = (patch: SettingsPatch): string | null => {
    for (const [key, value] of Object.entries(patch)) {
      const refused = refusal(key, value);
      if (refused !== null) return refused;
    }
    for (const [key, value] of Object.entries(patch)) {
      if (FAKE_DEFAULTS[key] === value) delete state.settings[key];
      else state.settings[key] = value;
    }
    return null;
  };

  const mutation = (error: string | null): SettingsMutation => {
    return error === null
      ? { ok: true, snapshot: snapshot(), error: null }
      : { ok: false, snapshot: snapshot(), error };
  };

  const port: SettingsPort = {
    create(dataDir) {
      state.dataDir = dataDir;
      const handle = `memory-${next}`;
      next += 1;
      state.open.add(handle);
      return handle;
    },

    snapshot: () => snapshot(),

    get: (_handle, key) => snapshot().settings[key],

    set(_handle, key, value) {
      const error = apply({ [key]: value });
      state.writes.push({ patch: { [key]: value }, ok: error === null });
      return mutation(error);
    },

    setMany(_handle, patch) {
      const error = apply(patch);
      state.writes.push({ patch, ok: error === null });
      return mutation(error);
    },

    reset(_handle, key) {
      delete state.settings[key];
      state.writes.push({ patch: { [key]: undefined }, ok: true });
      return mutation(null);
    },

    recent: (_handle, kind) => [...state.recent[kind]],

    addRecent(_handle, kind, entries) {
      for (const entry of [...entries].reverse()) {
        state.recent[kind] = state.recent[kind].filter((item) => item.path !== entry.path);
        state.recent[kind].unshift(entry);
      }
      state.recent[kind] = state.recent[kind].slice(0, 20);
      return [...state.recent[kind]];
    },

    removeRecent(_handle, kind, path) {
      state.recent[kind] = state.recent[kind].filter((item) => item.path !== path);
      return [...state.recent[kind]];
    },

    keymapOverrides: () =>
      (snapshot().settings["player/keymap"] as Record<string, string[]>) ?? {},

    languageTag(_handle) {
      const language = snapshot().settings["player/language"];
      // The `system` sentinel and an empty value both mean "follow the user's
      // own languages" (`schema.rs::language_tag`).
      return typeof language === "string" && language !== "" && language !== SYSTEM_LANGUAGE
        ? language.replace(/_/g, "-")
        : null;
    },

    destroy(handle) {
      state.open.delete(handle);
    },
  };

  return { port, state };
}

/** The memory `.gpls` port: registered documents in, recorded saves out. */
export interface MemoryPlaylistStore {
  port: PlaylistPort;
  /** Documents `open` answers, by path. */
  documents: Map<string, PlaylistOpenResult>;
  /** Every save attempted, in order. */
  saves: { path: string; session: PlaylistSaveSession; globals: SettingsPatch }[];
  /** What a save answers; `ok` by default. */
  saveError: string | null;
}

/** Build a memory playlist port over a registry of documents. */
export function createMemoryPlaylistPort(documents: Map<string, PlaylistOpenResult>): MemoryPlaylistStore {
  const store: MemoryPlaylistStore = {
    port: {
      open(path) {
        const document = documents.get(path);
        if (document === undefined) {
          return {
            ...emptyDocument(path),
            ok: false,
            error: `no such playlist: ${path}`,
          };
        }
        return document;
      },
      save(path, session, globals): PlaylistSaveResult {
        store.saves.push({ path, session, globals });
        if (store.saveError !== null) return { ok: false, error: store.saveError };
        return {
          ok: true,
          path,
          baseDir: path.slice(0, path.lastIndexOf("/")),
          videoCount: session.videos.length,
          preservedCount: session.preserved.length,
        };
      },
    },
    documents,
    saves: [],
    saveError: null,
  };

  return store;
}

/** A minimal open result for a test's registered document. */
export function emptyDocument(path: string): PlaylistOpenResult {
  return {
    ok: true,
    path,
    baseDir: path.slice(0, path.lastIndexOf("/")),
    overrides: {},
    videos: [],
    preserved: [],
    gridState: {},
    bookmarks: [],
    lists: [],
    windowState: null,
    snapshots: null,
    saveFlags: { position: false, state: false, window: false, pathsRelative: false },
    report: {
      loadedCount: 0,
      skippedNonLocal: [],
      skippedMissingLocal: [],
      skippedInvalid: 0,
      skippedLists: [],
      notice: null,
    },
    skippedRemoteCount: 0,
  };
}

/** A document with the given videos and overrides. */
export function documentWith(
  path: string,
  videos: { uri: string; title?: string }[],
  overrides: SettingsPatch = {},
  extra: Partial<PlaylistOpenResult> = {},
): PlaylistOpenResult {
  return {
    ...emptyDocument(path),
    videos: videos.map((video) => ({ ...video })),
    overrides,
    report: { ...emptyDocument(path).report, loadedCount: videos.length },
    ...extra,
  };
}
