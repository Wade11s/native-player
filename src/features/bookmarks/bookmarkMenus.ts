// The Bookmarks, Chapters and Playlist Settings menus (P2.5, issue #20).
//
// Pure builders: they take a snapshot of what a file has and the handlers to
// call, and answer `MenuItem` trees. Nothing here touches the application menu,
// so a test inspects the array and invokes an item's `onSelect` directly — the
// shape `src/runtime/actionMenus.ts` uses, with its own `SEPARATOR`.
//
// The placement is upstream's (`gridplayer/params/menu.py:480-511`), and the
// order tests are upstream's own (`tests/test_menu_bookmarks.py`,
// `tests/test_menu_chapters.py`):
//
// - inside **Playback**: `… Jump (to)`, `Chapters`, `Bookmarks`, `Loop` — the
//   chapters immediately before the bookmarks, the bookmarks immediately before
//   the loop;
// - **Chapters**: `Previous Chapter`, `Next Chapter`, `---`, then the chapter
//   list inline (its own title never appears);
// - **Bookmarks**: `Add Bookmark`, `Previous Bookmark`, `Next Bookmark`,
//   `Manage Bookmarks…`, `---`, then the bookmark list inline;
// - **Loop**: `Loop`, `Random Loop`, `---`, `Set Loop Start`, `Set Loop End`,
//   `Loop Chapter`, `Loop Reset` — `Loop Chapter` between the two set points and
//   the reset (`params/menu.py:503-511`);
// - **Playlist Settings**: `Edit Playlist Settings`, `---`, `Lists in Playlist`,
//   `Bookmarks in Playlist`, `Share Bookmarks`, `---`;
// - **[ALL] → Playback → Bookmarks** has only the two jumps.
//
// A bookmark item **captures its own time** in the closure it is given, never
// its label: two bookmarks may be called the same thing, and both must seek to
// their own place (`test_the_bookmark_menu_item_keeps_its_place`). The label
// still carries the time (`timed_title`: `Name<TAB>01:05`) so the viewer can
// tell them apart.

import type { MenuItem } from "nsh/desktop";

import type { Bookmark, BookmarkFormat, Chapter } from "./types";

/** A separator, the shape `MenuItem` has for one. */
const SEPARATOR: MenuItem = { type: "separator" };

/** Upstream's Playback submenu order (`params/menu.py:480-511`). */
export const PLAYBACK_SUBMENU_ORDER = ["Jump (to)", "Chapters", "Bookmarks", "Loop"] as const;

/** Upstream's Chapters submenu, by action name. */
export const CHAPTERS_SUBMENU_ACTIONS = [
  "Previous Chapter",
  "Next Chapter",
  "---",
  "Chapter List",
] as const;

/** Upstream's Bookmarks submenu, by action name. */
export const BOOKMARKS_SUBMENU_ACTIONS = [
  "Add Bookmark",
  "Previous Bookmark",
  "Next Bookmark",
  "Manage Bookmarks",
  "---",
  "Bookmark List",
] as const;

/** Upstream's Loop submenu, by action name (`params/menu.py:503-511`). */
export const LOOP_SUBMENU_ACTIONS = [
  "Loop",
  "Random Loop",
  "---",
  "Set Loop Start",
  "Set Loop End",
  "Loop Chapter",
  "Loop Reset",
] as const;

/** Upstream's Playlist Settings section, by action name. */
export const PLAYLIST_SETTINGS_ACTIONS = [
  "Edit Playlist Settings",
  "---",
  "Lists in Playlist",
  "Bookmarks in Playlist",
  "Share Bookmarks",
  "---",
] as const;

/** Upstream's `[ALL] → Playback → Bookmarks`, by action name. */
export const ALL_BOOKMARKS_SUBMENU_ACTIONS = [
  "Previous Bookmark [ALL]",
  "Next Bookmark [ALL]",
] as const;

/** What a file's chapters look like to the menu. */
export interface ChaptersMenuState {
  chapters: readonly Chapter[];
  /** Which chapter the video is in. */
  currentIndex: number | null;
  /** The file's length, for the labels' clock layout. */
  lengthMs: number;
  /** Whether a jump would land inside the loop (all true when unset). */
  isReachable?: (index: number) => boolean;
}

/** What a file's bookmarks look like to the menu. */
export interface BookmarksMenuState {
  bookmarks: readonly Bookmark[];
  /** The file's length, for the labels' clock layout. */
  lengthMs: number;
  /** The bookmark the video is at, for the checkmark. */
  currentIndex: number | null;
  /** Whether a jump would land inside the loop. */
  isReachable?: (index: number) => boolean;
}

/** What the menu items do. */
export interface BookmarkMenuHandlers {
  previousChapter(): void;
  nextChapter(): void;
  /** Jump exactly to a chapter's start. */
  seekChapter(index: number, startMs: number): void;
  addBookmark(): void;
  previousBookmark(): void;
  nextBookmark(): void;
  manageBookmarks(): void;
  /** Jump exactly to a bookmark's own time. */
  seekBookmark(timeMs: number): void;
  previousBookmarkAll(): void;
  nextBookmarkAll(): void;
  loopChapter(): void;
  bookmarksInPlaylist(): void;
  shareBookmarks(): void;
  editPlaylistSettings?(): void;
  listsInPlaylist?(): void;
}

/** A chapter's name, as upstream's `ChapterControl.name` answers it. */
function chapterLabel(chapter: Chapter, index: number): string {
  return chapter.name !== null && chapter.name !== ""
    ? chapter.name
    : `Chapter ${index + 1}`;
}

/** One chapter item: its name and where it is, checked on the current one. */
function chapterItem(
  chapter: Chapter,
  index: number,
  state: ChaptersMenuState,
  handlers: BookmarkMenuHandlers,
  format: BookmarkFormat,
): MenuItem {
  return {
    label: format.timedTitle(chapterLabel(chapter, index), chapter.startMs, state.lengthMs),
    checked: state.currentIndex === index,
    disabled: state.isReachable !== undefined && !state.isReachable(index),
    onSelect: () => handlers.seekChapter(index, chapter.startMs),
  };
}

/** One bookmark item: its name and where it is, capturing its own time. */
function bookmarkItem(
  bookmark: Bookmark,
  index: number,
  state: BookmarksMenuState,
  handlers: BookmarkMenuHandlers,
  format: BookmarkFormat,
): MenuItem {
  return {
    label: format.timedTitle(
      bookmark.name ?? format.defaultBookmarkName(index),
      bookmark.timeMs,
      state.lengthMs,
    ),
    checked: state.currentIndex === index,
    disabled: state.isReachable !== undefined && !state.isReachable(index),
    onSelect: () => handlers.seekBookmark(bookmark.timeMs),
  };
}

/**
 * The Chapters submenu (`Playback → Chapters`).
 *
 * No chapters, no submenu: an empty array, which the shell omits — upstream's
 * `Chapter List` and both jumps carry `show_if: is_active_has_chapters`, so a
 * file without chapters has nothing to show.
 */
export function buildChaptersMenu(
  state: ChaptersMenuState,
  handlers: BookmarkMenuHandlers,
  format: BookmarkFormat,
): MenuItem[] {
  if (state.chapters.length === 0) return [];

  const hasChapters = state.chapters.length > 0;

  return [
    {
      label: "Previous Chapter",
      disabled: !hasChapters,
      onSelect: () => handlers.previousChapter(),
    },
    {
      label: "Next Chapter",
      disabled: !hasChapters,
      onSelect: () => handlers.nextChapter(),
    },
    SEPARATOR,
    ...state.chapters.map((chapter, index) =>
      chapterItem(chapter, index, state, handlers, format),
    ),
  ];
}

/**
 * The Bookmarks submenu (`Playback → Bookmarks`).
 *
 * The four commands are always there (upstream gates them on "is the active
 * video seekable"), and the list follows a separator only when the file has
 * bookmarks at all (`Bookmark List`'s `show_if: is_active_has_bookmarks`).
 * A file with none therefore shows no separator and no placeholder row.
 */
export function buildBookmarksMenu(
  state: BookmarksMenuState,
  handlers: BookmarkMenuHandlers,
  format: BookmarkFormat,
): MenuItem[] {
  const items: MenuItem[] = [
    { label: "Add Bookmark", onSelect: () => handlers.addBookmark() },
    {
      label: "Previous Bookmark",
      disabled: state.bookmarks.length === 0,
      onSelect: () => handlers.previousBookmark(),
    },
    {
      label: "Next Bookmark",
      disabled: state.bookmarks.length === 0,
      onSelect: () => handlers.nextBookmark(),
    },
    { label: "Manage Bookmarks…", onSelect: () => handlers.manageBookmarks() },
  ];

  if (state.bookmarks.length === 0) return items;

  items.push(SEPARATOR);
  items.push(
    ...state.bookmarks.map((bookmark, index) =>
      bookmarkItem(bookmark, index, state, handlers, format),
    ),
  );

  return items;
}

/** `[ALL] → Playback → Bookmarks`: the two jumps, nothing else. */
export function buildBookmarksAllMenu(handlers: BookmarkMenuHandlers): MenuItem[] {
  return [
    { label: "Previous Bookmark", onSelect: () => handlers.previousBookmarkAll() },
    { label: "Next Bookmark", onSelect: () => handlers.nextBookmarkAll() },
  ];
}

/**
 * The Loop submenu with `Loop Chapter` in its place: after `Set Loop End`, and
 * before `Loop Reset` (`params/menu.py:503-511`).
 *
 * The rest of the loop's items belong to P2.1's controller; this only inserts
 * the one item issue #20 owns, so there is still one loop submenu.
 */
export function insertLoopChapter(
  loopItems: MenuItem[],
  options: { hasChapters: boolean; handlers: BookmarkMenuHandlers },
): MenuItem[] {
  if (!options.hasChapters) return loopItems;

  const item: MenuItem = {
    label: "Loop Chapter",
    onSelect: () => options.handlers.loopChapter(),
  };

  const reset = loopItems.findIndex(
    (item) => !("type" in item) && item.label === "Loop Reset",
  );

  if (reset < 0) return [...loopItems, item];

  return [...loopItems.slice(0, reset), item, ...loopItems.slice(reset)];
}

/**
 * The Playlist Settings section's bookmark items: `Bookmarks in Playlist…` and
 * the `Share Bookmarks` checkmark.
 *
 * Neither is gated on a video being open — `test_they_are_there_with_no_video_open`
 * — so the section can be built with nothing playing.
 */
export function buildPlaylistBookmarksSettingsSection(
  isShared: boolean,
  handlers: BookmarkMenuHandlers,
): MenuItem[] {
  return [
    {
      label: "Lists in Playlist…",
      onSelect: () => handlers.listsInPlaylist?.(),
    },
    {
      label: "Bookmarks in Playlist…",
      onSelect: () => handlers.bookmarksInPlaylist(),
    },
    {
      label: "Share bookmarks between cells with the same file",
      checked: isShared,
      onSelect: () => handlers.shareBookmarks(),
    },
  ];
}

/**
 * The first six Playlist Settings items, with the bookmark actions where
 * upstream puts them: after editing the playlist and the lists, before the
 * separator that follows.
 */
export function buildPlaylistSettingsMenu(
  isShared: boolean,
  handlers: BookmarkMenuHandlers,
): MenuItem[] {
  return [
    { label: "Edit Playlist Settings…", onSelect: () => handlers.editPlaylistSettings?.() },
    SEPARATOR,
    ...buildPlaylistBookmarksSettingsSection(isShared, handlers),
    SEPARATOR,
  ];
}

/** The action names a menu builder produced, separators as `---` — the form
 * upstream's placement tests compare. */
export function actionNamesOf(items: readonly MenuItem[]): string[] {
  return items.map((item) => ("type" in item ? "---" : (item.label ?? "")));
}
