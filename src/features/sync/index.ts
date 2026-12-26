// The sync feature's public surface (P2.4, issue #19).
//
// The shell composes exactly three things from here:
//
// ```tsx
// const controller = createSyncController({ port: rustSyncPort(), cells });
// controller.attach();                        // when the grid opens
// <SyncOffsetDialog controller={controller} />;  // once, in the grid
// <SyncModeControls controller={controller} />;  // in the playlist's Sync section
// ```
//
// The shell's adapter applies `controller.lastOutcome().commands` to its
// sessions (`play`, `pause`, `set_rate`, `seek_absolute_ms`, the renderer for
// `view`) and calls `controller.reportApplied(cell, paused, outcome.token)` with
// each broadcast's token; engine reports go to `controller.report(...)`.
// `dispose()` destroys the coordinator when the grid closes.
//
// The actions' intents for `#13`'s registry are `createSyncActionIntents`,
// below: the ids are upstream's (`Offset +1 Frame`, `Seek Sync (Timecode)`, …)
// and each answers the `SyncAction` it maps to, so the shell connects the menu
// without this feature touching `src/runtime/`.

export { createMemorySyncPort, type MemorySyncPort } from "./memorySyncPort";
export {
  createSyncActionIntents,
  type SyncActionIntent,
  type SyncActionIntents,
} from "./syncActionIntents";
export {
  rustSyncPort,
  type SyncBridgePort,
  type SyncGoToOutcome,
  type SyncModule,
} from "./syncBridge";
export {
  createSyncController,
  INITIAL_SYNC_STATE,
  type SyncController,
  type SyncControllerDeps,
} from "./syncController";
export { SyncModeControls, type SyncModeControlsProps } from "./SyncModeControls";
export { SyncOffsetDialog, type SyncOffsetDialogProps } from "./SyncOffsetDialog";
export {
  clampOffset,
  DEFAULT_SEEK_STEPS,
  DEFAULT_SYNC_CONFIG,
  formatSeekStep,
  MAX_OFFSET_MS,
  offsetText,
  seekStepMs,
  SEEK_SYNC_MODES,
  sharedTimeOf,
  stepMsFor,
  timeText,
  timeTextPrecise,
  type CellDescriptor,
  type CellObservation,
  type SeekSlotName,
  type SeekSteps,
  type SeekSyncModeName,
  type SyncAction,
  type SyncCellState,
  type SyncCommand,
  type SyncConfig,
  type SyncNote,
  type SyncOutcome,
  type SyncState,
  type ViewPatch,
} from "./types";
