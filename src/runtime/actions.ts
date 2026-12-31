// The unified action manifest and dispatcher (P1.7, issue #13).
//
// One table describes every local action: its stable id, English source
// title, category, target, upstream default shortcut, menu placement, a
// disabled guard, a checked selector and a handler. The macOS application
// menu, cell context menus, the keyboard keymap and any cell/overlay button
// all go through `dispatchAction`, so a disabled action is equally disabled
// by menu click, shortcut and programmatic call (SPEC §5.5).
//
// Design rules this file keeps:
//
// 1. **No translation at import time.** `title`/`titles` hold the English
//    source string; `titleAtRender` applies the injected `t` at menu-build
//    time (P3.4 plugs in the bundles).
// 2. **No stringly command dispatch.** Every handler is a typed closure
//    calling a typed `ActionEngine` method or an injected shell intent. The
//    upstream oracle's `func` tuples are documentation, never evaluated.
// 3. **No real panels, dialogs or URLs in tests.** File panels, settings,
//    About, updates, issue reporting, window state, picture state and list
//    navigation are `ActionIntents` the shell provides; tests inject
//    recording stand-ins.
// 4. **The context cell is explicit.** `target: "contextCell"` resolves only
//    from `DispatchOptions.targetCellId`, so a menu opened on B never falls
//    back to the active A.
// 5. **The disabled guard runs inside `dispatchAction`.** A disabled action
//    returns `{ dispatched: false, reason: "disabled" }` and never runs its
//    handler, whichever path called it.
//
// The local subset filters upstream's 606 actions down to what NativePlayer
// implements (SPEC scope: local files only, no streaming/VLC/network). The
// ADR `0011` records the counts and the excluded groups; `shortcutParity`
// proves the `upstreamKey`/`defaultKey` mapping against the golden oracle.

import {
  type ActionCategory,
  type ActionContext,
  type ActionContextState,
  type ActionEngine,
  type ActionIntents,
  type ActionTarget,
  type ActionViewSetting,
  type CellActionState,
  type CellPicturePatch,
  type CellTransform,
  type CellViewMode,
  type DispatchOptions,
  type DispatchResult,
  type GridMode,
  type SeekSyncMode,
} from "./actionTypes";
import {
  broadcastTargets,
  emptySyncBroadcastState,
  planBroadcast,
} from "./actionBroadcast";
import {
  activeCell,
  activeHasVideo,
  hasAnyVideo,
  hasVideo,
  isAspectRatio,
  isGridMode,
  isPausable,
  isSeekable,
  isTransform,
  isViewMode,
  loopsFile,
  playableCells,
  selectedTrackOf,
  tracksOf,
} from "./actionPredicates";

/**
 * What a handler receives: the snapshot, the resolved cells and the injected
 * surroundings. `targetCell` is the first resolved cell (the common case);
 * `targetCellIds` is every cell the action runs on.
 */
export interface ActionRun {
  /** The injected engine commands and shell intents. */
  ctx: ActionContext;
  /** The snapshot the dispatch was guarded against. */
  state: ActionContextState;
  /** The manifest entry. */
  action: ActionDef;
  /** Every resolved cell, in order. */
  targetCellIds: string[];
  /** The first resolved cell's state. */
  targetCell: CellActionState | undefined;
  /** The dispatch's dynamic arguments. */
  options: DispatchOptions;
}

/** One manifest entry. */
export interface ActionDef {
  /** A stable id, named after the upstream action where one exists. */
  id: ActionId;
  /** The English source title (never translated at import time). */
  title: string;
  /** A toggle's `[unchecked, checked]` titles (Play/Pause, Mute/Unmute). */
  titles?: readonly [string, string];
  /** The menu's own label when it differs from the action's name (upstream's
   * `+%v` seek items, whose name is the keymap title). */
  menuTitle?: string;
  /** Its menu category. */
  category: ActionCategory;
  /** What it acts on. */
  target: ActionTarget;
  /** The NSH keystroke from upstream's keyboard default, if any. */
  defaultKey?: string;
  /** The upstream action name the entry mirrors (`params/actions.py`). */
  upstreamKey?: string;
  /** Fire again on the auto-repeats of a held key (`repeat: true`). */
  repeat?: boolean;
  /** Who dispatches the default key: the keymap binding (transport) or the
   * menu item itself (App/File globals, so macOS's standard menu keys work
   * even when no keymap binding is installed). */
  keyOwner?: "keymap" | "menu";
  /** The application menu path (top-level menu, then submenus), in order. */
  menuPath: readonly string[];
  /** Whether the item is shown/enabled for this state and target. */
  isEnabled(state: ActionContextState, targetCell: CellActionState | undefined, targetCellIds: string[]): boolean;
  /** Whether the item is checked (choices and toggles). */
  isChecked?(state: ActionContextState, targetCell: CellActionState | undefined): boolean;
  /** What choosing it does. */
  run(run: ActionRun): void;
}

/** Every local action id (exhaustive: a manifest entry must use one). */
export type ActionId =
  | "file.openFiles"
  | "file.openFolder"
  | "file.openPlaylist"
  | "file.savePlaylist"
  | "file.savePlaylistAs"
  | "file.closeVideo"
  | "file.closeAllCells"
  | "file.settings"
  | "file.about"
  | "file.quit"
  | "playback.playPause"
  | "playback.play"
  | "playback.pause"
  | "playback.playAll"
  | "playback.pauseAll"
  | "playback.playPauseAll"
  | "playback.stop"
  | "playback.nextFile"
  | "playback.previousFile"
  | "playback.seekForwardShort"
  | "playback.seekBackwardShort"
  | "playback.seekForwardMedium"
  | "playback.seekBackwardMedium"
  | "playback.seekForwardLong"
  | "playback.seekBackwardLong"
  | "playback.rateUp"
  | "playback.rateDown"
  | "playback.rateReset"
  | "playback.loopFile"
  | "playback.setLoopStart"
  | "playback.setLoopEnd"
  | "playback.loopReset"
  | "playback.togglePauseSync"
  | "playback.toggleRateSync"
  | "playback.toggleViewSync"
  | "playback.toggleSingleMode"
  | "playback.fullscreen"
  | "video.viewModeFill"
  | "video.viewModeFit"
  | "video.viewModeStretch"
  | "video.aspectDefault"
  | "video.aspect16x9"
  | "video.aspect4x3"
  | "video.aspect1x1"
  | "video.aspect16x10"
  | "video.aspect2_21x1"
  | "video.aspect2_35x1"
  | "video.aspect2_39x1"
  | "video.aspect5x4"
  | "video.transformNone"
  | "video.rotate90"
  | "video.rotate180"
  | "video.rotate270"
  | "video.flipHorizontal"
  | "video.flipVertical"
  | "video.transpose"
  | "video.antiTranspose"
  | "video.anchorTopLeft"
  | "video.anchorTop"
  | "video.anchorTopRight"
  | "video.anchorLeft"
  | "video.anchorCenter"
  | "video.anchorRight"
  | "video.anchorBottomLeft"
  | "video.anchorBottom"
  | "video.anchorBottomRight"
  | "video.zoomIn"
  | "video.zoomOut"
  | "video.zoomReset"
  | "audio.trackSelect"
  | "audio.trackOff"
  | "audio.volumeUp"
  | "audio.volumeDown"
  | "audio.toggleMute"
  | "audio.cycleTrack"
  | "audio.volumeMax100"
  | "audio.volumeMax150"
  | "audio.volumeMax200"
  | "subtitles.trackSelect"
  | "subtitles.trackOff"
  | "subtitles.loadExternal"
  | "subtitles.cycleTrack"
  | "window.minimize"
  | "window.zoom"
  | "window.toggleAlwaysOnTop"
  | "view.gridModeAutoRows"
  | "view.gridModeAutoCols"
  | "view.gridModeAutoShapes"
  | "view.gridModeFixed"
  | "view.gridIncreaseSize"
  | "view.gridDecreaseSize"
  | "view.toggleGridFit"
  | "view.toggleGridLock"
  | "view.toggleGridLines"
  | "view.toggleOverlayBorder"
  | "view.overlayShowPointer"
  | "view.overlayShowAlways"
  | "view.overlayShowNever"
  | "playlist.seekSyncDisabled"
  | "playlist.seekSyncPercent"
  | "playlist.seekSyncTimecode"
  | "help.checkForUpdates"
  | "help.reportIssue";

/**
 * Actions whose default key deliberately differs from upstream's, with the
 * reason. `shortcutParity` asserts each one really is a deviation and that
 * the upstream value it departs from is still what the oracle holds.
 *
 * The App/File group follows SPEC §9.7 (macOS menu conventions) and issue
 * #13 (Space is the Active Cell's play/pause). Everywhere else upstream's
 * binding is kept exactly.
 */
export const KEYMAP_DEVIATIONS: Partial<Record<ActionId, string>> = {
  "file.openFiles":
    "SPEC §9.7 / macOS convention: Open is Cmd+O. Upstream Add - Files is Ctrl+A, which macOS uses for Select All.",
  "file.openFolder":
    "Upstream Add - Folder has no default shortcut; Cmd+Shift+O is the macOS companion to Cmd+O (Open Files), added here.",
  "file.openPlaylist":
    "macOS convention: Open Playlist is Cmd+Option+O because Open Files takes Cmd+O (upstream Open Playlist is Ctrl+O).",
  "file.settings":
    "SPEC §9.7: Settings… is Cmd+, on macOS (upstream Settings is F6).",
  "file.about":
    "The App menu's About item carries no shortcut on macOS (upstream About is F1).",
  "file.quit":
    "SPEC §9.7 / macOS convention: Quit is Cmd+Q through the unsaved-changes intent (upstream Quit is the bare Q key).",
  "playback.playPause":
    "Upstream's Qt Ctrl+Space is Cmd+Space on macOS, which the system reserves for Spotlight; the Active Cell's Play / Pause uses the physical Control+Space instead (issue #87). Space itself now drives the [ALL] toggle, exactly as upstream.",
};

/** The application menu's top-level order (ADR `0011`). */
export const APPLICATION_MENU_ORDER = [
  "App",
  "File",
  "Playback",
  "Video",
  "Audio",
  "Subtitles",
  "Window",
  "View",
  "Help",
] as const;

/** The three upstream seek steps in milliseconds (`settings.py:221-223`). */
export const SEEK_STEP_MS = {
  short: 5_000,
  medium: 15_000,
  long: 30_000,
} as const;

/** The upstream playback-rate bounds (`params/static.py:33-34`). */
export const MIN_RATE = 0.2;
/** The upstream playback-rate upper bound. */
export const MAX_RATE = 12;

/** The upstream volume key step in percentage points
 * (`video_block_audio.py:48`, `0.05`). */
export const VOLUME_STEP_PERCENT = 5;

/** The upstream picture-zoom steps: 10 % of the whole picture, 1.0–10.0. */
export const ZOOM_STEP = 0.1;
/** The smallest and largest picture zoom (`params/static.py:21-22`). */
export const MIN_ZOOM = 1;
/** The largest picture zoom. */
export const MAX_ZOOM = 10;

/**
 * One playback-rate press: up/down by 0.1 rounded to one decimal, clamped to
 * `0.2..12`; `0` resets to `1.0` (upstream `video_block.py:3176-3192`).
 */
export function nextRate(current: number, direction: -1 | 0 | 1): number {
  if (direction === 0) return 1;
  const stepped = Math.round((current + direction * 0.1) * 10) / 10;
  return Math.max(MIN_RATE, Math.min(MAX_RATE, stepped));
}

/**
 * One volume press: five percentage points, clamped to `0..=maximum`
 * (upstream `video_block_audio.py:717-740`).
 */
export function nextVolumePercent(current: number, direction: -1 | 1, maximum: number): number {
  const stepped = Math.round((current + direction * VOLUME_STEP_PERCENT) * 100) / 100;
  return Math.max(0, Math.min(maximum, stepped));
}

/**
 * One picture-zoom press, mirroring upstream `zoom_stepped`
 * (`utils/step_sizes.py:86-125`): rungs of 10 % of the whole picture, from
 * the nearest rung, clamped to 1.0–10.0 (`zoom_proportional = false`,
 * `zoom_step = 10` in `settings.py:223-224`).
 */
export function nextZoom(current: number, direction: -1 | 1): number {
  const rungs = current / ZOOM_STEP;
  let rung = Math.round(rungs) + direction;
  let stepped = Math.round(rung * ZOOM_STEP * 100) / 100;
  stepped = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, stepped));
  while (stepped === current && stepped > MIN_ZOOM && stepped < MAX_ZOOM) {
    rung += direction;
    stepped = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, Math.round(rung * ZOOM_STEP * 100) / 100));
  }
  return stepped;
}

/** The engine commands of a dispatch, never assumed present. */
function engineOf(run: ActionRun): Partial<ActionEngine> {
  return run.ctx.engine ?? {};
}

/** The shell intents of a dispatch, never assumed present. */
function intentsOf(run: ActionRun): Partial<ActionIntents> {
  return run.ctx.intents ?? {};
}

/** The sync bookkeeping (the revision only grows; P2.4 feeds echo events). */
let syncState = emptySyncBroadcastState();

/** Pause/play the other cells when Pause Sync is on (origin excluded). */
function broadcastPlayback(run: ActionRun, cell: CellActionState, command: "play" | "pause"): void {
  if (!run.state.pauseSync) return;

  const engine = engineOf(run);
  const targets = broadcastTargets(
    run.state.order,
    (id) => isPausable(run.state.cells[id]),
    cell.id,
  );
  const plan = planBroadcast(syncState, {
    type: "local",
    originId: cell.id,
    command,
    targets,
  });
  syncState = plan.state;
  for (const command of plan.commands) {
    if (command.command === "play") engine.play?.(command.targetId);
    else if (command.command === "pause") engine.pause?.(command.targetId);
  }
}

/** Set the other cells' rate when Rate Sync is on (origin excluded). */
function broadcastRate(run: ActionRun, cell: CellActionState, rate: number): void {
  if (!run.state.rateSync) return;

  const engine = engineOf(run);
  const targets = broadcastTargets(
    run.state.order,
    (id) => isSeekable(run.state.cells[id]),
    cell.id,
  );
  const plan = planBroadcast(syncState, {
    type: "local",
    originId: cell.id,
    command: "rate",
    rate,
    targets,
  });
  syncState = plan.state;
  for (const command of plan.commands) {
    engine.setRate?.(command.targetId, rate);
  }
}

/** The target cell that holds a video, else `undefined`. */
function videoTarget(run: ActionRun): CellActionState | undefined {
  return hasVideo(run.targetCell) ? run.targetCell : undefined;
}

/** Each target cell that holds a video, as `[id, state]`. */
function videoTargets(run: ActionRun): readonly (readonly [string, CellActionState])[] {
  return run.targetCellIds
    .map((id) => [id, run.state.cells[id]] as const)
    .filter((entry): entry is readonly [string, CellActionState] => hasVideo(entry[1]));
}

/** Run an engine command on each target cell that holds a video. */
function onVideos(run: ActionRun, command: (engine: Partial<ActionEngine>, id: string) => void): void {
  const engine = engineOf(run);
  for (const [id] of videoTargets(run)) command(engine, id);
}

/** The picture patch of one target cell. */
function onPicture(run: ActionRun, patch: CellPicturePatch): void {
  const intents = intentsOf(run);
  for (const [id] of videoTargets(run)) intents.setCellPicture?.(id, patch);
}

/** Show/enable for an action on the active cell's video. */
function activeNeedsVideo(state: ActionContextState): boolean {
  return activeHasVideo(state);
}

const VIEW_MODE_ACTIONS: readonly {
  id: ActionId;
  title: string;
  mode: CellViewMode;
  upstreamKey: string;
}[] = [
  { id: "video.viewModeFill", title: "Fill", mode: "fill", upstreamKey: "View Mode Fill" },
  { id: "video.viewModeFit", title: "Fit", mode: "fit", upstreamKey: "View Mode Fit" },
  { id: "video.viewModeStretch", title: "Stretch", mode: "stretch", upstreamKey: "View Mode Stretch" },
];

const ASPECT_ACTIONS: readonly {
  id: ActionId;
  title: string;
  ratio: string | null;
  upstreamKey: string;
}[] = [
  { id: "video.aspectDefault", title: "Default", ratio: null, upstreamKey: "Aspect Ratio Default" },
  { id: "video.aspect16x9", title: "16:9", ratio: "16:9", upstreamKey: "Aspect Ratio 16:9" },
  { id: "video.aspect4x3", title: "4:3", ratio: "4:3", upstreamKey: "Aspect Ratio 4:3" },
  { id: "video.aspect1x1", title: "1:1", ratio: "1:1", upstreamKey: "Aspect Ratio 1:1" },
  { id: "video.aspect16x10", title: "16:10", ratio: "16:10", upstreamKey: "Aspect Ratio 16:10" },
  { id: "video.aspect2_21x1", title: "2.21:1", ratio: "2.21:1", upstreamKey: "Aspect Ratio 2.21:1" },
  { id: "video.aspect2_35x1", title: "2.35:1", ratio: "2.35:1", upstreamKey: "Aspect Ratio 2.35:1" },
  { id: "video.aspect2_39x1", title: "2.39:1", ratio: "2.39:1", upstreamKey: "Aspect Ratio 2.39:1" },
  { id: "video.aspect5x4", title: "5:4", ratio: "5:4", upstreamKey: "Aspect Ratio 5:4" },
];

const TRANSFORM_ACTIONS: readonly {
  id: ActionId;
  title: string;
  transform: CellTransform;
  upstreamKey: string;
}[] = [
  { id: "video.transformNone", title: "No Transform", transform: "none", upstreamKey: "No Transform" },
  { id: "video.rotate90", title: "Rotate 90", transform: "rotate_90", upstreamKey: "Rotate 90" },
  { id: "video.rotate180", title: "Rotate 180", transform: "rotate_180", upstreamKey: "Rotate 180" },
  { id: "video.rotate270", title: "Rotate 270", transform: "rotate_270", upstreamKey: "Rotate 270" },
  {
    id: "video.flipHorizontal",
    title: "Flip Horizontally",
    transform: "hflip",
    upstreamKey: "Flip Horizontally",
  },
  {
    id: "video.flipVertical",
    title: "Flip Vertically",
    transform: "vflip",
    upstreamKey: "Flip Vertically",
  },
  { id: "video.transpose", title: "Transpose", transform: "transpose", upstreamKey: "Transpose" },
  {
    id: "video.antiTranspose",
    title: "Anti-transpose",
    transform: "antitranspose",
    upstreamKey: "Anti-transpose",
  },
];

const ANCHOR_ACTIONS: readonly {
  id: ActionId;
  title: string;
  anchor: string;
  upstreamKey: string;
}[] = [
  { id: "video.anchorTopLeft", title: "Top Left", anchor: "top-left", upstreamKey: "Align Top Left" },
  { id: "video.anchorTop", title: "Top", anchor: "top", upstreamKey: "Align Top" },
  { id: "video.anchorTopRight", title: "Top Right", anchor: "top-right", upstreamKey: "Align Top Right" },
  { id: "video.anchorLeft", title: "Left", anchor: "left", upstreamKey: "Align Left" },
  { id: "video.anchorCenter", title: "Center", anchor: "center", upstreamKey: "Align Center" },
  { id: "video.anchorRight", title: "Right", anchor: "right", upstreamKey: "Align Right" },
  { id: "video.anchorBottomLeft", title: "Bottom Left", anchor: "bottom-left", upstreamKey: "Align Bottom Left" },
  { id: "video.anchorBottom", title: "Bottom", anchor: "bottom", upstreamKey: "Align Bottom" },
  { id: "video.anchorBottomRight", title: "Bottom Right", anchor: "bottom-right", upstreamKey: "Align Bottom Right" },
];

const GRID_MODE_ACTIONS: readonly {
  id: ActionId;
  title: string;
  mode: GridMode;
}[] = [
  { id: "view.gridModeAutoRows", title: "Auto Rows", mode: "auto_rows" },
  { id: "view.gridModeAutoCols", title: "Auto Columns", mode: "auto_cols" },
  { id: "view.gridModeAutoShapes", title: "Fit Shapes", mode: "auto_shapes" },
  { id: "view.gridModeFixed", title: "Fixed Grid", mode: "fixed" },
];

const SEEK_SYNC_ACTIONS: readonly {
  id: ActionId;
  title: string;
  mode: SeekSyncMode;
  upstreamKey: string;
}[] = [
  {
    id: "playlist.seekSyncDisabled",
    title: "Disabled",
    mode: "disabled",
    upstreamKey: "Seek Sync (Disabled)",
  },
  {
    id: "playlist.seekSyncPercent",
    title: "Sync By Percent",
    mode: "percent",
    upstreamKey: "Seek Sync (Percent)",
  },
  {
    id: "playlist.seekSyncTimecode",
    title: "Sync By Timecode",
    mode: "timecode",
    upstreamKey: "Seek Sync (Timecode)",
  },
];

/** The volume caps (`params/static.py:181`). */
const VOLUME_CAP_ACTIONS: readonly {
  id: ActionId;
  title: string;
  percent: number;
  upstreamKey: string;
}[] = [
  { id: "audio.volumeMax100", title: "100%", percent: 100, upstreamKey: "Maximum Volume 100%" },
  { id: "audio.volumeMax150", title: "150%", percent: 150, upstreamKey: "Maximum Volume 150%" },
  { id: "audio.volumeMax200", title: "200%", percent: 200, upstreamKey: "Maximum Volume 200%" },
];

/** The manifest entries, in declaration order. */
const BASE_ACTIONS: readonly ActionDef[] = [
  // App / File.
  {
    id: "file.openFiles",
    title: "Open Files…",
    category: "file",
    target: "none",
    defaultKey: "mod+o",
    upstreamKey: "Add - Files",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: () => true,
    run: (run) => {
      void intentsOf(run).openFiles?.();
    },
  },
  {
    id: "file.openFolder",
    title: "Open Folder…",
    category: "file",
    target: "none",
    defaultKey: "mod+shift+o",
    upstreamKey: "Add - Folder",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: () => true,
    run: (run) => {
      void intentsOf(run).openFolder?.();
    },
  },
  {
    id: "file.openPlaylist",
    title: "Open Playlist…",
    category: "file",
    target: "none",
    defaultKey: "mod+alt+o",
    upstreamKey: "Open Playlist",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: () => true,
    run: (run) => {
      void intentsOf(run).openPlaylist?.();
    },
  },
  {
    id: "file.savePlaylist",
    title: "Save Playlist",
    category: "file",
    target: "none",
    defaultKey: "mod+s",
    upstreamKey: "Save Playlist",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: () => true,
    run: (run) => {
      void intentsOf(run).savePlaylist?.();
    },
  },
  {
    id: "file.savePlaylistAs",
    title: "Save Playlist As…",
    category: "file",
    target: "none",
    defaultKey: "mod+shift+s",
    upstreamKey: "Save Playlist As",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: () => true,
    run: (run) => {
      void intentsOf(run).savePlaylistAs?.();
    },
  },
  {
    id: "file.closeVideo",
    title: "Close Video",
    category: "file",
    target: "active",
    defaultKey: "mod+w",
    upstreamKey: "Close",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: (state) => activeHasVideo(state),
    run: (run) => {
      const intents = intentsOf(run);
      for (const [id] of videoTargets(run)) intents.closeCell?.(id);
    },
  },
  {
    id: "file.closeAllCells",
    title: "Close All Cells",
    category: "file",
    target: "none",
    defaultKey: "mod+shift+q",
    upstreamKey: "Close Playlist",
    keyOwner: "menu",
    menuPath: ["File"],
    isEnabled: (state) => hasAnyVideo(state),
    run: (run) => {
      intentsOf(run).closeAllCells?.();
    },
  },
  {
    id: "file.settings",
    title: "Settings…",
    category: "file",
    target: "none",
    defaultKey: "mod+,",
    upstreamKey: "Settings",
    keyOwner: "menu",
    menuPath: ["App"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).openSettings?.();
    },
  },
  {
    id: "file.about",
    title: "About NativePlayer",
    category: "file",
    target: "none",
    upstreamKey: "About",
    keyOwner: "menu",
    menuPath: ["App"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).openAbout?.();
    },
  },
  {
    id: "file.quit",
    title: "Quit NativePlayer",
    category: "file",
    target: "none",
    defaultKey: "mod+q",
    upstreamKey: "Quit",
    keyOwner: "menu",
    menuPath: ["App"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).requestQuit?.();
    },
  },

  // Playback.
  {
    id: "playback.playPause",
    title: "Play/Pause",
    titles: ["Play", "Pause"],
    category: "playback",
    target: "active",
    defaultKey: "ctrl+space",
    upstreamKey: "Play / Pause",
    keyOwner: "keymap",
    menuPath: ["Playback"],
    isEnabled: (state) => isPausable(activeCell(state)),
    isChecked: (_state, targetCell) => targetCell?.playback === "playing",
    run: (run) => {
      const cell = videoTarget(run);
      const engine = engineOf(run);
      if (cell === undefined) return;
      const command = cell.playback === "playing" ? "pause" : "play";
      if (command === "pause") engine.pause?.(cell.id);
      else engine.play?.(cell.id);
      broadcastPlayback(run, cell, command);
    },
  },
  {
    id: "playback.play",
    title: "Play",
    category: "playback",
    target: "active",
    menuPath: ["Playback"],
    isEnabled: (state) => isPausable(activeCell(state)),
    run: (run) => {
      for (const [id, cell] of videoTargets(run)) {
        engineOf(run).play?.(id);
        broadcastPlayback(run, cell, "play");
      }
    },
  },
  {
    id: "playback.pause",
    title: "Pause",
    category: "playback",
    target: "active",
    menuPath: ["Playback"],
    isEnabled: (state) => isPausable(activeCell(state)),
    run: (run) => {
      for (const [id, cell] of videoTargets(run)) {
        engineOf(run).pause?.(id);
        broadcastPlayback(run, cell, "pause");
      }
    },
  },
  {
    id: "playback.playAll",
    title: "Play All",
    category: "playback",
    target: "all",
    upstreamKey: "Play [ALL]",
    menuPath: ["Playback"],
    isEnabled: (state) => hasAnyVideo(state),
    run: (run) => {
      onVideos(run, (engine, id) => engine.play?.(id));
    },
  },
  {
    id: "playback.pauseAll",
    title: "Pause All",
    category: "playback",
    target: "all",
    upstreamKey: "Pause [ALL]",
    menuPath: ["Playback"],
    isEnabled: (state) => hasAnyVideo(state),
    run: (run) => {
      onVideos(run, (engine, id) => engine.pause?.(id));
    },
  },
  {
    // Upstream `video_blocks.py` `cmd_all_play_pause`: a group toggle, not a
    // per-cell flip — if at least one video is unpaused, pause ALL; otherwise
    // (every video paused) play ALL. Space is the one key that runs it.
    id: "playback.playPauseAll",
    title: "Play / Pause All",
    category: "playback",
    target: "all",
    defaultKey: "space",
    upstreamKey: "Play / Pause [ALL]",
    keyOwner: "keymap",
    menuPath: ["Playback"],
    isEnabled: (state) => hasAnyVideo(state),
    run: (run) => {
      const anyPlaying = videoTargets(run).some(([, cell]) => cell.playback !== "paused");
      onVideos(run, (engine, id) => {
        if (anyPlaying) engine.pause?.(id);
        else engine.play?.(id);
      });
    },
  },
  {
    id: "playback.stop",
    title: "Stop",
    category: "playback",
    target: "active",
    upstreamKey: "Stop",
    menuPath: ["Playback"],
    isEnabled: activeNeedsVideo,
    run: (run) => {
      onVideos(run, (engine, id) => engine.stop?.(id));
    },
  },
  {
    id: "playback.nextFile",
    title: "Play Next File",
    category: "playback",
    target: "active",
    defaultKey: "pagedown",
    upstreamKey: "Play Next File",
    keyOwner: "keymap",
    menuPath: ["Playback"],
    isEnabled: (state) => activeHasVideo(state),
    run: (run) => {
      const intents = intentsOf(run);
      for (const [id] of videoTargets(run)) intents.nextFile?.(id);
    },
  },
  {
    id: "playback.previousFile",
    title: "Play Previous File",
    category: "playback",
    target: "active",
    defaultKey: "pageup",
    upstreamKey: "Play Previous File",
    keyOwner: "keymap",
    menuPath: ["Playback"],
    isEnabled: (state) => activeHasVideo(state),
    run: (run) => {
      const intents = intentsOf(run);
      for (const [id] of videoTargets(run)) intents.previousFile?.(id);
    },
  },
  {
    id: "playback.seekForwardShort",
    title: "Seek Forward (Short)",
    menuTitle: "+5s",
    category: "playback",
    target: "active",
    defaultKey: "mod+right",
    upstreamKey: "+5s",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Seek"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const step = run.ctx.seekStepsMs?.().short ?? SEEK_STEP_MS.short;
      onVideos(run, (engine, id) => engine.seekRelative?.(id, step));
    },
  },
  {
    id: "playback.seekBackwardShort",
    title: "Seek Backward (Short)",
    menuTitle: "-5s",
    category: "playback",
    target: "active",
    defaultKey: "mod+left",
    upstreamKey: "-5s",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Seek"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const step = run.ctx.seekStepsMs?.().short ?? SEEK_STEP_MS.short;
      onVideos(run, (engine, id) => engine.seekRelative?.(id, -step));
    },
  },
  {
    id: "playback.seekForwardMedium",
    title: "Seek Forward (Medium)",
    menuTitle: "+15s",
    category: "playback",
    target: "active",
    defaultKey: "mod+]",
    upstreamKey: "+15s",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Seek"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const step = run.ctx.seekStepsMs?.().medium ?? SEEK_STEP_MS.medium;
      onVideos(run, (engine, id) => engine.seekRelative?.(id, step));
    },
  },
  {
    id: "playback.seekBackwardMedium",
    title: "Seek Backward (Medium)",
    menuTitle: "-15s",
    category: "playback",
    target: "active",
    defaultKey: "mod+[",
    upstreamKey: "-15s",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Seek"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const step = run.ctx.seekStepsMs?.().medium ?? SEEK_STEP_MS.medium;
      onVideos(run, (engine, id) => engine.seekRelative?.(id, -step));
    },
  },
  {
    id: "playback.seekForwardLong",
    title: "Seek Forward (Long)",
    menuTitle: "+30s",
    category: "playback",
    target: "active",
    defaultKey: "mod+'",
    upstreamKey: "+30s",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Seek"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const step = run.ctx.seekStepsMs?.().long ?? SEEK_STEP_MS.long;
      onVideos(run, (engine, id) => engine.seekRelative?.(id, step));
    },
  },
  {
    id: "playback.seekBackwardLong",
    title: "Seek Backward (Long)",
    menuTitle: "-30s",
    category: "playback",
    target: "active",
    defaultKey: "mod+;",
    upstreamKey: "-30s",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Seek"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const step = run.ctx.seekStepsMs?.().long ?? SEEK_STEP_MS.long;
      onVideos(run, (engine, id) => engine.seekRelative?.(id, -step));
    },
  },
  {
    id: "playback.rateUp",
    title: "Faster",
    category: "playback",
    target: "active",
    defaultKey: "c",
    upstreamKey: "Faster",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Speed"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const rate = nextRate(cell.rate, 1);
      engineOf(run).setRate?.(cell.id, rate);
      broadcastRate(run, cell, rate);
    },
  },
  {
    id: "playback.rateDown",
    title: "Slower",
    category: "playback",
    target: "active",
    defaultKey: "x",
    upstreamKey: "Slower",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Playback", "Speed"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const rate = nextRate(cell.rate, -1);
      engineOf(run).setRate?.(cell.id, rate);
      broadcastRate(run, cell, rate);
    },
  },
  {
    id: "playback.rateReset",
    title: "Normal",
    category: "playback",
    target: "active",
    defaultKey: "z",
    upstreamKey: "Normal",
    keyOwner: "keymap",
    menuPath: ["Playback", "Speed"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const rate = nextRate(1, 0);
      for (const [id, cell] of videoTargets(run)) {
        engineOf(run).setRate?.(id, rate);
        broadcastRate(run, cell, rate);
      }
    },
  },
  {
    id: "playback.loopFile",
    title: "Loop This File",
    category: "playback",
    target: "active",
    upstreamKey: "When Finished Loop File",
    menuPath: ["Playback", "Loop"],
    isEnabled: activeNeedsVideo,
    isChecked: (_state, targetCell) => loopsFile(targetCell),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      engineOf(run).setEndAction?.(cell.id, loopsFile(cell) ? "pause" : "loop_file");
    },
  },
  {
    id: "playback.setLoopStart",
    title: "Set Loop Start",
    category: "playback",
    target: "active",
    defaultKey: ",",
    upstreamKey: "Set Loop Start",
    keyOwner: "keymap",
    menuPath: ["Playback", "Loop"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      engineOf(run).setLoopRange?.(cell.id, Math.round(cell.positionMs), cell.loopEndMs);
    },
  },
  {
    id: "playback.setLoopEnd",
    title: "Set Loop End",
    category: "playback",
    target: "active",
    defaultKey: ".",
    upstreamKey: "Set Loop End",
    keyOwner: "keymap",
    menuPath: ["Playback", "Loop"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      engineOf(run).setLoopRange?.(cell.id, cell.loopStartMs, Math.round(cell.positionMs));
    },
  },
  {
    id: "playback.loopReset",
    title: "Loop Reset",
    category: "playback",
    target: "active",
    defaultKey: "/",
    upstreamKey: "Loop Reset",
    keyOwner: "keymap",
    menuPath: ["Playback", "Loop"],
    isEnabled: (state) => isSeekable(activeCell(state)),
    run: (run) => {
      onVideos(run, (engine, id) => engine.clearLoop?.(id));
    },
  },
  {
    id: "playback.togglePauseSync",
    title: "Play / Pause",
    category: "playback",
    target: "none",
    upstreamKey: "Sync Play / Pause",
    menuPath: ["Playback", "Sync"],
    isEnabled: () => true,
    isChecked: (state) => state.pauseSync,
    run: (run) => {
      intentsOf(run).setViewSetting?.("pauseSync", !run.state.pauseSync);
    },
  },
  {
    id: "playback.toggleRateSync",
    title: "Speed",
    category: "playback",
    target: "none",
    upstreamKey: "Sync Speed",
    menuPath: ["Playback", "Sync"],
    isEnabled: () => true,
    isChecked: (state) => state.rateSync,
    run: (run) => {
      intentsOf(run).setViewSetting?.("rateSync", !run.state.rateSync);
    },
  },
  {
    id: "playback.toggleViewSync",
    title: "Zoom and Position",
    category: "playback",
    target: "none",
    upstreamKey: "Sync Zoom and Position",
    menuPath: ["Playback", "Sync"],
    isEnabled: () => true,
    isChecked: (state) => state.viewSync,
    run: (run) => {
      intentsOf(run).setViewSetting?.("viewSync", !run.state.viewSync);
    },
  },
  {
    id: "playback.toggleSingleMode",
    title: "Single Mode",
    titles: ["Enter Single Mode", "Leave Single Mode"],
    category: "playback",
    target: "active",
    upstreamKey: "Single Mode ON / OFF",
    menuPath: ["Playback"],
    isEnabled: (state) => activeHasVideo(state),
    isChecked: (state) =>
      state.singleMode.active && state.singleMode.videoId !== null && state.singleMode.videoId === state.activeCellId,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const active = run.state.singleMode.active && run.state.singleMode.videoId === cell.id;
      intentsOf(run).setSingleMode?.(active ? null : cell.id);
    },
  },
  {
    id: "playback.fullscreen",
    title: "Fullscreen",
    category: "window",
    target: "none",
    defaultKey: "f",
    upstreamKey: "Fullscreen",
    keyOwner: "keymap",
    menuPath: ["Playback"],
    isEnabled: () => true,
    isChecked: (state) => state.fullscreen,
    run: (run) => {
      intentsOf(run).setFullscreen?.(!run.state.fullscreen);
    },
  },

  // Video.
  ...VIEW_MODE_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "video",
      target: "active",
      upstreamKey: entry.upstreamKey,
      menuPath: ["Video", "View Mode"],
      isEnabled: activeNeedsVideo,
      isChecked: (_state, targetCell) => isViewMode(targetCell, entry.mode),
      run: (run) => onPicture(run, { viewMode: entry.mode }),
    }),
  ),
  ...ASPECT_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "video",
      target: "active",
      upstreamKey: entry.upstreamKey,
      menuPath: ["Video", "Aspect Ratio"],
      isEnabled: activeNeedsVideo,
      isChecked: (_state, targetCell) => isAspectRatio(targetCell, entry.ratio),
      run: (run) => onPicture(run, { aspectRatio: entry.ratio }),
    }),
  ),
  ...TRANSFORM_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "video",
      target: "active",
      upstreamKey: entry.upstreamKey,
      menuPath: ["Video", "Transform"],
      isEnabled: activeNeedsVideo,
      isChecked: (_state, targetCell) => isTransform(targetCell, entry.transform),
      run: (run) => onPicture(run, { transform: entry.transform }),
    }),
  ),
  ...ANCHOR_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "video",
      target: "active",
      upstreamKey: entry.upstreamKey,
      menuPath: ["Video", "Position"],
      isEnabled: activeNeedsVideo,
      isChecked: (_state, targetCell) => targetCell?.anchor === entry.anchor,
      run: (run) => onPicture(run, { anchor: entry.anchor }),
    }),
  ),
  {
    id: "video.zoomIn",
    title: "Zoom In",
    category: "video",
    target: "active",
    defaultKey: "shift+plus",
    upstreamKey: "Zoom In",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Video", "Zoom"],
    isEnabled: activeNeedsVideo,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      onPicture(run, { scale: nextZoom(cell.scale, 1) });
    },
  },
  {
    id: "video.zoomOut",
    title: "Zoom Out",
    category: "video",
    target: "active",
    defaultKey: "minus",
    upstreamKey: "Zoom Out",
    repeat: true,
    keyOwner: "keymap",
    menuPath: ["Video", "Zoom"],
    isEnabled: activeNeedsVideo,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      onPicture(run, { scale: nextZoom(cell.scale, -1) });
    },
  },
  {
    id: "video.zoomReset",
    title: "Zoom Reset",
    category: "video",
    target: "active",
    defaultKey: "shift+8",
    upstreamKey: "Zoom Reset",
    keyOwner: "keymap",
    menuPath: ["Video", "Zoom"],
    isEnabled: activeNeedsVideo,
    run: (run) => onPicture(run, { scale: 1 }),
  },

  // Audio.
  {
    id: "audio.trackSelect",
    title: "Audio Track",
    category: "audio",
    target: "active",
    menuPath: ["Audio", "Audio Track"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    isChecked: (state) => false,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const trackId = run.options.trackId ?? (typeof run.options.value === "number" ? run.options.value : null);
      if (trackId === null) return;
      engineOf(run).selectTrack?.(cell.id, "audio", trackId);
    },
  },
  {
    id: "audio.trackOff",
    title: "Disable Audio",
    category: "audio",
    target: "active",
    menuPath: ["Audio", "Audio Track"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    isChecked: (_state, targetCell) => targetCell !== undefined && targetCell.audioTrack === null && targetCell.audioTracks.length > 0,
    run: (run) => {
      onVideos(run, (engine, id) => engine.selectTrack?.(id, "audio", null));
    },
  },
  {
    id: "audio.volumeUp",
    title: "Increase Volume",
    category: "audio",
    target: "active",
    upstreamKey: "Audio Volume - Increase",
    menuPath: ["Audio"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      engineOf(run).setVolumePercent?.(
        cell.id,
        nextVolumePercent(cell.volumePercent, 1, cell.volumeMaxPercent),
      );
    },
  },
  {
    id: "audio.volumeDown",
    title: "Decrease Volume",
    category: "audio",
    target: "active",
    upstreamKey: "Audio Volume - Decrease",
    menuPath: ["Audio"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      engineOf(run).setVolumePercent?.(
        cell.id,
        nextVolumePercent(cell.volumePercent, -1, cell.volumeMaxPercent),
      );
    },
  },
  {
    id: "audio.toggleMute",
    title: "Mute",
    titles: ["Mute", "Unmute"],
    category: "audio",
    target: "active",
    upstreamKey: "Audio Volume - Mute / Unmute",
    menuPath: ["Audio"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    isChecked: (_state, targetCell) => targetCell?.muted === true,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      engineOf(run).setMuted?.(cell.id, !cell.muted);
    },
  },
  {
    id: "audio.cycleTrack",
    title: "Cycle Audio Track",
    category: "audio",
    target: "active",
    menuPath: ["Audio"],
    isEnabled: (state) => hasVideo(activeCell(state)) && tracksOf(activeCell(state), "audio").length > 0,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const tracks = cell.audioTracks;
      const index = tracks.findIndex((track) => track.id === cell.audioTrack);
      const next = index + 1 >= tracks.length ? null : tracks[index + 1].id;
      engineOf(run).selectTrack?.(cell.id, "audio", next);
    },
  },
  ...VOLUME_CAP_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "audio",
      target: "active",
      upstreamKey: entry.upstreamKey,
      menuPath: ["Audio", "Maximum Volume"],
      isEnabled: (state) => hasVideo(activeCell(state)),
      isChecked: (_state, targetCell) => targetCell?.volumeMaxPercent === entry.percent,
      run: (run) => {
        onVideos(run, (engine, id) => engine.setVolumeMax?.(id, entry.percent));
      },
    }),
  ),

  // Subtitles.
  {
    id: "subtitles.trackSelect",
    title: "Subtitle Track",
    category: "subtitles",
    target: "active",
    menuPath: ["Subtitles", "Subtitle Track"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    isChecked: (state) => false,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const trackId = run.options.trackId ?? (typeof run.options.value === "number" ? run.options.value : null);
      if (trackId === null) return;
      engineOf(run).selectTrack?.(cell.id, "subtitle", trackId);
    },
  },
  {
    id: "subtitles.trackOff",
    title: "Off",
    category: "subtitles",
    target: "active",
    menuPath: ["Subtitles", "Subtitle Track"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    isChecked: (_state, targetCell) => targetCell !== undefined && targetCell.subtitleTrack === null,
    run: (run) => {
      onVideos(run, (engine, id) => engine.selectTrack?.(id, "subtitle", null));
    },
  },
  {
    id: "subtitles.loadExternal",
    title: "Load External Subtitle…",
    category: "subtitles",
    target: "active",
    menuPath: ["Subtitles"],
    isEnabled: (state) => hasVideo(activeCell(state)),
    run: (run) => {
      const intents = intentsOf(run);
      for (const [id] of videoTargets(run)) intents.loadExternalSubtitle?.(id);
    },
  },

  // Window.
  {
    id: "subtitles.cycleTrack",
    title: "Cycle Subtitle Track",
    category: "subtitles",
    target: "active",
    menuPath: ["Subtitles"],
    isEnabled: (state) => hasVideo(activeCell(state)) && tracksOf(activeCell(state), "subtitle").length > 0,
    run: (run) => {
      const cell = videoTarget(run);
      if (cell === undefined) return;
      const tracks = cell.subtitleTracks;
      const index = tracks.findIndex((track) => track.id === cell.subtitleTrack);
      const next = index + 1 >= tracks.length ? null : tracks[index + 1].id;
      engineOf(run).selectTrack?.(cell.id, "subtitle", next);
    },
  },
  {
    id: "window.minimize",
    title: "Minimize",
    category: "window",
    target: "none",
    menuPath: ["Window"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).minimizeWindow?.();
    },
  },
  {
    id: "window.zoom",
    title: "Zoom",
    category: "window",
    target: "none",
    menuPath: ["Window"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).zoomWindow?.();
    },
  },
  {
    id: "window.toggleAlwaysOnTop",
    title: "Always on Top",
    category: "window",
    target: "none",
    menuPath: ["Window"],
    isEnabled: () => true,
    isChecked: (state) => state.alwaysOnTop,
    run: (run) => {
      intentsOf(run).setAlwaysOnTop?.(!run.state.alwaysOnTop);
    },
  },

  // View / grid.
  ...GRID_MODE_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "view",
      target: "none",
      menuPath: ["View", "Grid Mode"],
      isEnabled: () => true,
      isChecked: (state) => isGridMode(state, entry.mode),
      run: (run) => {
        intentsOf(run).applyLayout?.(JSON.stringify({ type: "setMode", mode: entry.mode }));
      },
    }),
  ),
  {
    id: "view.gridIncreaseSize",
    title: "Increase Grid Size",
    category: "view",
    target: "none",
    menuPath: ["View"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).applyLayout?.(JSON.stringify({ type: "increaseGridSize" }));
    },
  },
  {
    id: "view.gridDecreaseSize",
    title: "Decrease Grid Size",
    category: "view",
    target: "none",
    menuPath: ["View"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).applyLayout?.(JSON.stringify({ type: "decreaseGridSize" }));
    },
  },
  {
    id: "view.toggleGridFit",
    title: "Fit Grid to Window",
    category: "view",
    target: "none",
    menuPath: ["View"],
    isEnabled: () => true,
    isChecked: (state) => state.grid.isFit,
    run: (run) => {
      intentsOf(run).applyLayout?.(JSON.stringify({ type: "toggleFit" }));
    },
  },
  {
    id: "view.toggleGridLock",
    title: "Lock Grid",
    category: "view",
    target: "none",
    menuPath: ["View"],
    isEnabled: () => true,
    isChecked: (state) => state.grid.isLinked,
    run: (run) => {
      intentsOf(run).applyLayout?.(JSON.stringify({ type: "toggleLinked" }));
    },
  },
  {
    id: "view.toggleGridLines",
    title: "Show Grid Lines",
    category: "view",
    target: "none",
    upstreamKey: "Show Grid Lines",
    menuPath: ["View"],
    isEnabled: () => true,
    isChecked: (state) => state.showGridLines,
    run: (run) => {
      intentsOf(run).setViewSetting?.("showGridLines", !run.state.showGridLines);
    },
  },
  {
    id: "view.toggleOverlayBorder",
    title: "Border on Active Video",
    category: "view",
    target: "none",
    upstreamKey: "Show Overlay Border",
    menuPath: ["View"],
    isEnabled: () => true,
    isChecked: (state) => state.showOverlayBorder,
    run: (run) => {
      intentsOf(run).setViewSetting?.("showOverlayBorder", !run.state.showOverlayBorder);
    },
  },

  {
    id: "view.overlayShowPointer",
    title: "When Pointer Stops",
    category: "view",
    target: "none",
    upstreamKey: "Overlay When Pointer Stops",
    menuPath: ["View", "Show Overlay"],
    isEnabled: () => true,
    isChecked: (state) => state.overlayShow === "pointer",
    run: (run) => {
      intentsOf(run).setViewSetting?.("overlayShow", "pointer");
    },
  },
  {
    id: "view.overlayShowAlways",
    title: "Always",
    category: "view",
    target: "none",
    upstreamKey: "Overlay Always",
    menuPath: ["View", "Show Overlay"],
    isEnabled: () => true,
    isChecked: (state) => state.overlayShow === "always",
    run: (run) => {
      intentsOf(run).setViewSetting?.("overlayShow", "always");
    },
  },
  {
    id: "view.overlayShowNever",
    title: "Never",
    category: "view",
    target: "none",
    upstreamKey: "Overlay Never",
    menuPath: ["View", "Show Overlay"],
    isEnabled: () => true,
    isChecked: (state) => state.overlayShow === "never",
    run: (run) => {
      intentsOf(run).setViewSetting?.("overlayShow", "never");
    },
  },

  // Playlist settings.
  ...SEEK_SYNC_ACTIONS.map(
    (entry): ActionDef => ({
      id: entry.id,
      title: entry.title,
      category: "playlist",
      target: "none",
      upstreamKey: entry.upstreamKey,
      menuPath: ["Playback", "Sync"],
      isEnabled: () => true,
      isChecked: (state) => state.seekSyncMode === entry.mode,
      run: (run) => {
        intentsOf(run).setViewSetting?.("seekSyncMode", entry.mode);
      },
    }),
  ),

  // Help.
  {
    id: "help.checkForUpdates",
    title: "Check for Updates…",
    category: "help",
    target: "none",
    menuPath: ["Help"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).checkForUpdates?.();
    },
  },
  {
    id: "help.reportIssue",
    title: "Report Issue…",
    category: "help",
    target: "none",
    menuPath: ["Help"],
    isEnabled: () => true,
    run: (run) => {
      intentsOf(run).reportIssue?.();
    },
  },
];

/** The manifest, frozen so no import can mutate the registry. */
export const ACTIONS: readonly ActionDef[] = Object.freeze(BASE_ACTIONS);

/** The manifest by id. */
export const ACTIONS_BY_ID: ReadonlyMap<string, ActionDef> = new Map(
  ACTIONS.map((action) => [action.id, action]),
);

/** The action with `id`, if the manifest has it. */
export function actionById(id: string): ActionDef | undefined {
  return ACTIONS_BY_ID.get(id);
}

/** The English source title (before the render-time translation). */
export function sourceTitle(def: ActionDef, state: ActionContextState, targetCell: CellActionState | undefined): string {
  if (def.titles !== undefined) {
    const checked = def.isChecked?.(state, targetCell) ?? false;
    return checked ? def.titles[1] : def.titles[0];
  }
  return def.menuTitle ?? def.title;
}

/**
 * The title a menu shows: the English source string resolved **now**, through
 * the injected translation (identity until P3.4). Nothing is translated when
 * the module is imported.
 */
export function titleAtRender(
  def: ActionDef,
  state: ActionContextState,
  targetCell: CellActionState | undefined,
  translate: (source: string) => string = (source) => source,
): string {
  return translate(sourceTitle(def, state, targetCell));
}

/** The actions a keymap binds: default keys with the keyboard as owner. */
export function keymappedActions(): ActionDef[] {
  return ACTIONS.filter(
    (action) => action.defaultKey !== undefined && (action.keyOwner ?? "keymap") === "keymap",
  );
}

/** The actions the application menu owns as shortcut dispatchers. */
export function menuKeyActions(): ActionDef[] {
  return ACTIONS.filter(
    (action) => action.defaultKey !== undefined && action.keyOwner === "menu",
  );
}

/**
 * Resolves an action's target cells from the snapshot and the dispatch's
 * options. Never guesses: `contextCell` resolves only from the explicit
 * clicked cell and `active` only from the store's active cell.
 */
export function resolveTargets(
  target: ActionTarget,
  state: ActionContextState,
  options: DispatchOptions,
): string[] {
  switch (target) {
    case "none":
      return [];
    case "all":
      return playableCells(state).map((cell) => cell.id);
    case "active": {
      // A context menu passes the clicked cell explicitly: it acts on that
      // cell even for a `target: "active"` item, and the Active Cell is
      // never touched (SPEC §5.5, issue #13).
      const override = options.targetCellId ?? options.contextCellId;
      if (override !== undefined) {
        return state.order.includes(override) ? [override] : [];
      }
      return state.activeCellId === null ? [] : [state.activeCellId];
    }
    case "contextCell": {
      const id = options.targetCellId ?? options.contextCellId;
      return id === undefined || !state.order.includes(id) ? [] : [id];
    }
  }
}

/** The first resolved cell's state. */
function targetCellOf(state: ActionContextState, targetIds: string[]): CellActionState | undefined {
  const id = targetIds[0];
  return id === undefined ? undefined : state.cells[id];
}

/**
 * Checks the disabled guard, resolves the target and runs the handler.
 *
 * Every trigger goes through here: an application-menu item's `onSelect`, a
 * context-menu item, a `keymap.bind` handler and a direct test call. The
 * guard runs first, so a disabled action never runs its handler whichever
 * path reached it (issue #13's acceptance criterion).
 */
export function dispatchAction(
  actionId: string,
  ctx: ActionContext,
  options: DispatchOptions = {},
): DispatchResult {
  const def = actionById(actionId);
  if (def === undefined) {
    const result: DispatchResult = {
      actionId,
      dispatched: false,
      reason: "unknown",
      targetCellIds: [],
    };
    ctx.observe?.(actionId, [], result);
    return result;
  }

  const state = ctx.state();
  const targetCellIds = resolveTargets(def.target, state, options);

  if (def.target !== "none" && targetCellIds.length === 0) {
    const result: DispatchResult = {
      actionId,
      dispatched: false,
      reason: "no-target",
      targetCellIds,
    };
    ctx.observe?.(actionId, targetCellIds, result);
    return result;
  }

  const targetCell = targetCellOf(state, targetCellIds);
  if (!def.isEnabled(state, targetCell, targetCellIds)) {
    const result: DispatchResult = {
      actionId,
      dispatched: false,
      reason: "disabled",
      targetCellIds,
    };
    ctx.observe?.(actionId, targetCellIds, result);
    return result;
  }

  def.run({
    ctx,
    state,
    action: def,
    targetCellIds,
    targetCell,
    options,
  });

  const result: DispatchResult = {
    actionId,
    dispatched: true,
    reason: "ok",
    targetCellIds,
  };
  ctx.observe?.(actionId, targetCellIds, result);
  return result;
}

/** The dynamic track items one cell offers, for the menu builders. */
export function trackChoices(
  state: ActionContextState,
  cellId: string | null,
  kind: "audio" | "subtitle",
): { id: number; label: string; checked: boolean }[] {
  const target = cellId === null ? undefined : state.cells[cellId];
  const selected = selectedTrackOf(target, kind);
  return tracksOf(target, kind).map((track) => ({
    id: track.id,
    label: track.label,
    checked: selected === track.id,
  }));
}

/** Whether a view-setting value is currently off, for the toggle handlers. */
export function isViewSettingOn(state: ActionContextState, setting: ActionViewSetting): boolean {
  switch (setting) {
    case "showOverlayBorder":
      return state.showOverlayBorder;
    case "showGridLines":
      return state.showGridLines;
    case "overlayShow":
      return state.overlayShow !== "never";
    case "pauseSync":
      return state.pauseSync;
    case "rateSync":
      return state.rateSync;
    case "viewSync":
      return state.viewSync;
    case "seekSyncMode":
      return state.seekSyncMode !== "disabled";
  }
}
