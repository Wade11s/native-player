// The shapes of the committed keymap/gesture golden oracle (issue #27).
//
// `keymap_gestures_oracle.json` is the reproducible golden file built by
// `/tmp/np-keymap-gestures-oracle/generate.py` (AST-extracted verbatim
// `gridplayer/utils/keymap.py`, `gridplayer/params/gestures.py` and
// `gridplayer/models/keymap_overrides.py`, executed against real PyQt6 value
// types with **no** `QCoreApplication` ever created). Its README records how.
//
// `.nsh/tsconfig.json` has no `resolveJsonModule`, and `src/` has no `fs`
// access at test time, so `keymapOracleData.ts` carries the same JSON as a
// typed TypeScript literal: `const data: KeymapOracle = {…}`. The explicit
// interface below is what keeps that large literal fast to check — every
// field is contextually typed, nothing is `as const`, and the JSON bytes are
// never hand-edited (the generator writes the literal).
//
// Only the case buckets the tests consume are declared; every bucket in the
// JSON has a matching field here, and `keymapRules.test.ts` asserts each
// bucket's length equals `counts[bucket]` so no case can be skipped silently.

/** A shortcut outcome for a mouse-sequence parse (both branches carry
 * `is_mouse_sequence`, so a test compares the whole object). */
export interface MouseSequenceResult {
  ok: boolean;
  /** The canonical sequence (`"Ctrl+Alt+Shift+Meta+Double Click"`). */
  sequence?: string;
  /** `str(sequence)`, the same text. */
  str?: string;
  modifiers?: string[];
  button_name?: string;
  is_wheel?: boolean;
  is_drag?: boolean;
  is_click?: boolean;
  /** The Qt `MouseButton` enum name a drag is made with. */
  drag_button?: string | null;
  /** Its integer mask (`LeftButton` = 1). */
  drag_button_mask?: number | null;
  is_mouse_sequence: boolean;
  /** `"ValueError"` when the input was not a mouse sequence. */
  error?: string;
  message?: string;
}

/** An outcome that only names the parsed sequence (`from_drag_press`,
 * `from_event`). */
export interface SequenceOnlyResult {
  ok: boolean;
  sequence?: string;
  error?: string;
  message?: string;
}

/** One `qkeysequences_for_shortcut` variant: its portable text and the Qt
 * combined key code (`modifiers | key`). */
export interface QKeySequenceVariant {
  portable: string;
  count: number;
  combined: number;
}

/** A gesture descriptor (`params/gestures.py` `GESTURES`). */
export interface GestureCase {
  kind: "FIXED" | "HOLD" | "DRAG";
  keys: string[];
  icon: string;
  title_source: string;
}

/** The Qt value tables the generator recorded (`constants.qt_constants`). */
export interface QtConstants {
  modifiers: Record<string, number>;
  mouseButtons: Record<string, number>;
  keys: Record<string, number>;
  qEventTypes: Record<string, number>;
}

/** What the generator recorded from upstream module scope. */
export interface KeymapConstants {
  WHEEL_NOTCH: number;
  WHEEL_PAUSE_MS: number;
  HOLD_KEYS: string[];
  GESTURE_MOVE_VIDEO: string;
  GESTURE_DROP_SWITCH: string;
  GESTURE_PAN: string;
  GESTURE_ZOOM_SELECT: string;
  GESTURES: Record<string, GestureCase>;
  /** `MouseButtonSequence.modifier_map` order: `Ctrl`, `Alt`, `Shift`, `Meta`. */
  modifier_map_order: string[];
  /** Qt `MouseButton` name → the click sequence's button name. */
  click_map: Record<string, string>;
  wheel_direction_map: Record<string, string>;
  /** Qt `MouseButton` name → the drag sequence's button name. */
  drag_map: Record<string, string>;
  qt_constants: QtConstants;
  /** The upstream actions whose `shares_keys` is `True` (only "Show Big"). */
  shares_keys_true_action_ids: string[];
  /** Upstream `default_keymap()`: every action without a `menu_generator`
   * plus the three non-`FIXED` gestures. */
  default_keymap_upstream_full: Record<string, string[]>;
  default_keymap_entry_count: number;
  keymap_overrides_root_model_fields: string[];
  has_key_sequence_from_event: boolean;
}

/** A case with no inputs and a plain output (the fidelity buckets). */
export interface PlainCase<TInput, TOutput> {
  input: TInput;
  output: TOutput;
}

export interface KeymapOracle {
  upstream_commit: string;
  actions_oracle_sha256: string;
  action_count_in_ACTIONS: number;
  source_files: string[];
  constants: KeymapConstants;
  /** The expected length of every bucket (and the wheel steps' total). */
  counts: Record<string, number>;

  mouse_sequence_cases: { input: string; result: MouseSequenceResult }[];
  from_drag_press_cases: {
    button: string;
    modifiersMask: number;
    result: SequenceOnlyResult;
  }[];
  from_event_cases: {
    evType: string;
    button: string | null;
    modsMask: number;
    dx: number;
    dy: number;
    result: SequenceOnlyResult;
  }[];
  normalize_shortcut_cases: PlainCase<string | null, string | null>[];
  normalize_shortcuts_cases: PlainCase<string[] | null, string[]>[];
  default_shortcuts_cases: {
    action: { keys?: string | string[] | null; key?: string | string[] | null };
    output: string[];
  }[];
  qkeysequences_for_shortcut_cases: PlainCase<string, QKeySequenceVariant[]>[];
  split_shortcuts_cases: {
    input: string[];
    keyboard: string[];
    mouse: string[];
  }[];
  drag_problem_cases: PlainCase<string, string | null>[];
  fit_shortcuts_cases: { actionId: string; input: string[]; output: string[] }[];
  merge_keymap_cases: {
    defaults: Record<string, string[]> | null;
    overrides: Record<string, string[]> | null;
    output: Record<string, string[]>;
  }[];
  dedupe_keymap_cases: {
    defaults: Record<string, string[]> | null;
    bindings: Record<string, string[]>;
    output: Record<string, string[]>;
  }[];
  sparse_overrides_cases: {
    defaults: Record<string, string[]> | null;
    bindings: Record<string, string[]>;
    output_root: Record<string, string[]>;
    bool: boolean;
    items: [string, string[]][];
  }[];
  keymap_overrides_model_cases: {
    input: Record<string, string[]>;
    bool: boolean;
    iter_keys: string[];
    items: [string, string[]][];
    get_missing: string[] | null;
    get_default: string[];
    getitem_first: string[] | null;
  }[];
  gesture_shortcuts_cases: {
    gestureId: string;
    overrides: Record<string, string[]> | null;
    fakeSettingsMapUsed: Record<string, string[]> | null;
    output: string[];
  }[];
  drop_switch_modifier_cases: {
    overrides: Record<string, string[]> | null;
    fakeSettingsMapUsed: Record<string, string[]> | null;
    outputMask: number | null;
  }[];
  find_duplicate_shortcuts_cases: {
    bindings: Record<string, string[]>;
    output: Record<string, string[]>;
  }[];
  is_gesture_press_cases: {
    gestureId: string;
    buttonMask: number;
    eventModifiersMask: number;
    queryKeyboardModifiersMask: number;
    overrides: Record<string, string[]>;
    output: boolean;
  }[];
  modifiers_after_cases: {
    keyName: string;
    startModifiersMask: number;
    eventType: string;
    outputMask: number;
  }[];
  key_sequence_from_event_cases: {
    keyName: string;
    modifiersMask: number;
    modifierLabel: string;
    output: string | null;
  }[];
  wheel_notches_sequence_cases: {
    name: string;
    steps: {
      dy: number;
      dx: number;
      modifiersMask: number;
      tsMs: number;
      notches: number;
    }[];
  }[];
}
