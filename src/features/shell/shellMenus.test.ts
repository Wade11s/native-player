import type { MenuItem } from "nsh/desktop";
import { expect, test } from "nsh/test";

import { buildApplicationMenuItems } from "../../runtime/actionMenus";
import { emptyActionContextState, type ActionContext } from "../../runtime/actionTypes";

import { initializeI18n, applyLanguageSetting, createLocalizedActionContext } from "../i18n";
import { CHECK_FOR_UPDATES_LABEL } from "../updates";

import { buildShellApplicationMenuItems, type ShellMenuActions } from "./shellMenus";

function labelsIn(items: readonly MenuItem[]): string[] {
  const out: string[] = [];
  for (const item of items) {
    if ("label" in item && typeof item.label === "string") out.push(item.label);
    if ("submenu" in item && Array.isArray(item.submenu)) out.push(...labelsIn(item.submenu));
  }
  return out;
}

function topSubmenu(items: readonly MenuItem[], label: string): MenuItem[] {
  for (const item of items) {
    if ("label" in item && item.label === label && "submenu" in item && Array.isArray(item.submenu)) {
      return item.submenu;
    }
  }
  throw new Error(`top-level menu ${label} not found`);
}

type CommandItem = MenuItem & {
  label?: string;
  onSelect?: () => void;
  disabled?: boolean;
  shortcut?: string;
};

function findItem(items: readonly MenuItem[], label: string): CommandItem {
  for (const item of items) {
    if ("label" in item && item.label === label) return item as CommandItem;
  }
  throw new Error(`item ${label} not found`);
}

function makeActions(): ShellMenuActions & { calls: string[] } {
  const calls: string[] = [];
  const record = (name: string) => () => {
    calls.push(name);
  };
  return {
    calls,
    openCheckup: record("checkup"),
    openBookmarks: record("bookmarks"),
    openBookmarkLibrary: record("library"),
    openGridTemplates: record("templates"),
    openShortcuts: record("shortcuts"),
    openPlaybackDecoding: record("decoding"),
    openLanguageUpdates: record("langUpdates"),
    openCredits: record("credits"),
    openLegacyImport: record("legacy"),
    moveToTrash: record("trash"),
  };
}

const BASE_CTX: ActionContext = {
  state: () => emptyActionContextState(),
  translate: (s) => s,
};

test("Check for Updates… appears exactly once in the whole menu bar, right before Settings…", () => {
  const actions = makeActions();
  const item: MenuItem = { label: CHECK_FOR_UPDATES_LABEL, onSelect: actions.openLanguageUpdates };
  const items = buildShellApplicationMenuItems(emptyActionContextState(), BASE_CTX, {
    updateItem: item,
    trash: { isDeletable: false, deleteMode: "trash", isDeleting: false },
    actions,
  });

  const all = labelsIn(items);
  expect(all.filter((l) => l === CHECK_FOR_UPDATES_LABEL).length).toBe(1);

  const appSub = topSubmenu(items, "NativePlayer");
  const labels = appSub.map((i) => ("label" in i ? i.label : ""));
  const uIdx = labels.indexOf(CHECK_FOR_UPDATES_LABEL);
  const sIdx = labels.indexOf("Settings…");
  expect(uIdx).toBeGreaterThanOrEqual(0);
  expect(sIdx).toBe(uIdx + 1);

  // Language & Updates and Credits sit right above the check item in App menu.
  expect(labels.includes("Language and Updates…")).toBe(true);
  expect(labels.includes("Translation Credits…")).toBe(true);
  expect(labels.indexOf("Language and Updates…")).toBeLessThan(uIdx);
  expect(labels.indexOf("Translation Credits…")).toBeLessThan(uIdx);

  // Base menu arrays were not mutated.
  const baseHelp = topSubmenu(buildApplicationMenuItems(emptyActionContextState(), BASE_CTX), "Help");
  expect(baseHelp.map((i) => ("label" in i ? i.label : "")).filter((l) => l === CHECK_FOR_UPDATES_LABEL).length).toBe(1);
});

test("Move to Trash carries the #29 predicate and policy, never a shortcut, and is disabled on permanent mode", () => {
  const actions = makeActions();
  const enabled = buildShellApplicationMenuItems(emptyActionContextState(), BASE_CTX, {
    updateItem: { label: CHECK_FOR_UPDATES_LABEL },
    trash: { isDeletable: true, deleteMode: "trash", isDeleting: false },
    actions,
  });
  const fileSub = topSubmenu(enabled, "File");
  const trashItem = findItem(fileSub, "Move to Trash") as { disabled?: boolean; onSelect?: () => void };
  expect(trashItem.disabled).toBe(false);
  expect("shortcut" in trashItem).toBe(false);
  expect("submenu" in trashItem).toBe(false);
  trashItem.onSelect?.();
  expect(actions.calls).toEqual(["trash"]);

  for (const trash of [
    { isDeletable: false, deleteMode: "trash" as const, isDeleting: false },
    { isDeletable: true, deleteMode: "permanent" as const, isDeleting: false },
    { isDeletable: true, deleteMode: "trash" as const, isDeleting: true },
  ]) {
    const dis = buildShellApplicationMenuItems(emptyActionContextState(), BASE_CTX, {
      updateItem: { label: CHECK_FOR_UPDATES_LABEL },
      trash,
      actions: makeActions(),
    });
    const entry = findItem(topSubmenu(dis, "File"), "Move to Trash") as { disabled?: boolean; shortcut?: string };
    expect(entry.disabled).toBe(true);
    expect(entry.shortcut).toBe(undefined);
  }
});

test("feature entrances appear in their documented menus with no duplicate labels and dispatch once", () => {
  const actions = makeActions();
  const items = buildShellApplicationMenuItems(emptyActionContextState(), BASE_CTX, {
    updateItem: { label: CHECK_FOR_UPDATES_LABEL },
    trash: { isDeletable: false, deleteMode: "trash", isDeleting: false },
    actions,
  });

  // Each shell-added label appears at most once in its target submenu. (The
  // untouched P1.7 base Playback menu already has two items labelled "Speed":
  // rate-speed and sync-speed — src/runtime stays at 0 diff.)
  const targetPairs: [string, string][] = [
    ["NativePlayer", "Language and Updates…"],
    ["NativePlayer", "Translation Credits…"],
    ["NativePlayer", "Check for Updates…"],
    ["File", "Move to Trash"],
    ["File", "Import from GridPlayer…"],
    ["Playback", "Manage Bookmarks…"],
    ["Playback", "Bookmark Library…"],
    ["View", "Grid Templates…"],
    ["Window", "Keyboard Shortcuts…"],
    ["Window", "Decoding and Playback…"],
    ["Window", "Checkup…"],
  ];
  for (const [top, label] of targetPairs) {
    const sub = topSubmenu(items, top);
    const count = sub.filter((i) => "label" in i && i.label === label).length;
    expect(count).toBe(1);
  }

  findItem(topSubmenu(items, "Playback"), "Manage Bookmarks…").onSelect?.();
  findItem(topSubmenu(items, "Playback"), "Bookmark Library…").onSelect?.();
  findItem(topSubmenu(items, "View"), "Grid Templates…").onSelect?.();
  findItem(topSubmenu(items, "Window"), "Keyboard Shortcuts…").onSelect?.();
  findItem(topSubmenu(items, "Window"), "Decoding and Playback…").onSelect?.();
  findItem(topSubmenu(items, "Window"), "Checkup…").onSelect?.();
  findItem(topSubmenu(items, "File"), "Import from GridPlayer…").onSelect?.();
  expect(actions.calls).toEqual(["bookmarks", "library", "templates", "shortcuts", "decoding", "checkup", "legacy"]);

  // Rebuilding twice over the same base context stays identical and side-effect free.
  const again = buildShellApplicationMenuItems(emptyActionContextState(), BASE_CTX, {
    updateItem: { label: CHECK_FOR_UPDATES_LABEL },
    trash: { isDeletable: false, deleteMode: "trash", isDeleting: false },
    actions: makeActions(),
  });
  expect(labelsIn(again)).toEqual(labelsIn(items));
});

test("createLocalizedActionContext translates application menu labels and restores English", () => {
  initializeI18n();
  const state = emptyActionContextState();
  const enBefore = buildApplicationMenuItems(state, BASE_CTX).map((i) => ("label" in i ? i.label : "")).filter(Boolean);
  try {
    applyLanguageSetting("zh_CN");
    const zhCtx = createLocalizedActionContext(BASE_CTX);
    const zhLabels = buildApplicationMenuItems(state, zhCtx).map((i) => ("label" in i ? i.label : "")).filter(Boolean);
    expect(zhLabels).not.toEqual(enBefore);
  } finally {
    applyLanguageSetting("en_US");
  }
  const restored = buildApplicationMenuItems(state, BASE_CTX).map((i) => ("label" in i ? i.label : "")).filter(Boolean);
  expect(restored).toEqual(enBefore);
});
