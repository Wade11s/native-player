// The Checkup screen's public surface (P3.6, issue #30).
//
// The shell mounts `<CheckupDialog>` from a menu item and hands it a controller;
// everything else here exists for that and for tests:
//
// - `createCheckupController` builds the run, the report, the clipboard copy
//   and the bundle export over injected ports;
// - `CheckupDialog` / `ExportSupportBundleSection` are the screen;
// - the predicates (`statusTag`, `rowSummaryText`, `rowToneClass`,
//   `elapsedText`) are pure, so a headless test can check a row's text without
//   a window;
// - `Diagnostics` is re-exported from `player-core` for the shell's own wiring.

export {
  CHECKUP_ROW_TITLES,
  DEBUG_LOGGING_SETTING_KEY,
  TICK_MS,
  createCheckupController,
  elapsedText,
  rowSummaryText,
  rowToneClass,
  statusTag,
  type CheckupController,
  type CheckupControllerDeps,
} from "./checkupController";
export {
  CheckupDialog,
  ExportSupportBundleSection,
  progressText,
  type CheckupDialogProps,
  type CheckupTranslate,
} from "./CheckupDialog";
export {
  bundleSummaryFrom,
  checkResultFrom,
  constantsFrom,
  expectEnvelope,
  fileNameFrom,
  parseEnvelope,
  planFrom,
  probeAnswerFrom,
  reportAnswerFrom,
  rowResultFrom,
  storageAnswerFrom,
  type DiagnosticsModule,
  type ProbeAnswer,
  type ReportAnswer,
  type StorageAnswer,
} from "./diagnosticsBridge";
export type {
  BundleRequest,
  BundleState,
  BundleSummary,
  CheckResult,
  CheckStatus,
  CheckupPlan,
  CheckupRow,
  ClipboardPort,
  CopyOutcome,
  DiagnosticsConstants,
  DiagnosticsProbePort,
  DisplayInfo,
  FinderPort,
  FolderPort,
  LogSettingsPort,
  PlanCheck,
  PlanGroup,
  RowResult,
  SaveDialogPort,
  Scheduler,
  StatusTags,
} from "./types";

/** `player-core`'s `Diagnostics`, for the shell's wiring. */
export { Diagnostics } from "player-core";
