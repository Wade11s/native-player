// The Booksmarks, Chapters and Playlist Settings menus (P2.5, issue #20).
//
// Ported from upstream's placement tests (`tests/test_menu_bookmarks.py`,
// `tests/test_menu_chapters.py`): where the submenus sit, what is in them, that
// a bookmark item keeps its own time, and that the playlist section is there
// with no video open. The time labels come from the real Rust implementation
// (`createRustBookmarkFormat`), so the label assertions are the oracle's.
import { expect, test } from "nsh/test";
import type { MenuItem } from "nsh/desktop";

import {
  actionNamesOf,
  buildBookmarksAllMenu,
  buildBookmarksMenu,
  buildChaptersMenu,
  buildPlaylistBookmarksSettingsSection,
  buildPlaylistSettingsMenu,
  insertLoopChapter,
  BOOKMARKS_SUBMENU_ACTIONS,
  CHAPTERS_SUBMENU_ACTIONS,
  LOOP_SUBMENU_ACTIONS,
  PLAYBACK_SUBMENU_ORDER,
  PLAYLIST_SETTINGS_ACTIONS,
  type BookmarkMenuHandlers,
} from "./bookmarkMenus";
import { createRustBookmarkFormat } from "./bookmarkBridge";
import type { Bookmark, Chapter } from "./types";

const format = createRustBookmarkFormat();

/** An item's label, failing loudly if the index is a separator. */
function labelAt(items: readonly MenuItem[], index: number): string {
  const item = items[index];
  if ("type" in item) throw new Error(`${index} is a separator`);
  return item.label ?? "";
}

/** Choose one item, failing loudly if the index is a separator. */
function choose(items: readonly MenuItem[], index: number): void {
  const item = items[index];
  if ("type" in item) throw new Error(`${index} is a separator`);
  item.onSelect?.();
}

/** A recording set of handlers. */
function handlers(): { handlers: BookmarkMenuHandlers; calls: string[] } {
  const calls: string[] = [];
  const record = (name: string) => () => {
    calls.push(name);
  };

  return {
    calls,
    handlers: {
      previousChapter: record("previousChapter"),
      nextChapter: record("nextChapter"),
      seekChapter: (index, startMs) => calls.push(`seekChapter(${index}, ${startMs})`),
      addBookmark: record("addBookmark"),
      previousBookmark: record("previousBookmark"),
      nextBookmark: record("nextBookmark"),
      manageBookmarks: record("manageBookmarks"),
      seekBookmark: (timeMs) => calls.push(`seekBookmark(${timeMs})`),
      previousBookmarkAll: record("previousBookmarkAll"),
      nextBookmarkAll: record("nextBookmarkAll"),
      loopChapter: record("loopChapter"),
      bookmarksInPlaylist: record("bookmarksInPlaylist"),
      shareBookmarks: record("shareBookmarks"),
    },
  };
}

const chapters: Chapter[] = [
  { startMs: 0, name: "Intro" },
  { startMs: 40_000, name: null },
  { startMs: 80_000, name: "End" },
];

function bookmark(timeMs: number, name: string | null = null): Bookmark {
  return { timeMs, name, color: null };
}

test("the chapters sit right after Jump (to), then the bookmarks, then the loop", () => {
  // `test_menu_chapters.py::test_chapters_come_right_after_the_other_jumps` and
  // `test_menu_bookmarks.py::test_bookmarks_sit_in_playback_right_after_the_chapters`.
  const order = [...PLAYBACK_SUBMENU_ORDER];

  expect(order.indexOf("Chapters")).toBe(order.indexOf("Jump (to)") + 1);
  expect(order.indexOf("Bookmarks")).toBe(order.indexOf("Chapters") + 1);
  expect(order.indexOf("Bookmarks")).toBeLessThan(order.indexOf("Loop"));
});

test("the chapters submenu is the two jumps, a separator, then the list", () => {
  // `test_menu_chapters.py::test_chapters_sit_in_playback_with_the_list_under_the_jumps`
  expect([...CHAPTERS_SUBMENU_ACTIONS]).toEqual([
    "Previous Chapter",
    "Next Chapter",
    "---",
    "Chapter List",
  ]);

  const { handlers: h } = handlers();
  const items = buildChaptersMenu(
    { chapters, currentIndex: 1, lengthMs: 100_000 },
    h,
    format,
  );

  expect(actionNamesOf(items).slice(0, 2)).toEqual(["Previous Chapter", "Next Chapter"]);
  expect(items[2]).toEqual({ type: "separator" });
  // The list is inline: its own title never appears, and each chapter carries
  // its name and where it is after a tab.
  expect(items).toHaveLength(6);
  expect(items[3]).toMatchObject({ label: "Intro\t00:00" });
  expect(items[4]).toMatchObject({ label: "Chapter 2\t00:40", checked: true });
  expect(items[5]).toMatchObject({ label: "End\t01:20" });
});

test("a chapter item jumps exactly to its own start", () => {
  const { handlers: h, calls } = handlers();
  const items = buildChaptersMenu(
    { chapters, currentIndex: 0, lengthMs: 100_000 },
    h,
    format,
  );

  choose(items, 5);
  expect(calls).toEqual(["seekChapter(2, 80000)"]);
});

test("a chapter the loop leaves out is disabled, never hidden", () => {
  const { handlers: h } = handlers();
  const items = buildChaptersMenu(
    {
      chapters,
      currentIndex: 0,
      lengthMs: 100_000,
      isReachable: (index) => index !== 2,
    },
    h,
    format,
  );

  expect(items[5]).toMatchObject({ disabled: true });
  expect(items[3]).toMatchObject({ disabled: false });
});

test("a file without chapters has no chapters submenu", () => {
  const { handlers: h } = handlers();
  expect(buildChaptersMenu({ chapters: [], currentIndex: null, lengthMs: 0 }, h, format)).toEqual([]);
});

test("the bookmarks submenu is the four commands, then the list", () => {
  // `test_menu_bookmarks.py::test_adding_jumping_and_the_manager_come_first_then_the_list`
  expect([...BOOKMARKS_SUBMENU_ACTIONS]).toEqual([
    "Add Bookmark",
    "Previous Bookmark",
    "Next Bookmark",
    "Manage Bookmarks",
    "---",
    "Bookmark List",
  ]);

  const { handlers: h } = handlers();
  const items = buildBookmarksMenu(
    { bookmarks: [bookmark(10_000), bookmark(45_000, "Goal")], currentIndex: 1, lengthMs: 100_000 },
    h,
    format,
  );

  expect(items.slice(0, 5).map((item) => ("type" in item ? "---" : item.label))).toEqual([
    "Add Bookmark",
    "Previous Bookmark",
    "Next Bookmark",
    "Manage Bookmarks…",
    "---",
  ]);
  expect(items[5]).toMatchObject({ label: "Bookmark 1\t00:10", checked: false });
  expect(items[6]).toMatchObject({ label: "Goal\t00:45", checked: true });
});

test("a file without bookmarks keeps the commands and adds no list", () => {
  const { handlers: h } = handlers();
  const items = buildBookmarksMenu({ bookmarks: [], currentIndex: null, lengthMs: 100_000 }, h, format);

  expect(items).toHaveLength(4);
  expect(items.some((item) => "type" in item)).toBe(false);
  expect(items[1]).toMatchObject({ disabled: true });
  expect(items[2]).toMatchObject({ disabled: true });
});

test("two bookmarks with the same label each jump to their own time", () => {
  // The closure-capture regression: the item carries its bookmark's time, never
  // its label, so identical labels cannot collide.
  const { handlers: h, calls } = handlers();
  const items = buildBookmarksMenu(
    {
      bookmarks: [bookmark(10_000, "Same"), bookmark(45_000, "Same")],
      currentIndex: null,
      lengthMs: 100_000,
    },
    h,
    format,
  );

  // Both are there, and their labels differ only by the time column.
  expect(items).toHaveLength(7);
  expect(labelAt(items, 5)).toBe("Same\t00:10");
  expect(labelAt(items, 6)).toBe("Same\t00:45");

  choose(items, 5);
  choose(items, 6);
  expect(calls).toEqual(["seekBookmark(10000)", "seekBookmark(45000)"]);
});

test("every video at once can only jump", () => {
  // `test_menu_bookmarks.py::test_every_video_at_once_can_only_jump`
  const { handlers: h, calls } = handlers();
  const items = buildBookmarksAllMenu(h);

  expect(items.map((item) => ("type" in item ? "---" : item.label))).toEqual([
    "Previous Bookmark",
    "Next Bookmark",
  ]);

  choose(items, 0);
  choose(items, 1);
  expect(calls).toEqual(["previousBookmarkAll", "nextBookmarkAll"]);
});

test("Loop Chapter sits between the set points and the reset", () => {
  // `test_menu_chapters.py::test_loop_chapter_is_with_the_rest_of_the_loop`
  const { handlers: h, calls } = handlers();
  const loopItems = LOOP_SUBMENU_ACTIONS.filter((name) => name !== "Loop Chapter").map(
    (name) => (name === "---" ? { type: "separator" as const } : { label: name }),
  );

  const inserted = insertLoopChapter(loopItems, { hasChapters: true, handlers: h });

  expect(actionNamesOf(inserted)).toEqual([...LOOP_SUBMENU_ACTIONS]);
  expect(actionNamesOf(inserted).indexOf("Loop Chapter")).toBe(
    actionNamesOf(inserted).indexOf("Loop Reset") - 1,
  );

  choose(inserted, 5);
  expect(calls).toEqual(["loopChapter"]);
});

test("a file without chapters has no Loop Chapter either", () => {
  const { handlers: h } = handlers();
  const loopItems = LOOP_SUBMENU_ACTIONS.filter((name) => name !== "Loop Chapter").map(
    (name) => (name === "---" ? { type: "separator" as const } : { label: name }),
  );

  expect(actionNamesOf(insertLoopChapter(loopItems, { hasChapters: false, handlers: h }))).toEqual(
    loopItems.map((item) => ("type" in item ? "---" : item.label ?? "")),
  );
});

test("the playlist settings section comes after editing the playlist", () => {
  // `test_menu_bookmarks.py::test_they_sit_in_playlist_settings_after_editing_them`
  const { handlers: h } = handlers();
  const items = buildPlaylistSettingsMenu(true, h);
  const names = actionNamesOf(items);

  expect(names).toHaveLength(PLAYLIST_SETTINGS_ACTIONS.length);
  expect(names[0]?.startsWith("Edit Playlist Settings")).toBe(true);
  expect(names[1]).toBe("---");
  expect(names[2]?.startsWith("Lists in Playlist")).toBe(true);
  expect(names[3]?.startsWith("Bookmarks in Playlist")).toBe(true);
  expect(names[4]?.startsWith("Share bookmarks")).toBe(true);
  expect(names[5]).toBe("---");
});

test("the playlist section is there with no video open", () => {
  // `test_menu_bookmarks.py::test_they_are_there_with_no_video_open`
  const { handlers: h, calls } = handlers();
  const items = buildPlaylistBookmarksSettingsSection(false, h);

  expect(items).toHaveLength(3);
  expect(items[2]).toMatchObject({ checked: false });

  choose(items, 1);
  choose(items, 2);
  expect(calls).toEqual(["bookmarksInPlaylist", "shareBookmarks"]);
});

test("sharing reads as it stands in the playlist", () => {
  // `test_menu_bookmarks.py::test_sharing_reads_as_it_does_in_the_settings`
  const { handlers: h } = handlers();

  expect(buildPlaylistBookmarksSettingsSection(true, h)[2]).toMatchObject({ checked: true });
});
