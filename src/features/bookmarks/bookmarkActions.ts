// The bookmark and chapter actions, and the keymap they may be given (P2.5,
// issue #20).
//
// A small registry of this feature's own, beside P1.7's bigger one: the actions
// are upstream's, with upstream's titles and upstream's show/enable rules
// (`gridplayer/params/actions.py:443-530`, `2244-2310`, `3801-3818`).
//
// **None of them comes with a default key.** Upstream's bookmark and chapter
// actions carry no `key` and no `keys`
// (`tests/test_menu_bookmarks.py::test_none_come_with_a_key`,
// `tests/test_menu_chapters.py::test_none_come_with_a_key`): whoever hops
// bookmarks picks the keys. They are still **keymap-assignable** through
// `player/keymap` — every one but the two menu generators (`Bookmark List` and
// `Chapter List`, "nothing to bind a key to"), exactly as upstream's keymap
// tree lists them.
//
// This is the feature's own registry rather than a second entry in P1.7's
// `ACTIONS`: issue #20 owns no file under `src/runtime/`, and the shell can
// merge these descriptors into its menus (ADR `0020` shows where).

import { keymap } from "nsh";

/** What the actions read: the active cell and what it has. */
export interface BookmarkActionState {
  /** The active cell has a seekable video. */
  hasVideo: boolean;
  /** The active cell's file has bookmarks. */
  hasBookmarks: boolean;
  /** The active cell's file has chapters. */
  hasChapters: boolean;
  /** Whether the playlist shares bookmarks between cells. */
  isShared: boolean;
}

/** One action of the feature. */
export interface BookmarkActionDef {
  /** This build's stable id (`bookmarks.add`). */
  id: string;
  /** Upstream's action name, for `player/keymap` overrides (`Add Bookmark`). */
  upstreamKey: string;
  /** Upstream's title, as the menu shows it. */
  title: string;
  /** What it acts on. */
  target: "active" | "all" | "none";
  /** Upstream's `show_if`: whether the item is in the menu at all. */
  showIf: (state: BookmarkActionState) => boolean;
  /** Upstream's `enable_if`: whether the item can be chosen. */
  enabled: (state: BookmarkActionState) => boolean;
  /** A checkmark's state (`Share Bookmarks`). */
  checked?: (state: BookmarkActionState) => boolean;
  /**
   * Never a default key: `undefined` here is the parity rule, and the type says
   * so once rather than ninety times.
   */
  defaultKey?: undefined;
  /** Whether `player/keymap` may bind it (the menu generators may not). */
  keymappable: boolean;
  /** Whether it is a menu generator whose title is never shown. */
  menuGenerator?: boolean;
}

const seekable = (state: BookmarkActionState): boolean => state.hasVideo;
const hasBookmarks = (state: BookmarkActionState): boolean => state.hasBookmarks;
const hasChapters = (state: BookmarkActionState): boolean => state.hasChapters;

/** Every action of the feature, in upstream's menu order per submenu. */
export const BOOKMARK_ACTIONS: readonly BookmarkActionDef[] = [
  {
    id: "chapters.previous",
    upstreamKey: "Previous Chapter",
    title: "Previous Chapter",
    target: "active",
    showIf: hasChapters,
    enabled: hasChapters,
    keymappable: true,
  },
  {
    id: "chapters.next",
    upstreamKey: "Next Chapter",
    title: "Next Chapter",
    target: "active",
    showIf: hasChapters,
    enabled: hasChapters,
    keymappable: true,
  },
  {
    id: "chapters.list",
    upstreamKey: "Chapter List",
    title: "Chapters",
    target: "active",
    showIf: hasChapters,
    enabled: hasChapters,
    keymappable: false,
    menuGenerator: true,
  },
  {
    id: "chapters.loop",
    upstreamKey: "Loop Chapter",
    title: "Loop Chapter",
    target: "active",
    showIf: hasChapters,
    enabled: hasChapters,
    keymappable: true,
  },
  {
    id: "bookmarks.add",
    upstreamKey: "Add Bookmark",
    title: "Add Bookmark",
    target: "active",
    showIf: seekable,
    enabled: seekable,
    keymappable: true,
  },
  {
    id: "bookmarks.previous",
    upstreamKey: "Previous Bookmark",
    title: "Previous Bookmark",
    target: "active",
    showIf: hasBookmarks,
    enabled: hasBookmarks,
    keymappable: true,
  },
  {
    id: "bookmarks.next",
    upstreamKey: "Next Bookmark",
    title: "Next Bookmark",
    target: "active",
    showIf: hasBookmarks,
    enabled: hasBookmarks,
    keymappable: true,
  },
  {
    id: "bookmarks.manage",
    upstreamKey: "Manage Bookmarks",
    title: "Manage Bookmarks…",
    target: "active",
    showIf: seekable,
    enabled: seekable,
    keymappable: true,
  },
  {
    id: "bookmarks.list",
    upstreamKey: "Bookmark List",
    title: "Bookmarks",
    target: "active",
    showIf: hasBookmarks,
    enabled: hasBookmarks,
    keymappable: false,
    menuGenerator: true,
  },
  {
    id: "bookmarks.previousAll",
    upstreamKey: "Previous Bookmark [ALL]",
    title: "Previous Bookmark",
    target: "all",
    showIf: hasBookmarks,
    enabled: hasBookmarks,
    keymappable: true,
  },
  {
    id: "bookmarks.nextAll",
    upstreamKey: "Next Bookmark [ALL]",
    title: "Next Bookmark",
    target: "all",
    showIf: hasBookmarks,
    enabled: hasBookmarks,
    keymappable: true,
  },
  {
    id: "playlist.bookmarksInPlaylist",
    upstreamKey: "Bookmarks in Playlist",
    title: "Bookmarks in Playlist…",
    target: "none",
    // There with no video open (`test_they_are_there_with_no_video_open`).
    showIf: () => true,
    enabled: () => true,
    keymappable: true,
  },
  {
    id: "playlist.shareBookmarks",
    upstreamKey: "Share Bookmarks",
    title: "Share bookmarks between cells with the same file",
    target: "none",
    showIf: () => true,
    enabled: () => true,
    checked: (state) => state.isShared,
    keymappable: true,
  },
];

/** One action by id. */
export function bookmarkActionById(id: string): BookmarkActionDef | undefined {
  return BOOKMARK_ACTIONS.find((action) => action.id === id);
}

/** The actions a keymap may bind (everything but the two menu generators). */
export function keymappableBookmarkActions(): BookmarkActionDef[] {
  return BOOKMARK_ACTIONS.filter((action) => action.keymappable);
}

/** The actions shown in a menu for `state` (upstream's `show_if`). */
export function visibleBookmarkActions(
  state: BookmarkActionState,
  filter: (action: BookmarkActionDef) => boolean = () => true,
): BookmarkActionDef[] {
  return BOOKMARK_ACTIONS.filter((action) => filter(action) && action.showIf(state));
}

/** A user keymap's overrides, keyed by id or by upstream name. */
export type BookmarkKeymapOverrides = Record<string, string[] | undefined>;

/** One effective binding. */
export interface BookmarkBinding {
  actionId: string;
  keystroke: string;
}

/**
 * The effective bindings: **only** what the user assigned.
 *
 * No action has a default key, so an empty keymap binds nothing at all — the
 * parity rule, and the reason the shell can call this on every mount without
 * claiming a single keystroke.
 */
export function effectiveBookmarkBindings(
  overrides: BookmarkKeymapOverrides = {},
): BookmarkBinding[] {
  const bindings: BookmarkBinding[] = [];

  for (const action of keymappableBookmarkActions()) {
    const assigned = overrides[action.id] ?? overrides[action.upstreamKey] ?? [];
    for (const keystroke of assigned) {
      bindings.push({ actionId: action.id, keystroke });
    }
  }

  return bindings;
}

/** What a bound keystroke does. */
export type BookmarkActionHandler = (action: BookmarkActionDef) => void;

/** The unbinds this module made (module scope: one app). */
let activeUnbinds: (() => void)[] = [];

/**
 * Bind the keystrokes the viewer assigned, and nothing else.
 *
 * Every binding uses `when: "notEditing"`, so typing in the bookmark's name
 * field types a key rather than jumping. A keystroke NSH rejects is logged and
 * skipped, never bound to something else. The returned function is the
 * disposer; `unbindAllBookmarkKeymaps()` clears everything this module bound
 * (the shell's quit path and every test's `finally`).
 */
export function bindBookmarkKeymap(
  state: BookmarkActionState,
  handlers: BookmarkActionHandler,
  overrides: BookmarkKeymapOverrides = {},
): () => void {
  unbindAllBookmarkKeymaps();

  for (const binding of effectiveBookmarkBindings(overrides)) {
    const action = bookmarkActionById(binding.actionId);
    if (action === undefined) continue;
    // A hidden action is not a key to press: upstream's `show_if` gates the
    // menu item, and a shortcut for an item that is not there would act on
    // something the viewer cannot see.
    if (!action.showIf(state)) continue;

    try {
      const unbind = keymap.bind(
        binding.keystroke,
        () => handlers(action),
        { when: "notEditing", repeat: false },
      );
      activeUnbinds.push(unbind);
    } catch (error) {
      console.error(
        `keymap: ${action.id} (${binding.keystroke}) was not bound:`,
        error,
      );
    }
  }

  return unbindAllBookmarkKeymaps;
}

/** Removes every binding this module made (idempotent). */
export function unbindAllBookmarkKeymaps(): void {
  for (const unbind of activeUnbinds) unbind();
  activeUnbinds = [];
}

/** Whether any binding is live (a test asserts cleanup). */
export function isBookmarkKeymapBound(): boolean {
  return activeUnbinds.length > 0;
}
