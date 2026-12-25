// The playlist document session (P1.9, issue #15): the open file, the dirty
// baseline, Save/Save As and the dirty-guarded Open/Quit/Close flows.
//
// # Dirty tracking (ADR `0012`)
//
// `isDirty()` compares a **fingerprint** of the document's serializable state
// (videos, overrides, grid, bookmarks, lists, window state, snapshots) with the
// fingerprint taken at the last open/save. A revision counter is kept for
// diagnostics (`revision`/`savedRevision`), but it is *not* what answers
// `isDirty`: changing the fit from A to B and back to A is not a change to the
// document, and a revision counter would nag about it.
//
// Playback positions are **never** part of the fingerprint: a 200 ms position
// tick must not mark the document dirty (the issue's explicit case). When
// `playlist/save_position` is on, positions are snapshotted from the engine by
// the injected `snapshotPositions` **at save time only**, and written into the
// file through the codec's own `save_position` rule.
//
// # Save semantics
//
// - `Save`: writes to `currentPath`; while untitled, asks the save panel for a
//   name first (default from the first video's name, `Untitled.gpls` otherwise).
// - `Save As`: always asks for a name.
// - A cancelled panel or a failed write changes **nothing** and answers
//   `{ok: false}`; the dirty guard then aborts the pending action.
// - Paths are computed by Rust against the **target file's own folder**, so Save
//   As into another folder keeps pointing at the same media on disk.

import { signal } from "nsh";

import { guardUnsavedChanges } from "./unsavedFlow";
import type { SettingsController } from "./settingsController";
import type { PlaylistPort } from "./settingsBridge";
import type {
  PlaylistOpenResult,
  PlaylistPanelPort,
  PlaylistSaveResult,
  PlaylistSaveSession,
  PlaylistSessionState,
  PlaylistVideoEntry,
  SettingsNotice,
  SettingsPatch,
  UnsavedChangesMode,
  UnsavedPrompt,
  UnsavedPromptOutcome,
} from "./types";

/** Works out the save panel's default name from the document. */
export type DefaultNameResolver = (state: PlaylistSessionState) => string;

/** What the session needs from the shell. */
export interface PlaylistSessionDeps {
  /** The native panels (injected: tests never open one). */
  panel: PlaylistPanelPort;
  /** The `.gpls` codec port (Rust in production). */
  playlistPort: PlaylistPort;
  /** The settings controller (globals, the unsaved mode, save flags). */
  settings: SettingsController;
  /** Show a notice. */
  notify?: (notice: SettingsNotice) => void;
  /** The translated Save/Discard/Cancel prompt (injected). */
  prompt: UnsavedPrompt;
  /** Apply an opened playlist to the shell (cells, lists, bookmarks). */
  applyPlaylist?: (result: PlaylistOpenResult) => void;
  /** Positions at save time, `uri → milliseconds` (only read when asked). */
  snapshotPositions?: () => Record<string, number>;
  /** Quit the app (`Application.quit`), injected. */
  quit?: () => void;
  /** A playlist was opened (the recent lists listen). */
  onOpened?: (path: string) => void;
  /** A playlist was saved (the recent lists listen). */
  onSaved?: (path: string, isNewPath: boolean) => void;
  /** The save panel's default name; `defaultSaveName` unless a test overrides. */
  defaultName?: DefaultNameResolver;
  /** The translated prompt strings (i18n supplies them in production). */
  promptText?: (state: PlaylistSessionState) => { title: string; description: string };
  /** The translated notices (i18n supplies them in production). */
  texts?: SessionTexts;
}

/** The sentences the session shows, so its logic carries no English. */
export interface SessionTexts {
  remoteSkipped(count: number): string;
  missingSkipped(count: number): string;
  unreadableSkipped(count: number): string;
  playlistSaveFailed(error: string): string;
  playlistSaved(): string;
  playlistOpenFailed(error: string): string;
  missingFile(path: string): string;
}

/** The default English sentences (the dialog passes the translated ones). */
export const defaultSessionTexts: SessionTexts = {
  remoteSkipped: (count) =>
    `${count} network/streaming ${count === 1 ? "entry was" : "entries were"} skipped — local playback only.`,
  missingSkipped: (count) =>
    `${count} missing local ${count === 1 ? "file was" : "files were"} skipped (kept in the playlist file).`,
  unreadableSkipped: (count) =>
    `${count} unreadable ${count === 1 ? "entry was" : "entries were"} skipped.`,
  playlistSaveFailed: (error) => `The playlist could not be saved: ${error}`,
  playlistSaved: () => "Playlist saved.",
  playlistOpenFailed: (error) => `The playlist could not be opened: ${error}`,
  missingFile: (path) => `File missing: ${path}`,
};

/** The empty, untitled document. */
export function emptySessionState(): PlaylistSessionState {
  return {
    currentPath: null,
    baseDir: null,
    videos: [],
    preserved: [],
    overrides: {},
    gridState: {},
    bookmarks: [],
    lists: [],
    windowState: null,
    snapshots: null,
    revision: 0,
    savedRevision: 0,
    dirty: false,
  };
}

/** What an open or save answers to the caller (and to the action intents). */
export interface SessionActionResult {
  ok: boolean;
  cancelled?: boolean;
  error?: string;
  result?: PlaylistOpenResult | PlaylistSaveResult;
}

/** The document session. */
export interface PlaylistSession {
  /** The document's state (read it in a JSX binding). */
  state: () => PlaylistSessionState;
  /** Whether the document differs from what was opened/saved. */
  isDirty(): boolean;
  /** Recompute the dirty flag after a structural or settings change. */
  markChanged(): void;
  /**
   * A playback position arrived (every 200 ms). Deliberately does **not** mark
   * the document dirty; positions are read at save time.
   */
  notePlaybackTick(): void;
  /** Replace the videos (an add/remove/move is a structural change). */
  setVideos(videos: PlaylistVideoEntry[]): void;
  /** Record or change one playlist-scoped override. */
  setOverride(key: string, value: unknown): void;
  /** Drop one override, so the global setting applies again. */
  resetOverride(key: string): void;
  /** Whether the playlist overrides `key`. */
  isOverridden(key: string): boolean;
  /** The playlist's own value for `key` (`undefined` when it has none). */
  overrideValue(key: string): unknown;
  /** Replace the live grid state that a save dumps. */
  setGridState(gridState: Record<string, unknown>): void;
  /** The save panel's default name for an untitled document. */
  defaultSaveName(): string;
  /** Save to the current file, or ask for a name while untitled. */
  save(): Promise<PlaylistSaveResult>;
  /** Always ask for a name, then save. */
  saveAs(): Promise<PlaylistSaveResult>;
  /** Dirty-guarded Open Playlist… (the panel, the codec, the baseline). */
  open(): Promise<SessionActionResult>;
  /** Dirty-guarded open of a known path (a recent playlist). */
  openPath(path: string): Promise<SessionActionResult>;
  /** Dirty-guarded Quit: calls the injected `quit` only once, after a pass. */
  requestQuit(): Promise<void>;
  /** Dirty-guarded window close (the red button, `closeOnPress: false`). */
  requestClose(): Promise<void>;
  /** Dirty-guarded Close/New Playlist: an empty untitled document. */
  closePlaylist(): Promise<boolean>;
}

/** A filename made safe for a save panel's name field. */
export function sanitizeFileName(name: string): string {
  const trimmed = name.trim().replace(/\.(gpls|mp4|mkv|mov|avi|webm|m4v|mp3|flac|wav|m4a|ogg)$/i, "");
  const safe = trimmed.replace(/[/:\\\0]/g, "-").trim();
  return safe === "" ? "Untitled" : safe;
}

/** Add the `.gpls` extension when the panel left it out. */
export function ensureGplsExtension(path: string): string {
  return path.toLowerCase().endsWith(".gpls") ? path : `${path}.gpls`;
}

/** The last path component of a `/`-separated path. */
function fileNameOf(path: string): string {
  const parts = path.split("/");
  return parts[parts.length - 1] ?? path;
}

/** Deterministic JSON: object keys sorted, so a fingerprint never drifts. */
export function stableStringify(value: unknown): string {
  if (value === null || typeof value !== "object") return JSON.stringify(value) ?? "null";
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(",")}]`;

  const entries = Object.entries(value as Record<string, unknown>)
    .filter(([, item]) => item !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));

  return `{${entries.map(([key, item]) => `${JSON.stringify(key)}:${stableStringify(item)}`).join(",")}}`;
}

/** The document's relevant state, without anything transient. */
export function documentFingerprint(state: PlaylistSessionState): string {
  const videos = state.videos.map((video) => {
    const { current_position: _position, playback_state: _playback, ...rest } = video;
    return rest;
  });

  return stableStringify({
    videos,
    preserved: state.preserved,
    overrides: state.overrides,
    gridState: state.gridState,
    bookmarks: state.bookmarks,
    lists: state.lists,
    windowState: state.windowState,
    snapshots: state.snapshots,
  });
}

/** Build the session. */
export function createPlaylistSession(deps: PlaylistSessionDeps): PlaylistSession {
  const notify = deps.notify ?? (() => {});
  const texts = deps.texts ?? defaultSessionTexts;

  const state = signal<PlaylistSessionState>(emptySessionState());
  let baseline = documentFingerprint(state());

  // One flag for both entry points (the red button and the Quit command): a
  // second signal while a prompt is up, or after the app was told to quit, is a
  // no-op, so the user is never asked twice.
  let quitInFlight = false;

  /** Publish a state and keep the dirty flag in step with the baseline. */
  function publish(next: PlaylistSessionState): void {
    next.dirty = documentFingerprint(next) !== baseline;
    state.set(next);
  }

  /** Record the current document as the reference point (after open/save). */
  function resetBaseline(next: PlaylistSessionState): void {
    baseline = documentFingerprint(next);
    next.dirty = false;
    next.savedRevision = next.revision;
    state.set(next);
  }

  function currentMode(): UnsavedChangesMode {
    const value = deps.settings.value("playlist/unsaved_changes");
    return value === "discard" || value === "auto_save_discard" || value === "auto_save_ask"
      ? value
      : "ask";
  }

  /** Ask the injected prompt, normalizing anything else to "cancel". */
  async function promptConfirm(): Promise<UnsavedPromptOutcome> {
    const text = deps.promptText?.(state()) ?? {
      title: "Save changes to the playlist?",
      description: "Your changes will be lost if you don't save them.",
    };
    const answer = await deps.prompt(text);
    return answer === "save" || answer === "discard" ? answer : "cancel";
  }

  /** The dirty guard over this document. */
  async function guard(): Promise<{ proceed: boolean }> {
    return guardUnsavedChanges({
      isDirty: session.isDirty(),
      mode: currentMode(),
      hasPath: state().currentPath !== null,
      promptConfirm,
      savePlaylist: () => session.save(),
    });
  }

  /** The document a save writes, with positions read at this moment. */
  function buildSaveSession(): PlaylistSaveSession {
    const current = state();
    const positions =
      deps.settings.bool("playlist/save_position") && deps.snapshotPositions !== undefined
        ? deps.snapshotPositions()
        : {};

    const videos = current.videos.map((video) => {
      const position = positions[video.uri];
      return position === undefined
        ? video
        : { ...video, current_position: Math.max(0, Math.round(position)) };
    });

    return {
      videos,
      overrides: current.overrides,
      gridState: current.gridState,
      preserved: current.preserved,
      bookmarks: current.bookmarks,
      lists: current.lists,
      windowState: current.windowState,
      snapshots: current.snapshots,
    };
  }

  /** Add the opened documents' notices, translated from their counts. */
  function reportNotices(result: PlaylistOpenResult): void {
    if (result.skippedRemoteCount > 0) {
      notify({ kind: "info", message: texts.remoteSkipped(result.skippedRemoteCount) });
    }
    if (result.report.skippedMissingLocal.length > 0) {
      notify({ kind: "warning", message: texts.missingSkipped(result.report.skippedMissingLocal.length) });
    }
    const unreadable = result.report.skippedInvalid + result.report.skippedLists.length;
    if (unreadable > 0) {
      notify({ kind: "warning", message: texts.unreadableSkipped(unreadable) });
    }
  }

  /** Open a path with no guard (the guard has already passed). */
  function openDirect(path: string): SessionActionResult {
    const result = deps.playlistPort.open(path, deps.settings.globals());
    if (!result.ok) {
      notify({ kind: "error", message: texts.playlistOpenFailed(result.error ?? "") });
      return { ok: false, error: result.error };
    }

    const revision = state().revision + 1;
    const next: PlaylistSessionState = {
      currentPath: path,
      baseDir: result.baseDir,
      videos: result.videos,
      preserved: result.preserved,
      overrides: result.overrides,
      gridState: result.gridState,
      bookmarks: result.bookmarks,
      lists: result.lists,
      windowState: result.windowState,
      snapshots: result.snapshots,
      revision,
      savedRevision: revision,
      dirty: false,
    };

    // The shell applies the videos/lists/bookmarks first, then the baseline is
    // reset — a clean file must never open dirty (the upstream regression).
    deps.applyPlaylist?.(result);
    resetBaseline(next);
    deps.onOpened?.(path);
    reportNotices(result);

    return { ok: true, result };
  }

  const session: PlaylistSession = {
    state,

    isDirty() {
      return documentFingerprint(state()) !== baseline;
    },

    markChanged() {
      const current = state();
      publish({ ...current, revision: current.revision + 1 });
    },

    notePlaybackTick() {
      // Deliberately nothing: a position tick is not a document change. `state`
      // is not touched at all, so no binding re-runs 50 times a minute either.
    },

    setVideos(videos) {
      const current = state();
      publish({ ...current, videos, revision: current.revision + 1 });
    },

    setOverride(key, value) {
      const current = state();
      publish({
        ...current,
        overrides: { ...current.overrides, [key]: value },
        revision: current.revision + 1,
      });
    },

    resetOverride(key) {
      const current = state();
      const overrides: SettingsPatch = { ...current.overrides };
      delete overrides[key];
      publish({ ...current, overrides, revision: current.revision + 1 });
    },

    isOverridden(key) {
      return key in state().overrides;
    },

    overrideValue(key) {
      return state().overrides[key];
    },

    setGridState(gridState) {
      const current = state();
      publish({ ...current, gridState, revision: current.revision + 1 });
    },

    defaultSaveName() {
      if (deps.defaultName !== undefined) return deps.defaultName(state());

      const first = state().videos[0];
      const name =
        first === undefined
          ? "Untitled"
          : sanitizeFileName(
              typeof first.title === "string" && first.title !== ""
                ? first.title
                : fileNameOf(first.uri),
            );

      return `${name}.gpls`;
    },

    async save() {
      // Whatever the settings dialog has pending must land before the file is
      // written from those settings.
      deps.settings.flush();

      const isNewPath = state().currentPath === null;
      let path = state().currentPath;

      if (path === null) {
        path = await deps.panel.savePlaylist(session.defaultSaveName());
        if (path === null) return { ok: false, cancelled: true };
      }

      path = ensureGplsExtension(path);
      const result = deps.playlistPort.save(path, buildSaveSession(), deps.settings.globals());

      if (!result.ok) {
        notify({ kind: "error", message: texts.playlistSaveFailed(result.error ?? "") });
        return result;
      }

      const current = state();
      const next: PlaylistSessionState = {
        ...current,
        currentPath: path,
        baseDir: result.baseDir ?? current.baseDir,
        revision: current.revision,
        savedRevision: current.revision,
      };
      resetBaseline(next);
      deps.onSaved?.(path, isNewPath);
      notify({ kind: "info", message: texts.playlistSaved() });

      return result;
    },

    async saveAs() {
      deps.settings.flush();

      const chosen = await deps.panel.savePlaylist(session.defaultSaveName());
      if (chosen === null) return { ok: false, cancelled: true };

      const path = ensureGplsExtension(chosen);
      const result = deps.playlistPort.save(path, buildSaveSession(), deps.settings.globals());

      if (!result.ok) {
        notify({ kind: "error", message: texts.playlistSaveFailed(result.error ?? "") });
        return result;
      }

      const current = state();
      const next: PlaylistSessionState = {
        ...current,
        currentPath: path,
        baseDir: result.baseDir ?? current.baseDir,
        savedRevision: current.revision,
      };
      resetBaseline(next);
      deps.onSaved?.(path, true);
      notify({ kind: "info", message: texts.playlistSaved() });

      return result;
    },

    async open() {
      const decision = await guard();
      if (!decision.proceed) return { ok: false, cancelled: true };

      const path = await deps.panel.pickPlaylist();
      if (path === null) return { ok: false, cancelled: true };

      return openDirect(path);
    },

    async openPath(path) {
      const decision = await guard();
      if (!decision.proceed) return { ok: false, cancelled: true };

      return openDirect(path);
    },

    async requestQuit() {
      if (quitInFlight) return;
      quitInFlight = true;

      const decision = await guard();
      if (!decision.proceed) {
        quitInFlight = false;
        return;
      }

      // Stays true: after `Application.quit()` a second signal is a no-op.
      deps.quit?.();
    },

    async requestClose() {
      await session.requestQuit();
    },

    async closePlaylist() {
      const decision = await guard();
      if (!decision.proceed) return false;

      const next = emptySessionState();
      next.revision = state().revision + 1;
      resetBaseline(next);
      return true;
    },
  };

  return session;
}
