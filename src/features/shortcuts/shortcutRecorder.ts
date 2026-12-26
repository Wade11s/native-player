// Turning a hardware key event into a shortcut, and the recorder's state
// machine (P3.3, issue #27).
//
// Pure: no `nsh` import, so the whole recording flow is unit-tested with plain
// event objects. `<KeyRecorderDialog>` is the one place that receives a real
// `KeyEvent` (`captureKeys="all"` on a focused view) and hands it here; a
// headless `nsh test` never synthesizes hardware keys into a view (spike
// `docs/spike/p3.3-shortcuts-verification.md` records the probe), so the tests
// drive `handle` directly with the same payload shape.
//
// # `KeyEvent` (`.nsh/types/nsh/types.d.ts`, `nsh_core::KeyEvent`)
//
// - `key`: the source's logical key (`"Enter"`, `"ArrowLeft"`, `" "`, or the
//   character in the layout's case);
// - `code`: the **physical** key (`"KeyA"`, `"Digit9"`, `"Equal"`, `""` when the
//   source has none);
// - `modifiers`: `{ control, alt, shift, platform, altGraph }` — `platform` is
//   Command on macOS (NSH's `mod`), `control` is the physical Control key (NSH's
//   `ctrl`).
//
// The chord is built from `code` when there is one, because NSH's keystroke
// grammar names "the character a key types on the US layout without Shift":
// `event.key` on Shift+1 is `"!"`, which NSH cannot name, while `code`
// `Digit1` gives `1` and the Shift modifier is kept as a modifier.
//
// Qt's own two shifted-punctuation names are respected: Shift with `Equal` is
// Qt's `+` (Key_Plus) and Shift with `Digit8` is its `*` (Key_Asterisk) — the
// spellings upstream's defaults use for Zoom In and Zoom Reset — so recording
// those keys produces exactly the default chord instead of an equivalent but
// different string.

/** The payload of `onKeyDown` as far as recording needs it. */
export interface RecorderKeyEvent {
  /** `KeyEvent.key`. */
  key: string;
  /** `KeyEvent.code` (`"KeyA"`, `"Equal"`, `""`). */
  code: string;
  /** `KeyEvent.modifiers`. */
  modifiers: {
    control: boolean;
    alt: boolean;
    shift: boolean;
    platform: boolean;
    altGraph: boolean;
  };
}

/** Keys that are only modifiers: a press of one is still "waiting". */
const MODIFIER_KEYS: ReadonlySet<string> = new Set([
  "Shift",
  "Control",
  "Alt",
  "Meta",
  "AltGraph",
  "CapsLock",
  "Fn",
  "OS",
  "Super",
  "Hyper",
  "Unidentified",
]);

/** The physical key codes and the Qt portable key each names. */
const CODE_KEYS: Readonly<Record<string, string>> = {
  Space: "Space",
  Enter: "Enter",
  NumpadEnter: "Enter",
  Tab: "Tab",
  Escape: "Esc",
  Backspace: "Backspace",
  Delete: "Del",
  Insert: "Ins",
  Home: "Home",
  End: "End",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  ArrowUp: "Up",
  ArrowDown: "Down",
  PageUp: "PgUp",
  PageDown: "PgDown",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Backslash: "\\",
  Backquote: "`",
};

/** The Qt portable key a logical `key` names, for events with no `code`. */
const LOGICAL_KEYS: Readonly<Record<string, string>> = {
  " ": "Space",
  Spacebar: "Space",
  Enter: "Enter",
  Tab: "Tab",
  Escape: "Esc",
  Esc: "Esc",
  Backspace: "Backspace",
  Delete: "Del",
  Insert: "Ins",
  Home: "Home",
  End: "End",
  ArrowLeft: "Left",
  ArrowRight: "Right",
  ArrowUp: "Up",
  ArrowDown: "Down",
  PageUp: "PgUp",
  PageDown: "PgDown",
  "-": "-",
  "=": "=",
  "[": "[",
  "]": "]",
  ";": ";",
  "'": "'",
  ",": ",",
  ".": ".",
  "/": "/",
  "\\": "\\",
  "`": "`",
};

/** The Qt operand order of a recorded chord (`Ctrl`, `Alt`, `Shift`, `Meta`). */
const MODIFIER_ORDER: readonly string[] = ["Ctrl", "Alt", "Shift", "Meta"];

/** The key a physical code names, or `null` when it names none. */
function keyOfCode(code: string): string | null {
  const named = CODE_KEYS[code];
  if (named !== undefined) return named;

  const letter = /^Key([A-Z])$/.exec(code);
  if (letter !== null) return letter[1];

  const digit = /^Digit([0-9])$/.exec(code);
  if (digit !== null) return digit[1] as string;

  const functionKey = /^F([0-9]{1,2})$/.exec(code);
  if (functionKey !== null) {
    const index = Number(functionKey[1]);
    return index >= 1 && index <= 35 ? `F${index}` : null;
  }

  return null;
}

/** The key a logical `KeyEvent.key` names, or `null` when it names none. */
function keyOfLogical(key: string): string | null {
  const named = LOGICAL_KEYS[key];
  if (named !== undefined) return named;
  if (key.length === 1) {
    if (/^[a-z]$/i.test(key)) return key.toUpperCase();
    if (/^[0-9]$/.test(key)) return key;
    // A punctuation character a key types *with* Shift is not a key NSH names;
    // only the unshifted ones above reach here.
    return null;
  }
  if (/^f[0-9]{1,2}$/i.test(key)) return `F${Number(key.slice(1))}`;
  return null;
}

/**
 * The Qt portable chord a key event is, or `null` while only modifiers are
 * held (or the key has no name).
 *
 * `platform` is Qt's `Ctrl` (Command on macOS) and physical `control` is Qt's
 * `Meta`, exactly the inverse of `toNshKeystroke`.
 */
export function keyEventToQtChord(event: RecorderKeyEvent): string | null {
  // A modifier's own key (by code, or by its logical name when the source has
  // no code) is not a chord: the dialog keeps waiting for the last key.
  if (event.code === "" && MODIFIER_KEYS.has(event.key)) return null;

  const shift = event.modifiers.shift;
  let key = event.code === "" ? keyOfLogical(event.key) : keyOfCode(event.code);
  if (key === null) return null;

  const held = new Set<string>();
  if (event.modifiers.platform) held.add("Ctrl");
  if (event.modifiers.alt) held.add("Alt");
  if (shift) held.add("Shift");
  if (event.modifiers.control) held.add("Meta");

  // Qt's two shifted-punctuation names, so Shift+= records `+` and Shift+8
  // records `*` — what upstream's defaults hold for Zoom In / Zoom Reset.
  if (shift && key === "=") {
    key = "+";
    held.delete("Shift");
  } else if (shift && key === "8") {
    key = "*";
    held.delete("Shift");
  }

  return [...MODIFIER_ORDER.filter((modifier) => held.has(modifier)), key].join("+");
}

/** The chord a bare Escape is. */
export const ESCAPE_CHORD = "Esc";

/** Where the recorder is. */
export type RecorderPhase =
  | "waiting"
  /** A valid chord is showing; Save binds it. */
  | "candidate"
  /** Escape was pressed with nothing showing: press it again to bind Escape. */
  | "escape-armed"
  /** The press named nothing this app can record (a bare modifier's release). */
  | "incomplete";

/** What the dialog shows. */
export interface RecorderState {
  phase: RecorderPhase;
  /** The candidate chord, canonical Qt. */
  candidate: string | null;
  /** The sentence under the preview. */
  hint: string;
}

/** How the recorder saves. */
export type RecorderMode = "replace" | "add";

/** What saving would write. */
export interface RecorderSave {
  ok: boolean;
  /** Why not (`no-candidate`, `too-many`). */
  reason?: "no-candidate" | "too-many";
  chords?: string[];
}

/**
 * The recorder's state machine.
 *
 * Escape UX (deterministic, and the only rule the app documents):
 *
 * - A bare Escape with nothing showing **arms** the escape binding: the dialog
 *   says "Press Escape again to bind Escape"; pressing Escape once more binds
 *   `Esc`. Clicking **Bind Escape** does the same in one step.
 * - A bare Escape with a candidate showing **clears** it and arms the escape
 *   binding, so a chord typed by mistake never needs Cancel to get rid of it.
 * - Cancel (or the dialog's close) closes without writing anything.
 */
export class ShortcutRecorder {
  private readonly existing: readonly string[];
  private readonly maxBindings: number;
  private current: RecorderState = {
    phase: "waiting",
    candidate: null,
    hint: "Press a key combination.",
  };

  constructor(options: { existing?: readonly string[]; maxBindings?: number } = {}) {
    this.existing = options.existing ?? [];
    this.maxBindings = options.maxBindings ?? Number.POSITIVE_INFINITY;
  }

  /** What the dialog shows now. */
  state(): RecorderState {
    return this.current;
  }

  /** The action's current chords (what "add" appends to). */
  chords(): string[] {
    return [...this.existing];
  }

  /** One key press. */
  handle(event: RecorderKeyEvent): void {
    const chord = keyEventToQtChord(event);

    if (chord === null) {
      // A modifier on its own changes nothing: the user is still composing.
      this.current = {
        phase: "incomplete",
        candidate: this.current.candidate,
        hint: "Keep the keys held and press the last one.",
      };
      return;
    }

    if (chord === ESCAPE_CHORD) {
      if (this.current.phase === "escape-armed") {
        this.bindEscape();
        return;
      }
      this.current = {
        phase: "escape-armed",
        candidate: null,
        hint: "Press Escape again to bind Escape.",
      };
      return;
    }

    this.current = { phase: "candidate", candidate: chord, hint: "Press Save to bind it." };
  }

  /** The **Bind Escape** button (and the second Escape press). */
  bindEscape(): void {
    this.current = {
      phase: "candidate",
      candidate: ESCAPE_CHORD,
      hint: "Press Save to bind it.",
    };
  }

  /** Forgets the candidate (not the dialog). */
  clear(): void {
    this.current = { phase: "waiting", candidate: null, hint: "Press a key combination." };
  }

  /**
   * The chords Save writes: the candidate alone when changing, or the action's
   * current list followed by it when adding. A hold gesture takes one key, so
   * adding a second is refused instead of silently slicing it away.
   */
  save(mode: RecorderMode): RecorderSave {
    const candidate = this.current.candidate;
    if (candidate === null) return { ok: false, reason: "no-candidate" };

    if (mode === "replace") return { ok: true, chords: [candidate] };

    // Re-recording a chord already there keeps its place (no duplicate).
    const chords = this.existing.includes(candidate)
      ? [...this.existing]
      : [...this.existing, candidate];
    if (chords.length > this.maxBindings) return { ok: false, reason: "too-many" };
    return { ok: true, chords };
  }
}
