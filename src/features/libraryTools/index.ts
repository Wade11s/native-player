// The library tools feature's public surface (P3.5, issue #29).
//
// The shell composes:
//
// ```tsx
// // Bookmark library manager, over P2.5's rows and store.
// <BookmarkLibraryDialog
//   open={libraryOpen()}
//   onOpenChange={(open) => libraryOpen.set(open)}
//   rows={bookmarks.state().rows}
//   context={{ currentUri, openCells: grid.cellsInOrder(), playlistUris }}
//   timeLabel={(ms) => BookmarkFormat.msTimeTxt(ms, null, true, 3)}
//   onGoTo={(row) => bookmarks.goToBookmark(row)}
//   onRename={(row, name) => bookmarks.renameBookmark(row, name)}
//   onDelete={(rows) => bookmarks.deleteBookmarks(rows)}
//   confirmDelete={(request) => showAlert(request).then((outcome) => outcome.confirmed === true)}
//   onExport={(rows) => saveBackup(backupText(rows))}
//   onImport={() => importBackupFromPanel()}
// />;
//
// // Per-cell playlist view over the cell's list.
// const playlist = createCellPlaylistController({
//   ...
//   orderIndices: (items, sort, reversed) =>
//     createRustM3uListPort(MediaLists).orderIndices(items, sort, reversed),
// });
// <CellPlaylistDialog controller={playlist} currentKey={cell.currentKey} totalCount={cell.items.length} ... />;
//
// // Local `.m3u` import/export.
// const m3u = createM3uController({ panel, files, lists: createRustM3uListPort(MediaLists), ... });
// <PlaylistTransferDialog state={m3u.state()} onImport={() => m3u.importWithPanel()} ... />;
//
// // Move to Trash, from the File menu, the context menu or a keymap.
// <MenuItem
//   actions={buildFileMenuDeleteSection({ isDeletable, deleteMode, isDeleting })}
//   ...
// />;
// ```
//
// `App.tsx` is outside this issue's file allowlist, so that wiring is the
// documented integration (ADR `0024`); everything it names is exported here.

export {
  BookmarkLibraryDialog,
  type BookmarkLibraryDialogProps,
} from "./BookmarkLibraryDialog";
export {
  buildPlaylistRows,
  createCellPlaylistController,
  formatDuration,
  itemsFromUris,
  ORDER_CHOICES,
  PLAY_SELECTED_LABEL,
  REMOVE_FROM_LIST_CAPTION,
  REMOVE_FROM_LIST_LABEL,
  REVEAL_IN_FINDER_LABEL,
  remapListIndex,
  removeItems,
  restoreOriginalOrder,
  applyOrder,
  type CellPlaylistController,
  type CellPlaylistDeps,
  type PlayItemAt,
  type PlaylistItem,
  type PlaylistRow,
} from "./cellPlaylist";
export { CellPlaylistDialog, playlistRowTestId, type CellPlaylistDialogProps } from "./CellPlaylistDialog";
export {
  backupText,
  bookmarksInOrder,
  deleteConfirmRequest,
  deleteTargets,
  fileKeyOf,
  filterLibraryRows,
  LIBRARY_SCOPES,
  LIBRARY_SORTS,
  normalizeBackupColor,
  parseBackup,
  posixNormpath,
  rowsForScope,
  rowsToBackup,
  rowKey,
  rowTestId,
  scopeTitle,
  sortLibraryRows,
  visibleLibraryRows,
  type BackupFile,
  type BackupBookmark,
  type BackupImport,
  type DeleteConfirmRequest,
  type LibraryScope,
  type LibrarySort,
  type ScopeContext,
  type SortDirection,
} from "./libraryRows";
export {
  CONTEXT_MENU_EVERYDAY_ACTIONS,
  DELETE_FILE_ACTION,
  DELETE_FILE_ACTION_ID,
  DELETE_FILE_TITLE,
  DELETE_FILE_UPSTREAM_TITLE,
  buildContextMenuDeleteSection,
  buildFileMenuDeleteSection,
  deleteActionEnabled,
  deleteSectionIndices,
  executeDeleteShortcut,
  type DeleteActionState,
  type DeleteFileAction,
  type MenuEntry,
} from "./libraryMenus";
export {
  createM3uController,
  createRustM3uListPort,
  defaultM3uName,
  EMPTY_IMPORT_STATE,
  GPLS_EXPORT_NOTE,
  HLS_NOT_A_LIST_NOTICE,
  importM3uDroppedPaths,
  isM3uPath,
  M3U_DEFAULT_EXTENSION,
  M3U_EXPORT_LABEL,
  M3U_EXPORT_NOTE,
  M3U_EXTENSIONS,
  M3U_IMPORT_LABEL,
  parseAnswer,
  pathDirname,
  type FileTextPort,
  type M3uController,
  type M3uControllerDeps,
  type M3uImportState,
  type M3uItemView,
  type M3uListPort,
  type M3uParseAnswer,
  type MediaListsModule,
  type PanelPort,
} from "./m3u";
export { PendingSeekController, type PendingSeek, type SeekDecision } from "./pendingSeek";
export { PlaylistTransferDialog, type PlaylistTransferDialogProps } from "./PlaylistTransferDialog";
export {
  executeMoveToTrash,
  MOVE_TO_TRASH_LABEL,
  PERMANENT_BLOCKED_NOTICE,
  TRASH_CANCEL_LABEL,
  trashConfirmRequest,
  type DeleteModeValue,
  type MoveToTrashDeps,
  type TrashOutcome,
} from "./trash";
