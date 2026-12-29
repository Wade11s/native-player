// The settings feature's public surface (P1.9, issue #15).
//
// The shell imports from here only: the controller over Rust's store, the
// document session, the recent lists, the settings intents, the dialog and the
// i18n seams. Nothing else in the app reaches into this directory's files.

export {
  createSettingsActionIntents,
  type SettingsActionIntentDeps,
  type SettingsActionIntents,
} from "./actionIntents";
export { applyLocale, languageOptions, sessionTexts, unsavedPromptText } from "./i18n";
export {
  createPlaylistSession,
  documentFingerprint,
  emptySessionState,
  ensureGplsExtension,
  sanitizeFileName,
  stableStringify,
  type DefaultNameResolver,
  type PlaylistSession,
  type PlaylistSessionDeps,
  type SessionActionResult,
  type SessionTexts,
} from "./playlistSession";
export { createRecentLists, type RecentKind, type RecentLists, type RecentListsDeps } from "./recentLists";
export {
  SettingsDialog,
  SettingsSectionFields,
  type PlaylistScopedSettings,
  type SectionId,
  type SettingsDialogProps,
  type SettingsSectionFieldsProps,
} from "./SettingsDialog";
export {
  createSettingsController,
  DEBOUNCE_MS,
  localeTagOf,
  type SettingsController,
  type SettingsControllerDeps,
  type SettingsState,
} from "./settingsController";
export {
  emptyOpenResult,
  resolveDataDir,
  rustPlaylistPort,
  rustSettingsPort,
  type PlaylistPort,
  type SettingsPort,
} from "./settingsBridge";
export {
  cancelUnsavedPrompt,
  guardUnsavedChanges,
  isUnsavedPromptOutcome,
  type GuardInput,
  type GuardSaveResult,
  type UnsavedPromptText,
} from "./unsavedFlow";
export { actionOf, createNativeUnsavedPrompt, UNSAVED_ACTION_IDS } from "./unsavedPrompt";
export type {
  PlaylistLoadReport,
  PlaylistOpenResult,
  PlaylistPanelPort,
  PlaylistSaveFlags,
  PlaylistSaveResult,
  PlaylistSaveSession,
  PlaylistSessionState,
  PlaylistVideoEntry,
  RecentEntry,
  RecentEntryView,
  SettingsMutation,
  SettingsNotice,
  SettingsPatch,
  SettingsSnapshot,
  UnsavedChangesMode,
  UnsavedGuardResult,
  UnsavedPrompt,
  UnsavedPromptOutcome,
} from "./types";
