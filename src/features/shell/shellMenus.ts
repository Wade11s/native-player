// Pure assembly of the root shell's application menu (ADR `0028` §3.1).
//
// Pure data in, plain `MenuItem[]` out: unit tests call this function directly
// without opening an app, and `AppShell` calls it inside its single
// `Menu.setApplicationMenu` effect. Never mutates `base` items or submenus.

import type { MenuItem } from "nsh/desktop";

import { buildApplicationMenuItems } from "../../runtime/actionMenus";
import type { ActionContext, ActionContextState } from "../../runtime/actionTypes";

import {
  buildFileMenuDeleteSection,
  type DeleteActionState,
  type MenuEntry,
} from "../libraryTools";
import { insertUpdateMenuItem } from "../updates";

export interface ShellMenuActions {
  openCheckup: () => void;
  openBookmarks: () => void;
  openBookmarkLibrary: () => void;
  openGridTemplates: () => void;
  openShortcuts: () => void;
  openPlaybackDecoding: () => void;
  openLanguageUpdates: () => void;
  openCredits: () => void;
  openLegacyImport: () => void;
  moveToTrash: () => void;
}

export interface ShellMenuOptions {
  /** Built via `buildCheckForUpdatesItem(updateController)`. */
  updateItem: MenuItem;
  /** Move to Trash predicate + policy snapshot (`#29` gates). */
  trash: DeleteActionState;
  actions: ShellMenuActions;
  /** Translate our own labels (`tSource` at runtime; identity in unit tests). */
  translate?: (source: string) => string;
}

const SEPARATOR: MenuItem = { type: "separator" };

type WithSubmenu = MenuItem & { submenu?: MenuItem[] };

function submenuOf(item: MenuItem | undefined): MenuItem[] | null {
  if (!item) return null;
  const sub = (item as WithSubmenu).submenu;
  return Array.isArray(sub) ? sub : null;
}

function labelOf(item: MenuItem): string | undefined {
  if (typeof item !== "object" || item === null) return undefined;
  const l = (item as { label?: string }).label;
  return typeof l === "string" ? l : undefined;
}

function command(label: string, onSelect: () => void, disabled = false): MenuItem {
  return { label, disabled, onSelect };
}

/** Copy outer menu items and any submenu arrays so base arrays stay untouched. */
function cloneMenus(items: readonly MenuItem[]): MenuItem[] {
  return items.map((item) => {
    const sub = submenuOf(item);
    if (sub !== null) {
      return { ...(item as WithSubmenu), submenu: [...sub] };
    }
    return { ...(item as object) } as MenuItem;
  });
}

/** Append a group of items with one separator before it, skipping duplicate labels. */
function appendGroup(target: MenuItem[], extras: readonly MenuItem[]): void {
  const fresh = extras.filter((item) => {
    const l = labelOf(item);
    if (l === undefined) return true;
    return !target.some((existing) => labelOf(existing) === l);
  });
  if (fresh.length === 0) return;
  const last = target.length > 0 ? target[target.length - 1] : undefined;
  if (target.length > 0 && (!last || !("type" in last) || (last as { type?: string }).type !== "separator")) {
    target.push(SEPARATOR);
  }
  target.push(...fresh);
}

/** Insert one command immediately before a matching label (`insertUpdateMenuItem` helper). */
function insertBefore(items: MenuItem[], item: MenuItem, beforeLabels: readonly string[]): MenuItem[] {
  return insertUpdateMenuItem(items, item, beforeLabels);
}

function findMenu(items: readonly MenuItem[], labels: readonly string[]): MenuItem[] | null {
  for (const label of labels) {
    const found = items.find((item) => labelOf(item) === label && submenuOf(item) !== null);
    if (found) {
      const sub = submenuOf(found);
      if (sub !== null) return sub;
    }
  }
  return null;
}

export function buildShellApplicationMenuItems(
  state: ActionContextState,
  ctx: ActionContext,
  options: ShellMenuOptions,
): MenuItem[] {
  const t = options.translate ?? ((source: string) => source);
  const items = cloneMenus(buildApplicationMenuItems(state, ctx));
  const { actions } = options;

  const settingsLabels = [
    t("Settings…"),
    "Settings…",
    "Settings",
    "Preferences…",
  ];

  // 1. App menu (NativePlayer): language/updates + credits before Settings, then
  //    "Check for Updates…" immediately before Settings… (upstream placement).
  const appSubmenu =
    findMenu(items, [t("NativePlayer"), "NativePlayer"]) ??
    submenuOf(items[0]);

  // Narrow to a concrete array without assuming `items[0]` when `appSubmenu` null.
  const appTarget: MenuItem[] | null =
    appSubmenu !== null
      ? appSubmenu
      : findFirstSubmenu(items);

  if (appTarget !== null) {
    const withSettings = insertBefore(
      appTarget,
      command(t("Language and Updates…"), actions.openLanguageUpdates),
      settingsLabels,
    );
    const withCredits = insertBefore(
      withSettings,
      command(t("Translation Credits…"), actions.openCredits),
      settingsLabels,
    );
    const withUpdates = insertUpdateMenuItem(withCredits, options.updateItem, settingsLabels);
    replaceSubmenu(items, appTarget, withUpdates);
  }

  // 2. File menu: Move to Trash section (separator + item, no shortcut) and legacy import.
  const fileSub = findMenu(items, [t("File"), "File"]);
  if (fileSub !== null) {
    const deleteEntries: readonly MenuEntry[] = buildFileMenuDeleteSection(options.trash);
    const deleteItems: MenuItem[] = deleteEntries.map((entry) =>
      entry.kind === "separator"
        ? SEPARATOR
        : command(t(entry.title), actions.moveToTrash, !entry.enabled),
    );
    // Drop leading separator duplication: appendGroup inserts its own separator.
    const itemOnly = deleteItems.filter((entry) => labelOf(entry) !== undefined);
    appendGroup(fileSub, [
      ...itemOnly,
      command(t("Import from GridPlayer…"), actions.openLegacyImport),
    ]);
  }

  // 3. Playback menu: Bookmarks manager and Bookmark Library manager.
  const playbackSub = findMenu(items, [t("Playback"), "Playback"]);
  if (playbackSub !== null) {
    appendGroup(playbackSub, [
      command(t("Manage Bookmarks…"), actions.openBookmarks),
      command(t("Bookmark Library…"), actions.openBookmarkLibrary),
    ]);
  }

  // 4. View menu: Grid Template Manager.
  const viewSub = findMenu(items, [t("View"), "View"]);
  if (viewSub !== null) {
    appendGroup(viewSub, [command(t("Grid Templates…"), actions.openGridTemplates)]);
  }

  // 4b. Help menu: remove the old placeholder `help.checkForUpdates` label so
  //     there is exactly ONE "Check for Updates…" item in the menu bar — the
  //     real controller-backed one before Settings in the App menu (ADR 0003).
  //     `intents.checkForUpdates` also points to the real controller, so the
  //     `help.checkForUpdates` action shortcut still checks for real.
  const helpSub = findMenu(items, [t("Help"), "Help"]);
  if (helpSub !== null) {
    const updateLabels = new Set<string>([
      labelOf(options.updateItem) ?? "Check for Updates…",
      t("Check for Updates…"),
      "Check for Updates…",
    ]);
    const filtered = helpSub.filter((item) => {
      const l = labelOf(item);
      return l === undefined || !updateLabels.has(l);
    });
    replaceSubmenu(items, helpSub, filtered);
  }

  // 5. Window menu: Keyboard Shortcuts, Decoding & Playback, Checkup.
  const windowSub = findMenu(items, [t("Window"), "Window"]);
  if (windowSub !== null) {
    appendGroup(windowSub, [
      command(t("Keyboard Shortcuts…"), actions.openShortcuts),
      command(t("Decoding and Playback…"), actions.openPlaybackDecoding),
      command(t("Checkup…"), actions.openCheckup),
    ]);
  }

  return items;
}

function findFirstSubmenu(items: readonly MenuItem[]): MenuItem[] | null {
  for (const item of items) {
    const sub = submenuOf(item);
    if (sub !== null) return sub;
  }
  return null;
}

function replaceSubmenu(items: MenuItem[], oldSub: MenuItem[], newSub: MenuItem[]): void {
  for (let i = 0; i < items.length; i += 1) {
    const item = items[i] as WithSubmenu;
    if (item.submenu === oldSub) {
      items[i] = { ...item, submenu: newSub };
      return;
    }
  }
}
