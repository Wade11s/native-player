// The legacy GridPlayer settings import's public surface (P2.9, issue #24).
//
// The shell imports only from this file: the controller over Rust's
// `LegacyImport` module, the two dialogs, the Qt → NSH keymap conversion and the
// types. `memoryPort.ts` is test support and is deliberately not exported.
//
// Shell wiring (also recorded in ADR `0017` and
// `docs/spike/p2.9-legacy-import-verification.md`):
//
// ```tsx
// const legacyImport = createLegacyImportController({
//   port: rustLegacyImportPort(),
//   dataDir: settingsController.state().dataDir,
//   chooseFile: () => protocolPanelPickLegacySettings(), // read-only open panel
//   applySettings: () => settingsController.refresh(),
// });
// legacyImport.start(); // first launch: prompt only if nothing exists yet
// // In the tree: <LegacyImportPrompt controller={legacyImport} canChooseFile />
// //              <LegacyImportDialog controller={legacyImport} canChooseFile />
// // Settings → General: a button whose onPress calls legacyImport.openManual().
// ```

export {
  buildSummary,
  createLegacyImportController,
  type LegacyImportController,
  type LegacyImportControllerDeps,
} from "./controller";
export { LegacyImportDialog, type LegacyImportDialogProps } from "./LegacyImportDialog";
export { LegacyImportPrompt, type LegacyImportPromptProps } from "./LegacyImportPrompt";
export {
  rustLegacyImportPort,
  type LegacyImportBridgeOptions,
  type LegacyImportModule,
} from "./legacyImportBridge";
export { convertLegacyKeymap } from "./qtKeymap";
export type {
  LegacyDroppedBinding,
  LegacyIgnoredGroup,
  LegacyImportApplyResult,
  LegacyImportCandidate,
  LegacyImportKind,
  LegacyImportPhase,
  LegacyImportPlan,
  LegacyImportPlanResult,
  LegacyImportPort,
  LegacyImportState,
  LegacyImportSummary,
  LegacyKeymapConversion,
  LegacyKeystrokeCollision,
  LegacyOfferedState,
  LegacyUnmappedKey,
} from "./types";
