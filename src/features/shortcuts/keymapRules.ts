// Upstream's keymap, mouse-sequence, gesture and wheel algorithms (P3.3,
// issue #27).
//
// Every function here is a faithful port of `vzhd1701/gridplayer` at commit
// `0d395209d6a59a98c64019ab0fbe92d147602f83`:
//
// - `gridplayer/utils/keymap.py` — `MouseButtonSequence`, `normalize_shortcut`,
//   `normalize_shortcuts`, `default_shortcuts`, `default_keymap`,
//   `drag_problem`, `fit_shortcuts`, `merge_keymap`, `dedupe_keymap`,
//   `sparse_overrides`, `gesture_shortcuts`, `is_gesture_press`,
//   `modifiers_after`, `drop_switch_modifier`, `normalize_key_sequence`,
//   `key_sequence_from_event`, `split_shortcuts`,
//   `find_duplicate_shortcuts`, `WheelNotches`;
// - `gridplayer/params/gestures.py` — `GESTURES`, `GestureKind`, `HOLD_KEYS`;
// - `gridplayer/models/keymap_overrides.py` — the `KeymapOverrides` root model.
//
// `src/features/shortcuts/fixtures/keymap_gestures_oracle.json` is the golden
// file the generator produced by executing those upstream functions verbatim
// against real PyQt6 value types (see its README). `keymapRules.test.ts`
// replays **every** case of **every** bucket against this module, which is why
// nothing here may be a table of special cases: the rules have to be the real
// ones or the oracle disagrees.
//
// One structural difference from upstream: `shares_keys` (`utils/keymap.py`)
// looks the action up in the app's action table, and `merge_keymap` asks
// whether an unknown override key is an action at all. Those two lookups are
// **injected** here (`createKeymapRules`) so this module stays pure and the
// tests can feed upstream's own answers, while the app feeds the local action
// registry (`src/features/shortcuts/canonicalMap.ts`).

/** A keymap: action (or gesture) id → its shortcuts, in canonical order. */
export type Keymap = Record<string, string[]>;

/** Sparse user overrides: exactly the entries that differ from the defaults. */
export type SparseOverrides = Record<string, string[]>;

/** The four upstream gestures' ids (`params/gestures.py`). */
export type GestureId =
  | "gesture:move_video"
  | "gesture:drop_switch"
  | "gesture:pan"
  | "gesture:zoom_select";

/** A gesture descriptor (`params/gestures.py` `Gesture`). */
export interface GestureDef {
  /** `DRAG` takes mouse drags; `HOLD` one hold key; `FIXED` is never set. */
  kind: "DRAG" | "HOLD" | "FIXED";
  /** Its upstream default shortcuts. */
  keys: readonly string[];
  /** The icon family name the editor shows. */
  icon: string;
  /** The English source title (`gesture_title`). */
  title: string;
}

/** The upstream `GESTURES` mapping, in its own order. */
export const GESTURES: Readonly<Record<GestureId, GestureDef>> = Object.freeze({
  "gesture:move_video": {
    kind: "FIXED",
    keys: ["Drag"],
    icon: "grid",
    title: "Move video to another cell",
  },
  "gesture:drop_switch": {
    kind: "HOLD",
    keys: ["Hold Shift"],
    icon: "drop-switch",
    title: "Hold to switch drop action",
  },
  "gesture:pan": {
    kind: "DRAG",
    keys: ["Middle-Drag"],
    icon: "anchor",
    title: "Move picture within its cell",
  },
  "gesture:zoom_select": {
    kind: "DRAG",
    keys: ["Ctrl+Drag"],
    icon: "zoom-selection",
    title: "Zoom into a part of the picture",
  },
});

/** The gesture ids, in `GESTURES` order. */
export const GESTURE_IDS: readonly GestureId[] = Object.keys(GESTURES) as GestureId[];

/**
 * The keys a video may be dropped with to drop it the other way. Meta is not
 * one: the desktop has it, and on macOS it is the Control key, with which a
 * click is a right click (`utils/keymap.py:84-88`).
 */
export const HOLD_KEYS: readonly string[] = ["Hold Shift", "Hold Ctrl", "Hold Alt"];

/** One plain mouse wheel notch, in the eighths of a degree Qt counts. */
export const WHEEL_NOTCH = 120;

/** How long a short turn is let go before the next notch starts over. */
export const WHEEL_PAUSE_MS = 500;

/**
 * The modifier order a **mouse** sequence writes its keys in: `Ctrl`, `Alt`,
 * `Shift`, `Meta` — note `Alt` before `Shift`, unlike the keyboard's
 * `MODIFIER_ORDER` (`utils/keymap.py:104-109` `modifier_map`).
 */
export const MOUSE_MODIFIER_ORDER: readonly string[] = ["Ctrl", "Alt", "Shift", "Meta"];

/** The Qt modifier bit each portable modifier name stands for. Qt's portable
 * `Ctrl` is the `ControlModifier` (`MODIFIER_ALIASES` + `QT_MODIFIERS`). */
export const PORTABLE_MODIFIER_BITS: Readonly<Record<string, number>> = Object.freeze({
  Ctrl: 0x04000000,
  Alt: 0x08000000,
  Shift: 0x02000000,
  Meta: 0x10000000,
});

/** Qt's `KeyboardModifier` bits (`constants.qt_constants.modifiers`). */
export const QT_MODIFIERS = {
  Shift: 0x02000000,
  Control: 0x04000000,
  Alt: 0x08000000,
  Meta: 0x10000000,
  Keypad: 0x20000000,
  GroupSwitch: 0x40000000,
} as const;

/** Qt's `MouseButton` values, in `click_map` order (`utils/keymap.py`). */
export const QT_MOUSE_BUTTONS: Readonly<Record<string, number>> = Object.freeze({
  LeftButton: 1,
  RightButton: 2,
  MiddleButton: 4,
  XButton1: 8,
  XButton2: 16,
  TaskButton: 32,
  ExtraButton4: 64,
  ExtraButton5: 128,
  ExtraButton6: 256,
  ExtraButton7: 512,
  ExtraButton8: 1024,
  ExtraButton9: 2048,
  ExtraButton10: 4096,
  ExtraButton11: 8192,
  ExtraButton12: 16384,
  ExtraButton13: 32768,
  ExtraButton14: 65536,
  ExtraButton15: 131072,
  ExtraButton16: 262144,
  ExtraButton17: 524288,
  ExtraButton18: 1048576,
  ExtraButton19: 2097152,
  ExtraButton20: 4194304,
  ExtraButton21: 8388608,
  ExtraButton22: 16777216,
  ExtraButton23: 33554432,
  ExtraButton24: 67108864,
});

/**
 * Qt `MouseButton` name → the click sequence's button name
 * (`utils/keymap.py:112-141`). The six named buttons keep their own names;
 * `ExtraButton4..24` are `Click-4..Click-24`.
 */
export const CLICK_MAP: Readonly<Record<string, string>> = Object.freeze({
  LeftButton: "Click",
  RightButton: "Right-Click",
  MiddleButton: "Middle-Click",
  XButton1: "Back-Click",
  XButton2: "Forward-Click",
  TaskButton: "Task-Click",
  ...Object.fromEntries(
    Array.from({ length: 21 }, (_, index) => [`ExtraButton${index + 4}`, `Click-${index + 4}`]),
  ),
});

/** Qt `MouseButton` name → the drag sequence's button name (`drag_map`). */
export const DRAG_MAP: Readonly<Record<string, string>> = Object.freeze(
  Object.fromEntries(
    Object.entries(CLICK_MAP).map(([button, name]) => [button, name.replace("Click", "Drag")]),
  ),
);

/** The four wheel directions (`wheel_direction_map`). */
export const WHEEL_DIRECTION_MAP: Readonly<Record<string, string>> = Object.freeze({
  UP: "Wheel-Up",
  DOWN: "Wheel-Down",
  LEFT: "Wheel-Left",
  RIGHT: "Wheel-Right",
});

/** The modifier bit each `HOLD_KEYS` entry stands for (`drop_switch_modifier`). */
export const HOLD_MODIFIER_MASKS: Readonly<Record<string, number>> = Object.freeze({
  "Hold Shift": QT_MODIFIERS.Shift,
  "Hold Ctrl": QT_MODIFIERS.Control,
  "Hold Alt": QT_MODIFIERS.Alt,
});

/** The modifier bit each modifier key's own `Key_*` value stands for
 * (`KEY_MODIFIERS`). */
export const KEY_MODIFIER_MASKS: Readonly<Record<number, number>> = Object.freeze({
  0x01000020: QT_MODIFIERS.Shift, // Key_Shift
  0x01000021: QT_MODIFIERS.Control, // Key_Control
  0x01000023: QT_MODIFIERS.Alt, // Key_Alt
  0x01000022: QT_MODIFIERS.Meta, // Key_Meta
});

/** Key values `key_sequence_from_event` refuses (a modifier alone, or none). */
const INCOMPLETE_KEYS: readonly number[] = [
  0x01000021, // Key_Control
  0x01000020, // Key_Shift
  0x01000023, // Key_Alt
  0x01000022, // Key_Meta
  0x01001103, // Key_AltGr
  0x01ffffff, // Key_unknown
];

/** `Qt.Key_Backtab`: it is Tab with Shift held. */
const KEY_BACKTAB = 0x01000002;
/** `Qt.Key_Tab`. */
const KEY_TAB = 0x01000001;

/** Everything Qt's modifier bits cover; what is left is the key's own code. */
const KEY_CODE_MASK = 0x01ffffff;

/**
 * Qt's own key values for the keys a shortcut names in portable text
 * (`Qt::Key`). ASCII letters, digits and printable punctuation are their own
 * character codes, so only the named keys need a table.
 */
export const QT_KEY_VALUES: Readonly<Record<string, number>> = Object.freeze({
  Space: 0x20,
  Escape: 0x01000000,
  Esc: 0x01000000,
  Tab: KEY_TAB,
  Backtab: KEY_BACKTAB,
  Backspace: 0x01000003,
  Return: 0x01000004,
  Enter: 0x01000005,
  Insert: 0x01000006,
  Ins: 0x01000006,
  Delete: 0x01000007,
  Del: 0x01000007,
  Pause: 0x01000008,
  Print: 0x01000009,
  SysReq: 0x0100000a,
  Clear: 0x0100000b,
  Home: 0x01000010,
  End: 0x01000011,
  Left: 0x01000012,
  Up: 0x01000013,
  Right: 0x01000014,
  Down: 0x01000015,
  PgUp: 0x01000016,
  PgDown: 0x01000017,
  CapsLock: 0x01000024,
  NumLock: 0x01000025,
  ScrollLock: 0x01000026,
  Menu: 0x01000027,
  Help: 0x01000028,
  Back: 0x01000061,
  Forward: 0x01000062,
  Stop: 0x01000063,
  Refresh: 0x01000064,
  "Volume Down": 0x01000070,
  "Volume Mute": 0x01000071,
  "Volume Up": 0x01000072,
  "Media Play": 0x01000073,
  "Media Stop": 0x01000074,
  "Media Previous": 0x01000075,
  "Media Next": 0x01000076,
  "Media Record": 0x01000077,
  "Media Pause": 0x01000078,
  "Toggle Media Play/Pause": 0x01000079,
  "Home Page": 0x0100007a,
  Favorites: 0x0100007b,
  Search: 0x0100007c,
  Standby: 0x0100007d,
  "Open URL": 0x0100007e,
  "Launch Mail": 0x0100007f,
  "Launch Media": 0x01000080,
  Calculator: 0x01000084,
  Computer: 0x01000085,
  Settings: 0x01000086,
  Cancel: 0x01020001,
  Select: 0x01020005,
  Yes: 0x01020006,
  No: 0x01020007,
  Exit: 0x0102000b,
  "Audio Cycle Track": 0x0100009f,
  "Cycle Audio Track": 0x010000a0,
  "Audio Forward": 0x010000a1,
  "Audio Back": 0x010000a2,
  "Audio Random Play": 0x010000a3,
  Subtitle: 0x010000a4,
  "Cycle Subtitle Track": 0x010000a5,
  "Toggle Call Hangup": 0x010000a6,
});

/** Qt `Key_F1`. */
const KEY_F1 = 0x01000030;

/** The portable spelling of a Qt named key, by its lowercase alias. */
const NAMED_KEY_ALIASES: Readonly<Record<string, string>> = (() => {
  const aliases: Record<string, string> = {};
  for (const name of Object.keys(QT_KEY_VALUES)) {
    aliases[name.toLowerCase()] = name;
  }
  // Spellings Qt accepts in portable text but prints differently.
  aliases.escape = "Esc";
  aliases.del = "Del";
  aliases.ins = "Ins";
  aliases.pageup = "PgUp";
  aliases.pagedown = "PgDown";
  aliases.return = "Return";
  return Object.freeze(aliases);
})();

/** The four portable modifier spellings, by their lowercase alias. */
const MODIFIER_ALIASES: Readonly<Record<string, string>> = {
  ctrl: "Ctrl",
  control: "Ctrl",
  alt: "Alt",
  shift: "Shift",
  meta: "Meta",
};

/** Why a drag cannot be one to set (`DragProblem`). */
export type DragProblem = "NOT_A_DRAG" | "MOVES_VIDEO" | "RIGHT_BUTTON" | "META";

/** A mouse sequence that could not be parsed (`ValueError` upstream). */
export class MouseSequenceError extends Error {
  constructor(message = "Bad mouse sequence") {
    super(message);
    this.name = "MouseSequenceError";
  }
}

/** One parsed `MouseButtonSequence`. */
export class MouseButtonSequence {
  /** Its modifiers, in `modifier_map` order (`Ctrl`, `Alt`, `Shift`, `Meta`). */
  readonly modifiers: readonly string[];
  /** The pressed button's name (`"Ctrl+Double Click-4"` → `"Double Click-4"`). */
  readonly buttonName: string;
  /** The canonical sequence (`"Ctrl+Alt+Shift+Meta+Double Click-4"`). */
  readonly sequence: string;

  /** Parses a canonical (or non-canonical but valid) sequence, or throws. */
  constructor(text: string) {
    const parsed = parseMouseSequenceText(text);
    this.modifiers = parsed.modifiers;
    this.buttonName = parsed.buttonName;
    this.sequence = parsed.sequence;
  }

  /** `str(sequence)`. */
  toString(): string {
    return this.sequence;
  }

  /** A wheel direction (`Wheel-Up`, …). */
  get isWheel(): boolean {
    return Object.values(WHEEL_DIRECTION_MAP).includes(this.buttonName);
  }

  /** A drag with a button and the keys held (`Drag`, `Middle-Drag`). */
  get isDrag(): boolean {
    return Object.values(DRAG_MAP).includes(this.buttonName);
  }

  /** A click, a double click, or a wheel turn: everything that is not a drag. */
  get isClick(): boolean {
    return !this.isWheel && !this.isDrag;
  }

  /** The Qt button a drag is made with, `null` when it is not a drag. */
  get dragButton(): string | null {
    for (const [button, name] of Object.entries(DRAG_MAP)) {
      if (name === this.buttonName) return button;
    }
    return null;
  }

  /** That button's Qt integer mask, `null` when it is not a drag. */
  get dragButtonMask(): number | null {
    const button = this.dragButton;
    return button === null ? null : (QT_MOUSE_BUTTONS[button] ?? null);
  }
}

/** The click names, the wheel names, the double-click names and the drag
 * names (`allowed_buttons`). */
const ALLOWED_BUTTONS: ReadonlySet<string> = (() => {
  const allowed = new Set<string>();
  for (const name of Object.values(CLICK_MAP)) {
    allowed.add(name);
    allowed.add(`Double ${name}`);
  }
  for (const name of Object.values(WHEEL_DIRECTION_MAP)) allowed.add(name);
  for (const name of Object.values(DRAG_MAP)) allowed.add(name);
  return allowed;
})();

/** Splits a sequence into its modifiers and button the way upstream does. */
function parseMouseSequenceText(text: string): {
  modifiers: readonly string[];
  buttonName: string;
  sequence: string;
} {
  const parts = text.split("+");
  const buttonName = parts.pop() ?? "";
  if (parts.some((modifier) => !MOUSE_MODIFIER_ORDER.includes(modifier))) {
    throw new MouseSequenceError();
  }
  if (!ALLOWED_BUTTONS.has(buttonName)) throw new MouseSequenceError();

  const modifiers = MOUSE_MODIFIER_ORDER.filter((modifier) => parts.includes(modifier));
  return {
    modifiers,
    buttonName,
    sequence: [...modifiers, buttonName].join("+"),
  };
}

/** Whether `text` parses as a mouse sequence (`is_mouse_sequence`, no trim). */
export function isMouseSequence(text: string): boolean {
  try {
    parseMouseSequenceText(text);
    return true;
  } catch {
    return false;
  }
}

/** The canonical `str(MouseButtonSequence(text))`, `null` when it is not one. */
export function normalizeMouseSequence(text: string): string | null {
  try {
    return new MouseButtonSequence(text).sequence;
  } catch {
    return null;
  }
}

/** The drag a press starts, with the keys held as it went down
 * (`from_drag_press`). Throws `MouseSequenceError` for a button that is not
 * a drag button. */
export function fromDragPress(button: string, modifiersMask: number): MouseButtonSequence {
  return convertButton({ button, isDouble: false, wheelDirection: null, modifiersMask, isDrag: true });
}

/** The sequence one mouse event stands for (`from_event`). */
export function fromEvent(event: {
  evType: string;
  button: string | null;
  dx: number;
  dy: number;
  modifiersMask: number;
}): MouseButtonSequence {
  switch (event.evType) {
    case "MouseButtonPress":
    case "MouseButtonRelease":
      return convertButton({
        button: event.button,
        isDouble: false,
        wheelDirection: null,
        modifiersMask: event.modifiersMask,
        isDrag: false,
      });
    case "MouseButtonDblClick":
      return convertButton({
        button: event.button,
        isDouble: true,
        wheelDirection: null,
        modifiersMask: event.modifiersMask,
        isDrag: false,
      });
    case "Wheel": {
      let direction: string;
      if (event.dy > 0) direction = "UP";
      else if (event.dy < 0) direction = "DOWN";
      else if (event.dx > 0) direction = "LEFT";
      else if (event.dx < 0) direction = "RIGHT";
      else throw new MouseSequenceError("Empty wheel event");

      return convertButton({
        button: null,
        isDouble: false,
        wheelDirection: direction,
        modifiersMask: event.modifiersMask,
        isDrag: false,
      });
    }
    default:
      throw new MouseSequenceError("Unsupported event");
  }
}

/** `_convert_button`: names a button and writes the sequence. */
function convertButton(conversion: {
  button: string | null;
  isDouble: boolean;
  wheelDirection: string | null;
  modifiersMask: number;
  isDrag: boolean;
}): MouseButtonSequence {
  let keyName: string | undefined;
  if (conversion.button !== null && conversion.isDrag) {
    keyName = DRAG_MAP[conversion.button];
  } else if (conversion.button !== null) {
    keyName = CLICK_MAP[conversion.button];
  } else if (conversion.wheelDirection !== null) {
    keyName = WHEEL_DIRECTION_MAP[conversion.wheelDirection];
  }

  if (keyName === undefined) throw new MouseSequenceError();

  if (conversion.isDouble) keyName = `Double ${keyName}`;

  const held = MOUSE_MODIFIER_ORDER.filter(
    (modifier) => (conversion.modifiersMask & PORTABLE_MODIFIER_BITS[modifier]) !== 0,
  );

  return new MouseButtonSequence([...held, keyName].join("+"));
}

/**
 * Why a drag cannot be set, `null` when it can (`drag_problem`): a right drag
 * opens the menu on the press on macOS, a `Meta` drag is the desktop's (and
 * the Control key there), and a plain unmodified left drag already moves the
 * video to another cell.
 */
export function dragProblem(shortcut: string): DragProblem | null {
  let sequence: MouseButtonSequence;
  try {
    sequence = new MouseButtonSequence(shortcut);
  } catch {
    return "NOT_A_DRAG";
  }

  if (!sequence.isDrag) return "NOT_A_DRAG";
  if (sequence.modifiers.includes("Meta")) return "META";
  if (sequence.dragButton === "RightButton") return "RIGHT_BUTTON";
  if (sequence.dragButton === "LeftButton" && sequence.modifiers.length === 0) return "MOVES_VIDEO";
  return null;
}

/** Whether `shortcut` is a valid mouse drag. */
export function isDragShortcut(shortcut: string): boolean {
  return isMouseSequence(shortcut) && new MouseButtonSequence(shortcut).isDrag;
}

/** The chord's modifiers and key, split the way Qt's portable parser does. */
function splitChord(chord: string): { modifiers: string[]; key: string } | null {
  if (chord === "+") return { modifiers: [], key: "+" };

  if (chord.endsWith("++")) {
    const prefix = chord.slice(0, -2);
    return { modifiers: prefix === "" ? [""] : prefix.split("+"), key: "+" };
  }

  const parts = chord.split("+");
  const key = parts.pop() ?? "";
  return { modifiers: parts, key };
}

/** The portable spelling of one key token, `null` when Qt would print none. */
function portableKeyOf(token: string): string | null {
  if (token.length === 1) {
    if (!/^[\x20-\x7e]$/.test(token)) return null;
    if (/[a-z]/.test(token)) return token.toUpperCase();
    return token;
  }

  const functionKey = /^f(\d{1,2})$/i.exec(token);
  if (functionKey !== null) {
    const index = Number(functionKey[1]);
    if (index < 1 || index > 35) return null;
    return `F${index}`;
  }

  return NAMED_KEY_ALIASES[token.toLowerCase()] ?? null;
}

/** One chord of Qt portable text, canonicalized, `null` when invalid. */
function qtPortableChord(chord: string): string | null {
  const split = splitChord(chord);
  if (split === null) return null;

  const modifiers = new Set<string>();
  for (const token of split.modifiers) {
    const modifier = MODIFIER_ALIASES[token.toLowerCase()];
    // Qt's portable grammar has no `Keypad`; an unknown modifier makes the
    // whole sequence print as nothing rather than being dropped.
    if (modifier === undefined) return null;
    modifiers.add(modifier);
  }

  const key = portableKeyOf(split.key);
  if (key === null) return null;

  const ordered = MOUSE_MODIFIER_ORDER.filter((modifier) => modifiers.has(modifier));
  return [...ordered, key].join("+");
}

/**
 * Qt `QKeySequence(text, PortableText).toString(PortableText)` — the exact
 * canonical spelling, **before** `normalize_shortcut`'s `Return` → `Enter`
 * collapse. `null` for text Qt would print as nothing.
 */
export function qtPortable(text: string): string | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;

  const chords = trimmed.split(", ");
  const normalized: string[] = [];
  for (const chord of chords) {
    const portable = qtPortableChord(chord);
    if (portable === null) return null;
    normalized.push(portable);
  }
  return normalized.join(", ");
}

/**
 * The canonical form of a shortcut for conflict checks and binding
 * (`normalize_shortcut`): `null` for empty/invalid input, hold keys as they
 * are, mouse sequences canonicalized, and keyboard chords round-tripped
 * through Qt's portable text with main-Return and keypad-Enter both stored as
 * the one logical `Enter`.
 */
export function normalizeShortcut(shortcut: string | null | undefined): string | null {
  if (shortcut === null || shortcut === undefined) return null;
  if (typeof shortcut !== "string") return null;
  if (shortcut.trim() === "") return null;

  const text = shortcut.trim();
  if (HOLD_KEYS.includes(text)) return text;

  const mouse = normalizeMouseSequence(text);
  if (mouse !== null) return mouse;

  const portable = qtPortable(text);
  if (portable === null) return null;
  return portable.replaceAll("Return", "Enter");
}

/** Normalizes a list, dropping invalids, keeping order, removing duplicates. */
export function normalizeShortcuts(shortcuts: readonly string[] | null | undefined): string[] {
  if (shortcuts === null || shortcuts === undefined || shortcuts.length === 0) return [];

  const result: string[] = [];
  const seen = new Set<string>();
  for (const item of shortcuts) {
    const normalized = normalizeShortcut(item);
    if (normalized === null || seen.has(normalized)) continue;
    seen.add(normalized);
    result.push(normalized);
  }
  return result;
}

/** An upstream action's declared shortcuts (`default_shortcuts`): `keys` wins
 * over the legacy `key`. */
export function defaultShortcuts(action: {
  keys?: string | readonly string[] | null;
  key?: string | readonly string[] | null;
}): string[] {
  let raw: string[];
  if ("keys" in action) {
    const keys = action.keys;
    raw = typeof keys === "string" ? [keys] : [...(keys ?? [])].map(String);
  } else {
    const key = action.key;
    if (key === null || key === undefined || key === "" || (Array.isArray(key) && key.length === 0)) {
      return [];
    }
    raw = typeof key === "string" ? [key] : [...key].map(String);
  }
  return normalizeShortcuts(raw);
}

/** The three settable gestures' defaults (`_default_gesture_keymap`). */
export function defaultGestureKeymap(): Keymap {
  const map: Keymap = {};
  for (const id of GESTURE_IDS) {
    const gesture = GESTURES[id];
    if (gesture.kind === "FIXED") continue;
    map[id] = [...gesture.keys];
  }
  return map;
}

/**
 * The shortcuts that can be what the action or gesture is set to
 * (`fit_shortcuts`): a drag only to a drag gesture, a hold key only to the
 * drop-switch gesture, neither to an action, and a `FIXED` gesture always its
 * own keys.
 */
export function fitShortcuts(actionId: string, shortcuts: readonly string[]): string[] {
  const normalized = normalizeShortcuts(shortcuts);
  const gesture = GESTURES[actionId as GestureId] as GestureDef | undefined;

  if (gesture === undefined) {
    return normalized.filter(
      (shortcut) => !HOLD_KEYS.includes(shortcut) && !isDragShortcut(shortcut),
    );
  }

  switch (gesture.kind) {
    case "DRAG":
      return normalized.filter((shortcut) => dragProblem(shortcut) === null);
    case "HOLD":
      return normalized.filter((shortcut) => HOLD_KEYS.includes(shortcut)).slice(0, 1);
    case "FIXED":
      return [...gesture.keys];
  }
}

/** Splits normalized shortcuts into the keyboard half and the mouse half
 * (`split_shortcuts`). Only the keyboard half may reach `keymap.bind`. */
export function splitShortcuts(shortcuts: readonly string[]): {
  keyboard: string[];
  mouse: string[];
} {
  const keyboard: string[] = [];
  const mouse: string[] = [];
  for (const shortcut of normalizeShortcuts(shortcuts)) {
    if (isMouseSequence(shortcut)) mouse.push(shortcut);
    else keyboard.push(shortcut);
  }
  return { keyboard, mouse };
}

/** A Qt key code from a named portable key, `null` when unknown. */
export function qtKeyCodeOf(name: string): number | null {
  if (name.length === 1) return name.charCodeAt(0);
  const named = QT_KEY_VALUES[name] ?? QT_KEY_VALUES[NAMED_KEY_ALIASES[name.toLowerCase()] ?? ""];
  return named ?? null;
}

/** The portable spelling of a Qt `Key_*` code, `null` when unknown. */
export function portableKeyOfCode(code: number): string | null {
  for (const [name, value] of Object.entries(QT_KEY_VALUES)) {
    if (value === code && name !== "Esc" && name !== "SysReq") return name;
  }
  if (code >= KEY_F1 && code <= KEY_F1 + 34) return `F${code - KEY_F1 + 1}`;
  if (code >= 0x41 && code <= 0x5a) return String.fromCharCode(code);
  if (code >= 0x30 && code <= 0x39) return String.fromCharCode(code);
  if (code === 0x20) return "Space";
  if (code >= 0x21 && code <= 0x7e) return String.fromCharCode(code);
  return null;
}

/** Qt's modifier bits and key code of one canonical chord. */
function combinedOfChord(chord: string): { portable: string; combined: number } | null {
  const portable = qtPortableChord(chord);
  if (portable === null) return null;

  const split = splitChord(portable);
  if (split === null) return null;

  const keyCode = qtKeyCodeOf(split.key);
  if (keyCode === null) return null;

  let combined = keyCode;
  for (const token of split.modifiers) {
    combined += PORTABLE_MODIFIER_BITS[token] ?? 0;
  }
  return { portable, combined };
}

/**
 * A key event's portable single-chord string (`normalize_key_sequence` +
 * `key_sequence_from_event`): `null` for a pure modifier key, the keypad and
 * group-switch bits stripped, `Backtab` as `Shift+Tab`, and `Return` as the
 * logical `Enter`.
 */
export function keySequenceFromEvent(event: {
  keyValue: number;
  modifiersMask: number;
}): string | null {
  if (INCOMPLETE_KEYS.includes(event.keyValue)) return null;

  let keyValue = event.keyValue;
  let modifiersMask = event.modifiersMask & ~(QT_MODIFIERS.Keypad | QT_MODIFIERS.GroupSwitch);

  if (keyValue === KEY_BACKTAB) {
    keyValue = KEY_TAB;
    modifiersMask |= QT_MODIFIERS.Shift;
  }

  return normalizeKeySequence(modifiersMask + keyValue);
}

/** A combined Qt key code as one portable chord, `Return` as `Enter`. */
export function normalizeKeySequence(combined: number): string {
  const keyCode = combined & KEY_CODE_MASK;
  const name = portableKeyOfCode(keyCode);
  if (name === null) return "";

  const held = MOUSE_MODIFIER_ORDER.filter(
    (modifier) => (combined & PORTABLE_MODIFIER_BITS[modifier]) !== 0,
  );

  const portable = [...held, name].join("+");
  const first = portable.split(", ")[0] ?? "";
  return first.replaceAll("Return", "Enter");
}

/** The modifiers held once a key is pressed or let go of (`modifiers_after`):
 * a modifier's own key may still report the modifiers as they were before it. */
export function modifiersAfter(event: {
  keyValue: number;
  modifiersMask: number;
  eventType: "KeyPress" | "KeyRelease";
}): number {
  const modifier = KEY_MODIFIER_MASKS[event.keyValue];
  if (modifier === undefined) return event.modifiersMask;
  if (event.eventType === "KeyRelease") return event.modifiersMask & ~modifier;
  return event.modifiersMask | modifier;
}

/**
 * The `QKeySequence` variants a shortcut binds (`qkeysequences_for_shortcut`):
 * logical `Enter` expands to both main-Return and keypad-Enter, deduped by the
 * combined code. A mouse sequence has none.
 */
export function qkeysequencesForShortcut(
  shortcut: string,
): { portable: string; count: number; combined: number }[] {
  if (isMouseSequence(shortcut)) return [];

  const variants = [shortcut];
  const parts = shortcut.split("+");
  const last = parts[parts.length - 1];
  if (last === "Enter") {
    variants.push(parts.length > 1 ? [...parts.slice(0, -1), "Return"].join("+") : "Return");
  } else if (last === "Return") {
    variants.push(parts.length > 1 ? [...parts.slice(0, -1), "Enter"].join("+") : "Enter");
  }

  const result: { portable: string; count: number; combined: number }[] = [];
  const seen = new Set<number>();
  for (const variant of variants) {
    const portable = qtPortable(variant);
    if (portable === null) continue;
    const chords = portable.split(", ");
    const first = combinedOfChord(chords[0] ?? "");
    if (first === null) continue;
    if (seen.has(first.combined)) continue;
    seen.add(first.combined);
    result.push({ portable, count: chords.length, combined: first.combined });
  }
  return result;
}

/**
 * Whole notches out of a wheel's turns, however finely it reports them
 * (`WheelNotches`): a plain wheel reports each notch as it clicks, a touchpad
 * a notch in many small turns, so turns are added up and a shortcut fired once
 * per whole notch. Turned the other way, on the other axis, with other keys
 * held, or after more than `WHEEL_PAUSE_MS` of rest, it starts over.
 */
export class WheelNotches {
  private rest = 0;
  private turned: string | null = null;
  private lastMs: number | null = null;

  /** How many notches this turn has come to. */
  notches(event: { dx: number; dy: number; modifiersMask: number; timestampMs: number }): number {
    const isVertical = event.dy !== 0;
    const turn = isVertical ? event.dy : event.dx;
    const turned = `${isVertical}|${turn > 0}|${event.modifiersMask}`;
    const isPaused = this.lastMs !== null && event.timestampMs - this.lastMs > WHEEL_PAUSE_MS;

    if (turned !== this.turned || isPaused) this.rest = 0;

    this.turned = turned;
    this.lastMs = event.timestampMs;

    this.rest += Math.abs(turn);
    const notches = Math.trunc(this.rest / WHEEL_NOTCH);
    this.rest -= notches * WHEEL_NOTCH;
    return notches;
  }

  /** Forgets the turn in progress (a disabled handler, a new cell). */
  reset(): void {
    this.rest = 0;
    this.turned = null;
    this.lastMs = null;
  }
}

/** The injections `createKeymapRules` needs to answer the two questions that
 * reach the action table upstream. */
export interface KeymapRulesDeps {
  /** Upstream `shares_keys(action_id)`: whether the action may share a key. */
  sharesKeys?: (actionId: string) => boolean;
  /** Upstream `default_keymap()`: every action with its default shortcuts. */
  defaultKeymap?: () => Keymap;
  /** Upstream `action_id in ACTIONS`, for an override key not in the defaults. */
  hasAction?: (actionId: string) => boolean;
  /** Upstream `Settings().get("player/keymap")`, for `overrides = None`. */
  settingsReader?: () => SparseOverrides | null;
}

/** The operations over a keymap's ownership, with upstream's own semantics. */
export interface KeymapRules {
  readonly sharesKeys: (actionId: string) => boolean;
  readonly hasAction: (actionId: string) => boolean;
  /** Upstream `default_keymap()`. */
  defaultKeymap(): Keymap;
  /** Defaults with sparse overrides applied and duplicates resolved. */
  mergeKeymap(defaults?: Keymap | null, overrides?: SparseOverrides | null): Keymap;
  /** One shortcut per action at most, by `(shares_keys, chord)` bucket. */
  dedupeKeymap(bindings: Keymap, defaults?: Keymap | null): Keymap;
  /** Only the entries that differ from the defaults. */
  sparseOverrides(bindings: Keymap, defaults?: Keymap | null): KeymapOverrides;
  /** What a gesture is set to, with the held key resolved through settings. */
  gestureShortcuts(
    gestureId: string,
    overrides?: SparseOverrides | null,
    settingsMap?: SparseOverrides | null,
  ): string[];
  /** The key held during a drop, as its Qt modifier mask. */
  dropSwitchModifier(
    overrides?: SparseOverrides | null,
    settingsMap?: SparseOverrides | null,
  ): number | null;
  /** Whether a press starts a drag the gesture is set to. */
  isGesturePress(
    gestureId: string,
    press: { button: string; modifiersMask: number },
    queryKeyboardModifiersMask: number,
    settingsMap?: SparseOverrides | null,
  ): boolean;
  /** Shortcut → the actions using it more than once, per `(shares_keys, chord)`. */
  findDuplicateShortcuts(bindings: Keymap): Record<string, string[]>;
}

/** One upstream `KeymapOverrides` root model: sparse overrides, queried the
 * way the pydantic model is (`bool`, `items`, `get`, `[]`). */
export class KeymapOverrides {
  readonly root: SparseOverrides;

  constructor(root: SparseOverrides = {}) {
    this.root = root;
  }

  /** Whether any override is stored. */
  bool(): boolean {
    return Object.keys(this.root).length > 0;
  }

  /** `root[key]`, `null` when absent (upstream raises `KeyError`). */
  at(key: string): string[] | null {
    return Object.prototype.hasOwnProperty.call(this.root, key) ? this.root[key] : null;
  }

  /** `root.get(key, fallback)`. */
  get(key: string, fallback: string[] | null = null): string[] | null {
    return this.at(key) ?? fallback;
  }

  /** Its keys, in insertion order. */
  keys(): string[] {
    return Object.keys(this.root);
  }

  /** Its `(key, shortcuts)` pairs, in insertion order. */
  items(): [string, string[]][] {
    return Object.entries(this.root);
  }

  /** The plain object the settings store persists. */
  toJSON(): SparseOverrides {
    return this.root;
  }
}

/** Builds the keymap rules over a set of injected lookups. */
export function createKeymapRules(deps: KeymapRulesDeps = {}): KeymapRules {
  const sharesKeys = deps.sharesKeys ?? (() => false);
  const hasAction = deps.hasAction ?? (() => false);
  const defaultKeymap: () => Keymap = deps.defaultKeymap ?? (() => ({}));

  const dedupeKeymap = (bindings: Keymap, defaults: Keymap | null = null): Keymap => {
    const base = defaults ?? defaultKeymap();
    const result: Keymap = {};
    for (const [actionId, shortcuts] of Object.entries(bindings)) {
      result[actionId] = normalizeShortcuts(shortcuts);
    }
    const defaultsNorm: Keymap = {};
    for (const [actionId, shortcuts] of Object.entries(base)) {
      defaultsNorm[actionId] = normalizeShortcuts(shortcuts);
    }

    const order = Object.keys(defaultsNorm);
    for (const actionId of Object.keys(result)) {
      if (!order.includes(actionId)) order.push(actionId);
    }

    const owners = new Map<string, { shared: boolean; shortcut: string; actionIds: string[] }>();
    for (const actionId of order) {
      for (const shortcut of result[actionId] ?? []) {
        const shared = sharesKeys(actionId);
        const key = `${shared ? "1" : "0"}|${shortcut}`;
        const bucket = owners.get(key);
        if (bucket === undefined) owners.set(key, { shared, shortcut, actionIds: [actionId] });
        else bucket.actionIds.push(actionId);
      }
    }

    for (const bucket of owners.values()) {
      const actionIds = bucket.actionIds;
      if (actionIds.length <= 1) continue;

      const nonDefaultOwners = actionIds.filter(
        (actionId) => !(defaultsNorm[actionId] ?? []).includes(bucket.shortcut),
      );
      let winner: string;
      if (nonDefaultOwners.length === 1) {
        winner = nonDefaultOwners[0];
      } else if (nonDefaultOwners.length > 1) {
        winner = order.find((actionId) => nonDefaultOwners.includes(actionId)) ?? nonDefaultOwners[0];
      } else {
        winner = order.find((actionId) => actionIds.includes(actionId)) ?? actionIds[0];
      }

      for (const actionId of actionIds) {
        if (actionId === winner) continue;
        result[actionId] = (result[actionId] ?? []).filter(
          (shortcut) => shortcut !== bucket.shortcut,
        );
      }
    }

    return result;
  };

  const mergeKeymap = (defaults: Keymap | null = null, overrides: SparseOverrides | null = null): Keymap => {
    const base = defaults ?? defaultKeymap();
    const result: Keymap = {};
    for (const [actionId, shortcuts] of Object.entries(base)) result[actionId] = [...shortcuts];

    if (overrides === null) return dedupeKeymap(result, base);

    for (const [actionId, shortcuts] of Object.entries(overrides)) {
      if (!(actionId in result) && !hasAction(actionId)) continue;
      result[actionId] = fitShortcuts(actionId, shortcuts ?? []);
    }
    return dedupeKeymap(result, base);
  };

  const sparseOverrides = (bindings: Keymap, defaults: Keymap | null = null): KeymapOverrides => {
    const base = defaults ?? defaultKeymap();
    const deduped = dedupeKeymap(bindings, base);
    const overrides: SparseOverrides = {};
    for (const [actionId, shortcuts] of Object.entries(deduped)) {
      const fallback = base[actionId] ?? [];
      if (shortcuts.length === fallback.length && shortcuts.every((s, i) => s === fallback[i])) {
        continue;
      }
      overrides[actionId] = [...shortcuts];
    }
    return new KeymapOverrides(overrides);
  };

  const gestureShortcuts = (
    gestureId: string,
    overrides: SparseOverrides | null = null,
    settingsMap: SparseOverrides | null = null,
  ): string[] => {
    const source =
      overrides !== null ? overrides : (settingsMap ?? deps.settingsReader?.() ?? {});
    const defaults = defaultGestureKeymap();
    const gestures: Keymap = {};
    for (const [id, keys] of Object.entries(defaults)) {
      gestures[id] = fitShortcuts(id, source[id] ?? keys);
    }
    return dedupeKeymap(gestures, defaults)[gestureId] ?? [];
  };

  const dropSwitchModifier = (
    overrides: SparseOverrides | null = null,
    settingsMap: SparseOverrides | null = null,
  ): number | null => {
    const held = gestureShortcuts("gesture:drop_switch", overrides, settingsMap);
    const first = held[0];
    return first === undefined ? null : (HOLD_MODIFIER_MASKS[first] ?? null);
  };

  const isGesturePress = (
    gestureId: string,
    press: { button: string; modifiersMask: number },
    queryKeyboardModifiersMask: number,
    settingsMap: SparseOverrides | null = null,
  ): boolean => {
    // As the drop does: the press may not say, where the window was not
    // focused when it came.
    const held = queryKeyboardModifiersMask | press.modifiersMask;

    let drag: MouseButtonSequence;
    try {
      drag = fromDragPress(press.button, held);
    } catch {
      return false;
    }

    return gestureShortcuts(gestureId, null, settingsMap).includes(drag.sequence);
  };

  const findDuplicateShortcuts = (bindings: Keymap): Record<string, string[]> => {
    const owners = new Map<string, { shortcut: string; actionIds: string[] }>();
    for (const [actionId, shortcuts] of Object.entries(bindings)) {
      for (const shortcut of normalizeShortcuts(shortcuts)) {
        const key = `${sharesKeys(actionId) ? "1" : "0"}|${shortcut}`;
        const bucket = owners.get(key);
        if (bucket === undefined) owners.set(key, { shortcut, actionIds: [actionId] });
        else bucket.actionIds.push(actionId);
      }
    }

    const duplicates: Record<string, string[]> = {};
    for (const bucket of owners.values()) {
      if (bucket.actionIds.length > 1) duplicates[bucket.shortcut] = bucket.actionIds;
    }
    return duplicates;
  };

  return {
    sharesKeys,
    hasAction,
    defaultKeymap,
    mergeKeymap,
    dedupeKeymap,
    sparseOverrides,
    gestureShortcuts,
    dropSwitchModifier,
    isGesturePress,
    findDuplicateShortcuts,
  };
}
