// The application menu bar and the cell context menus (P1.7, issue #13).
//
// Both are built from the same manifest (`actions.ts`) and the same snapshot
// (`activeCellStore.actionStateSnapshot()`), so a disabled action is disabled
// in both places and a checkmark reads the same state:
//
// - `buildApplicationMenuItems(state, ctx)` → the macOS menu bar, installed
//   inside an `effect` so `checked`/`disabled`/labels follow the signals it
//   reads. The first submenu is the App menu (AppKit titles it with the app's
//   name), then File, Playback, Video, Audio, Subtitles, Window, View, Help
//   (ADR `0011`).
// - `buildContextMenuItems(cellId, state, ctx)` → the menu `Menu.popup` shows
//   on `onContextMenu`. Every item dispatches with `{ targetCellId: cellId }`,
//   so a menu opened on B acts on B even when A is the Active Cell; the
//   Active Cell is never changed by opening a menu (upstream's
//   `contextMenuEvent` only records the position, `menu.py:25-47`).
//
// Menu-owned globals (Open/Save/Settings/Quit) carry their `shortcut` and
// dispatch from the item itself; transport keys are owned by
// `actionKeymap.ts` (with `when: "notEditing"`) and their menu items omit
// `shortcut` because macOS menus have no display-only shortcut field.
// Measured on NSH 0.10.1 (P0.4,
// `docs/spike/p0.4-input-and-overlay.md` §5): a `keymap.bind` handler wins
// over a menu item with the same shortcut, so pressing Space dispatches
// exactly once, through the keymap.

import { cleanup, effect } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import {
  ACTIONS,
  SEEK_STEP_MS,
  actionById,
  dispatchAction,
  titleAtRender,
  trackChoices,
} from "./actions";
import type {
  ActionContext,
  ActionContextState,
  ActionMenuItem,
  CellActionState,
  DispatchOptions,
} from "./actionTypes";

/** The identity translation until P3.4's bundles are wired. */
function translateWith(ctx: ActionContext): (source: string) => string {
  return ctx.translate ?? ((source) => source);
}

/** The cell an item is about (the clicked one for a context menu). */
function targetCellOf(
  state: ActionContextState,
  def: { target: string },
  contextCellId?: string,
): CellActionState | undefined {
  if (contextCellId !== undefined) return state.cells[contextCellId];
  if (def.target === "active" && state.activeCellId !== null) {
    return state.cells[state.activeCellId];
  }
  return undefined;
}

/** The target ids an item's enabled guard is evaluated with. */
function targetIdsOf(
  state: ActionContextState,
  def: { target: string },
  contextCellId?: string,
): string[] {
  if (contextCellId !== undefined) return [contextCellId];
  if (def.target === "active") {
    return state.activeCellId === null ? [] : [state.activeCellId];
  }
  if (def.target === "all") {
    return state.order.filter((id) => state.cells[id]?.hasVideo === true);
  }
  return [];
}

/**
 * One menu item for a manifest action.
 *
 * `contextCellId` makes every item target that cell: the context menu's
 * playback/video/audio items all pass it, so the right-clicked cell is the
 * only cell they touch. The disabled flag is the same `isEnabled` guard
 * `dispatchAction` runs (the item is dimmed **and** the guard refuses a
 * programmatic or shortcut call).
 */
export function menuItemFor(
  actionId: string,
  state: ActionContextState,
  ctx: ActionContext,
  contextCellId?: string,
): MenuItem | null {
  const def = actionById(actionId);
  if (def === undefined) return null;

  const translate = translateWith(ctx);
  const targetCell = targetCellOf(state, def, contextCellId);
  const targetIds = targetIdsOf(state, def, contextCellId);
  const enabled = def.isEnabled(state, targetCell, targetIds);
  const checked = def.isChecked?.(state, targetCell);

  const dispatchOptions: DispatchOptions =
    contextCellId === undefined ? {} : { targetCellId: contextCellId };

  const item: Extract<MenuItem, { onSelect?: () => void }> = {
    label: titleAtRender(def, state, targetCell, translate),
    onSelect: () => {
      dispatchAction(def.id, ctx, dispatchOptions);
    },
  };

  if (def.defaultKey !== undefined && def.keyOwner === "menu") {
    item.shortcut = def.defaultKey;
    // Only a menu-owned global carries its shortcut here: NSH's `MenuItem`
    // has no display-only shortcut field on macOS, and an AppKit key
    // equivalent for an unmodified key (Space) would be claimed before a
    // focused text field sees it. Keymap-owned shortcuts are dispatched by
    // `actionKeymap.ts` alone, so one key has exactly one owner and a
    // focused `Input` always keeps the keys it types (SPEC §9.7's
    // recommended solution). The keymap's `keystrokeLabel`/`keymap.label`
    // still gives the hint outside the menu bar.
  }
  if (!enabled) item.disabled = true;
  if (checked !== undefined) item.checked = checked;

  return item;
}

/** A separator item. */
const SEPARATOR: MenuItem = { type: "separator" };

/** The items that exist, dropping `null` (an unknown action id). */
function list(...entries: (MenuItem | null)[]): MenuItem[] {
  return entries.filter((entry): entry is MenuItem => entry !== null);
}

/** A labelled submenu, or `null` when it would have nothing in it. */
function sub(label: string, items: MenuItem[]): MenuItem | null {
  const meaningful = items.filter((item) => item !== SEPARATOR);
  if (meaningful.length === 0) return null;
  return { label, submenu: items };
}

/** The non-empty groups, with one separator between adjacent groups. */
function separated(...groups: MenuItem[][]): MenuItem[] {
  const items: MenuItem[] = [];
  for (const group of groups) {
    if (group.length === 0) continue;
    if (items.length > 0) items.push(SEPARATOR);
    items.push(...group);
  }
  return items;
}

/** A manifest item, or `null`. */
function act(
  id: string,
  state: ActionContextState,
  ctx: ActionContext,
  contextCellId?: string,
): MenuItem | null {
  return menuItemFor(id, state, ctx, contextCellId);
}

/** Manifest items by id, dropping the ones that do not exist. */
function acts(
  ids: readonly string[],
  state: ActionContextState,
  ctx: ActionContext,
  contextCellId?: string,
): MenuItem[] {
  return ids
    .map((id) => act(id, state, ctx, contextCellId))
    .filter((item): item is MenuItem => item !== null);
}

/** The actions whose menu path is exactly `path`, in manifest order. */
function submenuOf(
  path: readonly string[],
  state: ActionContextState,
  ctx: ActionContext,
): MenuItem[] {
  const ids: string[] = [];
  for (const def of ACTIONS) {
    if (def.menuPath.length !== path.length) continue;
    if (!path.every((part, index) => def.menuPath[index] === part)) continue;
    ids.push(def.id);
  }
  return acts(ids, state, ctx);
}

/** The Audio menu's track submenu (dynamic items + "Disabled"). */
function audioTrackItems(
  state: ActionContextState,
  ctx: ActionContext,
  cellId: string | null,
): MenuItem[] {
  const t = translateWith(ctx);
  const choices = trackChoices(state, cellId, "audio");
  const off = act("audio.trackOff", state, ctx, cellId ?? undefined);
  const items = list(off);

  if (choices.length === 0) {
    items.push({ label: t("No Audio Tracks"), disabled: true });
    return items;
  }

  items.push(SEPARATOR);
  for (const choice of choices) {
    items.push({
      label: choice.label,
      checked: choice.checked,
      onSelect: () => {
        dispatchAction("audio.trackSelect", ctx, {
          ...(cellId === null ? {} : { targetCellId: cellId }),
          trackId: choice.id,
        });
      },
    });
  }
  return items;
}

/** The Subtitles menu's track submenu (dynamic items + "Off"). */
function subtitleTrackItems(
  state: ActionContextState,
  ctx: ActionContext,
  cellId: string | null,
): MenuItem[] {
  const t = translateWith(ctx);
  const choices = trackChoices(state, cellId, "subtitle");
  const off = act("subtitles.trackOff", state, ctx, cellId ?? undefined);
  const items = list(off);

  if (choices.length === 0) {
    items.push({ label: t("No Subtitle Tracks"), disabled: true });
    return items;
  }

  items.push(SEPARATOR);
  for (const choice of choices) {
    items.push({
      label: choice.label,
      checked: choice.checked,
      onSelect: () => {
        dispatchAction("subtitles.trackSelect", ctx, {
          ...(cellId === null ? {} : { targetCellId: cellId }),
          trackId: choice.id,
        });
      },
    });
  }
  return items;
}

/** The View Mode submenu for one target cell. */
function viewModeItems(state: ActionContextState, ctx: ActionContext, cellId?: string): MenuItem[] {
  return acts(
    ["video.viewModeFill", "video.viewModeFit", "video.viewModeStretch"],
    state,
    ctx,
    cellId,
  );
}

/** The Aspect Ratio submenu for one target cell. */
function aspectItems(state: ActionContextState, ctx: ActionContext, cellId?: string): MenuItem[] {
  return acts(
    [
      "video.aspectDefault",
      "video.aspect16x9",
      "video.aspect4x3",
      "video.aspect1x1",
      "video.aspect16x10",
      "video.aspect2_21x1",
      "video.aspect2_35x1",
      "video.aspect2_39x1",
      "video.aspect5x4",
    ],
    state,
    ctx,
    cellId,
  );
}

/** The Position (anchor) submenu for one target cell. */
function anchorItems(state: ActionContextState, ctx: ActionContext, cellId?: string): MenuItem[] {
  return acts(
    [
      "video.anchorTopLeft",
      "video.anchorTop",
      "video.anchorTopRight",
      "video.anchorLeft",
      "video.anchorCenter",
      "video.anchorRight",
      "video.anchorBottomLeft",
      "video.anchorBottom",
      "video.anchorBottomRight",
    ],
    state,
    ctx,
    cellId,
  );
}

/** The Transform submenu for one target cell. */
function transformItems(state: ActionContextState, ctx: ActionContext, cellId?: string): MenuItem[] {
  return acts(
    [
      "video.transformNone",
      "video.rotate90",
      "video.rotate180",
      "video.rotate270",
      "video.flipHorizontal",
      "video.flipVertical",
      "video.transpose",
      "video.antiTranspose",
    ],
    state,
    ctx,
    cellId,
  );
}

/** The Volume cap submenu. */
function volumeCapItems(state: ActionContextState, ctx: ActionContext, cellId?: string): MenuItem[] {
  return acts(["audio.volumeMax100", "audio.volumeMax150", "audio.volumeMax200"], state, ctx, cellId);
}

/** The Sync submenu (P1: real state; P2.4 expands the engine behavior). */
function syncItems(state: ActionContextState, ctx: ActionContext): MenuItem[] {
  return acts(
    [
      "playback.togglePauseSync",
      "playback.toggleRateSync",
      "playback.toggleViewSync",
      "playlist.seekSyncDisabled",
      "playlist.seekSyncPercent",
      "playlist.seekSyncTimecode",
    ],
    state,
    ctx,
  );
}

/**
 * The macOS application menu bar for this snapshot.
 *
 * The App menu is custom (About opens our dialog, Settings… is `mod+,`, Quit
 * goes through `requestQuit()` so P1.9's unsaved-changes prompt can run);
 * Hide/Hide Others/Show All are native roles. The Window menu's Minimize,
 * Zoom and Enter Full Screen are native roles too, so they act on the focused
 * window without a handler.
 */
export function buildApplicationMenuItems(
  state: ActionContextState,
  ctx: ActionContext,
): ActionMenuItem[] {
  const t = translateWith(ctx);

  const appMenu: MenuItem = {
    label: t("NativePlayer"),
    submenu: separated(
      list(act("file.about", state, ctx)),
      list(act("file.settings", state, ctx)),
      [{ role: "hide" }, { role: "hideOthers" }, { role: "showAll" }],
      list(act("file.quit", state, ctx)),
    ),
  };

  const fileMenu: MenuItem = {
    label: t("File"),
    submenu: separated(
      acts(["file.openFiles", "file.openFolder", "file.openPlaylist"], state, ctx),
      acts(["file.savePlaylist", "file.savePlaylistAs"], state, ctx),
      acts(["file.closeVideo", "file.closeAllCells"], state, ctx),
    ),
  };

  const seekSubmenu = separated(
    acts(
      ["playback.seekForwardShort", "playback.seekForwardMedium", "playback.seekForwardLong"],
      state,
      ctx,
    ),
    acts(
      ["playback.seekBackwardShort", "playback.seekBackwardMedium", "playback.seekBackwardLong"],
      state,
      ctx,
    ),
  );
  const speedSubmenu = acts(["playback.rateUp", "playback.rateDown", "playback.rateReset"], state, ctx);
  const loopSubmenu = acts(
    ["playback.setLoopStart", "playback.setLoopEnd", "playback.loopFile", "playback.loopReset"],
    state,
    ctx,
  );

  const playbackMenu: MenuItem = {
    label: t("Playback"),
    submenu: separated(
      acts(
        ["playback.playPause", "playback.playAll", "playback.pauseAll", "playback.stop"],
        state,
        ctx,
      ),
      acts(["playback.previousFile", "playback.nextFile"], state, ctx),
      list(
        sub(t("Seek"), seekSubmenu),
        sub(t("Speed"), speedSubmenu),
        sub(t("Loop"), loopSubmenu),
      ),
      syncItems(state, ctx),
      list(
        act("playback.toggleSingleMode", state, ctx),
        act("playback.fullscreen", state, ctx),
      ),
    ),
  };

  const videoMenu: MenuItem = {
    label: t("Video"),
    submenu: separated(
      list(sub(t("View Mode"), viewModeItems(state, ctx))),
      list(sub(t("Aspect Ratio"), aspectItems(state, ctx))),
      list(sub(t("Transform"), transformItems(state, ctx))),
      list(sub(t("Position"), anchorItems(state, ctx))),
      list(sub(t("Zoom"), acts(["video.zoomIn", "video.zoomOut", "video.zoomReset"], state, ctx))),
    ),
  };

  const audioMenu: MenuItem = {
    label: t("Audio"),
    submenu: separated(
      list(sub(t("Audio Track"), audioTrackItems(state, ctx, state.activeCellId))),
      list(act("audio.cycleTrack", state, ctx)),
      list(sub(t("Maximum Volume"), volumeCapItems(state, ctx))),
      acts(["audio.volumeUp", "audio.volumeDown", "audio.toggleMute"], state, ctx),
    ),
  };

  const subtitlesMenu: MenuItem = {
    label: t("Subtitles"),
    submenu: separated(
      list(sub(t("Subtitle Track"), subtitleTrackItems(state, ctx, state.activeCellId))),
      list(act("subtitles.cycleTrack", state, ctx)),
      list(act("subtitles.loadExternal", state, ctx)),
    ),
  };

  const windowMenu: MenuItem = {
    label: t("Window"),
    submenu: separated(
      [{ role: "minimize" }, { role: "zoom" }],
      [{ role: "toggleFullScreen" }],
      list(act("window.toggleAlwaysOnTop", state, ctx)),
    ),
  };

  const viewMenu: MenuItem = {
    label: t("View"),
    submenu: separated(
      list(sub(t("Grid Mode"), submenuOf(["View", "Grid Mode"], state, ctx))),
      acts(["view.gridIncreaseSize", "view.gridDecreaseSize"], state, ctx),
      acts(["view.toggleGridFit", "view.toggleGridLock"], state, ctx),
      acts(["view.toggleGridLines"], state, ctx),
      list(sub(t("Show Overlay"), submenuOf(["View", "Show Overlay"], state, ctx))),
      acts(["view.toggleOverlayBorder"], state, ctx),
    ),
  };

  const helpMenu: MenuItem = {
    label: t("Help"),
    submenu: separated(acts(["help.checkForUpdates", "help.reportIssue"], state, ctx)),
  };

  // The bar order is the documented one; a menu that a future filter empties
  // still contributes its label (the builder never invents menus).
  return [
    appMenu,
    fileMenu,
    playbackMenu,
    videoMenu,
    audioMenu,
    subtitlesMenu,
    windowMenu,
    viewMenu,
    helpMenu,
  ];
}

/**
 * The context menu for one cell, mirroring upstream `params/menu.py`'s
 * `video_active` section restricted to local playback (ADR `0011` records the
 * omitted groups: chapters, bookmarks, snapshots, parameters, grids/tiles).
 *
 * Every item targets `cellId`; opening the menu never changes the Active
 * Cell.
 */
export function buildContextMenuItems(
  cellId: string,
  state: ActionContextState,
  ctx: ActionContext,
): ActionMenuItem[] {
  const t = translateWith(ctx);
  const cell = state.cells[cellId];
  const hasCellVideo = cell?.hasVideo === true;

  const audioGroup = separated(
    list(sub(t("Audio Track"), audioTrackItems(state, ctx, cellId))),
    list(sub(t("Maximum Volume"), volumeCapItems(state, ctx, cellId))),
    acts(["audio.volumeUp", "audio.volumeDown", "audio.toggleMute"], state, ctx, cellId),
  );

  const videoGroup = separated(
    list(sub(t("View Mode"), viewModeItems(state, ctx, cellId))),
    list(sub(t("Aspect Ratio"), aspectItems(state, ctx, cellId))),
    list(sub(t("Transform"), transformItems(state, ctx, cellId))),
    list(sub(t("Position"), anchorItems(state, ctx, cellId))),
    list(sub(t("Zoom"), acts(["video.zoomIn", "video.zoomOut", "video.zoomReset"], state, ctx, cellId))),
  );

  const subtitlesGroup = separated(
    list(sub(t("Subtitle Track"), subtitleTrackItems(state, ctx, cellId))),
    acts(["subtitles.loadExternal"], state, ctx, cellId),
  );

  const items: MenuItem[] = separated(
    acts(["playback.playPause", "playback.stop"], state, ctx, cellId),
    acts(["playback.previousFile", "playback.nextFile"], state, ctx, cellId),
    audioGroup,
    videoGroup,
    subtitlesGroup,
    syncItems(state, ctx),
    acts(["file.closeVideo"], state, ctx, cellId),
  );

  // A cell with no video still shows the menu (Close and the track lists are
  // there), with its items dimmed; `dispatchAction` runs the same guard.
  if (!hasCellVideo) {
    for (const item of items) {
      if (item !== SEPARATOR && "onSelect" in item) item.disabled = true;
    }
  }

  return items;
}

/**
 * Installs the menu bar and keeps it in sync: call it once from a component
 * body. The effect re-runs whenever a signal the snapshot reads changes, and
 * the component's cleanup restores the platform's default menu, so no menu
 * (or shortcut) leaks into a later test in the same process.
 */
export function installApplicationMenu(ctx: ActionContext): void {
  effect(() => {
    Menu.setApplicationMenu(buildApplicationMenuItems(ctx.state(), ctx));
  });

  cleanup(() => {
    Menu.setApplicationMenu(null);
  });
}

/** Restores the platform's default menu (test cleanup and teardown). */
export function resetApplicationMenu(): void {
  Menu.setApplicationMenu(null);
}

/**
 * Opens a cell's context menu at a page position and resolves the popup's
 * promise safely: dismissal by Escape/outside click resolves it, and a
 * refusal is logged instead of becoming an unhandled rejection (P0.4 measured
 * both).
 */
export function showCellContextMenu(
  cellId: string,
  at: { x: number; y: number },
  ctx: ActionContext,
): void {
  const items = buildContextMenuItems(cellId, ctx.state(), ctx);
  void Menu.popup(items, at).catch((error: unknown) => {
    console.error("cell context menu:", error);
  });
}

/**
 * Flattens menu items to `"Playback > Seek > +5s"` labels, for the tests and
 * the ADR. Inline separators are skipped.
 */
export function flattenMenuItemLabels(
  items: readonly (MenuItem | null | undefined | false)[],
  prefix: string[] = [],
): string[] {
  const labels: string[] = [];
  for (const item of items) {
    if (item === null || item === undefined || item === false) continue;
    // The union's separator variant is the only one with a `type`.
    if ("type" in item) continue;
    const label = item.label ?? item.role ?? "";
    const path = [...prefix, label];
    labels.push(path.join(" > "));
    if (item.submenu !== undefined) {
      labels.push(...flattenMenuItemLabels(item.submenu, path));
    }
  }
  return labels;
}

/** The seek step labels, for the ADR and tests (`5s`, `15s`, `30s`). */
export const SEEK_STEP_LABELS = {
  short: `${SEEK_STEP_MS.short / 1000}s`,
  medium: `${SEEK_STEP_MS.medium / 1000}s`,
  long: `${SEEK_STEP_MS.long / 1000}s`,
} as const;
