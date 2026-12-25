// The overlay's bridge and pure helpers (P1.6, issue #12).
//
// Two kinds of test live here, and the difference matters:
//
// - **Bridge tests** call the real `player-core` `OverlayEngine` straight from
//   the test file. That works under plain headless `nsh test`; under
//   `nsh test --target macos --headless` a module member is not reachable from
//   a test file (P0.4 §8.3: the module runs in the app on the host), so those
//   skip themselves with the documented reason — the same pattern
//   `PlaylistCodec.test.tsx` and `App.stubs.test.tsx` use. The app-driven
//   `Overlay.native.test.tsx` covers the same surface on the target.
// - **Pure-helper tests** run in both modes, because they never touch the
//   module.
//
// What the bridge returns is already proved exhaustively on the Rust side
// (`cargo test`: 86 unit tests, 9 `overlay_engine.rs` cases, and the 95-case
// upstream oracle). This file proves the TSX side reads it as the UI expects.
import { expect, test } from "nsh/test";
import { OverlayEngine } from "player-core";
import {
  DEFAULT_RULES,
  DEFAULT_SETTINGS,
  defaultRules,
  isMouseEventEnabled,
  layoutFor,
  mouseAction,
  mouseBindings,
  overlayFromLegacy,
  overlayTrace,
  progressTxt,
  rulesFromSettings,
  settingKeys,
  timeTxt,
  wheelNotches,
  type OverlayRules,
  type OverlayShowKind,
  type OverlayState,
  type OverlayTierKind,
  type WheelNotchState,
} from "./overlayBridge";
import {
  MAX_ZOOM,
  MIN_ZOOM,
  clampVolumePercent,
  isNewScrubPreview,
  seekMsForPercent,
  zoomStepped,
} from "./cellInput";
import { asNumber, seekCommitChanged, seekPreviewChanged, volumeChanged } from "./CellOverlay";
import { lineWidth, markLabel } from "./OverlayMarks";
import { createClickTimer, DOUBLE_CLICK_WINDOW_MS } from "./clickTimer";
import {
  createCellOverlayController,
  type CellOverlayActions,
  type CellOverlayState,
} from "./cellOverlayController";

/**
 * A deliberately out-of-union value, for the tests that prove a bad playlist
 * setting is an answer rather than a throw. One helper here keeps every call
 * site cast-free and states the intent once.
 */
function invalidInput<T>(value: unknown): T {
  return value as T;
}

/** One callback the overlay called, in order, with its argument when it has
 * one. */
interface Recorded {
  name: string;
  value?: number;
  focus?: { x: number; y: number };
}

/** The shell's callbacks, recorded, so a controller's effect can be asserted
 * without a preview stage. */
function recordingActions(): { actions: CellOverlayActions; calls: Recorded[] } {
  const calls: Recorded[] = [];
  const note = (name: string, value?: number) => calls.push({ name, value });

  return {
    calls,
    actions: {
      onPlayPause: () => note("play_pause"),
      onClose: () => note("close"),
      onPrevious: () => note("previous"),
      onNext: () => note("next"),
      onSeek: (positionMs) => note("seek", positionMs),
      onSeekRelative: (deltaMs) => note("seek_relative", deltaMs),
      onVolume: (percent) => note("volume", percent),
      onMuteToggle: () => note("mute"),
      onSingleMode: () => note("single_mode"),
      onZoom: (scale, focus) => calls.push({ name: "zoom", value: scale, focus }),
      onPan: (translation) => note("pan", translation.x),
      onPreviewSeek: (positionMs) => note("preview_seek", positionMs),
    },
  };
}

/** A playing video cell at a known position, for the controller tests. */
function playingCell(overrides: Partial<CellOverlayState> = {}): CellOverlayState {
  return {
    mode: "video",
    title: "Aurora.mkv",
    isPlaying: true,
    positionMs: 1_000,
    lengthMs: 60_000,
    msPerFrame: 40,
    ...overrides,
  };
}

/** The runner's own words for "reach this through the app" (target runs). */
const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/**
 * Whether native module members are reachable from a test file, i.e. whether
 * this is a pure headless run. Anything else is a real failure, never a skip.
 */
function moduleReachableFromTestFile(): boolean {
  try {
    OverlayEngine.defaultRules();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

// ---------------------------------------------------------------- the bridge

test("the documented defaults are the module's own defaults", () => {
  if (!moduleReachableFromTestFile()) return;

  const answer = defaultRules();
  expect(answer.ok).toBe(true);
  if (!answer.ok) return;

  // `DEFAULT_RULES` is the overlay's fallback when the bridge cannot answer;
  // this is what keeps the two from drifting.
  expect(answer.value).toEqual(DEFAULT_RULES);
});

test("the thirteen setting keys carry upstream's defaults", () => {
  if (!moduleReachableFromTestFile()) return;

  const answer = settingKeys();
  expect(answer.ok).toBe(true);
  if (!answer.ok) return;

  expect(answer.value.keys.map((entry) => entry.key)).toEqual([
    "playlist/overlay_show",
    "playlist/overlay_delayed",
    "playlist/overlay_delay",
    "playlist/overlay_timeout",
    "playlist/overlay_keep_pointed",
    "playlist/overlay_fade",
    "playlist/overlay_on_load",
    "playlist/overlay_line",
    "playlist/overlay_marks",
    "playlist/overlay_marks_shown",
    "playlist/overlay_opacity",
    "playlist/overlay_parts",
    "playlist/show_overlay_border",
  ]);

  const defaults = Object.fromEntries(
    answer.value.keys.map((entry) => [entry.key, entry.default]),
  );
  expect(defaults["playlist/overlay_show"]).toBe(DEFAULT_SETTINGS.overlay_show);
  expect(defaults["playlist/overlay_delay"]).toBe(DEFAULT_SETTINGS.overlay_delay);
  expect(defaults["playlist/overlay_timeout"]).toBe(DEFAULT_SETTINGS.overlay_timeout);
  expect(defaults["playlist/overlay_marks_shown"]).toEqual(
    DEFAULT_SETTINGS.overlay_marks_shown,
  );
  expect(defaults["playlist/overlay_parts"]).toEqual(DEFAULT_SETTINGS.overlay_parts);
});

test("a playlist's settings read into rules, and a bad one answers an error", () => {
  if (!moduleReachableFromTestFile()) return;

  const answer = rulesFromSettings({
    overlay_show: "never",
    overlay_parts: ["title", "seek_bar"],
    overlay_delayed: false,
    overlay_delay: 0.9,
  });

  expect(answer.ok).toBe(true);
  if (!answer.ok) return;
  expect(answer.value.show).toBe("never");
  expect(answer.value.is_never).toBe(true);
  expect(answer.value.is_on_pointer).toBe(false);
  expect(answer.value.delay_ms).toBe(0);
  // Declaration order, not the order the settings listed them in.
  expect(answer.value.parts).toEqual(["title", "seek_bar"]);

  const bad = rulesFromSettings({
    ...DEFAULT_SETTINGS,
    // A string the enum does not have: the bridge answers, it does not throw.
    overlay_show: invalidInput<OverlayShowKind>("sometimes"),
  });
  expect(bad.ok).toBe(false);
  if (!bad.ok) expect(bad.error).toContain("sometimes");
});

test("the tiers come from the sizes, with upstream's slack", () => {
  if (!moduleReachableFromTestFile()) return;

  const walk: {
    width: number;
    height: number;
    current: OverlayTierKind | null;
    tier: OverlayTierKind;
  }[] = [
    { width: 600, height: 320, current: null, tier: "full" },
    { width: 520, height: 280, current: "full", tier: "compact" },
    // 320×180 is still Compact: its least size is 300×160, with a 16 px
    // slack under it, so Strip starts below 284×144.
    { width: 320, height: 180, current: "compact", tier: "compact" },
    { width: 250, height: 120, current: "compact", tier: "strip" },
    { width: 140, height: 80, current: "strip", tier: "mini" },
    // Coming back up needs to be clearly past each line.
    { width: 150, height: 90, current: "mini", tier: "mini" },
    { width: 120, height: 100, current: "compact", tier: "mini" },
  ];

  for (const step of walk) {
    const answer = layoutFor(step.width, step.height, step.current);
    expect(answer.ok).toBe(true);
    if (!answer.ok) continue;
    expect(answer.value.tier).toBe(step.tier);
  }

  const full = layoutFor(600, 320, null);
  expect(full.ok).toBe(true);
  if (full.ok) {
    expect(full.value.slack).toBe(16);
    expect(full.value.parts).toContain("size");
    expect(full.value.parts).toContain("volume");
  }

  const mini = layoutFor(140, 80, null);
  expect(mini.ok).toBe(true);
  if (mini.ok) {
    expect(mini.value.parts).toEqual(["close", "play_pause", "previous_next", "seek_line"]);
  }
});

test("a paused, loud cell keeps the marks its playlist allows", () => {
  if (!moduleReachableFromTestFile()) return;

  const rules = rulesFromSettings({
    overlay_marks: true,
    overlay_marks_shown: ["paused", "loud", "sound_on", "list_place"],
  });
  expect(rules.ok).toBe(true);
  if (!rules.ok) return;

  const answer = overlayTrace(
    {
      mode: "video",
      is_playing: false,
      is_pausable: true,
      is_heard: true,
      volume: 1.5,
      is_live: false,
      rate: 1,
      zoom: 1,
      sync_offset: "",
      loop_start: 0,
      loop_end: 100,
      has_effects: false,
      list_place: "3/12",
    },
    {
      mode: "video",
      is_active: false,
      position_ms: 0,
      length_ms: 60_000,
      still_text: null,
      is_waiting: false,
    },
    rules.value,
  );

  expect(answer.ok).toBe(true);
  if (!answer.ok) return;
  expect(answer.value.marks.map((mark) => mark.kind)).toEqual([
    "paused",
    "loud",
    "list_place",
  ]);
  expect(answer.value.marks[1].text).toBe("150%");
  expect(answer.value.has_trace).toBe(true);
  expect(answer.value.is_line).toBe(false);
});

test("the wheel accumulates to whole notches and names the sequence", () => {
  if (!moduleReachableFromTestFile()) return;

  const start: WheelNotchState = { rest: 0, turned: null, last_ms: null };
  const first = wheelNotches(start, {
    delta_x: 0,
    delta_y: 20,
    delta_mode: "points",
    modifiers: {},
    timestamp_ms: 0,
  });
  expect(first.ok).toBe(true);
  if (!first.ok) return;
  expect(first.value.notches).toBe(0);
  expect(first.value.sequence).toBe("Wheel-Down");

  const second = wheelNotches(first.value.state, {
    delta_x: 0,
    delta_y: 30,
    delta_mode: "points",
    modifiers: {},
    timestamp_ms: 16,
  });
  expect(second.ok).toBe(true);
  if (!second.ok) return;
  expect(second.value.notches).toBe(1);

  // A line-based wheel is one notch per line.
  const line = wheelNotches(start, {
    delta_x: 0,
    delta_y: -1,
    delta_mode: "lines",
    modifiers: { shift: true },
    timestamp_ms: 0,
  });
  expect(line.ok).toBe(true);
  if (line.ok) {
    expect(line.value.notches).toBe(1);
    expect(line.value.sequence).toBe("Shift+Wheel-Up");
  }
});

test("upstream's default mouse bindings are all there and nothing else is", () => {
  if (!moduleReachableFromTestFile()) return;

  const bindings = mouseBindings();
  expect(bindings.ok).toBe(true);
  if (!bindings.ok) return;

  expect(bindings.value.bindings.map((entry) => entry.sequence)).toEqual([
    "Click",
    "Double Click",
    "Wheel-Up",
    "Wheel-Down",
    "Shift+Wheel-Up",
    "Shift+Wheel-Down",
    "Ctrl+Wheel-Up",
    "Ctrl+Wheel-Down",
    "Middle-Drag",
    "Ctrl+Drag",
  ]);

  const click = mouseAction("Click");
  expect(click.ok).toBe(true);
  if (click.ok) expect(click.value).toEqual({ kind: "play_pause" });

  const double = mouseAction("Double Click");
  if (double.ok) expect(double.value).toEqual({ kind: "single_mode" });

  const seek = mouseAction("Shift+Wheel-Down");
  if (seek.ok) expect(seek.value).toEqual({ kind: "seek_percent", percent: 5 });

  for (const unbound of ["Back-Click", "Forward-Click", "Middle-Click", "Right-Click"]) {
    const answer = mouseAction(unbound);
    expect(answer.ok).toBe(true);
    if (answer.ok) expect(answer.value).toBe(null);
  }
});

test("the two guards turn off their own events and no others", () => {
  if (!moduleReachableFromTestFile()) return;

  const off = { disable_mouse_click_events: true, disable_mouse_wheel_events: false };
  expect(isMouseEventEnabled(off, "click")).toBe(false);
  expect(isMouseEventEnabled(off, "wheel")).toBe(true);
  expect(isMouseEventEnabled(off, "aux")).toBe(true);

  const none = { disable_mouse_click_events: false, disable_mouse_wheel_events: false };
  expect(isMouseEventEnabled(none, "click")).toBe(true);
});

test("the times read like upstream's", () => {
  if (!moduleReachableFromTestFile()) return;

  expect(progressTxt(0, 0)).toBe("0:00");
  expect(progressTxt(83_000, 240_000)).toBe("01:23 / 04:00");
  expect(progressTxt(3_600_000, 5_400_000)).toBe("01:00:00 / 01:30:00");
  expect(timeTxt(65)).toBe("01:05");
  expect(timeTxt(5, 30)).toBe("0:05");
});

test("the legacy settings migrate the way upstream migrates them", () => {
  if (!moduleReachableFromTestFile()) return;

  const disabled = overlayFromLegacy(true, null);
  expect(disabled.ok).toBe(true);
  if (disabled.ok) {
    expect(disabled.value.overlay_show).toBe("never");
    expect(disabled.value.show_overlay_border).toBe(false);
  }

  const neverHidden = overlayFromLegacy(false, false);
  if (neverHidden.ok) expect(neverHidden.value.overlay_show).toBe("always");

  // `null` is a setting the playlist never had, which is not `false`.
  const neither = overlayFromLegacy(null, null);
  if (neither.ok) expect(Object.keys(neither.value)).toEqual([]);
});

test("the overlay state the reducer works on is the one the UI sends", () => {
  if (!moduleReachableFromTestFile()) return;

  const state: OverlayState = {
    is_up: false,
    is_trace: false,
    is_rest_used: false,
    is_pointer_on_cell: true,
    is_on_controls: false,
    delay_deadline_ms: 1_300,
    hide_deadline_ms: null,
    away_since_ms: null,
  };
  const rules: OverlayRules = DEFAULT_RULES;

  // The controller's own shape round-trips through the bridge unchanged.
  const answer = JSON.parse(
    OverlayEngine.reduce(
      JSON.stringify(state),
      JSON.stringify({ type: "pointer_leave" }),
      1_500,
      JSON.stringify(rules),
      false,
    ),
  ) as {
    ok: boolean;
    value: { is_pointer_on_cell: boolean; away_since_ms: number };
  };
  expect(answer.ok).toBe(true);
  expect(answer.value.is_pointer_on_cell).toBe(false);
  expect(answer.value.away_since_ms).toBe(1_500);
});

// ------------------------------------------------- the controller, wired

test("Mini's seek line obeys the playlist's seek_bar part", () => {
  if (!moduleReachableFromTestFile()) return;

  const keepsBar = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions: recordingActions().actions,
  });
  keepsBar.setSize(140, 80);
  expect(keepsBar.tier()).toBe("mini");
  expect(keepsBar.hasSeekLine()).toBe(true);

  // The playlist turned the bar off: Mini has no line either
  // (`_sync_seek_line`'s `_has_bar_part`, `video_overlay.py:1324-1335`).
  const withoutBar = createCellOverlayController({
    settings: {
      ...DEFAULT_SETTINGS,
      overlay_parts: DEFAULT_SETTINGS.overlay_parts.filter((part) => part !== "seek_bar"),
    },
    actions: recordingActions().actions,
  });
  withoutBar.setSize(140, 80);
  expect(withoutBar.tier()).toBe("mini");
  expect(withoutBar.hasSeekLine()).toBe(false);
  // The rest of Mini is untouched by that setting.
  expect(withoutBar.parts()).toContain("play_pause");
});

test("the picture pans only when the shell grants it, and a Ctrl-drag is not a pan", () => {
  if (!moduleReachableFromTestFile()) return;

  const off = recordingActions();
  const defaulted = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions: off.actions,
  });
  defaulted.setSize(600, 320);
  defaulted.setCell(playingCell({ zoom: 2 }));
  defaulted.panStart({ origin: { x: 0, y: 0 }, modifiers: {} });
  defaulted.panEnd({ cancelled: false, translation: { x: 30, y: 0 } });
  expect(off.calls.filter((call) => call.name === "pan")).toEqual([]);

  const on = recordingActions();
  const granted = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions: on.actions,
    input: { isPanEnabled: true },
  });
  granted.setSize(600, 320);
  granted.setCell(playingCell({ zoom: 2 }));

  granted.panStart({ origin: { x: 0, y: 0 }, modifiers: {} });
  granted.panEnd({ cancelled: false, translation: { x: 30, y: 0 } });
  expect(on.calls.filter((call) => call.name === "pan")).toEqual([
    { name: "pan", value: 30 },
  ]);

  // A cancelled drag never pans, and Ctrl-drag is the zoom selection.
  granted.panStart({ origin: { x: 0, y: 0 }, modifiers: {} });
  granted.panEnd({ cancelled: true, translation: { x: 30, y: 0 } });
  granted.panStart({ origin: { x: 0, y: 0 }, modifiers: { control: true } });
  granted.panEnd({ cancelled: false, translation: { x: 30, y: 0 } });
  expect(on.calls.filter((call) => call.name === "pan")).toHaveLength(1);
});

test("a pinch zooms about the pointer or the centre as the playlist asks", () => {
  if (!moduleReachableFromTestFile()) return;

  const centre = recordingActions();
  const about = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions: centre.actions,
  });
  about.setSize(600, 320);
  about.setCell(playingCell({ zoom: 1 }));
  about.pinch({ delta: 0.1, position: { x: 30, y: 40 } });
  expect(centre.calls.filter((call) => call.name === "zoom")).toEqual([
    { name: "zoom", value: 1.1, focus: { x: 0.5, y: 0.5 } },
  ]);

  const atPointer = recordingActions();
  const focused = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions: atPointer.actions,
    input: { zoomToCursor: true },
  });
  focused.setSize(600, 320);
  focused.setCell(playingCell({ zoom: 1 }));
  focused.pinch({ delta: 0.1, position: { x: 30, y: 40 } });
  expect(atPointer.calls.filter((call) => call.name === "zoom")).toEqual([
    { name: "zoom", value: 1.1, focus: { x: 30, y: 40 } },
  ]);
});

test("the controller settles the overlay through the reducer", () => {
  if (!moduleReachableFromTestFile()) return;

  const controller = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions: recordingActions().actions,
  });
  controller.setSize(600, 320);
  controller.setCell(playingCell());

  // The pointer starts the show delay; nothing else is pending.
  controller.pointerEnter({ x: 10, y: 10 });
  expect(controller.peekState().delay_deadline_ms).not.toBe(null);

  controller.settle();
  expect(controller.peekState().delay_deadline_ms).toBe(null);
  expect(controller.peekState().hide_deadline_ms).toBe(null);
  expect(controller.peekState().is_up).toBe(false);
});

test("the seek bar's preview is throttled and its release commits", () => {
  if (!moduleReachableFromTestFile()) return;

  const { actions, calls } = recordingActions();
  const controller = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions,
  });

  controller.seekPreview(1_000);
  controller.seekPreview(1_050);
  controller.seekPreview(1_100);
  expect(
    calls.filter((call) => call.name === "preview_seek").map((call) => call.value),
  ).toEqual([1_000, 1_100]);

  controller.seekCommit(1_200);
  expect(calls.at(-1)).toEqual({ name: "seek", value: 1_200 });

  // The commit resets the throttle, so the next drag's first move previews.
  controller.seekPreview(1_300);
  expect(calls.at(-1)).toEqual({ name: "preview_seek", value: 1_300 });

  // The volume bar never seeks.
  controller.setVolumePercent(150);
  expect(calls.filter((call) => call.name === "seek")).toHaveLength(1);
  expect(calls.at(-1)).toEqual({ name: "volume", value: 100 });
});

test("the bars' Slider handlers reach the controller and only their own action", () => {
  const { actions, calls } = recordingActions();
  const controller = createCellOverlayController({
    settings: DEFAULT_SETTINGS,
    actions,
  });

  // The volume bar's move: clamped to the playlist's cap, and nothing else.
  volumeChanged(controller, 140);
  expect(calls).toEqual([{ name: "volume", value: 100 }]);

  // The seek bar's preview and landing.
  seekPreviewChanged(controller, 1_000);
  seekCommitChanged(controller, 1_200);
  expect(calls.filter((call) => call.name === "preview_seek")).toEqual([
    { name: "preview_seek", value: 1_000 },
  ]);
  expect(calls.filter((call) => call.name === "seek")).toEqual([
    { name: "seek", value: 1_200 },
  ]);

  // Neither bar's handler seeks relatively or pans.
  expect(calls.filter((call) => call.name === "seek_relative")).toHaveLength(0);
  expect(calls.filter((call) => call.name === "pan")).toHaveLength(0);
});

// ------------------------------------------------------------ pure helpers

test("zoom steps climb upstream's rungs and stop at the ends", () => {
  // Ten-percent rungs of the whole picture (`playlist/zoom_step` 10).
  expect(zoomStepped(1, 1)).toBe(1.1);
  expect(zoomStepped(1.1, 1)).toBe(1.2);
  expect(zoomStepped(1.2, -1)).toBe(1.1);
  expect(zoomStepped(1, -1)).toBe(MIN_ZOOM);
  expect(zoomStepped(MAX_ZOOM, 1)).toBe(MAX_ZOOM);
  expect(zoomStepped(MAX_ZOOM, -1)).toBe(9.9);

  // A scale off the rungs (a selection zoom) rounds to the nearest one.
  expect(zoomStepped(1.53, 1)).toBe(1.6);
  expect(zoomStepped(9.9, 1)).toBe(MAX_ZOOM);
});

test("a scrub preview is throttled to a tenth of a second", () => {
  // Under the window: dropped, so a drag does not flood the engine with seeks
  // it will overtake (`SCRUB_PREVIEW_MS`, 100).
  expect(isNewScrubPreview(1_000, 1_099)).toBe(false);
  expect(isNewScrubPreview(1_000, 1_050)).toBe(false);
  // At the window, and either way, it is a new preview.
  expect(isNewScrubPreview(1_000, 1_100)).toBe(true);
  expect(isNewScrubPreview(1_100, 1_000)).toBe(true);
});

test("a wheel's percentage becomes a seek in milliseconds", () => {
  expect(seekMsForPercent(1, 240_000)).toBe(2_400);
  expect(seekMsForPercent(-5, 240_000)).toBe(-12_000);
  // No length yet: no seek, never a NaN or an Infinity.
  expect(seekMsForPercent(1, 0)).toBe(0);
});

test("the volume is clamped to what the video allows", () => {
  expect(clampVolumePercent(120, 100)).toBe(100);
  expect(clampVolumePercent(120, 150)).toBe(120);
  expect(clampVolumePercent(-5, 150)).toBe(0);
});

test("the trace line's fill is a clamped fraction", () => {
  expect(lineWidth(0, 60_000)).toBe(0);
  expect(lineWidth(30_000, 60_000)).toBe(50);
  expect(lineWidth(90_000, 60_000)).toBe(100);
  expect(lineWidth(1_000, 0)).toBe(0);
});

test("a mark says what it is when it has no text of its own", () => {
  expect(markLabel({ kind: "paused", text: "" })).toBe("Paused");
  expect(markLabel({ kind: "sound_on", text: "" })).toBe("Sound on");
  expect(markLabel({ kind: "loud", text: "150%" })).toBe("150%");
  expect(markLabel({ kind: "list_place", text: "3/12" })).toBe("3/12");
});

test("a slider's value is one number, whichever shape it reports", () => {
  expect(asNumber(42)).toBe(42);
  expect(asNumber([7, 9])).toBe(7);
});

test("a double click never first fires the single click", async () => {
  const calls: string[] = [];
  const timer = createClickTimer({
    onSingleClick: () => calls.push("single"),
    onDoubleClick: () => calls.push("double"),
    delayMs: 40,
  });

  timer.press(1);
  timer.press(2);
  // The window is 40 ms here; waiting past it proves nothing followed.
  await new Promise((resolve) => setTimeout(resolve, 120));

  expect(calls).toEqual(["double"]);
  expect(timer.isPending()).toBe(false);
});

test("a single click fires once the window is out, and cancel drops it", async () => {
  const calls: string[] = [];
  const make = () =>
    createClickTimer({
      onSingleClick: () => calls.push("single"),
      onDoubleClick: () => calls.push("double"),
      delayMs: 40,
    });

  const timer = make();
  timer.press(1);
  expect(timer.isPending()).toBe(true);
  await new Promise((resolve) => setTimeout(resolve, 120));
  expect(calls).toEqual(["single"]);

  const cancelled = make();
  cancelled.press(1);
  cancelled.cancel();
  await new Promise((resolve) => setTimeout(resolve, 120));
  // The cancelled click never ran: still the one before it.
  expect(calls).toEqual(["single"]);
});

test("a triple click is not a second double click, and a keyboard press is at once", () => {
  const calls: string[] = [];
  const timer = createClickTimer({
    onSingleClick: () => calls.push("single"),
    onDoubleClick: () => calls.push("double"),
    delayMs: 40,
  });

  timer.press(3);
  expect(calls).toEqual([]);

  // `clickCount: 0` is a keyboard press (Enter/Space) or an assistive
  // technology's default action: nothing is coming after it.
  timer.press(0);
  expect(calls).toEqual(["single"]);

  expect(DOUBLE_CLICK_WINDOW_MS).toBe(500);
});
