// The Qt → NSH keymap conversion (issue #24).
//
// The conversion rule itself belongs to `toNshKeystroke` (P1.7) and is pinned
// by `ActionTypes`' own tests; this file proves the **import** layer around it:
//
// - the macOS Qt modifier mapping through real GridPlayer examples
//   (`Ctrl` → `mod`/⌘, `Meta` → `ctrl`/⌃), with the modifier table below, whose
//   exact row count the test asserts;
// - matching legacy English action names (and ids) to this build's manifest;
// - dropping and counting what cannot be imported: unknown actions, the
//   `[ALL]` variants this build has no entries for, mouse sequences, gestures,
//   unparseable shortcuts and non-string entries;
// - keeping "this action has no keys" overrides, and reporting keystroke
//   collisions without silently rewriting the user's bindings.
import { expect, test } from "nsh/test";

import { convertLegacyKeymap } from "./qtKeymap";

/** `[qt portable shortcut, expected NSH keystroke]`. */
const MODIFIER_TABLE: [string, string][] = [
  // Qt portable Ctrl is macOS Command; Meta is macOS Control.
  ["Ctrl+O", "mod+o"],
  ["Ctrl+Shift+O", "mod+shift+o"],
  ["Control+O", "mod+o"],
  ["Cmd+O", "mod+o"],
  ["Command+O", "mod+o"],
  ["Meta+K", "ctrl+k"],
  ["Meta+Shift+F", "ctrl+shift+f"],
  ["Alt+F", "alt+f"],
  ["Option+F", "alt+f"],
  ["Shift+Alt+F5", "alt+shift+f5"],
  ["Ctrl+Alt+P", "mod+alt+p"],
  // Named keys.
  ["Space", "space"],
  ["Return", "enter"],
  ["Enter", "enter"],
  ["Esc", "escape"],
  ["Escape", "escape"],
  ["Tab", "tab"],
  ["Backspace", "backspace"],
  ["Del", "delete"],
  ["Delete", "delete"],
  ["Insert", "insert"],
  ["Up", "up"],
  ["Down", "down"],
  ["Left", "left"],
  ["Right", "right"],
  ["Home", "home"],
  ["End", "end"],
  ["PgUp", "pageup"],
  ["PageUp", "pageup"],
  ["PgDown", "pagedown"],
  ["PageDown", "pagedown"],
  // Punctuation keeps the character the key types; `+`/`*` are Shifted.
  ["Ctrl++", "mod+shift+plus"],
  ["Ctrl+*", "mod+shift+8"],
  ["Ctrl+-", "mod+minus"],
  ["Ctrl+=", "mod+plus"],
  ["Ctrl+[", "mod+["],
  ["Ctrl+;", "mod+;"],
  // A capital letter is the same key, not Shift.
  ["N", "n"],
  ["Ctrl+N", "mod+n"],
  ["F6", "f6"],
];

test("the Qt portable modifiers map like Qt does on macOS (40 rows)", () => {
  expect(MODIFIER_TABLE.length).toBe(40);

  for (const [qt, expected] of MODIFIER_TABLE) {
    const conversion = convertLegacyKeymap({ "Play / Pause": [qt] });
    expect([qt, conversion.overrides["playback.playPause"]]).toEqual([qt, [expected]]);
  }
});

test("a legacy action resolves by upstream name and by canonical id", () => {
  const byName = convertLegacyKeymap({ "Play / Pause": ["Space"] });
  const byId = convertLegacyKeymap({ "playback.playPause": ["Space"] });

  expect(byName.overrides).toEqual({ "playback.playPause": ["space"] });
  expect(byId.overrides).toEqual({ "playback.playPause": ["space"] });
  expect(byName.imported).toBe(1);
});

test("duplicate shortcuts for one action are imported once", () => {
  const conversion = convertLegacyKeymap({
    "Play / Pause": ["Space", "Space", "Ctrl+Space"],
  });

  expect(conversion.overrides["playback.playPause"]).toEqual(["space", "mod+space"]);
  expect(conversion.imported).toBe(2);
});

test("an empty list is kept, so the action's default does not come back", () => {
  const conversion = convertLegacyKeymap({ "Play / Pause": [] });

  expect(conversion.overrides).toEqual({ "playback.playPause": [] });
  expect(conversion.imported).toBe(0);
});

test("a single string is accepted as a one-shortcut list", () => {
  const conversion = convertLegacyKeymap({ "Play / Pause": "Ctrl+Space" });
  expect(conversion.overrides["playback.playPause"]).toEqual(["mod+space"]);
});

test("mouse sequences, gestures and unknown actions are counted, not imported", () => {
  const conversion = convertLegacyKeymap({
    "Play / Pause": ["Click", "Double Click", "Wheel-Up", "Ctrl+Space"],
    "gesture:pan": ["Middle-Drag"],
    "Play [ALL]": ["Ctrl+Alt+P"],
    "Unknown From A Later Release": ["Ctrl+U"],
  });

  expect(conversion.overrides).toEqual({
    "playback.playPause": ["mod+space"],
    "playback.playAll": ["mod+alt+p"],
  });
  expect(conversion.mouseSequences).toEqual([{ action: "Play / Pause", count: 3 }]);
  expect(conversion.gestures).toEqual([{ action: "gesture:pan", count: 1 }]);
  expect(conversion.unknownActions).toEqual([
    { action: "Unknown From A Later Release", count: 1 },
  ]);
  // `Play [ALL]` exists in the manifest (Play All) but has no default key yet:
  // its override is stored for later and reported, not thrown away.
  expect(conversion.storedUnbound).toEqual([{ action: "Play [ALL]", count: 1 }]);
});

test("the user's non-keyboard bindings survive as reported, not as keys", () => {
  // Upstream keeps "Hold Shift" and "Middle-Drag" in the same map; neither is a
  // keystroke, so neither may become one (`keymap.bind` would refuse it).
  const conversion = convertLegacyKeymap({
    "Play / Pause": ["Hold Shift", "Middle-Drag", "Drag-4"],
  });

  expect(conversion.overrides["playback.playPause"]).toBeUndefined();
  expect(conversion.mouseSequences).toEqual([{ action: "Play / Pause", count: 3 }]);
});

test("every button's drag sequence is classified, never unparseable", () => {
  // Upstream builds the drag names by replacing "Click" with "Drag" in the
  // button map (`utils/keymap.py:136-139`), so Back/Forward/Task drags exist
  // exactly like their clicks (review L2). A modifier before one is part of the
  // same sequence (`MouseSequence.__init__` splits `*modifiers, button`).
  const sequences = [
    "Drag",
    "Right-Drag",
    "Middle-Drag",
    "Back-Drag",
    "Forward-Drag",
    "Task-Drag",
    "Drag-4",
    "Ctrl+Back-Drag",
    "Meta+Shift+Forward-Drag",
  ];

  const conversion = convertLegacyKeymap({ "Play / Pause": sequences });

  expect(conversion.mouseSequences).toEqual([{ action: "Play / Pause", count: sequences.length }]);
  expect(conversion.unparseable).toEqual([]);
  expect(conversion.overrides["playback.playPause"]).toBeUndefined();

  // The click forms of the same buttons stay classified too.
  const clicks = convertLegacyKeymap({
    "Play / Pause": ["Click", "Right-Click", "Back-Click", "Forward-Click", "Task-Click", "Ctrl+Back-Click"],
  });
  expect(clicks.mouseSequences).toEqual([{ action: "Play / Pause", count: 6 }]);
  expect(clicks.unparseable).toEqual([]);
});

test("a shortcut the normalizer refuses is reported with its reason", () => {
  const conversion = convertLegacyKeymap({
    "Play / Pause": ["Ctrl+Hyper+Z", "Ctrl+", ""],
    "Zoom In": ["Ctrl+Shift+O"],
  });

  expect(conversion.unparseable).toHaveLength(3);
  expect(conversion.unparseable[0].shortcut).toBe("Ctrl+Hyper+Z");
  expect(conversion.unparseable[0].error).toContain("unknown Qt modifier Hyper");
  expect(conversion.unparseable[2].error).toContain("empty shortcut");
  // The valid one in the same map still imports.
  expect(conversion.overrides["video.zoomIn"]).toEqual(["mod+shift+o"]);
});

test("non-string entries are counted, never coerced", () => {
  const conversion = convertLegacyKeymap({
    "Play / Pause": ["Space", 42, null, { key: "x" }],
  });

  expect(conversion.overrides["playback.playPause"]).toEqual(["space"]);
  expect(conversion.nonStrings).toEqual([{ action: "Play / Pause", count: 3 }]);
});

test("an action the current keymap does not bind is stored and reported", () => {
  // View Mode Fill is menu-only in P1.7 (`defaultKey` is unset), so its imported
  // shortcut cannot fire yet: the override is kept for when it can, and the
  // summary says so.
  const conversion = convertLegacyKeymap({ "View Mode Fill": ["Meta+Shift+F"] });

  expect(conversion.overrides).toEqual({ "video.viewModeFill": ["ctrl+shift+f"] });
  expect(conversion.storedUnbound).toEqual([{ action: "View Mode Fill", count: 1 }]);
});

test("a keystroke shared with another action is reported, and the import keeps it", () => {
  // Ctrl+S is Save Playlist's default; the user's GridPlayer Play/Pause binding
  // must not silently disappear, and must not silently shadow Save either.
  const conversion = convertLegacyKeymap({ "Play / Pause": ["Ctrl+S"] });

  expect(conversion.overrides).toEqual({ "playback.playPause": ["mod+s"] });
  expect(conversion.collisions).toEqual([
    { keystroke: "mod+s", actionIds: ["file.savePlaylist", "playback.playPause"] },
  ]);
});

test("the real manifest's own shared defaults produce no collision noise", () => {
  const conversion = convertLegacyKeymap({});
  expect(conversion.collisions).toEqual([]);
});

test("an empty legacy keymap imports nothing and reports nothing", () => {
  const conversion = convertLegacyKeymap({});

  expect(conversion).toEqual({
    overrides: {},
    imported: 0,
    unknownActions: [],
    mouseSequences: [],
    gestures: [],
    unparseable: [],
    nonStrings: [],
    storedUnbound: [],
    collisions: [],
  });
});
