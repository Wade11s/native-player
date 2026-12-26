// The keymap/gesture algorithms against the golden oracle (P3.3, issue #27).
//
// `./fixtures/keymap_gestures_oracle.json` was produced by executing upstream
// `gridplayer/utils/keymap.py`, `gridplayer/params/gestures.py` and
// `gridplayer/models/keymap_overrides.py` verbatim (AST-extracted) against real
// PyQt6 value types with no `QCoreApplication` ever created. Every bucket is
// replayed here in full: the first test pins the expected length of all 21
// buckets (and the wheel sequences' 41 steps) so a case can never be silently
// skipped, and each bucket's own test then asserts every case.
//
// The rules' two action-table lookups are injected with upstream's own
// answers: `shares_keys` from `constants.shares_keys_true_action_ids` (the
// only action whose `shares_keys` is true is "Show Big"), and the default
// keymap from `constants.default_keymap_upstream_full` — which covers every
// upstream action that has a default (`menu_generator` actions aside), so it
// also answers "is this id an action" for the three merge cases that name one.

import { expect, test } from "nsh/test";

import {
  CLICK_MAP,
  DRAG_MAP,
  createKeymapRules,
  defaultGestureKeymap,
  defaultShortcuts,
  dragProblem,
  fitShortcuts,
  fromDragPress,
  fromEvent,
  GESTURES,
  HOLD_KEYS,
  KeymapOverrides,
  MOUSE_MODIFIER_ORDER,
  MouseButtonSequence,
  MouseSequenceError,
  modifiersAfter,
  normalizeShortcut,
  normalizeShortcuts,
  qkeysequencesForShortcut,
  QT_MOUSE_BUTTONS,
  splitShortcuts,
  WHEEL_DIRECTION_MAP,
  WHEEL_NOTCH,
  WHEEL_PAUSE_MS,
  WheelNotches,
  keySequenceFromEvent,
} from "./keymapRules";
import {
  KEYMAP_GESTURES_ORACLE,
  KEYMAP_ORACLE_BYTE_LENGTH,
  KEYMAP_ORACLE_CANONICAL_FNV1A,
  KEYMAP_ORACLE_CANONICAL_LENGTH,
  KEYMAP_ORACLE_SHA256,
} from "./fixtures/keymapOracleData";

const oracle = KEYMAP_GESTURES_ORACLE;
const upstreamDefaults = oracle.constants.default_keymap_upstream_full;
const sharesTrue = new Set(oracle.constants.shares_keys_true_action_ids);

/** The rules with upstream's own `shares_keys`, defaults and Settings map.
 *
 * `settingsReader` returns what the generator's stubbed `Settings()` held
 * while it recorded the last `is_gesture_press` cases (the generator sets it
 * once for the drop-switch cases and never clears it), which is exactly the
 * state those cases were computed under. */
const rules = createKeymapRules({
  sharesKeys: (actionId) => sharesTrue.has(actionId),
  defaultKeymap: () => upstreamDefaults,
  hasAction: (actionId) => actionId in upstreamDefaults,
  settingsReader: () => ({ "gesture:drop_switch": ["Hold Alt"] }),
});

/** The generator's recorded Qt key values, by `Key_*` name. */
const qtKeys = oracle.constants.qt_constants.keys;

/** A mouse button's Qt name for its integer mask (the masks those cases use). */
function buttonNameOfMask(mask: number): string {
  for (const [name, value] of Object.entries(QT_MOUSE_BUTTONS)) {
    if (value === mask) return name;
  }
  throw new Error(`no mouse button with mask ${mask}`);
}

/** FNV-1a (64 bit) over the canonical JSON, matching the generator's digest.
 * The oracle is ASCII-only (the generator asserts it), so each code point is
 * one UTF-8 byte. */
function fnv1a64(text: string): bigint {
  let hash = 0xcbf29ce484222325n;
  for (let index = 0; index < text.length; index += 1) {
    hash ^= BigInt(text.charCodeAt(index));
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return hash;
}

test("the committed oracle has every expected bucket and case count", () => {
  // The committed file's own identity: the brief's pinned SHA-256, its byte
  // length, and a digest of the literal the tests actually replay.
  expect(KEYMAP_ORACLE_SHA256).toBe(
    "bee6c2193f178dc2bb362a976ea9fb5b063ce432e7ca9e77a4e82bb8d32382de",
  );
  expect(KEYMAP_ORACLE_BYTE_LENGTH).toBe(725_725);
  expect(JSON.stringify(oracle).length).toBe(KEYMAP_ORACLE_CANONICAL_LENGTH);
  expect(fnv1a64(JSON.stringify(oracle))).toBe(KEYMAP_ORACLE_CANONICAL_FNV1A);

  expect(oracle.action_count_in_ACTIONS).toBe(606);
  expect(oracle.upstream_commit).toBe("0d395209d6a59a98c64019ab0fbe92d147602f83");

  // Every bucket, spelled out, with the number of cases the oracle holds.
  const expected: Record<string, number> = {
    mouse_sequence_cases: 1123,
    drag_press_cases: 30,
    from_event_cases: 94,
    normalize_shortcut_cases: 56,
    normalize_shortcuts_cases: 4,
    default_shortcuts_cases: 12,
    qkeysequences_for_shortcut_cases: 9,
    split_shortcuts_cases: 3,
    drag_problem_cases: 83,
    fit_shortcuts_cases: 56,
    merge_keymap_cases: 19,
    dedupe_keymap_cases: 7,
    sparse_overrides_cases: 5,
    keymap_overrides_model_cases: 3,
    gesture_shortcuts_cases: 20,
    drop_switch_modifier_cases: 5,
    find_duplicate_shortcuts_cases: 6,
    is_gesture_press_cases: 11,
    modifiers_after_cases: 51,
    key_sequence_from_event_cases: 119,
    wheel_notches_sequence_cases: 10,
    wheel_notches_step_count: 41,
  };
  for (const [bucket, count] of Object.entries(expected)) {
    expect(oracle.counts[bucket]).toBe(count);
  }

  // And each array really holds that many cases.
  const buckets: [string, unknown[]][] = [
    ["mouse_sequence_cases", oracle.mouse_sequence_cases],
    ["drag_press_cases", oracle.from_drag_press_cases],
    ["from_event_cases", oracle.from_event_cases],
    ["normalize_shortcut_cases", oracle.normalize_shortcut_cases],
    ["normalize_shortcuts_cases", oracle.normalize_shortcuts_cases],
    ["default_shortcuts_cases", oracle.default_shortcuts_cases],
    ["qkeysequences_for_shortcut_cases", oracle.qkeysequences_for_shortcut_cases],
    ["split_shortcuts_cases", oracle.split_shortcuts_cases],
    ["drag_problem_cases", oracle.drag_problem_cases],
    ["fit_shortcuts_cases", oracle.fit_shortcuts_cases],
    ["merge_keymap_cases", oracle.merge_keymap_cases],
    ["dedupe_keymap_cases", oracle.dedupe_keymap_cases],
    ["sparse_overrides_cases", oracle.sparse_overrides_cases],
    ["keymap_overrides_model_cases", oracle.keymap_overrides_model_cases],
    ["gesture_shortcuts_cases", oracle.gesture_shortcuts_cases],
    ["drop_switch_modifier_cases", oracle.drop_switch_modifier_cases],
    ["find_duplicate_shortcuts_cases", oracle.find_duplicate_shortcuts_cases],
    ["is_gesture_press_cases", oracle.is_gesture_press_cases],
    ["modifiers_after_cases", oracle.modifiers_after_cases],
    ["key_sequence_from_event_cases", oracle.key_sequence_from_event_cases],
    ["wheel_notches_sequence_cases", oracle.wheel_notches_sequence_cases],
  ];
  for (const [bucket, cases] of buckets) {
    expect(`${bucket}=${cases.length}`).toBe(`${bucket}=${oracle.counts[bucket]}`);
  }

  let steps = 0;
  for (const sequence of oracle.wheel_notches_sequence_cases) steps += sequence.steps.length;
  expect(`wheel_notches_step_count=${steps}`).toBe(
    `wheel_notches_step_count=${oracle.counts.wheel_notches_step_count}`,
  );
});

test("the recorded constants are the module's own tables", () => {
  const constants = oracle.constants;
  expect(constants.WHEEL_NOTCH).toBe(WHEEL_NOTCH);
  expect(constants.WHEEL_PAUSE_MS).toBe(WHEEL_PAUSE_MS);
  expect(constants.HOLD_KEYS).toEqual([...HOLD_KEYS]);
  expect(constants.modifier_map_order).toEqual([...MOUSE_MODIFIER_ORDER]);
  expect(constants.click_map).toEqual(CLICK_MAP);
  expect(constants.drag_map).toEqual(DRAG_MAP);
  expect(constants.wheel_direction_map).toEqual(WHEEL_DIRECTION_MAP);
  expect(constants.qt_constants.mouseButtons).toEqual(QT_MOUSE_BUTTONS);

  // The four gesture descriptors, exactly as `params/gestures.py` holds them.
  expect(Object.keys(GESTURES)).toEqual(Object.keys(constants.GESTURES));
  for (const id of Object.keys(constants.GESTURES) as (keyof typeof GESTURES)[]) {
    const recorded = constants.GESTURES[id];
    expect(recorded.kind).toBe(GESTURES[id].kind);
    expect(recorded.keys).toEqual([...GESTURES[id].keys]);
    expect(recorded.icon).toBe(GESTURES[id].icon);
    expect(recorded.title_source).toBe(GESTURES[id].title);
  }

  // Upstream's default keymap holds ours for the three settable gestures, and
  // says nothing of the fixed one (it is never set).
  const defaults = defaultGestureKeymap();
  expect(Object.keys(defaults)).toEqual([
    "gesture:drop_switch",
    "gesture:pan",
    "gesture:zoom_select",
  ]);
  for (const [id, keys] of Object.entries(defaults)) {
    expect(upstreamDefaults[id]).toEqual(keys);
  }
  expect(upstreamDefaults["gesture:move_video"]).toBe(undefined);
  expect(Object.keys(upstreamDefaults).length).toBe(constants.default_keymap_entry_count);
});

test("every mouse_sequence_cases case parses exactly as upstream", () => {
  let checked = 0;
  for (const testCase of oracle.mouse_sequence_cases) {
    let actual: Record<string, unknown>;
    try {
      const sequence = new MouseButtonSequence(testCase.input);
      actual = {
        ok: true,
        sequence: sequence.sequence,
        str: sequence.toString(),
        modifiers: [...sequence.modifiers],
        button_name: sequence.buttonName,
        is_wheel: sequence.isWheel,
        is_drag: sequence.isDrag,
        is_click: sequence.isClick,
        drag_button: sequence.dragButton,
        drag_button_mask: sequence.dragButtonMask,
        is_mouse_sequence: true,
      };
    } catch (error) {
      if (!(error instanceof MouseSequenceError)) throw error;
      actual = {
        ok: false,
        error: "ValueError",
        message: error.message,
        is_mouse_sequence: false,
      };
    }
    expect(actual).toEqual(testCase.result);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.mouse_sequence_cases);
});

test("every from_drag_press_cases case names the same drag", () => {
  let checked = 0;
  for (const testCase of oracle.from_drag_press_cases) {
    let actual: Record<string, unknown>;
    try {
      actual = {
        ok: true,
        sequence: fromDragPress(testCase.button, testCase.modifiersMask).sequence,
      };
    } catch (error) {
      if (!(error instanceof MouseSequenceError)) throw error;
      actual = { ok: false, error: "ValueError", message: error.message };
    }
    expect(actual).toEqual(testCase.result);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.drag_press_cases);
});

test("every from_event_cases case maps the event like upstream", () => {
  let checked = 0;
  for (const testCase of oracle.from_event_cases) {
    let actual: Record<string, unknown>;
    try {
      actual = {
        ok: true,
        sequence: fromEvent({
          evType: testCase.evType,
          button: testCase.button,
          dx: testCase.dx,
          dy: testCase.dy,
          modifiersMask: testCase.modsMask,
        }).sequence,
      };
    } catch (error) {
      if (!(error instanceof MouseSequenceError)) throw error;
      actual = { ok: false, error: "ValueError", message: error.message };
    }
    expect(actual).toEqual(testCase.result);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.from_event_cases);
});

test("every normalize_shortcut_cases case normalizes exactly", () => {
  let checked = 0;
  for (const testCase of oracle.normalize_shortcut_cases) {
    expect(normalizeShortcut(testCase.input)).toBe(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.normalize_shortcut_cases);
});

test("every normalize_shortcuts_cases case normalizes the list in order", () => {
  let checked = 0;
  for (const testCase of oracle.normalize_shortcuts_cases) {
    expect(normalizeShortcuts(testCase.input)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.normalize_shortcuts_cases);
});

test("every default_shortcuts_cases case resolves keys over the legacy key", () => {
  let checked = 0;
  for (const testCase of oracle.default_shortcuts_cases) {
    expect(defaultShortcuts(testCase.action)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.default_shortcuts_cases);
});

test("every qkeysequences_for_shortcut_cases case expands Enter/Return", () => {
  let checked = 0;
  for (const testCase of oracle.qkeysequences_for_shortcut_cases) {
    expect(qkeysequencesForShortcut(testCase.input)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.qkeysequences_for_shortcut_cases);
});

test("every split_shortcuts_cases case partitions keyboard from mouse", () => {
  let checked = 0;
  for (const testCase of oracle.split_shortcuts_cases) {
    expect(splitShortcuts(testCase.input)).toEqual({
      keyboard: testCase.keyboard,
      mouse: testCase.mouse,
    });
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.split_shortcuts_cases);
});

test("every drag_problem_cases case names the same problem", () => {
  let checked = 0;
  for (const testCase of oracle.drag_problem_cases) {
    expect(dragProblem(testCase.input)).toBe(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.drag_problem_cases);
});

test("every fit_shortcuts_cases case keeps only what the target can be", () => {
  let checked = 0;
  for (const testCase of oracle.fit_shortcuts_cases) {
    expect(fitShortcuts(testCase.actionId, testCase.input)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.fit_shortcuts_cases);
});

test("every merge_keymap_cases case applies overrides and dedupes", () => {
  let checked = 0;
  for (const testCase of oracle.merge_keymap_cases) {
    expect(rules.mergeKeymap(testCase.defaults, testCase.overrides)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.merge_keymap_cases);
});

test("every dedupe_keymap_cases case leaves one owner per chord bucket", () => {
  let checked = 0;
  for (const testCase of oracle.dedupe_keymap_cases) {
    expect(rules.dedupeKeymap(testCase.bindings, testCase.defaults)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.dedupe_keymap_cases);
});

test("every sparse_overrides_cases case keeps only what differs", () => {
  let checked = 0;
  for (const testCase of oracle.sparse_overrides_cases) {
    const overrides = rules.sparseOverrides(testCase.bindings, testCase.defaults);
    expect({
      output_root: overrides.toJSON(),
      bool: overrides.bool(),
      items: overrides.items(),
    }).toEqual({
      output_root: testCase.output_root,
      bool: testCase.bool,
      items: testCase.items,
    });
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.sparse_overrides_cases);
});

test("every keymap_overrides_model_cases case answers like the root model", () => {
  let checked = 0;
  for (const testCase of oracle.keymap_overrides_model_cases) {
    const model = new KeymapOverrides(testCase.input);
    const keys = model.keys();
    expect({
      bool: model.bool(),
      iter_keys: keys,
      items: model.items(),
      get_missing: model.get("missing"),
      get_default: model.get("missing", ["fallback"]),
      getitem_first: keys.length > 0 ? model.at(keys[0]) : null,
    }).toEqual({
      bool: testCase.bool,
      iter_keys: testCase.iter_keys,
      items: testCase.items,
      get_missing: testCase.get_missing,
      get_default: testCase.get_default,
      getitem_first: testCase.getitem_first,
    });
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.keymap_overrides_model_cases);
});

test("every gesture_shortcuts_cases case resolves the same shortcuts", () => {
  let checked = 0;
  for (const testCase of oracle.gesture_shortcuts_cases) {
    expect(
      rules.gestureShortcuts(testCase.gestureId, testCase.overrides, testCase.fakeSettingsMapUsed),
    ).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.gesture_shortcuts_cases);
});

test("every drop_switch_modifier_cases case resolves the held key", () => {
  let checked = 0;
  for (const testCase of oracle.drop_switch_modifier_cases) {
    expect(
      rules.dropSwitchModifier(testCase.overrides, testCase.fakeSettingsMapUsed),
    ).toBe(testCase.outputMask);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.drop_switch_modifier_cases);
});

test("every find_duplicate_shortcuts_cases case groups by shares_keys", () => {
  let checked = 0;
  for (const testCase of oracle.find_duplicate_shortcuts_cases) {
    expect(rules.findDuplicateShortcuts(testCase.bindings)).toEqual(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.find_duplicate_shortcuts_cases);
});

test("every is_gesture_press_cases case matches the configured drag exactly", () => {
  let checked = 0;
  for (const testCase of oracle.is_gesture_press_cases) {
    expect(
      rules.isGesturePress(
        testCase.gestureId,
        {
          button: buttonNameOfMask(testCase.buttonMask),
          modifiersMask: testCase.eventModifiersMask,
        },
        testCase.queryKeyboardModifiersMask,
      ),
    ).toBe(testCase.output);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.is_gesture_press_cases);
});

test("every modifiers_after_cases case tracks the modifier's own key", () => {
  let checked = 0;
  for (const testCase of oracle.modifiers_after_cases) {
    const keyValue = qtKeys[testCase.keyName];
    expect(keyValue).not.toBe(undefined);
    expect(
      modifiersAfter({
        keyValue,
        modifiersMask: testCase.startModifiersMask,
        eventType: testCase.eventType as "KeyPress" | "KeyRelease",
      }),
    ).toBe(testCase.outputMask);
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.modifiers_after_cases);
});

test("every key_sequence_from_event_cases case builds the same portable chord", () => {
  let checked = 0;
  for (const testCase of oracle.key_sequence_from_event_cases) {
    const keyValue = qtKeys[testCase.keyName];
    expect(keyValue).not.toBe(undefined);
    expect(keySequenceFromEvent({ keyValue, modifiersMask: testCase.modifiersMask })).toBe(
      testCase.output,
    );
    checked += 1;
  }
  expect(checked).toBe(oracle.counts.key_sequence_from_event_cases);
});

test("every wheel_notches_sequence_cases step returns the same notch count", () => {
  let checked = 0;
  for (const testCase of oracle.wheel_notches_sequence_cases) {
    const wheel = new WheelNotches();
    const actual: { dy: number; dx: number; modifiersMask: number; tsMs: number; notches: number }[] =
      [];
    for (const step of testCase.steps) {
      actual.push({
        dy: step.dy,
        dx: step.dx,
        modifiersMask: step.modifiersMask,
        tsMs: step.tsMs,
        notches: wheel.notches({
          dx: step.dx,
          dy: step.dy,
          modifiersMask: step.modifiersMask,
          timestampMs: step.tsMs,
        }),
      });
      checked += 1;
    }
    expect(actual).toEqual(testCase.steps);
  }
  expect(checked).toBe(oracle.counts.wheel_notches_step_count);
});
