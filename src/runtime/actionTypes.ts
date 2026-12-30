// The actions registry's types and the one keystroke normalizer (P1.7,
// issue #13).
//
// Everything here is **pure**: no signals, no native module calls, no
// translation at import time. `src/runtime/actions.ts` builds the manifest
// from these types, `src/runtime/actionMenus.ts` turns a state snapshot into
// native menu items, and `src/runtime/actionKeymap.ts` binds the keyboard.
// Keeping the types apart means the menu builder, the dispatcher and the
// tests import shapes only, never the live store.

import type { MenuItem } from "nsh/desktop";

/**
 * Where an action appears in the application menu. Matches the issue's
 * category list; `help` carries the Help menu's two items and `file` the
 * App menu's own entries (About/Settings/Quit), documented in ADR `0011`.
 */
export type ActionCategory =
  | "file"
  | "playback"
  | "video"
  | "audio"
  | "subtitles"
  | "playlist"
  | "window"
  | "view"
  | "help";

/**
 * What an action acts on (SPEC §5.5):
 *
 * - `active`: the Active Cell (menu bar transport, keyboard transport).
 * - `all`: every open, video-bearing cell (Pause All, grid-wide toggles).
 * - `contextCell`: the cell a context menu was opened on. The caller passes
 *   it explicitly; it never falls back to the active cell, so a menu on B can
 *   never touch A.
 * - `none`: app-level (open panels, settings, window state).
 */
export type ActionTarget = "active" | "all" | "contextCell" | "none";

/** One audio or subtitle track a cell can choose. */
export interface TrackInfo {
  /** The mpv track id. */
  id: number;
  /** The label the menu shows (`English`, `Commentary`, a file name). */
  label: string;
  /** The language tag, when known. */
  language?: string | null;
}

/** A cell's view mode (`params/static.py` `ViewMode` values). */
export type CellViewMode = "fill" | "fit" | "stretch";

/** A cell's picture transform (`params/static.py` `Transform` values). */
export type CellTransform =
  | "none"
  | "rotate_90"
  | "rotate_180"
  | "rotate_270"
  | "hflip"
  | "vflip"
  | "transpose"
  | "antitranspose";

/** The grid modes P1.7 wires (`layout/state.rs` `LayoutAction::SetMode`). */
export type GridMode = "auto_rows" | "auto_cols" | "auto_shapes" | "fixed";

/** The seek-sync states (`params/static.py` `SeekSyncMode`). */
export type SeekSyncMode = "disabled" | "percent" | "timecode";

/**
 * One cell as the action registry sees it.
 *
 * The engine owns playback; this is the snapshot the shell builds from the
 * roster (`SessionSummary`) plus the small pieces TSX owns (view mode,
 * aspect ratio, transform, scale, loop points). The registry only reads it.
 */
export interface CellActionState {
  /** The slot's stable id (also its `gtestID` in the grid). */
  id: string;
  /** Whether a video session is open in the slot. */
  hasVideo: boolean;
  /** `playing`, `paused` or `stopped` (the engine's `playback`). */
  playback: "playing" | "paused" | "stopped";
  /** Whether the file can be paused/played (upstream `is_active_pausable`). */
  pausable: boolean;
  /** Whether the file can seek (upstream `is_active_seekable`). */
  seekable: boolean;
  /** Duration in milliseconds (`0` until known). */
  durationMs: number;
  /** Position in milliseconds. */
  positionMs: number;
  /** Playback rate. */
  rate: number;
  /** Requested volume in percent. */
  volumePercent: number;
  /** The volume cap: 100, 150 or 200. */
  volumeMaxPercent: number;
  /** Whether the cell is muted. */
  muted: boolean;
  /** The picture's view mode. */
  viewMode: CellViewMode;
  /** The aspect ratio override, `null` for the file's own. */
  aspectRatio: string | null;
  /** The picture transform. */
  transform: CellTransform;
  /** The picture's anchor position (`center`, `top-left`, …), `null` for the
   * renderer's default. */
  anchor: string | null;
  /** The picture zoom (`1` is whole). */
  scale: number;
  /** The A-B loop range, in milliseconds. */
  loopStartMs: number | null;
  loopEndMs: number | null;
  /** The end-of-file action (`loop_file`, `next_file`, `pause`, …). */
  endAction: string;
  /** The cell's audio tracks (empty until the shell supplies them). */
  audioTracks: TrackInfo[];
  /** The chosen audio track id, `null` for the file's own. */
  audioTrack: number | null;
  /** The cell's subtitle tracks. */
  subtitleTracks: TrackInfo[];
  /** The chosen subtitle track id, `null` for none. */
  subtitleTrack: number | null;
  /** A friendly error when the cell failed, `null` when healthy. */
  error: string | null;
}

/** Grid-wide state the menus read (`GridLayoutSnapshot`). */
export interface GridActionState {
  /** The `.gpls` mode string. */
  mode: string;
  /** The mode actually laid out. */
  resolvedMode: string;
  /** Fill Gaps (upstream `grid_fit`). */
  isFit: boolean;
  /** Link Rows (upstream `grid_link`). */
  isLinked: boolean;
  /** The Auto grid's videos per line (`0` for Automatic). */
  size: number;
  /** The Fixed grid's rows and columns. */
  rows: number;
  cols: number;
}

/** Single Mode's state the menus read. */
export interface SingleModeActionState {
  /** Whether Single Mode is on. */
  active: boolean;
  /** The video shown big, when any. */
  videoId: string | null;
}

/**
 * Everything the action registry reads. Built by
 * `activeCellStore.actionStateSnapshot()`; tests may build one by hand.
 */
export interface ActionContextState {
  /** The Active Cell, `null` on an empty grid. */
  activeCellId: string | null;
  /** Every slot id, in layout order (empty slots included). */
  order: string[];
  /** Per-slot state, by slot id. */
  cells: Record<string, CellActionState | undefined>;
  /** Whether a playlist file was opened. */
  playlistLoaded: boolean;
  /** Whether the playlist has unsaved changes (Save's enablement). */
  playlistChanged: boolean;
  /** The grid's state. */
  grid: GridActionState;
  /** Single Mode. */
  singleMode: SingleModeActionState;
  /** Show the active cell's border (upstream `show_overlay_border`). */
  showOverlayBorder: boolean;
  /** Show grid lines (upstream `show_grid_lines`). */
  showGridLines: boolean;
  /** When a cell's overlay shows (`overlay_show`; the P1.6 overlay rules
   * read it, P1.7 wires the menu). */
  overlayShow: "pointer" | "always" | "never";
  /** Pause/play sync (`playlist/pause_sync`). */
  pauseSync: boolean;
  /** Rate sync (`playlist/rate_sync`). */
  rateSync: boolean;
  /** Zoom and position sync (`playlist/view_sync`). */
  viewSync: boolean;
  /** The seek sync mode. */
  seekSyncMode: SeekSyncMode;
  /** The window is full screen. */
  fullscreen: boolean;
  /** The window floats above other apps. */
  alwaysOnTop: boolean;
}

/** The state a fresh snapshot starts from (a grid with no cells). */
export function emptyActionContextState(): ActionContextState {
  return {
    activeCellId: null,
    order: [],
    cells: {},
    playlistLoaded: false,
    playlistChanged: false,
    grid: {
      mode: "auto_rows",
      resolvedMode: "auto_rows",
      isFit: true,
      isLinked: true,
      size: 0,
      rows: 3,
      cols: 3,
    },
    singleMode: { active: false, videoId: null },
    showOverlayBorder: true,
    showGridLines: true,
    overlayShow: "pointer",
    pauseSync: false,
    rateSync: false,
    viewSync: false,
    seekSyncMode: "disabled",
    fullscreen: false,
    alwaysOnTop: false,
  };
}

/** The default per-cell state (a slot with no video). */
export function defaultCellActionState(id: string): CellActionState {
  return {
    id,
    hasVideo: false,
    playback: "stopped",
    pausable: false,
    seekable: false,
    durationMs: 0,
    positionMs: 0,
    rate: 1,
    volumePercent: 100,
    volumeMaxPercent: 100,
    muted: false,
    viewMode: "fit",
    aspectRatio: null,
    transform: "none",
    anchor: null,
    scale: 1,
    loopStartMs: null,
    loopEndMs: null,
    endAction: "pause",
    audioTracks: [],
    audioTrack: null,
    subtitleTracks: [],
    subtitleTrack: null,
    error: null,
  };
}

/**
 * The engine commands an action may run. The shell adapts
 * `src/runtime/engineStore.ts`'s `engineCommands` to this interface; tests
 * pass a recording stand-in, so **no test ever opens a session**.
 */
export interface ActionEngine {
  /** Start/resume the cell's session. */
  play(id: string): void;
  /** Pause the cell's session. */
  pause(id: string): void;
  /** Flip pause. */
  togglePause(id: string): void;
  /** Stop, keeping the file loaded. */
  stop(id: string): void;
  /**
   * Seek by a relative number of milliseconds (`deltaMs` is ms, never seconds).
   * The shell adapter owning a session must forward `exact` explicitly to
   * `PlayerEngine.seekRelative(id, deltaMs, exact)`: pass `false` for upstream's
   * keyframe-relative default seek and `true` only for exact seeks.
   */
  seekRelative(id: string, deltaMs: number): void;
  /** Set the requested volume in percent. */
  setVolumePercent(id: string, percent: number): void;
  /** Set the volume cap. */
  setVolumeMax(id: string, percent: number): void;
  /** Mute or unmute. */
  setMuted(id: string, muted: boolean): void;
  /** Flip mute. */
  toggleMute(id: string): void;
  /** Set the playback rate (the engine clamps it). */
  setRate(id: string, rate: number): void;
  /** Store the A-B loop range (`null` clears a side). */
  setLoopRange(id: string, startMs: number | null, endMs: number | null): void;
  /** Clear both loop bounds. */
  clearLoop(id: string): void;
  /** Set the end-of-file action. */
  setEndAction(id: string, action: string): void;
  /** Select an audio or subtitle track (`null` disables it). */
  selectTrack(id: string, kind: "audio" | "subtitle", trackId: number | null): void;
}

/**
 * The shell-level things an action can ask for that are not engine commands:
 * native panels, dialogs, window state and the app menu's own items.
 *
 * Every one is **injected** by the shell that mounts the player. Tests pass
 * recording stand-ins, so no automated run ever opens a file panel, a modal
 * or a browser. A missing intent is a no-op (the action still counts as
 * dispatched and still ran its enablement guard).
 */
export interface ActionIntents {
  /** File > Open Files… (the shell calls `Panel.pickVideos` / intake). */
  openFiles(): void | Promise<void>;
  /** File > Open Folder… (`Panel.pickFolder`). */
  openFolder(): void | Promise<void>;
  /** File > Open Playlist… (`Panel.pickPlaylist` + the codec). */
  openPlaylist(): void | Promise<void>;
  /** File > Save Playlist (`Panel.savePlaylist` + the writer). */
  savePlaylist(): void | Promise<void>;
  /** File > Save Playlist As… */
  savePlaylistAs(): void | Promise<void>;
  /** Close one cell's video (the shell closes its session, then calls
   * `activeCellStore.onCellClosed`). */
  closeCell(cellId: string): void;
  /** Close every cell (`Library.closeAll`). */
  closeAllCells(): void;
  /** Open the Settings dialog (P1.9). */
  openSettings(): void;
  /** Open the About dialog (P1.9/P3.4). */
  openAbout(): void;
  /** Ask for updates (P3.8; a placeholder until the real updater). */
  checkForUpdates(): void;
  /** Report an issue (the shell calls `openUrl` at its level; tests never
   * open a browser). */
  reportIssue(): void;
  /** Enter or leave full screen (`WindowRef`). */
  setFullscreen(fullscreen: boolean): void;
  /** Minimize the window. */
  minimizeWindow(): void;
  /** Zoom the window. */
  zoomWindow(): void;
  /** Float the window above other apps (`WindowRef.set`). */
  setAlwaysOnTop(alwaysOnTop: boolean): void;
  /** Quit through the unsaved-changes flow (P1.9), never `role: "quit"`. */
  requestQuit(): void;
  /** Play the next file of a cell's list (the shell runs the navigation). */
  nextFile(cellId: string): void;
  /** Play the previous file of a cell's list. */
  previousFile(cellId: string): void;
  /** Apply a per-cell picture change the renderer owns (view mode, aspect
   * ratio, transform, zoom). P1.7 wires the menu; the picture state arrives
   * with the player shell. */
  setCellPicture(cellId: string, patch: CellPicturePatch): void;
  /** Choose an external subtitle file with the shell's own panel and add it
   * to the cell. P1.7 proves the route; P2.2 wires the `sub-add` command. */
  loadExternalSubtitle(cellId: string): void;
  /** Apply a `GridEngine.apply` action (mode, size, fit, link). */
  applyLayout(actionJson: string): void;
  /** Enter or leave Single Mode for a cell (the layout engine's action). */
  setSingleMode(cellId: string | null): void;
  /** Toggle one of the menu-owned view settings (`showOverlayBorder`,
   * `showGridLines`, `pauseSync`, `rateSync`, `viewSync`, `seekSyncMode`). */
  setViewSetting(setting: ActionViewSetting, value: boolean | string): void;
  /** Open the Parameters inspector (P2.2; P1.7 does not add a menu item). */
  openParameters(cellId: string | null): void;
}

/** A per-cell picture change (`video.*` actions). */
export interface CellPicturePatch {
  /** The new view mode. */
  viewMode?: CellViewMode;
  /** The new aspect ratio (`null` restores the file's own). */
  aspectRatio?: string | null;
  /** The new transform. */
  transform?: CellTransform;
  /** The new anchor position. */
  anchor?: string | null;
  /** The new zoom (`1` is whole). */
  scale?: number;
}

/** The menu-owned settings `setViewSetting` writes. */
export type ActionViewSetting =
  | "showOverlayBorder"
  | "showGridLines"
  | "overlayShow"
  | "pauseSync"
  | "rateSync"
  | "viewSync"
  | "seekSyncMode";

/** One dispatch's inputs beyond the action id. */
export interface DispatchOptions {
  /** The cell a context menu was opened on (`target: "contextCell"`). */
  targetCellId?: string;
  /** The same, under the name handlers use (`contextCellId`). */
  contextCellId?: string;
  /** A dynamic argument: the audio/subtitle track, the aspect ratio, the
   * transform, the grid mode, the seek-sync mode or the volume cap. */
  value?: string | number;
  /** A dynamic track id (`null` clears the track). */
  trackId?: number | null;
}

/** What one dispatch did — the deterministic answer tests assert. */
export interface DispatchResult {
  /** The action that was asked for. */
  actionId: string;
  /** Whether its handler ran. */
  dispatched: boolean;
  /** Why it did not run: `disabled` (hidden/disabled in the menu), `no-target`
   * (an active/context target with no cell), `unknown` (no such action). */
  reason: "ok" | "disabled" | "no-target" | "unknown";
  /** The cells it ran on, in resolution order. */
  targetCellIds: string[];
}

/** The injected, test-replaceable surroundings of a dispatch. */
export interface ActionContext {
  /** The current snapshot (read at dispatch and menu-build time). */
  state(): ActionContextState;
  /** The typed engine commands; tests pass a recording stand-in. */
  engine?: Partial<ActionEngine>;
  /** The shell's UI intents; every one is optional. */
  intents?: Partial<ActionIntents>;
  /** A translation function applied to English source strings **at render
   * time**. Default: identity (P3.4 adds the real bundles). */
  translate?: (source: string) => string;
  /** Called after every dispatch with the action and the cells it ran on.
   * The preview's dispatch counter proves single execution. */
  observe?: (actionId: string, targetCellIds: string[], result: DispatchResult) => void;
  /** Optional live seek step sizes in milliseconds (falls back to `SEEK_STEP_MS`). */
  seekStepsMs?: () => { short: number; medium: number; long: number };
}

/** A native menu item, re-exported so feature code imports one type. */
export type ActionMenuItem = MenuItem;

/** A keystroke's modifiers in the order NSH prints them. */
const MODIFIER_ORDER = ["mod", "ctrl", "alt", "shift"] as const;

/** The NSH keystroke a Qt modifier name becomes. */
const QT_MODIFIERS: Record<string, string> = {
  // Qt's portable "Ctrl" is Command on macOS (the modifier a QKeySequence
  // prints as ⌘); "Meta" is the physical Control key there
  // (`gridplayer/utils/keymap.py:73-77,95-101`: "on macOS it is the Control
  // key, with which a click is a right click").
  Ctrl: "mod",
  Control: "mod",
  Cmd: "mod",
  Command: "mod",
  Meta: "ctrl",
  Alt: "alt",
  Option: "alt",
  Shift: "shift",
};

/** The NSH key name a Qt key name becomes. */
const QT_KEYS: Record<string, string> = {
  Space: "space",
  Esc: "escape",
  Escape: "escape",
  Return: "enter",
  Enter: "enter",
  Tab: "tab",
  Backspace: "backspace",
  Del: "delete",
  Delete: "delete",
  Insert: "insert",
  Up: "up",
  Down: "down",
  Left: "left",
  Right: "right",
  Home: "home",
  End: "end",
  PgUp: "pageup",
  PageUp: "pageup",
  PgDown: "pagedown",
  PageDown: "pagedown",
  // The key that types `=` without Shift: NSH names the key "plus" and
  // notes `plus` (`=`) in its keystroke grammar.
  "-": "minus",
  "=": "plus",
};

/**
 * Translates an upstream Qt portable shortcut (`"Ctrl+Space"`,
 * `"Ctrl+Shift+]"`, `"+"`, `"*"`, `"F6"`) to NSH's keystroke syntax
 * (`"mod+space"`, `"mod+shift+]"`, `"shift+plus"`, `"shift+8"`, `"f6"`).
 *
 * Verified rules:
 *
 * - Qt portable `Ctrl` is macOS **Command** → NSH `mod`; Qt `Meta` is macOS
 *   **Control** → NSH `ctrl` (`gridplayer/utils/keymap.py:73-77,95-101`).
 * - NSH keys are "the character a key types on the US layout without Shift"
 *   (`.nsh/types/nsh/index.d.ts`, `Keymap`), so Qt's `+` (Shift+`=`) is
 *   `shift+plus`, `*` (Shift+8) is `shift+8`, and `[`, `]`, `'`, `;`, `,`,
 *   `.`, `/`, `-` stay themselves.
 * - A capital letter is the same key, not Shift (`"N"` → `"n"`), per the
 *   same grammar.
 *
 * Throws a `TypeError` for a shortcut this grammar cannot express — upstream
 * input is external data, and silently binding something else would be worse
 * than a test failure.
 */
export function toNshKeystroke(qtShortcut: string): string {
  const text = qtShortcut.trim();
  if (text === "") {
    throw new TypeError("an empty shortcut is not a keystroke");
  }

  const parts = text.split("+");
  let key: string;
  if (parts.length > 1 && parts[parts.length - 1] === "") {
    // A trailing `+` is the `+` key itself ("Ctrl++", "Shift++", "+"): its
    // split leaves two empty parts after the modifiers. One is an empty key
    // ("Ctrl+"), which is not a shortcut.
    parts.pop();
    if (parts.length > 0 && parts[parts.length - 1] === "") {
      while (parts.length > 0 && parts[parts.length - 1] === "") parts.pop();
      key = "+";
    } else {
      key = "";
    }
  } else {
    key = parts.pop() ?? "";
  }

  const modifiers = new Set<string>();
  for (const part of parts) {
    const modifier = QT_MODIFIERS[part];
    if (modifier === undefined) {
      throw new TypeError(`unknown Qt modifier ${part} in ${JSON.stringify(qtShortcut)}`);
    }
    modifiers.add(modifier);
  }

  const ordered = MODIFIER_ORDER.filter((modifier) => modifiers.has(modifier));

  // The two shifted punctuation keys, named by the character they type.
  if (key === "+") {
    modifiers.add("shift");
    return [...MODIFIER_ORDER.filter((modifier) => modifiers.has(modifier)), "plus"].join("+");
  }
  if (key === "*") {
    modifiers.add("shift");
    return [...MODIFIER_ORDER.filter((modifier) => modifiers.has(modifier)), "8"].join("+");
  }

  const named = QT_KEYS[key] ?? key.toLowerCase();
  if (named === "") {
    throw new TypeError(`no key in ${JSON.stringify(qtShortcut)}`);
  }
  return [...ordered, named].join("+");
}

