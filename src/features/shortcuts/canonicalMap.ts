// The app's canonical keymap: local defaults, NSH ↔ Qt canonicalization and
// the input canonicalizer the editor and the settings store share (P3.3,
// issue #27).
//
// Three notations meet here, and the ADR (`docs/decisions/0019-…`) records why:
//
// 1. **Upstream's Qt portable text** is the one internal, persisted notation
//    (`"Ctrl+Shift+O"`, `"Enter"`, `"Middle-Drag"`, `"Hold Shift"`) — the
//    strings `utils/keymap.py` writes into `player/keymap`.
// 2. **NSH keystroke syntax** (`"mod+shift+o"`, `"space"`, `"ctrl+right"`) is
//    what `keymap.bind` and `keymap.label` take. `toNshKeystroke`
//    (`src/runtime/actionTypes.ts`) translates Qt → NSH for the action
//    registry; this module owns the exact inverse so a local `ActionDef`'s
//    `defaultKey` round-trips `NSH → Qt → NSH` with no loss.
// 3. **P2.9 (#24) legacy imports** wrote NSH strings into `player/keymap`
//    (`{"playback.playPause": ["mod+p"]}`), and upstream keys may be keyed by
//    the upstream action name (`{"Play / Pause": ["Ctrl+Alt+P"]}`).
//    `canonicalizeKeymapInput` accepts both, so an imported map is visible and
//    editable in the editor with zero format conversion errors.
//
// Nothing in this file imports `nsh`: the live `keymap.bind` calls live in
// `./shortcutBindings.ts`, so the pure tests run without an app.

import { actionById, ACTIONS, dispatchAction, keymappedActions, type ActionDef } from "../../runtime/actions";
import { type ActionContext, toNshKeystroke } from "../../runtime/actionTypes";
import {
  defaultGestureKeymap,
  dragProblem,
  DRAG_MAP,
  fitShortcuts,
  GESTURES,
  HOLD_KEYS,
  type GestureId,
  isMouseSequence,
  normalizeShortcut,
  normalizeShortcuts,
  type Keymap,
  type KeymapRules,
  type SparseOverrides,
  createKeymapRules,
} from "./keymapRules";

/** The one settings key every binding and gesture override lives under. */
export const KEYMAP_SETTING_KEY = "player/keymap";

/** The documented NativePlayer keymap file format (`Export Keymap…`). */
export const KEYMAP_FILE_FORMAT = "nativeplayer-keymap";

/** Its version: the only one this build writes or reads. */
export const KEYMAP_FILE_VERSION = 1;

/**
 * The extra local shortcut this feature wires: upstream's `Reopen Closed
 * Video` (`params/actions.py`, legacy key `Ctrl+Shift+T`). It is not in the
 * action manifest (P3.3 owns it), so it has its own id and its own binding.
 */
export const REOPEN_CLOSED_VIDEO_ID = "shortcuts.reopenClosedVideo";

/** Its upstream default, in Qt portable text (`Ctrl+Shift+T`). */
export const REOPEN_CLOSED_VIDEO_DEFAULT = "Ctrl+Shift+T";

/** The NSH modifier each inverse Qt modifier is (the inverse of
 * `QT_MODIFIERS` in `src/runtime/actionTypes.ts`). */
const NSH_MODIFIERS: Readonly<Record<string, string>> = {
  mod: "Ctrl",
  ctrl: "Meta",
  alt: "Alt",
  shift: "Shift",
};

/** The Qt portable key name each NSH name is (the inverse of `QT_KEYS`). */
const NSH_KEY_NAMES: Readonly<Record<string, string>> = {
  space: "Space",
  escape: "Esc",
  enter: "Enter",
  tab: "Tab",
  backspace: "Backspace",
  delete: "Del",
  insert: "Ins",
  up: "Up",
  down: "Down",
  left: "Left",
  right: "Right",
  home: "Home",
  end: "End",
  pageup: "PgUp",
  pagedown: "PgDown",
  minus: "-",
  // NSH names the key that types `=` without Shift "plus"; the shifted form is
  // Qt's `+` (see `nshChordToQtChord`).
  plus: "=",
};

/** Whether a keystroke is written in NSH's syntax rather than Qt's.
 *
 * Deterministic and documented (ADR `0019` §canonicalization): a chord whose
 * **first** token is lowercase `mod` or `ctrl` is NSH (`toNshKeystroke` always
 * writes `mod` first, so this is the spelling P2.9 wrote), and so is an
 * all-lowercase chord whose key is one of NSH's own names (`space`, `escape`,
 * `pagedown`, `plus`, …). Anything else — `"Ctrl+O"`, `"Shift+Ctrl+O"`,
 * `"space"` too, which both notations read the same — is Qt.
 */
export function looksLikeNshChord(keystroke: string): boolean {
  const text = keystroke.trim();
  if (text === "") return false;

  const parts = text.split("+");
  const key = parts[parts.length - 1] ?? "";
  const modifiers = parts.slice(0, -1);

  const first = modifiers[0];
  if (first === "mod" || first === "ctrl") return true;
  if (!modifiers.every((modifier) => modifier in NSH_MODIFIERS)) return false;
  if (key !== key.toLowerCase()) return false;
  return key in NSH_KEY_NAMES;
}

/**
 * The Qt portable chord an NSH keystroke names: the exact inverse of
 * `toNshKeystroke` (`src/runtime/actionTypes.ts`), so
 * `toNshKeystroke(normalizeShortcut(nshChordToQtChord(k))) === k` for every
 * keystroke the app binds.
 *
 * `mod` is Qt's `Ctrl` (Command on macOS) and `ctrl` is Qt's `Meta` (the
 * physical Control key), as `toNshKeystroke` reads them.
 *
 * Throws a `TypeError` for a keystroke this grammar cannot express: NSH input
 * is external data, and binding something else would be worse than a failure
 * the caller can report.
 */
export function nshChordToQtChord(keystroke: string): string {
  const text = keystroke.trim();
  if (text === "") throw new TypeError("an empty keystroke is not a shortcut");

  const parts = text.split("+");
  const key = parts.pop() ?? "";
  if (key === "") throw new TypeError(`no key in ${JSON.stringify(keystroke)}`);

  const modifiers = new Set<string>();
  for (const part of parts) {
    const modifier = NSH_MODIFIERS[part];
    if (modifier === undefined) {
      throw new TypeError(`unknown NSH modifier ${part} in ${JSON.stringify(keystroke)}`);
    }
    modifiers.add(modifier);
  }

  // The two shifted punctuation keys are one key in Qt, named by what it
  // types: NSH `shift+plus` is Qt's `+` (Key_Plus) and NSH `shift+8` its `*`
  // (Key_Asterisk) — which is the spelling upstream's defaults use
  // (`"Zoom In": ["+"]`, `"Zoom Reset": ["*"]`). `toNshKeystroke` writes them
  // back as `shift+plus`/`shift+8`.
  let keyName = key;
  let shiftedPunctuation = false;
  if (modifiers.has("Shift") && (key === "plus" || key === "8")) {
    keyName = key === "plus" ? "+" : "*";
    modifiers.delete("Shift");
    shiftedPunctuation = true;
  }

  let qtKey: string;
  const named = shiftedPunctuation ? undefined : NSH_KEY_NAMES[keyName];
  if (named !== undefined) {
    qtKey = named;
  } else if (/^f\d{1,2}$/.test(keyName)) {
    qtKey = keyName.toUpperCase();
  } else if (keyName.length === 1) {
    qtKey = /[a-z]/.test(keyName) ? keyName.toUpperCase() : keyName;
  } else {
    throw new TypeError(`unknown NSH key ${key} in ${JSON.stringify(keystroke)}`);
  }

  const ordered = ["Ctrl", "Alt", "Shift", "Meta"].filter((modifier) =>
    modifiers.has(modifier),
  );
  return [...ordered, qtKey].join("+");
}

/** A local keystroke or Qt shortcut as canonical Qt portable text. */
export function toCanonicalQt(shortcut: string): string | null {
  const text = shortcut.trim();
  if (text === "") return null;
  if (isMouseSequence(text)) return normalizeShortcut(text);

  try {
    const qt = looksLikeNshChord(text) ? nshChordToQtChord(text) : text;
    return normalizeShortcut(qt);
  } catch {
    // A chord Qt refused but NSH can express (an unusual modifier order in a
    // hand-written file): try the other reading before dropping the binding.
    try {
      return normalizeShortcut(nshChordToQtChord(text));
    } catch {
      return null;
    }
  }
}

/**
 * The upstream defaults a `defaultKey` alone cannot carry, restored by Reset
 * and shown by the editor.
 *
 * `ActionDef.defaultKey` is one NSH keystroke (P1.7's shape), while upstream's
 * `default_keymap()` may give an action several: a second alternative chord
 * (`Close` is `Ctrl+W` **and** `Ctrl+F4`), a mouse chord (`Zoom In` also turns
 * `Ctrl+Wheel-Up`), a media key (`Pause [ALL]` is `Media Pause`), or a click
 * (`Play / Pause` clicks the cell). These are exactly those, cited from
 * upstream `params/actions.py` as the oracle recorded them — nothing else, and
 * the snapshot test fails if a local default ever drifts from them.
 */
export const EXTRA_DEFAULT_BINDINGS: Readonly<Record<string, readonly string[]>> = Object.freeze({
  /** `Close` (`params/actions.py`): `["Ctrl+W", "Ctrl+F4"]`. */
  "file.closeVideo": ["Ctrl+F4"],
  /** `Pause [ALL]`: a media key. NSH's keystroke grammar has no media keys, so
   * it is displayed and persisted like upstream's, and never bound (ADR 0019). */
  "playback.pauseAll": ["Media Pause"],
  /** `Single Mode ON / OFF`: a double click on a cell. */
  "playback.toggleSingleMode": ["Double Click"],
  /** `Zoom In` / `Zoom Out`: a wheel turn with Control held. */
  "video.zoomIn": ["Ctrl+Wheel-Up"],
  "video.zoomOut": ["Ctrl+Wheel-Down"],
  /** `Play / Pause` also clicks the cell (its keyboard chord is the documented
   * `#13` deviation, the click is upstream's own default). */
  "playback.playPause": ["Click"],
  /** `Play / Pause [ALL]` (: `Space`) also answers the two media keys, which
   * NSH's keystroke grammar cannot name (ADR 0019): displayed and persisted
   * like upstream's, never bound. */
  "playback.playPauseAll": ["Media Play", "Toggle Media Play/Pause"],
});

/** Whether `defaultKey` is bound by `bindActionKeymap` (P1.7's projection). */
export function isKeymappedAction(action: ActionDef): boolean {
  return action.defaultKey !== undefined && (action.keyOwner ?? "keymap") === "keymap";
}

/**
 * Every local action's default bindings, keyed by `ActionDef.id`: the
 * canonical Qt chords of its NSH `defaultKey` plus `EXTRA_DEFAULT_BINDINGS`,
 * or `[]` for an action with none (it can still be bound from the editor,
 * which is why it is here at all). Includes the extra `Reopen Closed Video`
 * entry.
 *
 * Menu-owned actions are included: their chords are bound by
 * `bindShortcutEntries` (which wins over the menu's own key equivalent, P0.4),
 * so an override really changes what the key does — the menu item keeps
 * *displaying* upstream's default until the menu builder reads overrides
 * (ADR `0019` §follow-up).
 */
export function keymapActionDefaults(): Keymap {
  const map: Keymap = {};
  for (const action of ACTIONS) {
    map[action.id] = [...defaultChordsOf(action), ...(EXTRA_DEFAULT_BINDINGS[action.id] ?? [])];
  }
  map[REOPEN_CLOSED_VIDEO_ID] = [REOPEN_CLOSED_VIDEO_DEFAULT];
  return map;
}

/** An action's default bindings in canonical Qt text. */
function defaultChordsOf(action: ActionDef): string[] {
  if (action.defaultKey === undefined) return [];
  try {
    const qt = nshChordToQtChord(action.defaultKey);
    const normalized = normalizeShortcut(qt);
    return normalized === null ? [] : [normalized];
  } catch {
    return [];
  }
}

/**
 * The defaults every override is compared against: the keymap-eligible local
 * actions (and the extra entry), then upstream's three settable gesture
 * defaults — exactly the shape of upstream's `default_keymap()` for the local
 * subset (a `FIXED` gesture is never set, so it has no default entry).
 */
export function localDefaults(): Keymap {
  const map = keymapActionDefaults();
  const gestures = defaultGestureKeymap();
  for (const [id, keys] of Object.entries(gestures)) map[id] = [...keys];
  return map;
}

/** The rules over the local action registry. */
export function createLocalKeymapRules(): KeymapRules {
  return createKeymapRules({
    sharesKeys: () => false,
    defaultKeymap: localDefaults,
    hasAction: (actionId) => actionById(actionId) !== undefined || actionId === REOPEN_CLOSED_VIDEO_ID,
  });
}

/**
 * A canonical Qt chord's display label, using the app's keystroke labeler
 * (`keymap.label` through `keystrokeLabel`).
 *
 * The conversion matters: `keymap.label` reads **NSH** keystrokes, where `ctrl`
 * is the physical Control key, so handing it Qt's `"Ctrl+O"` would print `⌃O`
 * instead of `⌘O`. Mouse sequences and hold keys have no label of their own and
 * show as themselves.
 */
export function qtChordLabel(chord: string, labelKeystroke: (keystroke: string) => string): string {
  if (isMouseSequence(chord) || chord.startsWith("Hold ")) return chord;
  try {
    return labelKeystroke(toNshKeystroke(chord));
  } catch {
    return chord;
  }
}

/**
 * The keyboard half of the effective map, as `keymap.bind` keystrokes.
 *
 * This is the projection that keeps mouse sequences out of `keymap.bind`:
 * `bindActionKeymap` passes whatever it is given straight to NSH, and a
 * `"Middle-Drag"` or `"Hold Shift"` string there is a rejected binding and a
 * `console.error`. Only keyboard chords are converted, so a gesture override
 * can never reach the keyboard.
 */
export function toNshKeymapOverrides(effective: Keymap): Record<string, string[]> {
  const overrides: Record<string, string[]> = {};

  for (const action of keymappedActions()) {
    const chords = effective[action.id] ?? [];
    const keystrokes: string[] = [];
    for (const chord of chords) {
      if (!isNshKeystroke(chord)) continue;
      try {
        keystrokes.push(toNshKeystroke(chord));
      } catch (error) {
        console.error(`keymap: ${action.id} (${chord}) has no NSH keystroke:`, error);
      }
    }
    overrides[action.id] = keystrokes;
  }

  return overrides;
}

/** One local shortcut entry the live binding owns outside the manifest: an
 * action with no default key, or a shortcut this feature adds. */
export interface ShortcutRunEntry {
  /** The catalog/action id the keystrokes belong to. */
  id: string;
  /** Its `keymap.bind` keystrokes (keyboard chords only). */
  keystrokes: string[];
  /** Fire again on the auto-repeats of a held key. */
  repeat?: boolean;
  /** What pressing it runs. */
  run: () => void;
}

/**
 * The run entries the live binding owns: every keymap-eligible action that
 * `bindActionKeymap` does **not** bind (it only walks actions with a
 * `defaultKey`), plus the extras this feature registers.
 *
 * `bindActionKeymap` keeps owning the actions with defaults — it applies the
 * `repeat` flag, `when: "notEditing"` and the single-owner unbinding, so this
 * module does not duplicate that. Everything here is bound by
 * `bindShortcutEntries` and released by the same disposer.
 */
export function buildShortcutRunEntries(options: {
  effective: Keymap;
  /** The default map, so a menu-owned action's untouched default is left to
   * the menu (ADR `0011`: macOS's own key equivalent, and NSH refuses to bind
   * e.g. `mod+q`). */
  defaults?: Keymap;
  /** The dispatch context the manifest actions run against. */
  dispatchContext: () => ActionContext;
  /** Run the extra `Reopen Closed Video` (the shell's closed-video store). */
  reopenClosedVideo?: () => void;
  /** Any further extra entries (kept for the shell's own wiring). */
  extraEntries?: ShortcutRunEntry[];
}): ShortcutRunEntry[] {
  const entries: ShortcutRunEntry[] = [];

  const defaults = options.defaults ?? keymapActionDefaults();

  for (const action of ACTIONS) {
    // `bindActionKeymap` owns the keymap-owned actions that have a default key.
    if (isKeymappedAction(action)) continue;

    const chords = options.effective[action.id] ?? [];
    // A menu-owned action's untouched default stays the menu's own key
    // equivalent (the keymap binds only what the user changed).
    const menuOwned = (action.keyOwner ?? "keymap") === "menu";
    const untouched =
      (defaults[action.id] ?? []).length === chords.length &&
      chords.every((chord, index) => chord === (defaults[action.id] ?? [])[index]);
    if (menuOwned && untouched) continue;

    const keystrokes = keyboardKeystrokesOf(chords);
    if (keystrokes.length === 0) continue;
    entries.push({
      id: action.id,
      keystrokes,
      repeat: action.repeat === true,
      run: () => dispatchAction(action.id, options.dispatchContext()),
    });
  }

  const extraKeystrokes = keyboardKeystrokesOf(options.effective[REOPEN_CLOSED_VIDEO_ID] ?? []);
  if (extraKeystrokes.length > 0) {
    entries.push({
      id: REOPEN_CLOSED_VIDEO_ID,
      keystrokes: extraKeystrokes,
      run: () => options.reopenClosedVideo?.(),
    });
  }

  entries.push(...(options.extraEntries ?? []));
  return entries;
}

/** Whether NSH's keystroke grammar can express this chord at all. A Qt named
 * key with a space in it (`Media Play`, `Toggle Media Play/Pause`) has no NSH
 * spelling, and `toNshKeystroke` would lowercase it into a nonsense keystroke
 * instead of refusing, so those are filtered here. */
export function isNshKeystroke(chord: string): boolean {
  if (isMouseSequence(chord) || chord.startsWith("Hold ")) return false;
  return !chord.includes(" ");
}

/** A `keymap.bind`-ready list from canonical Qt chords (keyboard only). */
export function keyboardKeystrokesOf(chords: readonly string[]): string[] {
  const keystrokes: string[] = [];
  for (const chord of normalizeShortcuts(chords)) {
    if (!isNshKeystroke(chord)) continue;
    try {
      keystrokes.push(toNshKeystroke(chord));
    } catch {
      // A chord this app cannot express is skipped rather than bound wrongly.
    }
  }
  return keystrokes;
}

/**
 * The result of canonicalizing external keymap JSON.
 *
 * `overrides` is the *declared* map (what the file said), keyed by canonical
 * `ActionDef.id` / `gesture:*` / extra id; the store merges it over the local
 * defaults and keeps the sparse difference, which is what upstream's
 * `KeymapOverrides` holds.
 */
export interface CanonicalKeymapInput {
  ok: boolean;
  /** The declared overrides, canonicalized. */
  overrides: SparseOverrides;
  /** Keys the input held that no local action, gesture or extra has. */
  unknownKeys: string[];
  /** Values that were not string arrays and were dropped, with the reason. */
  dropped: string[];
  /** Why the whole input was refused (`ok: false`). */
  error?: string;
}

/** Whether `value` is a plain object (`[object Object]`). */
function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Accepts a persisted `player/keymap` map, a bare upstream `KeymapOverrides`
 * object, or a P2.9 (#24) NSH-notation map, and answers canonical Qt
 * overrides keyed by `ActionDef.id`.
 *
 * Upstream action names (`"Play / Pause"`) map through `ActionDef.upstreamKey`
 * to the local id; `gesture:*` ids stay as they are; anything else is
 * reported as unknown and dropped (upstream's `merge_keymap` skips an id that
 * is neither a default nor an action).
 *
 * A single string value is accepted as a one-chord list: a hand-written or
 * migrated file that lost its array is still readable, and the tolerance is
 * documented rather than silent. Any other value is dropped with a reason.
 */
export function canonicalizeKeymapInput(raw: unknown): CanonicalKeymapInput {
  if (!isPlainObject(raw)) {
    return {
      ok: false,
      overrides: {},
      unknownKeys: [],
      dropped: [],
      error: "a keymap must be a JSON object of action id → shortcuts",
    };
  }

  const overrides: SparseOverrides = {};
  const unknownKeys: string[] = [];
  const dropped: string[] = [];

  for (const [key, value] of Object.entries(raw)) {
    const id = canonicalEntryId(key);
    if (id === null) {
      unknownKeys.push(key);
      continue;
    }

    let rawShortcuts: unknown[];
    if (typeof value === "string") rawShortcuts = [value];
    else if (Array.isArray(value)) rawShortcuts = value;
    else {
      dropped.push(`${key}: expected an array of shortcuts`);
      continue;
    }

    const canonical: string[] = [...(overrides[id] ?? [])];
    for (const item of rawShortcuts) {
      if (typeof item !== "string") {
        dropped.push(`${key}: expected strings, found ${typeof item}`);
        continue;
      }
      const shortcut = toCanonicalQt(item);
      if (shortcut === null) {
        dropped.push(`${key}: ${JSON.stringify(item)} is not a shortcut`);
        continue;
      }
      canonical.push(shortcut);
    }
    overrides[id] = normalizeShortcuts(canonical);
  }

  return { ok: true, overrides, unknownKeys, dropped };
}

/** The canonical id a stored key names, `null` when nothing local has it. */
export function canonicalEntryId(key: string): string | null {
  if (key in GESTURES) return key;

  const direct = actionById(key);
  if (direct !== undefined) return direct.id;

  for (const action of ACTIONS) {
    if (action.upstreamKey === key) return action.id;
  }

  if (key === REOPEN_CLOSED_VIDEO_ID) return key;
  return null;
}

/** One row's worth of catalog: static shape, not the live bindings. */
export interface ShortcutCatalogEntry {
  /** `ActionDef.id`, a `gesture:*` id, or the extra entry's id. */
  id: string;
  /** The English source title (translated at render time). */
  title: string;
  /** Its menu category (`ActionCategory`, or `"gestures"`). */
  category: string;
  /** What kind of thing it is. */
  kind: "action" | "gesture" | "extra";
  /** The upstream action name, when it has one (search matches it too). */
  upstreamKey?: string;
  /** Its default bindings, canonical Qt. */
  defaultBindings: string[];
  /** Whether the editor may change it. */
  editable: boolean;
  /** Why not, when it may not. */
  readOnlyReason?: string;
  /** The macOS menu's own shortcut for a menu-owned action, canonical Qt. */
  menuShortcut?: string;
  /** Whether the macOS menu bar also owns this shortcut (ADR `0011`): the
   * keymap wins over it, but the menu item keeps showing it. */
  menuOwned: boolean;
  /** How many shortcuts it may hold (`1` for the drop-switch hold key). */
  maxBindings: number;
}

/** The category labels the editor's filter offers, in menu order. */
export const SHORTCUT_CATEGORIES: readonly { value: string; title: string }[] = [
  { value: "file", title: "File" },
  { value: "playback", title: "Playback" },
  { value: "video", title: "Video" },
  { value: "audio", title: "Audio" },
  { value: "subtitles", title: "Subtitles" },
  { value: "playlist", title: "Playlist" },
  { value: "window", title: "Window" },
  { value: "view", title: "View" },
  { value: "help", title: "Help" },
  { value: "gestures", title: "Gestures" },
];

/** The English category label a filter value stands for. */
export function categoryTitle(value: string): string {
  return SHORTCUT_CATEGORIES.find((entry) => entry.value === value)?.title ?? value;
}

/**
 * The whole catalog the editor lists: every keymap-eligible local action
 * (all 102 actions; the menu-owned ones carry `menuOwned` so the editor can
 * say the macOS menu bar also knows the shortcut, ADR `0011`/`0019`), the extra
 * `Reopen Closed Video`, and the four gestures (the fixed one read-only).
 */
export function shortcutCatalog(): ShortcutCatalogEntry[] {
  const entries: ShortcutCatalogEntry[] = [];

  for (const action of ACTIONS) {
    const keymapOwned = (action.keyOwner ?? "keymap") === "keymap";
    const entry: ShortcutCatalogEntry = {
      id: action.id,
      title: action.title,
      category: action.category,
      kind: "action",
      upstreamKey: action.upstreamKey,
      defaultBindings: [
        ...defaultChordsOf(action),
        ...(EXTRA_DEFAULT_BINDINGS[action.id] ?? []),
      ],
      editable: true,
      menuOwned: !keymapOwned,
      maxBindings: Number.POSITIVE_INFINITY,
    };
    if (!keymapOwned && action.defaultKey !== undefined) {
      // The menu's own key equivalent, shown beside the row so the user sees
      // both what the keymap binds and what the menu still displays.
      entry.menuShortcut = defaultChordsOf(action)[0];
    }
    entries.push(entry);
  }

  entries.push({
    id: REOPEN_CLOSED_VIDEO_ID,
    title: "Reopen Closed Video",
    category: "playback",
    kind: "extra",
    upstreamKey: "Reopen Closed Video",
    defaultBindings: [REOPEN_CLOSED_VIDEO_DEFAULT],
    editable: true,
    menuOwned: false,
    maxBindings: Number.POSITIVE_INFINITY,
  });

  for (const id of Object.keys(GESTURES) as GestureId[]) {
    const gesture = GESTURES[id];
    const entry: ShortcutCatalogEntry = {
      id,
      title: gesture.title,
      category: "gestures",
      kind: "gesture",
      defaultBindings: [...gesture.keys],
      editable: gesture.kind !== "FIXED",
      menuOwned: false,
      maxBindings: gesture.kind === "HOLD" ? 1 : Number.POSITIVE_INFINITY,
    };
    if (gesture.kind === "FIXED") {
      entry.readOnlyReason = "Moving a video is always a plain drag.";
    }
    entries.push(entry);
  }

  return entries;
}

/**
 * The shortcuts a gesture can be set to, as the editor's picker offers them:
 *
 * - a `HOLD` gesture: the three hold keys, exactly `fitShortcuts`' input space;
 * - a `DRAG` gesture: every drag `dragProblem` allows — the three modifiers
 *   over every drag button but the right one (which opens the menu on the
 *   press) and never `Meta` (the desktop's key), derived from upstream's own
 *   `drag_map` so no list is transcribed by hand;
 * - a `FIXED` gesture: only its own keys (it is never set).
 */
export function gestureChoices(gestureId: string): string[] {
  const gesture = GESTURES[gestureId as GestureId];
  if (gesture === undefined) return [];
  if (gesture.kind === "FIXED") return [...gesture.keys];
  if (gesture.kind === "HOLD") return [...HOLD_KEYS];

  const modifierSets = [
    "",
    "Shift+",
    "Ctrl+",
    "Alt+",
    "Ctrl+Shift+",
    "Alt+Shift+",
    "Ctrl+Alt+",
    "Ctrl+Alt+Shift+",
  ];
  const buttons = Object.values(DRAG_MAP).filter((name) => !name.startsWith("Right-"));
  const choices: string[] = [];
  for (const button of buttons) {
    for (const modifiers of modifierSets) {
      const sequence = `${modifiers}${button}`;
      if (dragProblem(sequence) === null) choices.push(sequence);
    }
  }
  return choices;
}

/** The catalog entry with `id`, when there is one. */
export function shortcutEntryById(id: string): ShortcutCatalogEntry | undefined {
  return shortcutCatalog().find((entry) => entry.id === id);
}

/** Whether `fitShortcuts` would keep every one of `chords` for `id`. */
export function shortcutsFit(id: string, chords: readonly string[]): boolean {
  const fitted = fitShortcuts(id, chords);
  const normalized = normalizeShortcuts(chords);
  return fitted.length === normalized.length && fitted.every((chord, index) => chord === normalized[index]);
}

