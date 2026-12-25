// One cell's overlay controller (P1.6, issue #12): the object a grid creates
// per cell and keeps for as long as the cell lives. It owns
//
// - **which tier** the cell's overlay is in (from its size, through Rust's
//   `layoutFor`, with upstream's 16 px slack),
// - **whether it is up** and what stays when it is not (through Rust's
//   `reduce`, on deadlines this file schedules),
// - **the marks and the line** (through Rust's `overlayTrace`),
// - **the buffering spinner** (through Rust's `stallReduce`),
// - **the pointer's meaning**: single click, double click, wheel, pinch, pan,
//   each through Rust's default sequence bindings and wheel accumulator.
//
// It touches no engine: every effect goes out through `actions`, the typed
// callback contract in `CellOverlayActions`, which the shell wires to
// `PlayerEngine` (`src/engine/engineStore.ts`'s command surface). That is what
// keeps the overlay testable with simulated cell states and no video at all.
//
// Time: `Date.now()` for the moment an event arrived, and one `setTimeout` for
// the next deadline the Rust reducer asks for. A `nsh test` `clock` moves both
// (`open(..., { clock })` mocks the wall clock, `app.clock.runFor` advances it
// with the timers), so a 300 ms delay, a 3 s timeout and a 500 ms leave are all
// proved without waiting. The controller never sleeps and never polls.

import { type Accessor, signal } from "nsh";
import {
  type CellMarkState,
  type HeldModifiersInput,
  type MouseAction,
  type MouseGuards,
  type OverlayMarkKind,
  type OverlayModeKind,
  type OverlayPartKind,
  type OverlayRules,
  type OverlaySettingsInput,
  type OverlayState,
  type OverlayTierKind,
  type StallState,
  type StatusMark,
  type TraceState,
  DEFAULT_RULES,
  INITIAL_OVERLAY_STATE,
  isMouseEventEnabled,
  layoutFor,
  mouseAction,
  opacityOf,
  overlayTrace,
  reduceOverlay,
  reduceStall,
  rulesFromSettings,
  progressTxt,
  wheelNotches,
  type WheelNotchState,
} from "./overlayBridge";
import {
  clampVolumePercent,
  isNewScrubPreview,
  seekMsForPercent,
  zoomStepped,
  type Point,
} from "./cellInput";
import { createClickTimer } from "./clickTimer";

/** The parts the four tiers show (`layout_for`'s `parts`), plus Mini's seek
 * line, which is not an `OverlayPart`. */
export interface TierView {
  tier: OverlayTierKind;
  /** The parts the size allows, in declaration order. */
  parts: OverlayPartKind[];
  /** Mini: the seek line along the bottom edge instead of a bar. */
  hasSeekLine: boolean;
}

/** What the cell's video is doing — the shell's state, pushed in. Every field
 * the overlay reads is here; none of them is read back from an engine. */
export interface CellOverlayState {
  /** The cell has a video loaded and playing. */
  mode: OverlayModeKind;
  /** The video's name (for the title part). */
  title: string;
  isPlaying: boolean;
  /** A still image or a stopped cell is not pausable. */
  isPausable?: boolean;
  isMuted?: boolean;
  hasAudio?: boolean;
  /** The volume multiplier: `1.0` is 100 %, up to `volumeMax / 100`. */
  volume?: number;
  isLive?: boolean;
  rate?: number;
  zoom?: number;
  syncOffsetText?: string;
  /** The A-B loop, in percent. */
  loopStart?: number;
  loopEnd?: number;
  hasEffects?: boolean;
  /** Where in its list the cell is (`"3/12"`). */
  listPlace?: string | null;
  /** Where the video is, and how long it is. */
  positionMs: number;
  lengthMs: number;
  /** A still image's caption, or another caption over the picture. */
  stillText?: string | null;
  /** The frame interval, for the buffering rule's 2.5-frame floor. */
  msPerFrame?: number;
  /** The cell is the active one (its border shows, `show_overlay_border`). */
  isActive?: boolean;
  /** The load failed, and what it said. */
  errorMessage?: string | null;
  /** A notice to show over the cell without blocking it — the streaming
   * refusal (`Library`'s `STREAMING_UNSUPPORTED_MESSAGE`) or a general
   * warning. Empty for none. */
  notice?: string | null;
  /** Previous/next exist in the cell's list. */
  canGoPrevious?: boolean;
  canGoNext?: boolean;
}

/** The state a cell starts in before the shell has said anything. */
export const EMPTY_CELL_STATE: CellOverlayState = {
  mode: "stopped",
  title: "",
  isPlaying: false,
  positionMs: 0,
  lengthMs: 0,
};

/**
 * What the overlay does, as callbacks the shell wires to the engine.
 *
 * Only six are required: play/pause, close, previous, next, seek and volume
 * are the overlay's own furniture. The rest are optional on purpose — a part
 * whose callback is absent is not rendered, so a shell that has no parameters
 * dialog yet (P2.2) shows no Parameters button rather than a dead one.
 */
export interface CellOverlayActions {
  /** Play or pause this cell (`Play / Pause`, `params/actions.py:115-123`). */
  onPlayPause(): void;
  /** Close the video in this cell (`close_video`). */
  onClose(): void;
  /** The previous file of the cell's list. */
  onPrevious(): void;
  /** The next file of the cell's list. */
  onNext(): void;
  /** Seek to an absolute position, in milliseconds. */
  onSeek(positionMs: number): void;
  /** Seek by a delta, in milliseconds (the wheel's percentages). */
  onSeekRelative(deltaMs: number): void;
  /** Set the volume, in percent (0..`volumeMax`). */
  onVolume(percent: number): void;
  /** Mute or unmute. */
  onMuteToggle(): void;
  /** Enter or leave Single Mode (the double click's default,
   * `params/actions.py:129-138`). */
  onSingleMode(): void;
  /** The parameters dialog (P2.2): the part is hidden without it. */
  onParameters?(): void;
  /** The next cell size step (P1.4's layout): hidden without it. */
  onSizeStep?(): void;
  /** Zoom the picture to `scale`, about `focus` in the cell's points. */
  onZoom?(scale: number, focus: Point): void;
  /** Move the picture within its cell, by the drag's translation. */
  onPan?(translation: Point): void;
  /** The load failed: try again. */
  onRetry?(): void;
  /** Show the error's details (the dialog mirrors `error_details.py`). */
  onErrorDetails?(): void;
  /** A right click, at the pointer (P1.7's cell menu). */
  onContextMenu?(position: Point): void;
  /** A seek the pointer is still dragging: a preview, not the landing. */
  onPreviewSeek?(positionMs: number): void;
}

/** The playlist's input settings the overlay obeys. */
export interface CellInputSettings {
  /** `playlist/disable_mouse_click_events`: clicks do nothing on the video. */
  disableMouseClickEvents?: boolean;
  /** `playlist/disable_mouse_wheel_events`: wheel turns do nothing. */
  disableMouseWheelEvents?: boolean;
  /** `video_defaults/volume_max`: 100, 150 or 200. */
  volumeMax?: number;
  /** `video_defaults/zoom_to_cursor`: zoom about the pointer, not the centre. */
  zoomToCursor?: boolean;
  /** Whether the pointer may pan the picture while zoomed (upstream's
   * `GESTURE_PAN` is middle-drag, which needs no threshold).
   *
   * Off by default, and opt-in: NSH's `PanEvent` reports no button
   * (`.nsh/types/nsh/types.d.ts` `PanEvent` — `cancelled`, `origin`,
   * `translation`, `velocity`), so a drag cannot be told from the
   * drag-to-reorder of P1.4 by its button. A shell that wants the picture to
   * pan grants it here and keeps the two apart itself. */
  isPanEnabled?: boolean;
}

export interface CellOverlayControllerOptions {
  /** The 13 playlist overlay settings. */
  settings: OverlaySettingsInput;
  /** What the overlay's controls do. */
  actions: CellOverlayActions;
  /** The input flags (defaults: all off, `volume_max` 100). */
  input?: CellInputSettings;
  /** The moment, in milliseconds (default `Date.now`; a test can pin it). */
  now?: () => number;
  /** Called when the Rust bridge could not answer, so a shell can log it once
   * instead of silently drawing the defaults. */
  onBridgeError?: (message: string) => void;
}

/** What a grid keeps per cell. */
export interface CellOverlayController {
  /** The rules it runs on. */
  readonly rules: OverlayRules;
  /** The overlay's controls are shown. */
  readonly isUp: Accessor<boolean>;
  /** Only what stays of it is shown (line, marks, border, spinner). */
  readonly isTrace: Accessor<boolean>;
  /** The size-adaptive layout it is in. */
  readonly tier: Accessor<OverlayTierKind>;
  /** The parts that layout shows, in declaration order. */
  readonly parts: Accessor<OverlayPartKind[]>;
  /** Mini: the seek line replaces the bar. */
  readonly hasSeekLine: Accessor<boolean>;
  /** The marks it shows with its controls gone, in display order. */
  readonly marks: Accessor<StatusMark[]>;
  /** The position line is wanted (`overlay_line`, with a length). */
  readonly isLine: Accessor<boolean>;
  /** The active cell's border is wanted (`show_overlay_border`). */
  readonly isBorder: Accessor<boolean>;
  /** Time standing still while playing: the buffering spinner. */
  readonly isWaiting: Accessor<boolean>;
  /** The cell's list has a file before this one. */
  readonly canGoPrevious: Accessor<boolean>;
  /** And after it. */
  readonly canGoNext: Accessor<boolean>;
  /** The shell gave the error state something to try again with. */
  readonly canRetry: Accessor<boolean>;
  /** The title text the overlay prints. */
  readonly title: Accessor<string>;
  /** `"01:23 / 04:00"`. */
  readonly progressText: Accessor<string>;
  /** The style opacity, from `overlay_opacity` (0..1). */
  readonly opacity: number;
  /** How long a fade takes, in milliseconds (0 when `overlay_fade` is off). */
  readonly fadeMs: number;
  /** The volume cap the playlist allows (100, 150 or 200). */
  readonly volumeMax: number;
  /** The shell gave the overlay a parameters dialog (P2.2). */
  canParameters(): boolean;
  /** The shell gave the overlay a cell-size step (P1.4's layout). */
  canSizeStep(): boolean;
  /** Play or pause this cell. */
  playPause(): void;
  /** The previous file of the cell's list. */
  previous(): void;
  /** The next file of the cell's list. */
  next(): void;
  /** Mute or unmute. */
  toggleMute(): void;
  /** The next cell size step. */
  sizeStep(): void;
  /** Open the parameters dialog. */
  parameters(): void;

  /** The cell's frame changed: pick its tier. */
  setSize(width: number, height: number): void;
  /** The cell's video state changed (from the shell's engine store). */
  setCell(state: CellOverlayState): void;

  /** The pointer arrived on the cell (`onMouseEnter`), where it is. */
  pointerEnter(position?: Point): void;
  /** The pointer moved over the cell (`onMouseMove`), where it is now. The
   * position matters: a "move" to the same place (the platform reports one
   * when what is under a still pointer changes) is not the pointer resting
   * again, and must not revive a click's spent rest. */
  pointerMove(position?: Point): void;
  /** The pointer left the cell (`onMouseLeave`). */
  pointerLeave(): void;
  /** The pointer came onto the overlay's controls, where it is (in the root
   * view's points, as `onMouseEnter` reports it). */
  controlsEnter(position?: Point): void;
  /** The pointer left the overlay's controls. */
  controlsLeave(): void;
  /** Something on the cell was pressed (a control, or the video area). */
  notePress(): void;

  /** A left press on the hit layer, with `PressEvent.clickCount`. */
  press(clickCount: number): void;
  /** A wheel turn over the cell. */
  wheel(turn: {
    delta: Point;
    deltaMode: "lines" | "points";
    modifiers: HeldModifiersInput;
    position: Point;
  }): void;
  /** A non-primary button (`onAuxClick`). */
  aux(event: { button: string; position: Point }): void;
  /** A trackpad pinch (`onPinch`). */
  pinch(event: { delta: number; position: Point }): void;
  /** A drag started (`onPanStart`): middle-drag pans, Ctrl-drag zooms. */
  panStart(event: { origin: Point; modifiers: HeldModifiersInput }): void;
  /** The drag ended (`onPanEnd`), with how far it moved. */
  panEnd(event: { cancelled: boolean; translation: Point }): void;
  /** A right click (`onContextMenu`). */
  contextMenu(event: { position: Point }): void;
  /** Try the failed load again (the error state's Retry). */
  retry(): void;
  /** Nothing is going on any more: settle the overlay where it stands
   * (upstream `settle_overlay`, `video_block.py:1705-1720`). */
  settle(): void;
  /** Close the video in this cell (the overlay's Close, and the error's). */
  close(): void;
  /** A slider drag on the seek bar: preview while moving. */
  seekPreview(positionMs: number): void;
  /** The seek bar's drag ended: land on this position. */
  seekCommit(positionMs: number): void;
  /** The volume slider moved: 0..100 of what the video allows. */
  setVolumePercent(percent: number): void;

  /** The reducer's state as it stands, for diagnostics and tests (never a
   * signal: the overlay's own bindings read the accessors above). */
  peekState(): OverlayState;
  /** Drop every timer (the cell is going away). A pending single click is
   * dropped with them, and every later call is inert: a disposed controller
   * never calls the shell back. Calling it twice is harmless. */
  dispose(): void;
}

/** The zoom the wheel's `Zoom In`/`Zoom Out` steps from. */
const ZOOM_WHEEL_FOCUS = { x: 0.5, y: 0.5 };

/**
 * Create one cell's overlay controller.
 *
 * Everything the controller decides is either Rust's (the timing reducer, the
 * tier, the marks, the wheel notches) or a pure function here; this object only
 * connects them to signals, timers and the shell's callbacks.
 */
export function createCellOverlayController(
  options: CellOverlayControllerOptions,
): CellOverlayController {
  const now = options.now ?? (() => Date.now());
  const input = options.input ?? {};
  const volumeMax = input.volumeMax ?? 100;

  // The rules, from Rust. A bridge that cannot answer falls back to the
  // documented upstream defaults rather than taking the cell down.
  const rulesAnswer = rulesFromSettings(options.settings);
  const rules: OverlayRules = rulesAnswer.ok ? rulesAnswer.value : DEFAULT_RULES;
  if (!rulesAnswer.ok) options.onBridgeError?.(rulesAnswer.error);

  const guards: MouseGuards = {
    disable_mouse_click_events: input.disableMouseClickEvents ?? false,
    disable_mouse_wheel_events: input.disableMouseWheelEvents ?? false,
  };

  const isUp = signal(false);
  const isTrace = signal(false);
  const tier = signal<OverlayTierKind>("full");
  const parts = signal<OverlayPartKind[]>([]);
  const hasSeekLine = signal(false);
  const marks = signal<StatusMark[]>([]);
  const isLine = signal(false);
  const isBorder = signal(false);
  const isWaiting = signal(false);
  const canGoPrevious = signal(false);
  const canGoNext = signal(false);
  const canRetry = signal(options.actions.onRetry !== undefined);
  const title = signal("");
  const progress = signal("0:00");

  let overlayState: OverlayState = { ...INITIAL_OVERLAY_STATE };
  let wheelState: WheelNotchState = { rest: 0, turned: null, last_ms: null };
  let stallState: StallState = { last_time_ms: null, is_waiting: false, deadline_ms: null };
  // Last position reported to the stall detector. Starts `null` (not 0) so the
  // first report of 0:00 counts as a move like upstream `note_time` (whose
  // `_last_time_ms` starts `None`).
  let lastNotedTimeMs: number | null = null;
  let cell: CellOverlayState = { ...EMPTY_CELL_STATE };
  let hasTrace = false;
  let tierNow: OverlayTierKind | null = null;
  let zoom = 1;
  let wakeTimer: number | null = null;
  let stallTimer: number | null = null;
  let disposed = false;
  let lastScrubMs = Number.NaN;
  let isPanning = false;
  let isZoomSelecting = false;
  // Where the pointer was, in the root view's points: the overlays' and the
  // controls' events are in different spaces, so only a page position can say
  // whether the pointer really moved (upstream compares the cursor's global
  // position for the same reason, `video_block_hover.py:70-81`).
  let lastPointer: Point | null = null;

  // The click splitter: one click plays/pauses, two enter/leave Single Mode,
  // and a pending click never outlives the cell.
  const clickTimer = createClickTimer({
    onSingleClick: () => {
      if (!isMouseEventEnabled(guards, "click")) return;
      options.actions.onPlayPause();
    },
    onDoubleClick: () => {
      if (!isMouseEventEnabled(guards, "click")) return;
      options.actions.onSingleMode();
    },
  });

  /** Report a bridge failure once, without interrupting the overlay. */
  const report = (answer: { ok: false; error: string } | { ok: true }) => {
    if (!answer.ok) options.onBridgeError?.(answer.error);
  };

  /** The cell's marks input, from the shell's state. */
  function markState(): CellMarkState {
    return {
      mode: cell.mode,
      is_playing: cell.isPlaying,
      is_pausable: cell.isPausable ?? true,
      is_heard: (cell.hasAudio ?? false) && !(cell.isMuted ?? false),
      volume: cell.volume ?? 1,
      is_live: cell.isLive ?? false,
      rate: cell.rate ?? 1,
      zoom: cell.zoom ?? zoom,
      sync_offset: cell.syncOffsetText ?? "",
      loop_start: cell.loopStart ?? 0,
      loop_end: cell.loopEnd ?? 100,
      has_effects: cell.hasEffects ?? false,
      list_place: cell.listPlace ?? null,
    };
  }

  /** The trace input, from the shell's state. */
  function traceState(): TraceState {
    return {
      mode: cell.mode,
      is_active: cell.isActive ?? false,
      position_ms: cell.positionMs,
      length_ms: cell.lengthMs,
      still_text: cell.stillText ?? null,
      is_waiting: stallState.is_waiting,
    };
  }

  /** Re-read the marks and the trace from Rust. */
  function refreshTrace(): void {
    const answer = overlayTrace(markState(), traceState(), rules);
    if (!answer.ok) {
      report(answer);
      return;
    }

    const next = answer.value;
    const changed = next.has_trace !== hasTrace;
    hasTrace = next.has_trace;

    marks.set(next.marks);
    isLine.set(next.is_line);
    isBorder.set(next.is_border);

    // The trace changing while the controls are hidden decides whether the
    // cell keeps anything at all (`put_overlay_away` does this itself).
    if (changed && !overlayState.is_up) {
      overlayState = { ...overlayState, is_trace: hasTrace };
      isTrace.set(hasTrace);
    }
  }

  /** The time part, from Rust (never re-implemented in TSX). */
  function refreshProgress(): void {
    progress.set(progressTxt(cell.positionMs, cell.lengthMs));
    title.set(cell.title);
  }

  /** Apply one event through the Rust reducer and reschedule its timer. */
  function send(event: unknown): void {
    if (disposed) return;

    const answer = reduceOverlay(overlayState, event, now(), rules, hasTrace);
    if (!answer.ok) {
      report(answer);
      return;
    }

    applyState(answer.value);
  }

  /** Store the reducer's answer, updating only the signals that changed (so a
   * pointer move that changes no visibility re-renders nothing). */
  function applyState(next: OverlayState): void {
    const wasUp = overlayState.is_up;
    const wasTrace = overlayState.is_trace;

    overlayState = next;

    if (next.is_up !== wasUp) isUp.set(next.is_up);
    if (next.is_trace !== wasTrace) isTrace.set(next.is_trace);

    scheduleWake();
    // While the controls are up nothing stays of them; once they go, the
    // marks and the line are read again for the new state.
    if (wasUp && !next.is_up) refreshTrace();
  }

  /** Sleep until the reducer's next deadline. One timer per cell, always
   * rescheduled from the answer, never a poll. */
  function scheduleWake(): void {
    if (wakeTimer !== null) {
      clearTimeout(wakeTimer);
      wakeTimer = null;
    }

    const deadline = overlayState.next_deadline_ms ?? null;
    if (disposed || deadline === null) return;

    const delay = Math.max(0, deadline - now());
    wakeTimer = setTimeout(() => {
      wakeTimer = null;
      send({ type: "tick" });
    }, delay);
  }

  /** Run the buffering detector, and sleep until it would show the spinner. */
  function watchStall(kind: "time" | "changed" | "stop" | "start" | "tick"): void {
    if (disposed) return;

    const before = stallState.is_waiting;

    const answer = reduceStall(stallState, stallEvent(kind, cell.positionMs), {
      is_watched: isWatchedForStall(cell),
      ms_per_frame: cell.msPerFrame ?? 0,
      rate: cell.rate ?? 1,
      now_ms: now(),
      loop_end_ms: loopEndMs(cell),
    });

    if (!answer.ok) {
      report(answer);
      return;
    }

    stallState = answer.value;
    if (stallState.is_waiting !== before) {
      isWaiting.set(stallState.is_waiting);
      refreshTrace();
    }

    if (stallTimer !== null) {
      clearTimeout(stallTimer);
      stallTimer = null;
    }

    const deadline = stallState.deadline_ms;
    if (disposed || deadline === null) return;

    stallTimer = setTimeout(() => {
      stallTimer = null;
      watchStall("tick");
    }, Math.max(0, deadline - now()));
  }

  /** Pick the tier for a size, with upstream's slack (`layoutFor`). */
  function pickTier(width: number, height: number): void {
    const answer = layoutFor(width, height, tierNow);
    if (!answer.ok) {
      report(answer);
      return;
    }

    tierNow = answer.value.tier;
    tier.set(answer.value.tier);

    // The size allows some parts; the playlist allows some; both must agree.
    // `seek_line` is Mini's bar, not an `OverlayPart`, so the playlist's
    // `seek_bar` setting gates it (`_sync_seek_line`'s `_has_bar_part`,
    // `video_overlay.py:1077-1078` and `1324-1335`).
    const allowed = answer.value.parts;
    const chosen = rules.parts.filter((part) => allowed.includes(part));
    parts.set(chosen);
    // `chosen` is the intersection with what the tier shows, and Mini's parts
    // name `seek_line` rather than `seek_bar` — so the playlist's own part is
    // asked directly (`_has_bar_part` asks `_parts`, not the layout,
    // `video_overlay.py:1077-1078`).
    hasSeekLine.set(allowed.includes("seek_line") && rules.parts.includes("seek_bar"));
  }

  /** A built answer for `setCell`'s transitions. */
  function transitionEvent(
    previous: CellOverlayState,
    next: CellOverlayState,
  ): string | null {
    if (next.mode !== previous.mode) {
      switch (next.mode) {
        case "video":
        case "held":
          return "loaded";
        case "stopped":
          return "stopped";
        case "loading":
          return "loaded";
        case "error":
          return null;
      }
    }

    if (next.isPlaying !== previous.isPlaying) {
      return next.isPlaying ? "playing" : "paused";
    }

    return null;
  }

  // Until the shell says how big the cell is, the overlay offers everything
  // the playlist allows; the first `setSize` narrows it (upstream defaults to
  // Full before its first layout too, `video_overlay.py:590-593`).
  parts.set(rules.parts);
  refreshProgress();

  return {
    rules,
    isUp,
    isTrace,
    tier,
    parts,
    hasSeekLine,
    marks,
    isLine,
    isBorder,
    isWaiting,
    canGoPrevious,
    canGoNext,
    canRetry,
    opacity: opacityOf(rules),
    fadeMs: rules.is_fade ? 180 : 0,
    volumeMax,

    canParameters: () => options.actions.onParameters !== undefined,
    canSizeStep: () => options.actions.onSizeStep !== undefined,

    // Every control spends the pointer's rest before it acts: upstream's
    // overlay emits `controls_pressed` on any press on it, which is
    // `hover.pressed()` (`video_block.py:665-680`, `hover.pressed` at
    // `video_block_hover.py:84-95`) — the overlay goes after its timeout from
    // the click, not kept up by a pointer that has not moved.
    playPause() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onPlayPause();
    },
    previous() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onPrevious();
    },
    next() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onNext();
    },
    toggleMute() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onMuteToggle();
    },
    sizeStep() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onSizeStep?.();
    },
    parameters() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onParameters?.();
    },

    setSize(width, height) {
      pickTier(width, height);
    },

    setCell(next) {
      const previous = cell;
      cell = { ...EMPTY_CELL_STATE, ...next };
      if (next.zoom !== undefined) zoom = next.zoom;

      refreshProgress();
      refreshTrace();

      canGoPrevious.set(cell.canGoPrevious ?? false);
      canGoNext.set(cell.canGoNext ?? false);

      const kind = transitionEvent(previous, cell);
      if (kind === "loaded") {
        lastNotedTimeMs = null;
        watchStall("start");
      }
      if (kind === "stopped") watchStall("stop");
      if (kind === "playing" || kind === "paused") watchStall("changed");
      if (kind !== null) send({ type: kind });

      // Report a position that differs from the last position the detector
      // was told (`note_time`'s `time_ms != last`, where `last` starts null so
      // a first report of 0 is noted and arms the watch). Repeated reports
      // of the same position never re-arm the deadline.
      if (cell.positionMs !== lastNotedTimeMs) {
        lastNotedTimeMs = cell.positionMs;
        watchStall("time");
      }
    },

    title,
    progressText: progress,

    pointerEnter(position) {
      send({ type: "pointer_enter", is_real_move: trackPointer(position) });
    },
    pointerMove(position) {
      send({
        type: "pointer_move",
        is_dragging: isPanning || isZoomSelecting,
        is_real_move: trackPointer(position),
      });
    },
    pointerLeave() {
      // Gone: wherever it comes back, it comes back from off the cell, so the
      // arrival is a real move even if it lands on the same point.
      lastPointer = null;
      send({ type: "pointer_leave" });
    },
    controlsEnter(position) {
      trackPointer(position);
      send({ type: "controls_enter" });
    },
    controlsLeave() {
      send({ type: "controls_leave" });
    },
    notePress() {
      send({ type: "controls_press" });
    },

    press(clickCount) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      // A press spends the pointer's rest whether or not it does anything
      // (`VideoBlock.mousePressEvent` → `hover.pressed()`), which is why the
      // guards are checked inside the timer's actions and not here.
      send({ type: "controls_press" });
      clickTimer.press(clickCount);
    },

    wheel(turn) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      if (!isMouseEventEnabled(guards, "wheel")) return;

      const answer = wheelNotches(wheelState, {
        delta_x: turn.delta.x,
        delta_y: turn.delta.y,
        delta_mode: turn.deltaMode,
        modifiers: turn.modifiers,
        timestamp_ms: now(),
      });
      if (!answer.ok) {
        report(answer);
        return;
      }

      wheelState = answer.value.state;
      if (answer.value.notches <= 0) return;

      for (let notch = 0; notch < answer.value.notches; notch += 1) {
        runSequence(answer.value.sequence, turn.position);
      }
    },

    aux(event) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      if (!isMouseEventEnabled(guards, "aux")) return;

      // Upstream binds no action to the auxiliary buttons
      // (`utils/keymap.py:104-107` recognizes them; no entry in
      // `params/actions.py` uses one), so this finds nothing and does nothing
      // — the same as upstream. A future mapping goes here.
      const name = auxiliarySequence(event.button);
      if (name !== null) runSequence(name, event.position);
    },

    pinch(event) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      if (options.actions.onZoom === undefined) return;
      if (!isMouseEventEnabled(guards, "aux")) return;

      const scale = Math.min(Math.max(zoom * (1 + event.delta), 1), 10);
      zoom = scale;
      options.actions.onZoom(scale, focusPoint(event.position, input.zoomToCursor));
    },

    panStart(event) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      // `GESTURE_PAN` is middle-drag; `GESTURE_ZOOM_SELECT` is Ctrl-drag
      // (`params/gestures.py:41-50`). NSH's `PanEvent` has no button, so a
      // plain drag becomes a pan only when the shell granted it — a plain
      // left drag belongs to P1.4's tile reorder otherwise.
      isPanning = input.isPanEnabled === true && event.modifiers.control !== true;
      isZoomSelecting = event.modifiers.control === true;
      send({ type: "pointer_move", is_dragging: true });
    },
    panEnd(event) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      // A drag pans the picture while it is held (`GESTURE_PAN` is
      // middle-drag); the distance is reported once, at the end, because a
      // pressed-move stream over a `gpuView` is not reliable on every host
      // (P0.4 §3 measured it: native yes, headless no).
      if (input.isPanEnabled === true && isPanning && !event.cancelled) {
        options.actions.onPan?.(event.translation);
      }
      isPanning = false;
      isZoomSelecting = false;
    },

    contextMenu(event) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      options.actions.onContextMenu?.(event.position);
    },

    retry() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onRetry?.();
    },

    settle() {
      send({ type: "settle" });
    },

    close() {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onClose();
    },

    seekPreview(positionMs) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      if (options.actions.onPreviewSeek === undefined) return;
      if (!Number.isNaN(lastScrubMs) && !isNewScrubPreview(lastScrubMs, positionMs)) return;

      lastScrubMs = positionMs;
      options.actions.onPreviewSeek(positionMs);
    },

    seekCommit(positionMs) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      lastScrubMs = Number.NaN;
      send({ type: "controls_press" });
      options.actions.onSeek(positionMs);
    },

    setVolumePercent(percent) {
      // A disposed cell is gone: nothing it is told calls the shell back.
      if (disposed) return;
      markPressed();
      options.actions.onVolume(clampVolumePercent(percent, volumeMax));
    },

    peekState: () => overlayState,

    dispose() {
      disposed = true;
      clickTimer.cancel();
      if (wakeTimer !== null) clearTimeout(wakeTimer);
      if (stallTimer !== null) clearTimeout(stallTimer);
      wakeTimer = null;
      stallTimer = null;
    },
  };

  /** The pointer's rest is spent: the overlay's timeout starts again from
   * now, so a click on any control lets it go after its time
   * (`video_block_hover.py:84-95`). */
  function markPressed(): void {
    send({ type: "controls_press" });
  }

  /** Remember where the pointer is and say whether it really moved. An event
   * with no position cannot tell, and is taken as a move: the platform only
   * reports those when something happened. */
  function trackPointer(position: Point | undefined): boolean {
    if (position === undefined) return true;

    const isRealMove =
      lastPointer === null ||
      position.x !== lastPointer.x ||
      position.y !== lastPointer.y;
    lastPointer = position;
    return isRealMove;
  }

  /** Run a bound sequence's action, `notches` times over. */
  function runSequence(sequence: string, position: Point): void {
    const answer = mouseAction(sequence);
    if (!answer.ok) {
      report(answer);
      return;
    }
    if (answer.value === null) return;

    runAction(answer.value, position);
  }

  /** Do what a bound action says, through the shell's callbacks. */
  function runAction(action: MouseAction, position: Point): void {
    switch (action.kind) {
      case "play_pause":
        options.actions.onPlayPause();
        return;
      case "single_mode":
        options.actions.onSingleMode();
        return;
      case "seek_percent": {
        const deltaMs = seekMsForPercent(action.percent, cell.lengthMs);
        if (deltaMs === 0) return;
        options.actions.onSeekRelative(deltaMs);
        return;
      }
      case "zoom_in":
      case "zoom_out": {
        if (options.actions.onZoom === undefined) return;
        const scale = zoomStepped(zoom, action.kind === "zoom_in" ? 1 : -1);
        zoom = scale;
        options.actions.onZoom(scale, focusPoint(position, input.zoomToCursor));
        return;
      }
      case "pan":
      case "zoom_select":
        // The drag itself carries these: a press with no move is a click
        // upstream (`params/gestures.py:1-8`), so nothing happens here.
        return;
    }
  }
}

/**
 * The zoom's focus point: the pointer's place in the cell when
 * `video_defaults/zoom_to_cursor` is on (upstream's default is off,
 * `settings.py`), the middle of the cell otherwise.
 */
function focusPoint(position: Point, isZoomToCursor: boolean | undefined): Point {
  return isZoomToCursor === true ? position : ZOOM_WHEEL_FOCUS;
}

/** `"3/12"` for a list place, or an empty title text. */
function auxiliarySequence(button: string): string | null {
  switch (button) {
    case "middle":
      return "Middle-Click";
    case "back":
      return "Back-Click";
    case "forward":
      return "Forward-Click";
    default:
      return null;
  }
}

/** Whether the buffering rule looks at this cell at all
 * (`_is_watched`, `video_block_buffering.py:97-112`). */
function isWatchedForStall(cell: CellOverlayState): boolean {
  return (
    cell.mode === "video" &&
    cell.isPlaying &&
    (cell.stillText ?? null) === null &&
    cell.lengthMs > 0
  );
}

/** Where the cell's loop ends, in milliseconds, or `null` while its length is
 * unknown. Upstream's `loop_end` is the length when the playlist set no loop
 * (`video_block.py:1466-1476`), so a plain video is held near its own end. */
function loopEndMs(cell: CellOverlayState): number | null {
  if (!(cell.lengthMs > 0)) return null;

  const percent = Math.min(Math.max(cell.loopEnd ?? 100, 0), 100);
  return Math.round((cell.lengthMs * percent) / 100);
}

/** The stall detector's event, tagged as Rust reads it. */
function stallEvent(
  kind: "time" | "changed" | "stop" | "start" | "tick",
  positionMs: number,
): unknown {
  switch (kind) {
    case "time":
      return { type: "time", time_ms: Math.round(positionMs) };
    case "changed":
      return { type: "playback_changed" };
    case "stop":
      return { type: "stop" };
    case "start":
      return { type: "start" };
    case "tick":
      return { type: "tick" };
  }
}

export type { OverlayMarkKind, OverlayPartKind, OverlayTierKind, OverlayModeKind };
