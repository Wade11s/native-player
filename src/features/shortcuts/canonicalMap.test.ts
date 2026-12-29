// The canonical map: local defaults, the NSH↔Qt bridge and the input
// canonicalizer (P3.3, issue #27).
//
// The upstream snapshot comparison here is the issue's own acceptance
// criterion ("Reset All to Defaults … verified by snapshot diff test comparing
// defaults table against AST-extracted upstream defaults for local subset"):
// every keymap-owned action whose upstream name is in the oracle's
// `default_keymap_upstream_full`, and which `#13`'s `KEYMAP_DEVIATIONS` does
// **not** list, must hold upstream's exact shortcuts — and the deviations the
// registry documents must still differ.

import { expect, test } from "nsh/test";
import { setLocale } from "nsh/i18n";

import { ACTIONS, KEYMAP_DEVIATIONS, keymappedActions } from "../../runtime/actions";
import { toNshKeystroke } from "../../runtime/actionTypes";
import {
  canonicalizeKeymapInput,
  categoryTitle,
  EXTRA_DEFAULT_BINDINGS,
  isKeymappedAction,
  isNshKeystroke,
  keymapActionDefaults,
  KEYMAP_FILE_FORMAT,
  KEYMAP_FILE_VERSION,
  KEYMAP_SETTING_KEY,
  localDefaults,
  looksLikeNshChord,
  nshChordToQtChord,
  REOPEN_CLOSED_VIDEO_DEFAULT,
  REOPEN_CLOSED_VIDEO_ID,
  shortcutCatalog,
  shortcutsFit,
  toCanonicalQt,
  toNshKeymapOverrides,
} from "./canonicalMap";
import { KEYMAP_GESTURES_ORACLE } from "./fixtures/keymapOracleData";
import { defaultGestureKeymap, GESTURES, normalizeShortcut } from "./keymapRules";

const oracle = KEYMAP_GESTURES_ORACLE;
const upstreamDefaults = oracle.constants.default_keymap_upstream_full;

test("the local keymap defaults describe all 103 actions", () => {
  // The registry's size is a fact of `main` (`#13`, one action added by #87);
  // the editor lists every action, so nothing local can silently go missing
  // from the catalog.
  expect(ACTIONS.length).toBe(103);
  expect(keymappedActions().length).toBe(20);
  expect(keymappedActions().every(isKeymappedAction)).toBe(true);
  expect(ACTIONS.filter(isKeymappedAction).length).toBe(20);

  const catalog = shortcutCatalog();
  expect(catalog.length).toBe(103 + 1 + 4);
  expect(catalog.filter((entry) => entry.kind === "action").length).toBe(103);
  expect(catalog.filter((entry) => entry.kind === "extra").length).toBe(1);
  expect(catalog.filter((entry) => entry.kind === "gesture").length).toBe(4);
  // Everything is editable but the fixed gesture: a menu-owned action's keys
  // are bound by the keymap too, and the keymap wins over the menu (P0.4).
  expect(catalog.filter((entry) => entry.editable).length).toBe(103 + 1 + 3);
  expect(catalog.filter((entry) => entry.menuOwned).length).toBe(10);
  // Nine of them carry a menu shortcut (About deliberately has none).
  expect(catalog.filter((entry) => entry.menuShortcut !== undefined).length).toBe(9);

  const defaults = localDefaults();
  expect(Object.keys(defaults).length).toBe(103 + 1 + 3);
  expect(defaults[REOPEN_CLOSED_VIDEO_ID]).toEqual([REOPEN_CLOSED_VIDEO_DEFAULT]);
  // The upstream defaults a single `defaultKey` cannot carry, cited one by one.
  expect(Object.keys(EXTRA_DEFAULT_BINDINGS).length).toBe(7);
});

test("every local default keystroke round-trips NSH → Qt → NSH exactly", () => {
  let checked = 0;
  for (const action of ACTIONS) {
    if (action.defaultKey === undefined) continue;
    const keystroke = action.defaultKey;
    const qt = nshChordToQtChord(keystroke);
    const canonical = normalizeShortcut(qt);
    expect(canonical).not.toBe(null);
    expect(toNshKeystroke(canonical as string)).toBe(keystroke);
    checked += 1;
  }
  expect(checked).toBe(29); // 20 keymap-owned + 9 menu-owned (About has none)
  expect(toNshKeystroke(normalizeShortcut(nshChordToQtChord("mod+shift+t")) as string)).toBe(
    "mod+shift+t",
  );
});

test("the shifted punctuation keys are Qt's own spellings", () => {
  // Qt names Key_Plus "+" and Key_Asterisk "*", which are Shift+= and
  // Shift+8: the inverse has to land on the spelling upstream's defaults use.
  expect(normalizeShortcut(nshChordToQtChord("shift+plus"))).toBe("+");
  expect(normalizeShortcut(nshChordToQtChord("shift+8"))).toBe("*");
  expect(normalizeShortcut(nshChordToQtChord("plus"))).toBe("=");
  expect(normalizeShortcut(nshChordToQtChord("minus"))).toBe("-");
  expect(normalizeShortcut(nshChordToQtChord("alt+shift+plus"))).toBe("Alt++");
  expect(toNshKeystroke("Alt++")).toBe("alt+shift+plus");
});

test("a keystroke is read as NSH or Qt by the documented rule", () => {
  for (const nsh of [
    "mod+p",
    "ctrl+right",
    "space",
    "escape",
    "pagedown",
    "shift+plus",
    "alt+space",
    "mod+,",
  ]) {
    expect(looksLikeNshChord(nsh)).toBe(true);
  }
  for (const qt of ["Ctrl+P", "Space", "Esc", "Ctrl+Shift++", "F5", "p", "Media Play"]) {
    expect(looksLikeNshChord(qt)).toBe(false);
  }
});

test("toCanonicalQt accepts Qt, NSH, mouse and hold strings", () => {
  expect(toCanonicalQt("Ctrl+O")).toBe("Ctrl+O");
  expect(toCanonicalQt("shift+ctrl+o")).toBe("Ctrl+Shift+O");
  expect(toCanonicalQt("mod+p")).toBe("Ctrl+P");
  expect(toCanonicalQt("space")).toBe("Space");
  expect(toCanonicalQt("Return")).toBe("Enter");
  expect(toCanonicalQt("Middle-Drag")).toBe("Middle-Drag");
  expect(toCanonicalQt("Hold Shift")).toBe("Hold Shift");
  expect(toCanonicalQt("Hyper+K")).toBe(null);
  expect(toCanonicalQt("")).toBe(null);
});

test("the local defaults match upstream's for the non-deviating subset", () => {
  const local = keymapActionDefaults();
  let compared = 0;
  let deviations = 0;

  for (const action of keymappedActions()) {
    const upstreamKey = action.upstreamKey;
    expect(upstreamKey).not.toBe(undefined);
    const upstream = upstreamDefaults[upstreamKey as string];
    if (upstream === undefined) continue;

    if (action.id in KEYMAP_DEVIATIONS) {
      deviations += 1;
      // A documented deviation really departs from upstream.
      expect(local[action.id]).not.toEqual(upstream);
      continue;
    }

    expect(`${action.id}=${JSON.stringify(local[action.id])}`).toBe(
      `${action.id}=${JSON.stringify(upstream)}`,
    );
    compared += 1;
  }

  expect(compared).toBe(19);
  expect(deviations).toBe(1); // playback.playPause (Cmd+Space is Spotlight)
  expect(Object.keys(KEYMAP_DEVIATIONS).length).toBe(7);

  // The three settable gestures are upstream's, exactly; the fixed one is
  // never set, so upstream's default keymap has no entry for it.
  const gestures = defaultGestureKeymap();
  for (const [id, keys] of Object.entries(gestures)) {
    expect(upstreamDefaults[id]).toEqual(keys);
  }
  expect(GESTURES["gesture:move_video"].keys).toEqual(["Drag"]);
  expect(upstreamDefaults["gesture:move_video"]).toBe(undefined);
});

test("a gesture's fixed keys are never overridable", () => {
  const fixed = shortcutCatalog().find((entry) => entry.id === "gesture:move_video");
  expect(fixed?.editable).toBe(false);
  expect(fixed?.maxBindings).toBe(Number.POSITIVE_INFINITY);
  expect(shortcutsFit("gesture:move_video", ["Drag"])).toBe(true);
  expect(shortcutsFit("gesture:move_video", ["Ctrl+Drag"])).toBe(false);
  expect(shortcutsFit("gesture:drop_switch", ["Hold Ctrl", "Hold Alt"])).toBe(false);
  expect(shortcutsFit("gesture:pan", ["Drag"])).toBe(false);
  expect(shortcutsFit("gesture:pan", ["Shift+Drag"])).toBe(true);
});

test("canonicalizeKeymapInput accepts upstream names, local ids and NSH chords", () => {
  const upstream = canonicalizeKeymapInput({ "Play / Pause": ["Ctrl+Alt+P"] });
  expect(upstream.ok).toBe(true);
  expect(upstream.overrides).toEqual({ "playback.playPause": ["Ctrl+Alt+P"] });

  const local = canonicalizeKeymapInput({ "playback.playPause": ["mod+shift+p"] });
  expect(local.ok).toBe(true);
  expect(local.overrides).toEqual({ "playback.playPause": ["Ctrl+Shift+P"] });

  // A P2.9 (#24) import: NSH keystrokes under local ids, mixed with a Qt
  // string under an upstream name — all readable, none refused.
  const mixed = canonicalizeKeymapInput({
    "playback.playPause": ["mod+p"],
    "file.openFiles": ["mod+alt+p"],
    "Play / Pause": ["Ctrl+Enter"],
  });
  expect(mixed.ok).toBe(true);
  expect(mixed.overrides["playback.playPause"]).toEqual(["Ctrl+P", "Ctrl+Enter"]);
  expect(mixed.dropped).toEqual([]);
  expect(mixed.unknownKeys).toEqual([]);

  const gestures = canonicalizeKeymapInput({
    "gesture:pan": ["Ctrl+Drag", "Alt+Drag"],
    "gesture:drop_switch": ["Hold Alt"],
  });
  expect(gestures.overrides).toEqual({
    "gesture:pan": ["Ctrl+Drag", "Alt+Drag"],
    "gesture:drop_switch": ["Hold Alt"],
  });

  // One string where an array should be: readable, and documented as such.
  expect(canonicalizeKeymapInput({ "playback.playPause": "Ctrl+P" }).overrides).toEqual({
    "playback.playPause": ["Ctrl+P"],
  });

  // An empty list is meaningful (unbound), not an error.
  expect(canonicalizeKeymapInput({ "playback.playPause": [] }).overrides).toEqual({
    "playback.playPause": [],
  });

  const bad = canonicalizeKeymapInput({
    "no-such-action": ["Ctrl+Q"],
    "playback.playPause": [42, "Hyper+K", "Ctrl+P"],
    "gesture:nope": ["Ctrl+Drag"],
  });
  expect(bad.unknownKeys).toEqual(["no-such-action", "gesture:nope"]);
  expect(bad.dropped.length).toBe(2); // the number and the bad chord
  expect(bad.overrides).toEqual({ "playback.playPause": ["Ctrl+P"] });

  expect(canonicalizeKeymapInput("not an object").ok).toBe(false);
  expect(canonicalizeKeymapInput([1, 2]).ok).toBe(false);
  expect(canonicalizeKeymapInput({ "playback.playPause": { a: 1 } }).dropped.length).toBe(1);
});

test("only the keyboard half of the map reaches keymap.bind", () => {
  const effective = localDefaults();
  effective["playback.playPause"] = ["Space", "Middle-Drag", "Hold Shift", "Ctrl+P"];
  effective[REOPEN_CLOSED_VIDEO_ID] = ["Ctrl+Shift+T"];

  const overrides = toNshKeymapOverrides(effective);
  // Every keymapped action is present, so an emptied list really unbinds.
  expect(Object.keys(overrides).length).toBe(keymappedActions().length);
  expect(overrides["playback.playPause"]).toEqual(["space", "mod+p"]);
  // A gesture id is not an action: it never enters the keyboard map at all.
  expect(overrides["gesture:pan"]).toBe(undefined);
  expect(overrides[REOPEN_CLOSED_VIDEO_ID]).toBe(undefined);

  for (const keystrokes of Object.values(overrides)) {
    for (const keystroke of keystrokes) {
      expect(keystroke.includes("Drag")).toBe(false);
      expect(keystroke.startsWith("Hold ")).toBe(false);
    }
  }
});

test("the exported file's constants are the documented v1 format", () => {
  expect(KEYMAP_SETTING_KEY).toBe("player/keymap");
  expect(KEYMAP_FILE_FORMAT).toBe("nativeplayer-keymap");
  expect(KEYMAP_FILE_VERSION).toBe(1);
  expect(categoryTitle("gestures")).toBe("Gestures");
  expect(categoryTitle("playback")).toBe("Playback");
});

test("the catalog's English titles survive a locale switch", () => {
  // Titles are English source strings; `#15` owns the runtime locale, and a
  // test that changed it must restore it (shared process).
  const before = shortcutCatalog().find((entry) => entry.id === "playback.playPause")?.title;
  try {
    setLocale("zh-CN");
    const after = shortcutCatalog().find((entry) => entry.id === "playback.playPause")?.title;
    expect(after).toBe(before);
  } finally {
    setLocale("en-US");
  }
});
