// The update check's public surface (P3.8, issue #32).
//
// The shell mounts `<UpdateCenter>` (or `<UpdateSettingsSection>` inside the
// settings pane) with a controller it builds from four ports: `bridge.ts` over
// `player-core`'s `Updates`, a settings port over `SettingsStore`, `fetcher.ts`
// (a 15 s `AbortController` fetch) and `openUrlPort.ts` (the browser hand-off).
// It also splices `buildCheckForUpdatesItem(controller)` into the App menu and
// calls `startAutomaticUpdateChecks(controller)` once at startup. ADR `0003`
// carries the wiring snippet and the reason there is no `nsh/updater` key in
// `nsh.json`.

export { UpdateCenter, type UpdateCenterProps } from "./UpdateCenter";
export {
  UpdateAvailableBanner,
  type UpdateAvailableBannerProps,
} from "./UpdateAvailableBanner";
export {
  UpdateNoticeDialog,
  updateDialogTitle,
  type UpdateNoticeDialogProps,
} from "./UpdateNoticeDialog";
export {
  UpdateSettingsSection,
  type UpdateSettingsSectionProps,
  type UpdateTranslate,
} from "./UpdateSettingsSection";
export {
  createUpdateController,
  initialUpdateState,
  startAutomaticUpdateChecks,
  DEFAULT_UPDATE_SCHEDULER,
  type UpdateController,
  type UpdateControllerDeps,
  type UpdateScheduler,
} from "./updateController";
export {
  CHECK_FOR_UPDATES_LABEL,
  SETTINGS_MENU_LABELS,
  buildCheckForUpdatesItem,
  insertUpdateMenuItem,
} from "./menu";
export {
  createRustUpdateBridge,
  updatesAvailable,
  availableFrom,
  type UpdateBridge,
  type UpdatesModule,
} from "./bridge";
export {
  createNshManifestFetcher,
  fetchLatestManifest,
  fetchManifestJson,
  timeoutReason,
  type FetchLike,
  type FetchResponseLike,
  type ManifestFetcher,
} from "./fetcher";
export { MemoryOpenUrlPort, createNshOpenUrlPort, type OpenUrlPort } from "./openUrlPort";
export {
  MemoryUpdateSettingsPort,
  readUpdateSettings,
  writeUpdateSettings,
  type UpdateSettingsPort,
} from "./settingsPort";
export * from "./types";
