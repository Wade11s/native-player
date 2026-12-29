// The feature's public surface (P3.3, issue #27): every name the shell imports
// resolves, and the pure pieces answer from the one place.
//
// This is the import a shell change would make; keeping it in a test means a
// rename in one module cannot leave `index.ts` exporting nothing.

import { expect, test } from "nsh/test";

import {
  bindingLabel,
  canonicalizeKeymapInput,
  countTxt,
  createClosedVideosStore,
  createKeymapBindingPort,
  createKeymapRules,
  createKeymapStore,
  createMouseGestureDispatcher,
  fitShortcuts,
  gestureChoices,
  GESTURES,
  HOLD_KEYS,
  KeymapEditor,
  KeymapOverrides,
  KeyRecorderDialog,
  keyEventToQtChord,
  keymapActionDefaults,
  KEYMAP_SETTING_KEY,
  localDefaults,
  MouseButtonSequence,
  normalizeShortcut,
  REOPEN_CLOSED_VIDEO_ID,
  ShortcutRecorder,
  shortcutCatalog,
  toCanonicalQt,
  WheelNotches,
} from "./index";

test("the public surface resolves", () => {
  expect(typeof createKeymapStore).toBe("function");
  expect(typeof createKeymapBindingPort).toBe("function");
  expect(typeof createMouseGestureDispatcher).toBe("function");
  expect(typeof createClosedVideosStore).toBe("function");
  expect(typeof createKeymapRules).toBe("function");
  expect(typeof KeymapEditor).toBe("function");
  expect(typeof KeyRecorderDialog).toBe("function");
  expect(typeof ShortcutRecorder).toBe("function");
  expect(typeof MouseButtonSequence).toBe("function");
  expect(typeof WheelNotches).toBe("function");
  expect(typeof KeymapOverrides).toBe("function");

  expect(KEYMAP_SETTING_KEY).toBe("player/keymap");
  expect(REOPEN_CLOSED_VIDEO_ID).toBe("shortcuts.reopenClosedVideo");
  expect(HOLD_KEYS.length).toBe(3);
  expect(Object.keys(GESTURES).length).toBe(4);

  // The pure helpers answer the same as their modules.
  expect(toCanonicalQt("mod+p")).toBe("Ctrl+P");
  expect(normalizeShortcut("Middle-Drag")).toBe("Middle-Drag");
  expect(canonicalizeKeymapInput({ "Play / Pause": ["Ctrl+P"] }).overrides).toEqual({
    "playback.playPause": ["Ctrl+P"],
  });
  expect(fitShortcuts("gesture:pan", ["Drag"])).toEqual([]);
  expect(gestureChoices("gesture:drop_switch")).toEqual([...HOLD_KEYS]);
  expect(gestureChoices("gesture:pan")).toContain("Middle-Drag");
  // Issue #87: `Space` is `Play / Pause [ALL]`'s; the Active Cell's own toggle
  // is the physical Control+Space (Qt's `Meta+Space`) plus upstream's click.
  expect(keymapActionDefaults()["playback.playPause"]).toEqual(["Meta+Space", "Click"]);
  expect(keymapActionDefaults()["playback.playPauseAll"]).toEqual([
    "Space",
    "Media Play",
    "Toggle Media Play/Pause",
  ]);
  expect(localDefaults()["gesture:pan"]).toEqual(["Middle-Drag"]);
  expect(shortcutCatalog().length).toBe(103 + 1 + 4);
  expect(bindingLabel("Ctrl+P", (chord) => chord)).toBe("Ctrl+P");
  expect(bindingLabel("Middle-Drag", (chord) => chord)).toBe("Middle-Drag");
  expect(keyEventToQtChord({ key: "p", code: "KeyP", modifiers: { control: false, alt: false, shift: false, platform: true, altGraph: false } })).toBe("Ctrl+P");
  expect(countTxt(40000)).toBe("40,000");
});
