// The bookmark and chapter actions (P2.5, issue #20).
//
// Ported from upstream's `TestTheirKeys` (`tests/test_menu_bookmarks.py:66-91`,
// `tests/test_menu_chapters.py:57-79`): **none of them comes with a key**, every
// one but the two menu generators can be given one in the keymap, and the
// show/enable rules are the ones upstream hangs on the actions.
import { expect, test } from "nsh/test";

import {
  bookmarkActionById,
  BOOKMARK_ACTIONS,
  effectiveBookmarkBindings,
  keymappableBookmarkActions,
  visibleBookmarkActions,
  type BookmarkActionState,
} from "./bookmarkActions";

const BOOKMARK_ACTION_KEYS = [
  "Add Bookmark",
  "Previous Bookmark",
  "Next Bookmark",
  "Manage Bookmarks",
  "Previous Bookmark [ALL]",
  "Next Bookmark [ALL]",
];

const CHAPTER_ACTION_KEYS = [
  "Previous Chapter",
  "Next Chapter",
  "Loop Chapter",
];

/** Everything a video can have. */
const READY: BookmarkActionState = {
  hasVideo: true,
  hasBookmarks: true,
  hasChapters: true,
  isShared: true,
};

test("none of them comes with a default key", () => {
  // `test_none_come_with_a_key`, both files.
  for (const upstreamKey of [...BOOKMARK_ACTION_KEYS, ...CHAPTER_ACTION_KEYS]) {
    const action = BOOKMARK_ACTIONS.find((candidate) => candidate.upstreamKey === upstreamKey);
    expect(action).toBeDefined();
    expect(action?.defaultKey).toBeUndefined();
  }

  // And nothing anywhere in the registry smuggles one in.
  for (const action of BOOKMARK_ACTIONS) {
    expect(action.defaultKey).toBeUndefined();
  }
});

test("all but the two menu generators can be given one in the keymap", () => {
  // `test_all_can_be_given_one_in_the_keymap`: "the bookmarks of one video are
  // nothing to bind a key to".
  const keymappable = keymappableBookmarkActions().map((action) => action.upstreamKey);

  for (const upstreamKey of [...BOOKMARK_ACTION_KEYS, ...CHAPTER_ACTION_KEYS]) {
    expect(keymappable).toContain(upstreamKey);
  }

  expect(keymappable).not.toContain("Bookmark List");
  expect(keymappable).not.toContain("Chapter List");
});

test("their show rules are upstream's", () => {
  // `params/actions.py`: Add/Manage are `is_active_seekable`, the jumps and the
  // list are `is_active_has_bookmarks`, the chapter actions
  // `is_active_has_chapters`.
  const empty: BookmarkActionState = {
    hasVideo: false,
    hasBookmarks: false,
    hasChapters: false,
    isShared: true,
  };

  const shownWhenEmpty = visibleBookmarkActions(empty).map((action) => action.upstreamKey);
  expect(shownWhenEmpty).toEqual(["Bookmarks in Playlist", "Share Bookmarks"]);

  const shownWithVideo = visibleBookmarkActions({ ...empty, hasVideo: true }).map(
    (action) => action.upstreamKey,
  );
  expect(shownWithVideo).toContain("Add Bookmark");
  expect(shownWithVideo).toContain("Manage Bookmarks");
  expect(shownWithVideo).not.toContain("Next Bookmark");
  expect(shownWithVideo).not.toContain("Next Chapter");

  const shownReady = visibleBookmarkActions(READY).map((action) => action.upstreamKey);
  expect(shownReady).toContain("Next Bookmark");
  expect(shownReady).toContain("Previous Chapter");
  expect(shownReady).toContain("Loop Chapter");
});

test("the manager is there whenever one can be added", () => {
  // `test_the_manager_is_there_whenever_one_can_be_added`: the two share their
  // `show_if`.
  const add = bookmarkActionById("bookmarks.add");
  const manage = bookmarkActionById("bookmarks.manage");
  expect(add?.showIf(READY)).toBe(manage?.showIf(READY));

  for (const state of [
    { hasVideo: false, hasBookmarks: false, hasChapters: false, isShared: true },
    { hasVideo: true, hasBookmarks: false, hasChapters: false, isShared: true },
  ]) {
    expect(add?.showIf(state)).toBe(manage?.showIf(state));
  }
});

test("sharing reads its checkmark from the playlist", () => {
  const share = bookmarkActionById("playlist.shareBookmarks");
  expect(share?.checked?.({ ...READY, isShared: true })).toBe(true);
  expect(share?.checked?.({ ...READY, isShared: false })).toBe(false);
});

test("a keymap binds nothing until the viewer assigns a key", () => {
  expect(effectiveBookmarkBindings()).toEqual([]);
  expect(effectiveBookmarkBindings({})).toEqual([]);
});

test("an assignment is read by id or by upstream name", () => {
  const byId = effectiveBookmarkBindings({ "bookmarks.next": ["n"] });
  expect(byId).toEqual([{ actionId: "bookmarks.next", keystroke: "n" }]);

  const byUpstream = effectiveBookmarkBindings({ "Next Bookmark": ["shift+n"] });
  expect(byUpstream).toEqual([{ actionId: "bookmarks.next", keystroke: "shift+n" }]);

  // An empty list clears whatever there was (there are no defaults, so this is
  // exactly "no key").
  expect(effectiveBookmarkBindings({ "bookmarks.next": [] })).toEqual([]);
});

test("the menu generators take no key even when asked", () => {
  const bindings = effectiveBookmarkBindings({
    "Bookmark List": ["b"],
    "Chapter List": ["c"],
  });

  expect(bindings).toEqual([]);
});
