// The bridge to `player-core`'s settings modules (P1.9, issue #15).
//
// Two ports, both **interfaces** so the controller, the document session and
// every test can run without the native module:
//
// - [`SettingsPort`] — the persisted settings store (a handle per data
//   directory in Rust), recent lists and keymap overrides.
// - [`PlaylistPort`] — opening and saving a `.gpls` with the codec.
//
// [`rustSettingsPort`] and [`rustPlaylistPort`] are the production adapters;
// they only translate JSON (the Rust modules answer JSON envelopes, never
// throw). A test passes its own in-memory port, so no automated run writes the
// user's real `settings.json`, opens a panel or loads libmpv.

import { PlaylistSettings, SettingsStore } from "player-core";

import type {
  PlaylistOpenResult,
  PlaylistSaveResult,
  PlaylistSaveSession,
  RecentEntry,
  SettingsMutation,
  SettingsPatch,
  SettingsSnapshot,
} from "./types";

/** Which recent list. */
export type RecentKind = "videos" | "playlists";

/**
 * The `player-core` `SettingsStore` members this bridge uses, as plain
 * signatures. The generated module satisfies them; a test passes an object of
 * its own, so the JSON translation is tested without the native module.
 */
export interface SettingsStoreModule {
  create(dataDir: string): string;
  reload?(handle: string): string;
  snapshot(handle: string): string;
  get(handle: string, key: string): string;
  set(handle: string, key: string, valueJson: string): string;
  setMany(handle: string, patchJson: string): string;
  reset(handle: string, key: string): string;
  recent(handle: string, kind: string): string;
  addRecent(handle: string, kind: string, itemsJson: string): string;
  removeRecent(handle: string, kind: string, path: string): string;
  keymapOverrides(handle: string): string;
  languageTag(handle: string): string;
  resolveDataDir(explicit: string | null, env: string | null, host: string | null): string;
  destroy(handle: string): boolean;
}

/** The `player-core` `PlaylistSettings` members this bridge uses. */
export interface PlaylistSettingsModule {
  open(path: string, globalsJson: string): string;
  save(path: string, sessionJson: string, globalsJson: string): string;
}

/** The persisted settings store's port. */
export interface SettingsPort {
  /** Open the store for `dataDir` and answer its handle. */
  create(dataDir: string): string;
  /** Re-read `settings.json` from disk into this handle (optional on fakes). */
  reload?(handle: string): SettingsSnapshot;
  /** The snapshot (resolved settings + load warnings). */
  snapshot(handle: string): SettingsSnapshot;
  /** One setting's value in effect. */
  get(handle: string, key: string): unknown;
  /** Set one setting (validated by Rust; atomic write). */
  set(handle: string, key: string, value: unknown): SettingsMutation;
  /** Set several settings with one atomic write. */
  setMany(handle: string, patch: SettingsPatch): SettingsMutation;
  /** Drop one setting, so its default applies again. */
  reset(handle: string, key: string): SettingsMutation;
  /** A recent list, newest first. */
  recent(handle: string, kind: RecentKind): RecentEntry[];
  /** Add entries (newest batch order), capped and persisted. */
  addRecent(handle: string, kind: RecentKind, entries: RecentEntry[]): RecentEntry[];
  /** Drop one path from a recent list. */
  removeRecent(handle: string, kind: RecentKind, path: string): RecentEntry[];
  /** The user's keymap overrides for P1.7's `effectiveBindings`. */
  keymapOverrides(handle: string): Record<string, string[]>;
  /** The BCP 47 tag of `player/language`, `null` when unset. */
  languageTag(handle: string): string | null;
  /** Close the store. */
  destroy(handle: string): void;
}

/** The `.gpls` document port. */
export interface PlaylistPort {
  /** Open a playlist, answering the shell's pieces (or `ok: false`). */
  open(path: string, globals: SettingsPatch): PlaylistOpenResult;
  /** Write a playlist from a session, computing paths against `path`'s folder. */
  save(path: string, session: PlaylistSaveSession, globals: SettingsPatch): PlaylistSaveResult;
}

/** A JSON answer, or an `ok: false` envelope for a malformed one. */
function parse<T>(text: string, what: string): T & { ok?: boolean; error?: string } {
  try {
    return JSON.parse(text) as T & { ok?: boolean; error?: string };
  } catch (error) {
    return { ok: false, error: `${what} answered no JSON: ${String(error)}` } as T & {
      ok: false;
      error: string;
    };
  }
}

/** The snapshot a failed read answers, so a caller never has to null-check. */
function emptySnapshot(dataDir: string, error: string): SettingsSnapshot {
  return {
    dataDir,
    path: `${dataDir}/settings.json`,
    settings: {},
    warning: error,
    recoveredFromCorrupt: false,
    corruptBackup: null,
  };
}

/**
 * The production settings port: `player-core`'s `SettingsStore`.
 *
 * `module` is the injected seam for `settingsBridge.test.ts`; the app passes
 * nothing and gets the real module.
 */
export function rustSettingsPort(module?: SettingsStoreModule): SettingsPort {
  const store: SettingsStoreModule = module ?? SettingsStore;
  return {
    create: (dataDir) => store.create(dataDir),

    reload(handle) {
      const fn = store.reload;
      if (typeof fn !== "function") {
        return emptySnapshot("", "SettingsStore.reload is unavailable");
      }
      const answer = parse<SettingsSnapshot & { ok?: boolean }>(
        fn(handle),
        "SettingsStore.reload",
      );
      if (answer.ok === false) {
        return emptySnapshot("", answer.error ?? "the settings store could not be reloaded");
      }
      return answer;
    },

    snapshot(handle) {
      // Rust answers the snapshot itself (`{ok, dataDir, settings, …}`), not a
      // `{snapshot}` envelope.
      const answer = parse<SettingsSnapshot & { ok?: boolean }>(
        store.snapshot(handle),
        "SettingsStore.snapshot",
      );
      if (answer.ok === false) {
        return emptySnapshot("", answer.error ?? "the settings store could not be read");
      }
      return answer;
    },

    get(handle, key) {
      const answer = parse<{ value?: unknown }>(store.get(handle, key), "SettingsStore.get");
      return answer.ok ? answer.value : undefined;
    },

    set(handle, key, value) {
      return parse<SettingsMutation>(store.set(handle, key, JSON.stringify(value)), "SettingsStore.set");
    },

    setMany(handle, patch) {
      return parse<SettingsMutation>(store.setMany(handle, JSON.stringify(patch)), "SettingsStore.setMany");
    },

    reset(handle, key) {
      return parse<SettingsMutation>(store.reset(handle, key), "SettingsStore.reset");
    },

    recent(handle, kind) {
      const answer = parse<{ entries?: { path: string; opened_at?: number }[] }>(
        store.recent(handle, kind),
        "SettingsStore.recent",
      );
      if (!answer.ok || !Array.isArray(answer.entries)) return [];
      return answer.entries.map((entry) => ({
        path: entry.path,
        openedAt: Number(entry.opened_at ?? 0),
      }));
    },

    addRecent(handle, kind, entries) {
      const items = entries.map((entry) => ({ path: entry.path, opened_at: entry.openedAt }));
      const answer = parse<{ entries?: { path: string; opened_at?: number }[] }>(
        store.addRecent(handle, kind, JSON.stringify(items)),
        "SettingsStore.addRecent",
      );
      if (!answer.ok || !Array.isArray(answer.entries)) return [];
      return answer.entries.map((entry) => ({
        path: entry.path,
        openedAt: Number(entry.opened_at ?? 0),
      }));
    },

    removeRecent(handle, kind, path) {
      const answer = parse<{ entries?: { path: string; opened_at?: number }[] }>(
        store.removeRecent(handle, kind, path),
        "SettingsStore.removeRecent",
      );
      if (!answer.ok || !Array.isArray(answer.entries)) return [];
      return answer.entries.map((entry) => ({
        path: entry.path,
        openedAt: Number(entry.opened_at ?? 0),
      }));
    },

    keymapOverrides(handle) {
      const answer = parse<{ overrides?: Record<string, string[]> }>(
        store.keymapOverrides(handle),
        "SettingsStore.keymapOverrides",
      );
      return answer.ok && answer.overrides !== undefined ? answer.overrides : {};
    },

    languageTag(handle) {
      const answer = parse<{ tag?: string | null }>(
        store.languageTag(handle),
        "SettingsStore.languageTag",
      );
      return answer.ok && typeof answer.tag === "string" && answer.tag !== "" ? answer.tag : null;
    },

    destroy(handle) {
      store.destroy(handle);
    },
  };
}

/** The production document port: `player-core`'s `PlaylistSettings`. */
export function rustPlaylistPort(module?: PlaylistSettingsModule): PlaylistPort {
  const playlist: PlaylistSettingsModule = module ?? PlaylistSettings;
  return {
    open(path, globals) {
      const answer = parse<PlaylistOpenResult>(
        playlist.open(path, JSON.stringify(globals)),
        "PlaylistSettings.open",
      );
      if (!answer.ok) {
        return {
          ...emptyOpenResult(path),
          ok: false,
          error: answer.error ?? "the playlist could not be opened",
        };
      }
      return answer;
    },

    save(path, session, globals) {
      const answer = parse<PlaylistSaveResult>(
        playlist.save(path, JSON.stringify(session), JSON.stringify(globals)),
        "PlaylistSettings.save",
      );
      if (!answer.ok) {
        return { ok: false, error: answer.error ?? "the playlist could not be saved" };
      }
      return answer;
    },
  };
}

/** An empty open result, for a file that could not be read. */
export function emptyOpenResult(path: string, error?: string): PlaylistOpenResult {
  return {
    ok: error === undefined,
    error,
    path,
    baseDir: "",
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

/**
 * The data directory for this launch, from the values the shell has:
 * an explicit `--user-data-dir`, `NATIVEPLAYER_DATA_DIR`, else the host's own.
 *
 * `null` when none is given — a caller with no answer must not invent one, and
 * a test always passes its own temporary directory.
 */
export function resolveDataDir(
  explicit: string | null | undefined,
  envDir: string | null | undefined,
  hostDir: string | null | undefined,
  module?: Pick<SettingsStoreModule, "resolveDataDir">,
): string | null {
  const store = module ?? SettingsStore;
  const resolved = store.resolveDataDir(
    explicit ?? null,
    envDir ?? null,
    hostDir ?? null,
  );
  return resolved === "" ? null : resolved;
}
