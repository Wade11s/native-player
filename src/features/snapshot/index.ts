// The snapshot feature's public surface (P2.6, issue #21).
//
// The shell imports from here only. Nothing outside this directory reaches into
// its files, and this directory edits no runtime file: the action registry
// (`src/runtime/actions.ts`) is P1.7's, so the descriptors here are what the
// shell adds to its own menu composition (`snapshotActionList()`), and the
// shortcut binder is what it calls next to `ActionRoot`.
//
// Wiring, in the shell (documented in
// `docs/decisions/0016-snapshot-capture-and-naming.md`):
//
// Wiring, in the shell (documented in
// `docs/decisions/0016-snapshot-capture-and-naming.md`):
//
// ```tsx
// const native = rustSnapshotPorts(Snapshot, {
//   // The shell's cell -> session map: the id `engineCommands.createSession`
//   // returned for that cell (the roster `engineAccessors()` reads is the
//   // same engine). Without it the cell id itself is taken as the session id.
//   sessionId: (cellId) => cellSessionId(cellId),
//   dataDir: () => dataDir,
// });
// const snapshots = createSnapshotController({
//   capture: native.capture,                   // Rust: capture + encode + write
//   clipboard: native.clipboard,
//   finder: native.finder,
//   settings: () => snapshotSettingsFromStore(store.get),
//   screenshotsFolder: () => native.naming.screenshotsDir("", dataDir),
// });
//
// // once, at the root, above the grid:
// <SnapshotToasts controller={snapshots} />
//
// // the default keys (alt+s, shift+alt+s, alt+shift+c):
// const unbind = bindSnapshotShortcuts(snapshotKeymapPort(), (key) =>
//   runSnapshotAction(key, shellSnapshotIntents(snapshots)),
// );
// // and `unbind()` + `snapshots.dispose()` with the window.
// ```
//
// The context-menu items use `snapshotActionList()` (title, action name,
// shortcut label) and call `runSnapshotAction` with the same intents, so a
// menu press and a key press run one code path.

export { SNAPSHOT_TEXT, formatSnapshotToastMessage, type SnapshotMessageAction } from "./labels";
export {
  SNAPSHOT_ACTIONS,
  SNAPSHOT_DISMISS_LABEL,
  bindSnapshotShortcuts,
  runSnapshotAction,
  snapshotActionList,
  snapshotKeymapPort,
  snapshotShortcutLabels,
  type SnapshotActionDescriptor,
  type SnapshotActionKey,
  type SnapshotIntentHandlers,
  type SnapshotKeymapPort,
} from "./snapshotActions";
export {
  createSnapshotController,
  TOAST_LIFETIME_MS,
  type SnapshotActionOptions,
  type SnapshotController,
} from "./snapshotController";
export {
  nowFields,
  parseSnapshotEnvelope,
  rustSnapshotPorts,
  snapshotSettingsFromStore,
  type RustSnapshotOptions,
  type RustSnapshotPorts,
  type SnapshotConstants,
  type SnapshotEnvelope,
  type SnapshotFilenameRequest,
  type SnapshotModule,
  type SnapshotNamingPort,
  type SnapshotNow,
} from "./snapshotBridge";
export {
  SnapshotToasts,
  snapshotToastClass,
  snapshotToastDetail,
  type SnapshotToastsProps,
} from "./SnapshotToasts";
export {
  SNAPSHOT_DEFAULTS,
  snapshotFailure,
  type SnapshotCapturePort,
  type SnapshotClipboardPort,
  type SnapshotControllerDeps,
  type SnapshotFinderPort,
  type SnapshotFormat,
  type SnapshotResult,
  type SnapshotScheduler,
  type SnapshotSettings,
  type SnapshotToast,
  type SnapshotToastKind,
} from "./types";
