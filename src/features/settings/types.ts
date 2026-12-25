// The settings feature's types (P1.9, issue #15).
//
// The Rust side (`ext/player-core/src/settings/`) owns the settings file, the
// three-tier precedence and the `.gpls` document; these interfaces are the
// JSON shapes it answers and the injected ports the shell supplies. Keeping
// them in one file means the controller, the dialog, the document session and
// the tests all speak the same names.

/** What closing a playlist with unsaved changes does (upstream's four modes). */
export type UnsavedChangesMode = "ask" | "discard" | "auto_save_discard" | "auto_save_ask";

/** One recent entry (`{path, openedAt}`; Rust stores `opened_at`). */
export interface RecentEntry {
  /** The canonical absolute local path. */
  path: string;
  /** When it was last opened, in epoch milliseconds. */
  openedAt: number;
}

/** A recent entry as a menu shows it. */
export interface RecentEntryView extends RecentEntry {
  /** Whether the file is there now (the caller's injected `fileExists`). */
  exists: boolean;
}

/** The store's snapshot: the resolved settings plus any load warning. */
export interface SettingsSnapshot {
  /** Where the store writes (`…/settings.json`). */
  dataDir: string;
  /** The settings file's path. */
  path: string;
  /** Every setting in effect, keyed by upstream's own string. */
  settings: Record<string, unknown>;
  /** A non-blocking notice from the load, `null` when clean. */
  warning: string | null;
  /** A corrupt file was moved aside and the defaults are in use. */
  recoveredFromCorrupt: boolean;
  /** Where the corrupt file was kept, when it was. */
  corruptBackup: string | null;
}

/** The answer to a settings mutation. */
export interface SettingsMutation {
  ok: boolean;
  snapshot?: SettingsSnapshot;
  error?: string | null;
}

/** What `setMany`/`set` accept: setting key → JSON value. */
export type SettingsPatch = Record<string, unknown>;

/** A notice the shell shows (never a native notification from a test). */
export interface SettingsNotice {
  /** `error` for a failed write, `warning` for a recovered file, `info` else. */
  kind: "error" | "warning" | "info";
  /** The sentence to show, in the user's language. */
  message: string;
}

/** A video entry in a `.gpls` document session (absolute path + explicit fields). */
export interface PlaylistVideoEntry {
  /** The absolute local path (or a streaming URL, kept but never played). */
  uri: string;
  /** The cell's title, when the file stores one. */
  title?: string;
  /** Everything else the entry explicitly stores (`rate`, `volume`, …). */
  [field: string]: unknown;
}

/** The report a `.gpls` open answers. */
export interface PlaylistLoadReport {
  loadedCount: number;
  skippedNonLocal: string[];
  skippedMissingLocal: string[];
  skippedInvalid: number;
  skippedLists: string[];
  notice: string | null;
}

/** The save flags a `.gpls` puts in effect (its own, else the global setting). */
export interface PlaylistSaveFlags {
  position: boolean;
  state: boolean;
  window: boolean;
  pathsRelative: boolean;
}

/** What opening a `.gpls` answers (Rust `PlaylistSettings.open`). */
export interface PlaylistOpenResult {
  ok: boolean;
  error?: string;
  path: string;
  baseDir: string;
  /** The playlist's own overrides (`playlist/…` and `video_defaults/…`). */
  overrides: SettingsPatch;
  /** The videos, absolute and explicit, as the file would write them. */
  videos: PlaylistVideoEntry[];
  /** The entries preserved for a missing local file (written back on save). */
  preserved: PlaylistVideoEntry[];
  gridState: Record<string, unknown>;
  bookmarks: unknown[];
  lists: unknown[];
  windowState: unknown;
  snapshots: unknown;
  saveFlags: PlaylistSaveFlags;
  report: PlaylistLoadReport;
  /** How many non-local (`http(s)://`) entries the file holds. */
  skippedRemoteCount: number;
}

/** What writing a `.gpls` answers (Rust `PlaylistSettings.save`). */
export interface PlaylistSaveResult {
  ok: boolean;
  cancelled?: boolean;
  error?: string;
  path?: string;
  baseDir?: string;
  videoCount?: number;
  preservedCount?: number;
}

/** The document a save writes (Rust `PlaylistSettings.save`'s session). */
export interface PlaylistSaveSession {
  videos: PlaylistVideoEntry[];
  overrides: SettingsPatch;
  gridState: Record<string, unknown>;
  preserved: PlaylistVideoEntry[];
  bookmarks: unknown[];
  lists: unknown[];
  windowState: unknown;
  snapshots: unknown;
}

/** The user's answer to the unsaved-changes prompt. */
export type UnsavedPromptOutcome = "cancel" | "discard" | "save";

/** Where the document stands, as the shell reads it. */
export interface PlaylistSessionState {
  /** The file the document is saved to, `null` while untitled. */
  currentPath: string | null;
  /** The folder the current file was opened from (Save's base). */
  baseDir: string | null;
  /** The videos in the document, in file order. */
  videos: PlaylistVideoEntry[];
  /** The preserved entries (a missing local file, kept for the next save). */
  preserved: PlaylistVideoEntry[];
  /** The playlist's own overrides. */
  overrides: SettingsPatch;
  /** The live grid state to dump on save. */
  gridState: Record<string, unknown>;
  bookmarks: unknown[];
  lists: unknown[];
  windowState: unknown;
  snapshots: unknown;
  /** Bumped by every structural/setting change (diagnostics, not `isDirty`). */
  revision: number;
  /** The revision that was last saved/opened. */
  savedRevision: number;
  /** Whether the document differs from what was last saved/opened. */
  dirty: boolean;
}

/** The native panels the session needs (injected: tests never open one). */
export interface PlaylistPanelPort {
  /** The open panel filtered to `.gpls`; `null` when the user cancels. */
  pickPlaylist(): Promise<string | null>;
  /** The save panel; `null` when the user cancels. */
  savePlaylist(defaultName: string): Promise<string | null>;
}

/** What the session's dirty guard and prompts need. */
export interface UnsavedPrompt {
  /** Ask, resolving the user's answer; never opens a modal in a test. */
  (request: { title: string; description: string }): Promise<UnsavedPromptOutcome>;
}

/** The result of the dirty guard. */
export interface UnsavedGuardResult {
  proceed: boolean;
  /** The user chose Discard (or the mode discards): nothing was saved. */
  discarded?: boolean;
  /** The user chose Save and the save succeeded. */
  saved?: boolean;
  /** The save was cancelled or failed, so the pending action was aborted. */
  abortedBySave?: boolean;
}
