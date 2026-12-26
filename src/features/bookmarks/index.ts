// The bookmarks, chapters and seek-bar marks feature's public surface (P2.5,
// issue #20).
//
// The shell composes:
//
// ```tsx
// const bookmarks = createBookmarkController({
//   port: createRustBookmarkPort(),
//   format: createRustBookmarkFormat(),
//   dataDir,                                   // <dataDir>/bookmarks.json
//   cells: () => grid.cellsInOrder(),          // [{ cell, uri }]
//   playback: (cellId) => engine.playbackFor(cellId),
//   seek: { seekAbsolute: (cell, ms, exact) => PlayerEngine.seekAbsolute(cell, ms, exact) },
//   openFileAndSeek: (uri, ms) => grid.openInNewCellAndSeek(uri, ms),
//   settings: { bookmarksShared, overlayLine, overlayMarks },
//   persistShared: (shared) => playlistSession.setOverride("playlist/bookmarks_shared", shared),
//   onSetLoopRange: (start, end) => loopController.setRange(start, end),
//   sessionFor: (cellId) => engine.sessionIdFor(cellId),
//   activeCell: () => activeCellStore.id(),
// });
// bookmarks.attach();                          // once, on the first cell
// bookmarks.refreshChapters(cellId, sessionId); // on file load and a poll tick
// <SeekBarMarks marks={markPositions(...)} band={loopBand(...)} />;
// <BookmarksDialog ... />;
// ```
//
// `App.tsx` is outside issue #20's file allowlist, so the wiring above is the
// documented integration (`docs/decisions/0020-bookmarks-chapters-marks.md`);
// every piece it names is exported here.

export {
  bindBookmarkKeymap,
  bookmarkActionById,
  BOOKMARK_ACTIONS,
  effectiveBookmarkBindings,
  isBookmarkKeymapBound,
  keymappableBookmarkActions,
  unbindAllBookmarkKeymaps,
  visibleBookmarkActions,
  type BookmarkActionDef,
  type BookmarkActionHandler,
  type BookmarkActionState,
  type BookmarkBinding,
  type BookmarkKeymapOverrides,
} from "./bookmarkActions";
export {
  createRustBookmarkFormat,
  createRustBookmarkPort,
  shareKindOf,
  type BookmarksModule,
} from "./bookmarkBridge";
export {
  bookmarkIndexInFile,
  createBookmarkController,
  EMPTY_BOOKMARK_STATE,
  findRow,
  findRowAt,
  scopeCell,
  shareKindOfPrompt,
  type BookmarkActionNotice,
  type BookmarkController,
  type BookmarkControllerDeps,
  type BookmarkViewState,
  type UndoEntry,
} from "./bookmarkController";
export {
  actionNamesOf,
  ALL_BOOKMARKS_SUBMENU_ACTIONS,
  buildBookmarksAllMenu,
  buildBookmarksMenu,
  buildChaptersMenu,
  buildPlaylistBookmarksSettingsSection,
  buildPlaylistSettingsMenu,
  BOOKMARKS_SUBMENU_ACTIONS,
  CHAPTERS_SUBMENU_ACTIONS,
  insertLoopChapter,
  LOOP_SUBMENU_ACTIONS,
  PLAYLIST_SETTINGS_ACTIONS,
  PLAYBACK_SUBMENU_ORDER,
  type BookmarkMenuHandlers,
  type BookmarksMenuState,
  type ChaptersMenuState,
} from "./bookmarkMenus";
export { BookmarkNameDialog, type BookmarkNameDialogProps } from "./BookmarkNameDialog";
export {
  BookmarksDialog,
  filterRows,
  rowTestId,
  sortRows,
  type BookmarkSort,
  type BookmarksDialogProps,
} from "./BookmarksDialog";
export {
  isAtBarEnd,
  loopBand,
  markPositions,
  percentAt,
  progressPercent,
} from "./markPositions";
export { SeekBarMarks, type SeekBarMarksProps } from "./SeekBarMarks";
export type {
  AddBookmarkResult,
  Bookmark,
  BookmarkEntry,
  BookmarkFormat,
  BookmarkRow,
  BookmarkSettings,
  BookmarkSnapshot,
  BookmarkStorePort,
  BookmarkSeekPort,
  CellFileState,
  CellPlayback,
  Chapter,
  ChapterRead,
  LoopBand,
  MarkPosition,
  MergeFileRow,
  OpenFileAndSeek,
  PlaylistBookmarkEntry,
  SeekMark,
  SeekMarkKindName,
  ShareKind,
  SharePrompt,
} from "./types";
