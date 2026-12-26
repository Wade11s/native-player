// The recorder's state machine and the key-event translation (P3.3, issue
// #27).
//
// Pure: plain `KeyEvent`-shaped objects in, canonical Qt chords out. The
// dialog's focused view hands the real event here; a headless test hands the
// same shape (NSH's headless engine does not synthesize hardware keys into a
// view — see `docs/spike/p3.3-shortcuts-verification.md`).

import { expect, test } from "nsh/test";

import {
  ESCAPE_CHORD,
  keyEventToQtChord,
  ShortcutRecorder,
  type RecorderKeyEvent,
} from "./shortcutRecorder";
import { normalizeShortcut } from "./keymapRules";
import { toNshKeystroke } from "../../runtime/actionTypes";

/** A key event with no modifiers. */
function keyEvent(key: string, code: string, modifiers: Partial<RecorderKeyEvent["modifiers"]> = {}): RecorderKeyEvent {
  return {
    key,
    code,
    modifiers: {
      control: false,
      alt: false,
      shift: false,
      platform: false,
      altGraph: false,
      ...modifiers,
    },
  };
}

test("a physical key becomes the Qt chord NSH can bind", () => {
  expect(keyEventToQtChord(keyEvent("p", "KeyP"))).toBe("P");
  expect(keyEventToQtChord(keyEvent("p", "KeyP", { platform: true }))).toBe("Ctrl+P");
  expect(keyEventToQtChord(keyEvent(" ", "Space"))).toBe("Space");
  expect(keyEventToQtChord(keyEvent(" ", "Space", { shift: true }))).toBe("Shift+Space");
  expect(keyEventToQtChord(keyEvent("Escape", "Escape"))).toBe(ESCAPE_CHORD);
  expect(keyEventToQtChord(keyEvent("p", "KeyP", { control: true }))).toBe("Meta+P");
  expect(keyEventToQtChord(keyEvent("ArrowRight", "ArrowRight", { alt: true }))).toBe("Alt+Right");
  expect(keyEventToQtChord(keyEvent("F5", "F5"))).toBe("F5");
  expect(keyEventToQtChord(keyEvent("Enter", "Enter"))).toBe("Enter");
  expect(keyEventToQtChord(keyEvent("Tab", "Tab", { platform: true, shift: true }))).toBe(
    "Ctrl+Shift+Tab",
  );
  // Every modifier at once, in Qt's own order.
  expect(
    keyEventToQtChord(
      keyEvent("k", "KeyK", { platform: true, alt: true, shift: true, control: true }),
    ),
  ).toBe("Ctrl+Alt+Shift+Meta+K");
});

test("the physical key is used, so a shifted digit stays a digit", () => {
  // `event.key` on Shift+1 is "!", which NSH cannot name; `code` is Digit1.
  expect(keyEventToQtChord(keyEvent("!", "Digit1", { shift: true }))).toBe("Shift+1");
  expect(keyEventToQtChord(keyEvent("@", "Digit2", { shift: true }))).toBe("Shift+2");
  // Qt's two shifted-punctuation names, so the recorded chord is the default's.
  expect(keyEventToQtChord(keyEvent("+", "Equal", { shift: true }))).toBe("+");
  expect(keyEventToQtChord(keyEvent("*", "Digit8", { shift: true }))).toBe("*");
  expect(keyEventToQtChord(keyEvent("=", "Equal"))).toBe("=");
  expect(keyEventToQtChord(keyEvent(",", "Comma", { platform: true }))).toBe("Ctrl+,");
});

test("a modifier on its own, or an unnamed key, is not a chord yet", () => {
  expect(keyEventToQtChord(keyEvent("Shift", "ShiftLeft", { shift: true }))).toBe(null);
  expect(keyEventToQtChord(keyEvent("Control", "ControlLeft", { control: true }))).toBe(null);
  expect(keyEventToQtChord(keyEvent("Alt", "AltRight", { alt: true }))).toBe(null);
  expect(keyEventToQtChord(keyEvent("Meta", "MetaLeft", { platform: true }))).toBe(null);
  expect(keyEventToQtChord(keyEvent("CapsLock", "CapsLock"))).toBe(null);
  expect(keyEventToQtChord(keyEvent("Unidentified", ""))).toBe(null);
  // A source with no `code` falls back to the logical key.
  expect(keyEventToQtChord(keyEvent("p", ""))).toBe("P");
  expect(keyEventToQtChord(keyEvent("Enter", ""))).toBe("Enter");
  expect(keyEventToQtChord(keyEvent("", ""))).toBe(null);
});

test("every recorded chord is one the keymap accepts", () => {
  // A recorded chord must survive the canonical normalizer and reach NSH.
  const events = [
    keyEvent("p", "KeyP"),
    keyEvent(" ", "Space", { shift: true }),
    keyEvent("Escape", "Escape"),
    keyEvent("ArrowLeft", "ArrowLeft", { platform: true }),
    keyEvent("+", "Equal", { shift: true }),
    keyEvent("*", "Digit8", { shift: true }),
    keyEvent("s", "KeyS", { platform: true, shift: true }),
    keyEvent(",", "Comma", { platform: true }),
  ];
  for (const event of events) {
    const chord = keyEventToQtChord(event);
    expect(chord).not.toBe(null);
    expect(normalizeShortcut(chord)).toBe(chord);
    expect(toNshKeystroke(chord as string)).not.toBe("");
  }
});

test("Escape cancels once and binds on the second press", () => {
  const recorder = new ShortcutRecorder({ existing: ["Space"] });
  expect(recorder.state().phase).toBe("waiting");

  recorder.handle(keyEvent("Escape", "Escape"));
  expect(recorder.state().phase).toBe("escape-armed");
  expect(recorder.state().candidate).toBe(null);
  expect(recorder.state().hint).toContain("Escape again");

  recorder.handle(keyEvent("Escape", "Escape"));
  expect(recorder.state().candidate).toBe(ESCAPE_CHORD);
  expect(recorder.save("replace")).toEqual({ ok: true, chords: [ESCAPE_CHORD] });
});

test("Escape after a candidate clears it and arms the escape binding", () => {
  const recorder = new ShortcutRecorder();
  recorder.handle(keyEvent("p", "KeyP", { platform: true }));
  expect(recorder.state().candidate).toBe("Ctrl+P");

  recorder.handle(keyEvent("Escape", "Escape"));
  expect(recorder.state().candidate).toBe(null);
  expect(recorder.state().phase).toBe("escape-armed");

  // And a second press binds Escape, as from the empty state.
  recorder.handle(keyEvent("Escape", "Escape"));
  expect(recorder.state().candidate).toBe(ESCAPE_CHORD);
});

test("Bind Escape does in one press what two Escapes do", () => {
  const recorder = new ShortcutRecorder();
  recorder.bindEscape();
  expect(recorder.state().candidate).toBe(ESCAPE_CHORD);
  // A later key replaces it.
  recorder.handle(keyEvent("k", "KeyK"));
  expect(recorder.state().candidate).toBe("K");
});

test("Save writes the candidate alone or appended, and refuses what cannot be", () => {
  const recorder = new ShortcutRecorder({ existing: ["Space", "Click"], maxBindings: 2 });
  // Nothing recorded yet: nothing to save.
  expect(recorder.save("add")).toEqual({ ok: false, reason: "no-candidate" });

  recorder.handle(keyEvent("p", "KeyP", { platform: true }));
  expect(recorder.save("replace")).toEqual({ ok: true, chords: ["Ctrl+P"] });
  // Two bindings are the most this target takes.
  expect(recorder.save("add")).toEqual({ ok: false, reason: "too-many" });

  // Re-recording an existing chord does not add a duplicate.
  recorder.handle(keyEvent(" ", "Space"));
  expect(recorder.save("add")).toEqual({ ok: true, chords: ["Space", "Click"] });
});

test("a hold gesture takes exactly one key", () => {
  const recorder = new ShortcutRecorder({ existing: ["Hold Shift"], maxBindings: 1 });
  recorder.handle(keyEvent("Alt", "AltLeft", { alt: true }));
  recorder.handle(keyEvent("Alt", "AltLeft", { alt: true }));
  // `Alt` alone names no chord: still waiting.
  expect(recorder.state().candidate).toBe(null);
  recorder.handle(keyEvent("x", "KeyX"));
  expect(recorder.save("add")).toEqual({ ok: false, reason: "too-many" });
  expect(recorder.save("replace")).toEqual({ ok: true, chords: ["X"] });
});

test("clear forgets the candidate but keeps the action's chords", () => {
  const recorder = new ShortcutRecorder({ existing: ["Space"] });
  recorder.handle(keyEvent("k", "KeyK"));
  recorder.clear();
  expect(recorder.state()).toEqual({
    phase: "waiting",
    candidate: null,
    hint: "Press a key combination.",
  });
  expect(recorder.chords()).toEqual(["Space"]);
});
