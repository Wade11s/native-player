// The shortcuts feature's public surface (P3.3, issue #27).
//
// The shell imports from here only: the store, the mouse/gesture dispatcher,
// the closed-video model, the editor, the live binding port, the canonical map
// and the recorder. Nothing else in the app reaches into this directory's
// files.
//
// How the shell mounts it (ADR `0019` has the full snippet):
//
// - one `createKeymapStore({ port: rustSettingsPort(), handle, binding:
//   createKeymapBindingPort({ reopenClosedVideo }), dispatchContext,
//   autoApplyBindings: true, labelOf: (chord) => qtChordLabel(chord,
//   keystrokeLabel) })` at the shell's root, `load()`ed once and `dispose()`d
//   on unmount — the store is the single owner of `player/keymap`, of the live
//   `keymap.bind` calls and of the recording suspension;
// - one `createMouseGestureDispatcher({ effectiveMap: store.effectiveMap,
//   settings })` whose intents the grid routes to the action dispatcher and the
//   pan / zoom-selection controllers;
// - one `createClosedVideosStore({ lists, gridFreeCapacity, putBackVideos,
//   gridPlaceOf })` fed by the cells' close path, with its `reopenLast` passed
//   to the binding port and to the `Reopen Closed Video` item;
// - `<KeymapEditor open={…} onOpenChange={…} store={…} labelOf={…} />` opened
//   from a `Settings → Keyboard Shortcuts…` menu item.

export {
  buildShortcutRunEntries,
  canonicalizeKeymapInput,
  canonicalEntryId,
  EXTRA_DEFAULT_BINDINGS,
  gestureChoices,
  isKeymappedAction,
  isNshKeystroke,
  keymapActionDefaults,
  KEYMAP_FILE_FORMAT,
  KEYMAP_FILE_VERSION,
  KEYMAP_SETTING_KEY,
  keyboardKeystrokesOf,
  localDefaults,
  looksLikeNshChord,
  nshChordToQtChord,
  qtChordLabel,
  REOPEN_CLOSED_VIDEO_DEFAULT,
  REOPEN_CLOSED_VIDEO_ID,
  SHORTCUT_CATEGORIES,
  shortcutCatalog,
  shortcutEntryById,
  shortcutsFit,
  toCanonicalQt,
  toNshKeymapOverrides,
  type CanonicalKeymapInput,
  type ShortcutCatalogEntry,
  type ShortcutRunEntry,
} from "./canonicalMap";
export {
  countTxt,
  createClosedVideosStore,
  getTimeTxt,
  KEPT_CLOSES,
  NO_ROOM_WARNING,
  timedTitle,
  type ClosedVideoCandidate,
  type ClosedVideoEntry,
  type ClosedVideoMenuItem,
  type ClosedVideoParams,
  type ClosedVideosDeps,
  type ClosedVideosStore,
  type ClosedVideoListsPort,
  type MediaListSnapshot,
  type ReopenResult,
} from "./closedVideos";
export {
  KeymapEditor,
  keymapTestId,
  type KeymapEditorProps,
  type KeymapFileDialogs,
  type ResetKind,
} from "./KeymapEditor";
export {
  KeyRecorderDialog,
  type KeyRecorderDialogProps,
  type RecorderCapture,
} from "./KeyRecorderDialog";
export {
  createKeymapRules,
  defaultGestureKeymap,
  defaultShortcuts,
  dragProblem,
  fitShortcuts,
  fromDragPress,
  fromEvent,
  GESTURE_IDS,
  GESTURES,
  HOLD_KEYS,
  isDragShortcut,
  isMouseSequence,
  keySequenceFromEvent,
  KeymapOverrides,
  MOUSE_MODIFIER_ORDER,
  MouseButtonSequence,
  MouseSequenceError,
  modifiersAfter,
  normalizeKeySequence,
  normalizeMouseSequence,
  normalizeShortcut,
  normalizeShortcuts,
  qkeysequencesForShortcut,
  splitShortcuts,
  WHEEL_NOTCH,
  WHEEL_PAUSE_MS,
  WheelNotches,
  type DragProblem,
  type GestureDef,
  type GestureId,
  type Keymap,
  type KeymapRules,
  type KeymapRulesDeps,
  type SparseOverrides,
} from "./keymapRules";
export {
  bindingLabel,
  createKeymapStore,
  type AssignmentResolution,
  type AssignmentResult,
  type KeymapConflict,
  type KeymapFilter,
  type KeymapImportResult,
  type KeymapRow,
  type KeymapRowKindFilter,
  type KeymapStore,
  type KeymapStoreDeps,
  type MouseBindingRow,
  type RecordCandidateResult,
} from "./keymapStore";
export {
  createMouseGestureDispatcher,
  type MouseEventInput,
  type MouseGestureDispatcher,
  type MouseGestureDispatcherDeps,
  type MouseGestureSettings,
  type MouseIntent,
} from "./mouseGestureDispatcher";
export {
  bindShortcutEntries,
  createKeymapBindingPort,
  type KeymapBindingPort,
} from "./shortcutBindings";
export {
  ESCAPE_CHORD,
  keyEventToQtChord,
  ShortcutRecorder,
  type RecorderKeyEvent,
  type RecorderMode,
  type RecorderPhase,
  type RecorderSave,
  type RecorderState,
} from "./shortcutRecorder";
