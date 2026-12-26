// The mouse/gesture dispatcher (P3.3, issue #27).
//
// The two settings are read live, exactly as `playlist/disable_mouse_*` is:
// upstream gates the wheel in `wheelEvent` and the click/double click in
// `mouseReleaseEvent`/`mouseDoubleClickEvent`, but never the press that starts
// a drag (`widgets/video_block.py:912-960`). The effective map is read live
// too, which is the acceptance test's "changing Wheel-Up takes effect without
// a restart".
//
// Pure: no app, no native wheel event, no video block — the dispatcher takes
// plain events and the test reads the intents.

import { expect, test } from "nsh/test";

import { createMemorySettingsPort } from "../settings/memoryPorts";
import { GESTURES, HOLD_MODIFIER_MASKS, type Keymap } from "./keymapRules";
import { createKeymapStore } from "./keymapStore";
import { createMouseGestureDispatcher, type MouseEventInput } from "./mouseGestureDispatcher";

/** A mutable map + settings the test flips between events. */
function harness(map: Keymap) {
  const state = {
    map,
    disableMouseClickEvents: false,
    disableMouseWheelEvents: false,
  };
  const dispatcher = createMouseGestureDispatcher({
    effectiveMap: () => state.map,
    settings: () => ({
      disableMouseClickEvents: state.disableMouseClickEvents,
      disableMouseWheelEvents: state.disableMouseWheelEvents,
    }),
  });
  return { state, dispatcher };
}

/** The local defaults' mouse chords, as the store would publish them. */
function defaultMap(): Keymap {
  return {
    "playback.playPause": ["Space", "Click"],
    "playback.toggleSingleMode": ["Double Click"],
    "video.zoomIn": ["+", "Ctrl+Wheel-Up"],
    "video.zoomOut": ["-", "Ctrl+Wheel-Down"],
    "playback.seekForwardShort": ["Ctrl+Right"],
    "audio.volumeUp": [],
    "gesture:pan": ["Middle-Drag"],
    "gesture:zoom_select": ["Ctrl+Drag"],
    "gesture:drop_switch": ["Hold Shift"],
    "gesture:move_video": ["Drag"],
  };
}

/** The action id one intent names (the tests only read action intents here). */
function actionIds(intents: { type: string; actionId?: string; gestureId?: string }[]): string[] {
  return intents.map((intent) => intent.actionId ?? intent.gestureId ?? "?");
}

/** A left-button release (upstream's click event). */
function click(modifiersMask = 0): MouseEventInput {
  return {
    kind: "release",
    button: "LeftButton",
    modifiersMask,
    timestampMs: 0,
  };
}

test("a click, a double click and a wheel turn reach their actions", () => {
  const { dispatcher } = harness(defaultMap());

  expect(dispatcher.handleMouseEvent(click())).toEqual([
    { type: "action", actionId: "playback.playPause", sequence: "Click" },
  ]);
  expect(dispatcher.handleMouseEvent({ ...click(), kind: "dblclick" })).toEqual([
    { type: "action", actionId: "playback.toggleSingleMode", sequence: "Double Click" },
  ]);
  expect(
    dispatcher.handleMouseEvent({
      kind: "wheel",
      button: null,
      dx: 0,
      dy: 120,
      modifiersMask: HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0,
      timestampMs: 10,
    }),
  ).toEqual([{ type: "action", actionId: "video.zoomIn", sequence: "Ctrl+Wheel-Up" }]);

  // An unbound chord runs nothing and is not "handled".
  expect(
    dispatcher.handleMouseEvent({ ...click(), button: "MiddleButton" }),
  ).toEqual([]);
  expect(dispatcher.isMouseEventBound(click())).toBe(true);
  expect(dispatcher.isMouseEventBound({ ...click(), button: "MiddleButton" })).toBe(false);
});

test("a wheel fires once per whole notch, however finely it reports", () => {
  const { dispatcher } = harness(defaultMap());
  const ctrl = HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0;
  const wheel = (dy: number, timestampMs: number) =>
    dispatcher.handleMouseEvent({
      kind: "wheel",
      button: null,
      dx: 0,
      dy,
      modifiersMask: ctrl,
      timestampMs,
    });

  // One click of a plain wheel: one notch.
  expect(wheel(120, 0).length).toBe(1);
  // Three notches in one event: three dispatches (upstream's `range(notches)`).
  expect(actionIds(wheel(360, 10))).toEqual([
    "video.zoomIn",
    "video.zoomIn",
    "video.zoomIn",
  ]);
  // A touchpad's eighths: thirty at a time until a whole notch comes to 120.
  expect(wheel(30, 20).length).toBe(0);
  expect(wheel(30, 30).length).toBe(0);
  expect(wheel(30, 40).length).toBe(0);
  expect(wheel(30, 50).length).toBe(1);
  // A pause longer than 500 ms lets the turn go (strictly more than 500).
  expect(wheel(100, 600).length).toBe(0);
  expect(wheel(20, 1100).length).toBe(1);
});

test("disable_mouse_click_events and disable_mouse_wheel_events gate exactly", () => {
  const { state, dispatcher } = harness(defaultMap());

  state.disableMouseClickEvents = true;
  expect(dispatcher.handleMouseEvent(click())).toEqual([]);
  expect(dispatcher.handleMouseEvent({ ...click(), kind: "dblclick" })).toEqual([]);
  // A press that starts a drag is not gated (upstream gates the release).
  expect(
    dispatcher.handleMouseEvent({
      kind: "drag_press",
      button: "MiddleButton",
      modifiersMask: 0,
      timestampMs: 20,
    }),
  ).toEqual([{ type: "gesture", gestureId: "gesture:pan", sequence: "Middle-Drag" }]);

  state.disableMouseClickEvents = false;
  state.disableMouseWheelEvents = true;
  expect(
    dispatcher.handleMouseEvent({
      kind: "wheel",
      button: null,
      dx: 0,
      dy: 120,
      modifiersMask: HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0,
      timestampMs: 30,
    }),
  ).toEqual([]);
  // The wheel's half-turn was reset, so the next turn starts from zero.
  state.disableMouseWheelEvents = false;
  expect(
    dispatcher.handleMouseEvent({
      kind: "wheel",
      button: null,
      dx: 0,
      dy: 60,
      modifiersMask: HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0,
      timestampMs: 40,
    }),
  ).toEqual([]);
  expect(dispatcher.handleMouseEvent(click())).toEqual([
    { type: "action", actionId: "playback.playPause", sequence: "Click" },
  ]);
});

test("a gesture press needs the drag and the keys held exactly", () => {
  const { dispatcher } = harness(defaultMap());
  const press = (button: string, modifiersMask: number, queryModifiersMask = 0) =>
    dispatcher.handleMouseEvent({
      kind: "drag_press",
      button,
      modifiersMask,
      queryModifiersMask,
      timestampMs: 0,
    });

  expect(press("MiddleButton", 0)).toEqual([
    { type: "gesture", gestureId: "gesture:pan", sequence: "Middle-Drag" },
  ]);
  expect(press("LeftButton", HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0)).toEqual([
    { type: "gesture", gestureId: "gesture:zoom_select", sequence: "Ctrl+Drag" },
  ]);
  // Keys held but not reported by the press still count (an unfocused window).
  expect(press("LeftButton", 0, HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0)).toEqual([
    { type: "gesture", gestureId: "gesture:zoom_select", sequence: "Ctrl+Drag" },
  ]);
  // One key more than the drag: no gesture (upstream: "the very ones").
  const ctrl = HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0;
  const shift = HOLD_MODIFIER_MASKS["Hold Shift"] ?? 0;
  expect(press("LeftButton", ctrl | shift)).toEqual([]);
  // A plain left drag moves the video; it is the drag-and-drop path's, not a
  // gesture press.
  expect(press("LeftButton", 0)).toEqual([]);
  // A right drag is never settable (the menu opens on the press).
  expect(press("RightButton", 0)).toEqual([]);

  expect(dispatcher.isGesturePress("gesture:pan", {
    kind: "drag_press",
    button: "MiddleButton",
    modifiersMask: 0,
    timestampMs: 0,
  })).toBe(true);
});

test("the drop-switch hold key is resolved from the effective map", () => {
  const { state, dispatcher } = harness(defaultMap());
  expect(dispatcher.dropSwitchModifier()).toBe(HOLD_MODIFIER_MASKS["Hold Shift"]);

  state.map = { ...state.map, "gesture:drop_switch": ["Hold Alt"] };
  expect(dispatcher.dropSwitchModifier()).toBe(HOLD_MODIFIER_MASKS["Hold Alt"]);

  state.map = { ...state.map, "gesture:drop_switch": [] };
  expect(dispatcher.dropSwitchModifier()).toBe(null);
});

test("moving a wheel chord takes effect without recreating the dispatcher", () => {
  const { state, dispatcher } = harness(defaultMap());
  const ctrl = HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0;
  const turn = () =>
    dispatcher.handleMouseEvent({
      kind: "wheel",
      button: null,
      dx: 0,
      dy: 120,
      modifiersMask: ctrl,
      timestampMs: 0,
    });

  expect(actionIds(turn())).toEqual(["video.zoomIn"]);

  // The store's reassign, as `applyAssignment(…, "reassign")` leaves it.
  state.map = {
    ...state.map,
    "video.zoomIn": ["+"],
    "playback.seekForwardShort": ["Ctrl+Right", "Ctrl+Wheel-Up"],
  };

  expect(turn()).toEqual([
    { type: "action", actionId: "playback.seekForwardShort", sequence: "Ctrl+Wheel-Up" },
  ]);
  expect(dispatcher.actionForSequence("Ctrl+Wheel-Up")).toBe("playback.seekForwardShort");
  // A gesture id is not an action: it never answers a chord lookup.
  expect(dispatcher.actionForSequence("Middle-Drag")).toBe(null);

  // A plain wheel turn assigned to a volume action, then re-pointed.
  state.map = { ...state.map, "audio.volumeUp": ["Wheel-Up"] };
  expect(
    actionIds(
      dispatcher.handleMouseEvent({
        kind: "wheel",
        button: null,
        dx: 0,
        dy: 120,
        modifiersMask: 0,
        timestampMs: 10,
      }),
    ),
  ).toEqual(["audio.volumeUp"]);
  state.map = { ...state.map, "audio.volumeUp": [], "playback.seekForwardShort": ["+5s", "Wheel-Up"] };
  expect(
    actionIds(
      dispatcher.handleMouseEvent({
        kind: "wheel",
        button: null,
        dx: 0,
        dy: 120,
        modifiersMask: 0,
        timestampMs: 20,
      }),
    ),
  ).toEqual(["playback.seekForwardShort"]);
});

test("the gesture table is upstream's, and every id resolves", () => {
  const { dispatcher } = harness(defaultMap());
  expect(Object.keys(GESTURES).length).toBe(4);
  expect(dispatcher.gestureShortcuts("gesture:pan")).toEqual(["Middle-Drag"]);
  expect(dispatcher.gestureShortcuts("gesture:zoom_select")).toEqual(["Ctrl+Drag"]);
  expect(dispatcher.gestureShortcuts("gesture:move_video")).toEqual(["Drag"]);
});

test("an event that names no chord is not ours", () => {
  const { dispatcher } = harness(defaultMap());
  // A wheel event with no delta: upstream raises `Empty wheel event`.
  expect(
    dispatcher.handleMouseEvent({
      kind: "wheel",
      button: null,
      dx: 0,
      dy: 0,
      modifiersMask: 0,
      timestampMs: 0,
    }),
  ).toEqual([]);
  // A left press with no bound "Click"? A press maps to Click, as Qt does.
  expect(
    dispatcher.handleMouseEvent({ kind: "press", button: "LeftButton", modifiersMask: 0, timestampMs: 0 }),
  ).toEqual([{ type: "action", actionId: "playback.playPause", sequence: "Click" }]);
  // An unknown button name is not a sequence.
  expect(dispatcher.handleMouseEvent({ ...click(), button: "NowhereButton" })).toEqual([]);
});

test("a store's reassignment changes what the dispatcher runs, live", () => {
  // The end-to-end shape the shell wires: the dispatcher reads the store's
  // effective map, so an assignment made in the editor is what the very next
  // wheel turn does — no restart, no recreated dispatcher.
  const memory = createMemorySettingsPort();
  const handle = memory.port.create("/memory/dispatcher");
  const store = createKeymapStore({ port: memory.port, handle });
  try {
    store.load();
    const settings = { disableMouseClickEvents: false, disableMouseWheelEvents: false };
    const dispatcher = createMouseGestureDispatcher({
      effectiveMap: store.effectiveMap,
      settings: () => settings,
    });

    const ctrl = HOLD_MODIFIER_MASKS["Hold Ctrl"] ?? 0;
    const turn = (timestampMs: number) =>
      dispatcher.handleMouseEvent({
        kind: "wheel",
        button: null,
        dx: 0,
        dy: 120,
        modifiersMask: ctrl,
        timestampMs,
      });

    // The defaults send Ctrl+Wheel-Up to Zoom In.
    expect(actionIds(turn(0))).toEqual(["video.zoomIn"]);

    // "Change the wheel action from one action to another": the acceptance
    // criterion, through the store the editor writes.
    const moved = store.assignMouseBinding("audio.volumeUp", "Ctrl+Wheel-Up", "reassign");
    expect(moved.ok).toBe(true);
    expect(actionIds(turn(10))).toEqual(["audio.volumeUp"]);
    expect(dispatcher.actionForSequence("Ctrl+Wheel-Up")).toBe("audio.volumeUp");

    // And the two settings still gate it.
    settings.disableMouseWheelEvents = true;
    expect(turn(20)).toEqual([]);
    settings.disableMouseWheelEvents = false;
    settings.disableMouseClickEvents = true;
    expect(actionIds(turn(30))).toEqual(["audio.volumeUp"]);
    expect(
      dispatcher.handleMouseEvent({ kind: "release", button: "LeftButton", modifiersMask: 0, timestampMs: 40 }),
    ).toEqual([]);
  } finally {
    store.dispose();
    memory.port.destroy(handle);
  }
});
