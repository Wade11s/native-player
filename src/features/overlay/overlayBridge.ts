// The TSX side of `player-core`'s `OverlayEngine` (P1.6, issue #12): the
// types the Rust module answers with, and thin functions that read them.
//
// Three rules shape this file:
//
// 1. **No module call at import time.** `nsh test` opens an app for every test
//    file in a chunk, and importing a feature must never reach into Rust
//    beyond declaring what it needs.
// 2. **No throwing at the UI.** Every answer is `{ ok: true, … }` or
//    `{ ok: false, error }`; a settings map the playlist made odd, a bridge
//    that is not there, malformed JSON — all of them come back as a value,
//    and the caller falls back to the documented upstream defaults. An overlay
//    must never take a cell down with it.
// 3. **One source of truth for the defaults.** `DEFAULT_RULES` mirrors
//    upstream's `_default_settings` and `Overlay.test.tsx` asserts it equal to
//    `OverlayEngine.defaultRules()`, so a drift between the two fails a test
//    rather than showing up as a wrong overlay on a real playlist.
//
// Units: every time is milliseconds, every size is logical points, and
// `opacity` is a percentage exactly as upstream stores it (`overlay_opacity`,
// 0–100) — the *style* opacity is that over 100, computed where it is used.

import { OverlayEngine } from "player-core";

/** When a cell's overlay shows (`OverlayShow`). */
export type OverlayShowKind = "pointer" | "always" | "never";

/** A part of the overlay a playlist can leave out (`OverlayPart`). */
export type OverlayPartKind =
  | "title"
  | "list_place"
  | "size"
  | "parameters"
  | "close"
  | "play_pause"
  | "previous_next"
  | "time"
  | "seek_bar"
  | "volume";

/** A mark a cell keeps with its controls gone (`OverlayMark`). */
export type OverlayMarkKind =
  | "paused"
  | "sound_on"
  | "loud"
  | "live"
  | "speed"
  | "zoomed"
  | "sync_offset"
  | "loop"
  | "effects"
  | "list_place";

/** What the cell shows, which says what it offers (`OverlayMode`). */
export type OverlayModeKind = "video" | "stopped" | "loading" | "held" | "error";

/** The four size-adaptive layouts (`OverlayTier`). */
export type OverlayTierKind = "mini" | "strip" | "compact" | "full";

/** The 13 playlist settings a cell's overlay is made of, key prefixes
 * dropped — the shape `OverlayEngine.rulesFromSettings` reads. */
export interface OverlaySettingsInput {
  overlay_show: OverlayShowKind;
  overlay_delayed: boolean;
  overlay_delay: number;
  overlay_timeout: number;
  overlay_keep_pointed: boolean;
  overlay_fade: boolean;
  overlay_on_load: boolean;
  overlay_line: boolean;
  overlay_marks: boolean;
  overlay_marks_shown: OverlayMarkKind[];
  overlay_opacity: number;
  overlay_parts: OverlayPartKind[];
  show_overlay_border: boolean;
}

/** What the overlay does, read from the settings (`OverlayRules`). */
export interface OverlayRules {
  show: OverlayShowKind;
  delay_ms: number;
  timeout_s: number;
  is_kept_pointed: boolean;
  is_fade: boolean;
  is_on_load: boolean;
  is_line: boolean;
  is_marks: boolean;
  mark_kinds: OverlayMarkKind[];
  opacity: number;
  parts: OverlayPartKind[];
  is_border: boolean;
  is_always: boolean;
  is_never: boolean;
  is_on_pointer: boolean;
}

/** One mark to draw. */
export interface StatusMark {
  kind: OverlayMarkKind;
  text: string;
}

/** One cell's overlay state over time (`OverlayState`), as the Rust reducer
 * keeps it. Plain numbers and booleans only: it is handed back on every
 * call. */
export interface OverlayState {
  is_up: boolean;
  is_trace: boolean;
  is_rest_used: boolean;
  is_pointer_on_cell: boolean;
  is_on_controls: boolean;
  delay_deadline_ms: number | null;
  hide_deadline_ms: number | null;
  away_since_ms: number | null;
  /** What the reducer asks the controller to wake up for next (the bridge
   * adds it to the answer; the Rust struct does not hold it). */
  next_deadline_ms?: number | null;
}

/** The state a cell's overlay starts at (mirror of `OverlayState::default`). */
export const INITIAL_OVERLAY_STATE: OverlayState = {
  is_up: false,
  is_trace: false,
  is_rest_used: false,
  is_pointer_on_cell: false,
  is_on_controls: false,
  delay_deadline_ms: null,
  hide_deadline_ms: null,
  away_since_ms: null,
};

/** The buffering detector's memory (`StallState`). */
export interface StallState {
  last_time_ms: number | null;
  is_waiting: boolean;
  deadline_ms: number | null;
}

/** What the marks are read from (`CellMarkState`). */
export interface CellMarkState {
  mode: OverlayModeKind;
  is_playing: boolean;
  is_pausable: boolean;
  is_heard: boolean;
  volume: number;
  is_live: boolean;
  rate: number;
  zoom: number;
  sync_offset: string;
  loop_start: number;
  loop_end: number;
  has_effects: boolean;
  list_place: string | null;
}

/** What decides whether anything stays with the controls gone
 * (`TraceState`). */
export interface TraceState {
  /** What the cell shows: the line is drawn only over a `video`
   * (`_is_line_shown_alone`, `video_overlay.py:1228-1237`). */
  mode: OverlayModeKind;
  is_active: boolean;
  position_ms: number;
  length_ms: number;
  still_text: string | null;
  is_waiting: boolean;
}

/** The marks and what stays (`OverlayEngine.overlayTrace`). */
export interface TraceAnswer {
  marks: StatusMark[];
  has_trace: boolean;
  is_line: boolean;
  is_border: boolean;
}

/** A tier and the parts it shows (`OverlayEngine.layoutFor`). */
export interface LayoutAnswer {
  tier: OverlayTierKind;
  parts: string[];
  slack: number;
}

/** Which way a wheel turned (`WheelDirection`). */
export interface WheelDirection {
  is_vertical: boolean;
  is_positive: boolean;
  modifiers: string;
}

/** The wheel's leftover travel between events (`WheelNotchState`). */
export interface WheelNotchState {
  rest: number;
  turned: WheelDirection | null;
  last_ms: number | null;
}

/** What one wheel event came to (`WheelResult`). */
export interface WheelNotches {
  notches: number;
  direction: WheelDirection;
  restarted: boolean;
  state: WheelNotchState;
  /** The upstream sequence this turn names (`"Wheel-Down"`,
   * `"Ctrl+Wheel-Up"`), for the action lookup. */
  sequence: string;
}

/** What a mouse sequence runs (`MouseAction`). */
export type MouseAction =
  | { kind: "play_pause" }
  | { kind: "single_mode" }
  | { kind: "seek_percent"; percent: number }
  | { kind: "zoom_in" }
  | { kind: "zoom_out" }
  | { kind: "pan" }
  | { kind: "zoom_select" };

/** The two playlist flags that turn mouse events off (`MouseGuards`). */
export interface MouseGuards {
  disable_mouse_click_events: boolean;
  disable_mouse_wheel_events: boolean;
}

/** The modifiers as NSH reports them on a pointer or wheel event. */
export interface HeldModifiersInput {
  control?: boolean;
  alt?: boolean;
  shift?: boolean;
  meta?: boolean;
}

/**
 * Upstream's `_default_settings` for the 13 overlay keys, as rules.
 *
 * Kept as a constant so the overlay still works when the bridge cannot answer
 * (and so pure helpers can be tested without a module). `Overlay.test.tsx`
 * asserts it equals `OverlayEngine.defaultRules().rules`.
 */
export const DEFAULT_RULES: OverlayRules = {
  show: "pointer",
  delay_ms: 300,
  timeout_s: 3,
  is_kept_pointed: true,
  is_fade: true,
  is_on_load: false,
  is_line: false,
  is_marks: false,
  mark_kinds: ["paused", "sound_on", "loud", "zoomed", "sync_offset"],
  opacity: 70,
  parts: [
    "title",
    "list_place",
    "size",
    "parameters",
    "close",
    "play_pause",
    "previous_next",
    "time",
    "seek_bar",
    "volume",
  ],
  is_border: true,
  is_always: false,
  is_never: false,
  is_on_pointer: true,
};

/** The 13 settings at upstream's defaults. */
export const DEFAULT_SETTINGS: OverlaySettingsInput = {
  overlay_show: "pointer",
  overlay_delayed: true,
  overlay_delay: 0.3,
  overlay_timeout: 3,
  overlay_keep_pointed: true,
  overlay_fade: true,
  overlay_on_load: false,
  overlay_line: false,
  overlay_marks: false,
  overlay_marks_shown: [
    "paused",
    "sound_on",
    "loud",
    "zoomed",
    "sync_offset",
  ],
  overlay_opacity: 70,
  overlay_parts: [
    "title",
    "list_place",
    "size",
    "parameters",
    "close",
    "play_pause",
    "previous_next",
    "time",
    "seek_bar",
    "volume",
  ],
  show_overlay_border: true,
};

/** What a bridge call answers: a value, or why it could not. */
export type Answer<T> = { ok: true; value: T } | { ok: false; error: string };

/** Read one of the module's JSON answers. */
function readAnswer<T>(text: string): Answer<T> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    return { ok: false, error: `The overlay engine answered something that is not JSON: ${String(error)}` };
  }

  if (typeof parsed !== "object" || parsed === null) {
    return { ok: false, error: "The overlay engine answered something that is not an object" };
  }

  const record = parsed as Record<string, unknown>;
  if (record.ok !== true) {
    const error = typeof record.error === "string" ? record.error : "unknown error";
    return { ok: false, error };
  }

  // Every successful answer is `{ ok: true, value }`, payload and envelope
  // kept apart (a bound action, no bound action and an empty migration map
  // all read the same way).
  return { ok: true, value: record.value as T };
}

/** Call one of the module's functions, turning a missing module (or a throw
 * inside it) into the same `{ ok: false }` a bad answer gets. */
function call<T>(read: () => string): Answer<T> {
  let text: string;
  try {
    text = read();
  } catch (error) {
    return { ok: false, error: `The overlay engine is not reachable: ${String(error)}` };
  }

  return readAnswer<T>(text);
}

/** The rules from a playlist's 13 overlay settings. */
export function rulesFromSettings(
  settings: Partial<OverlaySettingsInput>,
): Answer<OverlayRules> {
  const merged = { ...DEFAULT_SETTINGS, ...settings };
  return call<OverlayRules>(() =>
    OverlayEngine.rulesFromSettings(JSON.stringify(merged)),
  );
}

/** The rules at upstream's defaults, read from Rust (so the two cannot
 * drift without a failing test). */
export function defaultRules(): Answer<OverlayRules> {
  const answer = call<{ settings: OverlaySettingsInput; rules: OverlayRules }>(() =>
    OverlayEngine.defaultRules(),
  );

  if (!answer.ok) return answer;
  return { ok: true, value: answer.value.rules };
}

/** Every setting key and its upstream default. */
export function settingKeys(): Answer<{ keys: { key: string; default: unknown }[] }> {
  return call(() => OverlayEngine.settingKeys());
}

/** The settings that replace "Disable overlay" and "Hide overlay after
 * timeout". `null` is a setting the playlist never had. */
export function overlayFromLegacy(
  isDisabled: boolean | null,
  isHiddenOnTimeout: boolean | null,
): Answer<Partial<OverlaySettingsInput>> {
  return call<Partial<OverlaySettingsInput>>(() =>
    OverlayEngine.overlayFromLegacy(isDisabled, isHiddenOnTimeout),
  );
}

/** The layout for a cell of this size, coming from the one it has. */
export function layoutFor(
  width: number,
  height: number,
  current: OverlayTierKind | null,
): Answer<LayoutAnswer> {
  return call<LayoutAnswer>(() => OverlayEngine.layoutFor(width, height, current));
}

/** Apply one overlay event to the state. */
export function reduceOverlay(
  state: OverlayState,
  event: unknown,
  nowMs: number,
  rules: OverlayRules,
  hasTrace: boolean,
): Answer<OverlayState> {
  return call<OverlayState>(() =>
    OverlayEngine.reduce(JSON.stringify(state), JSON.stringify(event), nowMs, JSON.stringify(rules), hasTrace),
  );
}

/** The state a cell's overlay starts at. */
export function defaultOverlayState(): Answer<OverlayState> {
  return call<OverlayState>(() => OverlayEngine.defaultState());
}

/** The marks and what stays with the controls gone. */
export function overlayTrace(
  cell: CellMarkState,
  trace: TraceState,
  rules: OverlayRules,
): Answer<TraceAnswer> {
  return call<TraceAnswer>(() =>
    OverlayEngine.overlayTrace(JSON.stringify(cell), JSON.stringify(trace), JSON.stringify(rules)),
  );
}

/** `"01:23 / 04:00"` — the time part. */
export function progressTxt(positionMs: number, lengthMs: number): string {
  try {
    return OverlayEngine.progressTxt(Math.round(positionMs), Math.round(lengthMs));
  } catch {
    return "0:00";
  }
}

/** One time laid out against a maximum (`"1:05"`). */
export function timeTxt(seconds: number, maxSeconds: number | null = null): string {
  try {
    return OverlayEngine.timeTxt(Math.round(seconds), maxSeconds);
  } catch {
    return "0:00";
  }
}

/** How many whole notches a wheel turn came to. */
export function wheelNotches(
  state: WheelNotchState,
  turn: {
    delta_x: number;
    delta_y: number;
    delta_mode: "lines" | "points";
    modifiers: HeldModifiersInput;
    timestamp_ms: number;
  },
): Answer<WheelNotches> {
  return call<WheelNotches>(() =>
    OverlayEngine.wheelNotches(JSON.stringify(state), JSON.stringify(turn)),
  );
}

/** The action a mouse sequence is bound to, or `null`. */
export function mouseAction(sequence: string): Answer<MouseAction | null> {
  return call<MouseAction | null>(() => OverlayEngine.mouseAction(sequence));
}

/** Every default sequence and its action. */
export function mouseBindings(): Answer<{
  bindings: { sequence: string; action: MouseAction }[];
}> {
  return call(() => OverlayEngine.mouseBindings());
}

/** Whether a click, a wheel turn or an auxiliary button reaches the cell. */
export function isMouseEventEnabled(
  guards: MouseGuards,
  kind: "click" | "wheel" | "aux",
): boolean {
  try {
    return OverlayEngine.isMouseEventEnabled(JSON.stringify(guards), kind);
  } catch {
    // No bridge: the guards are off by upstream default, so the events are
    // live. Failing open is the right way round for a pointer.
    return true;
  }
}

/** Apply one event to the buffering detector. */
export function reduceStall(
  state: StallState,
  event: unknown,
  context: {
    is_watched: boolean;
    ms_per_frame: number;
    rate: number;
    now_ms: number;
    /** Where the video's loop ends (`null`: no length yet). */
    loop_end_ms: number | null;
  },
): Answer<StallState> {
  return call<StallState>(() =>
    OverlayEngine.stallReduce(JSON.stringify(state), JSON.stringify(event), JSON.stringify(context)),
  );
}

/** The strings the shell needs to name modes and tiers, from Rust. */
export function describe(): Answer<{
  modes: string[];
  shows: string[];
  tiers: string[];
  delta_modes: string[];
}> {
  return call(() => OverlayEngine.describe());
}

/** The style opacity an `overlay_opacity` percentage means (clamped). */
export function opacityOf(rules: OverlayRules): number {
  const percent = Number.isFinite(rules.opacity) ? rules.opacity : 70;
  return Math.min(100, Math.max(0, percent)) / 100;
}
