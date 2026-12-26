// The runtime mouse/gesture dispatcher (P3.3, issue #27).
//
// Upstream resolves a mouse event through the keymap in
// `player/managers/actions.py` (`handle_mouse_event`) and its gestures in
// `player/managers/{pan,zoom_select,drag_n_drop}.py`. This module is the same
// resolution, pure: given one mouse event it answers what should run, and the
// shell wires the answers to its own sinks (the action dispatcher, the pan
// controller, the zoom-selection controller, the closed-video store).
//
// The rules it keeps, from upstream:
//
// - `MouseButtonSequence.from_event` names the chord; an event that names none
//   is not ours (`MouseButtonSequenceError` → no intents).
// - `playlist/disable_mouse_click_events` gates **click and double-click**
//   chords (upstream gates `mouseReleaseEvent`/`mouseDoubleClickEvent`, not the
//   press that starts a drag).
// - `playlist/disable_mouse_wheel_events` gates **wheel** chords only.
// - A wheel chord fires **once per whole notch** (`WheelNotches`), so a
//   touchpad that reports a notch in many small turns still seeks once.
// - A gesture press is its configured drag with the keys held *exactly*
//   (`is_gesture_press`): one drag set to Ctrl and another to Ctrl+Shift are
//   told apart, and an extra Shift held makes Ctrl+Drag stop matching.
//
// The effective map is read **live** on every event (`effectiveMap()`), which
// is what makes "change Wheel-Up from Volume to Seek" take effect without
// recreating the dispatcher or restarting the app.

import {
  fromDragPress,
  fromEvent,
  GESTURES,
  HOLD_MODIFIER_MASKS,
  type GestureId,
  type Keymap,
  MouseSequenceError,
  WheelNotches,
} from "./keymapRules";

/** The two settings that silence mouse chords (`playlist/disable_mouse_*`). */
export interface MouseGestureSettings {
  /** `playlist/disable_mouse_click_events`. */
  disableMouseClickEvents: boolean;
  /** `playlist/disable_mouse_wheel_events`. */
  disableMouseWheelEvents: boolean;
}

/** What a mouse event resolves to. */
export type MouseIntent =
  | {
      /** A bound chord: run this action. */
      type: "action";
      actionId: string;
      /** The chord that matched (`"Wheel-Up"`, `"Ctrl+Click"`). */
      sequence: string;
    }
  | {
      /** A drag press one of the settable gestures claims. */
      type: "gesture";
      gestureId: GestureId;
      /** The drag that matched (`"Middle-Drag"`). */
      sequence: string;
    };

/** One mouse event, in the terms the rules need. */
export interface MouseEventInput {
  /** `press`/`release`/`dblclick` map as Qt's event types do; `drag_press` is
   * the press that may start a gesture drag; `wheel` is a turn. */
  kind: "press" | "release" | "dblclick" | "drag_press" | "wheel";
  /** The Qt `MouseButton` name (`"LeftButton"`), `null` for a wheel turn. */
  button?: string | null;
  /** The wheel's turned degrees (`angleDelta`). */
  dx?: number;
  dy?: number;
  /** The keys held, as Qt's modifier mask. */
  modifiersMask: number;
  /** The keys held as the keyboard reports them (an unfocused window's press
   * may carry none of them). */
  queryModifiersMask?: number;
  /** The event's own timestamp, in milliseconds. */
  timestampMs: number;
}

/** What the dispatcher needs from its surroundings. */
export interface MouseGestureDispatcherDeps {
  /** The effective keymap, read live so a rebind applies at once. */
  effectiveMap: () => Keymap;
  /** The two `playlist/disable_mouse_*` settings, read live. */
  settings: () => MouseGestureSettings;
}

/** The mouse/gesture resolution surface the shell plugs into its sinks. */
export interface MouseGestureDispatcher {
  /** What one mouse event runs, in order. */
  handleMouseEvent(event: MouseEventInput): MouseIntent[];
  /** Whether the event matches a bound chord (a hover hint reads it). */
  isMouseEventBound(event: MouseEventInput): boolean;
  /** The action a chord is bound to, `null` when unbound. */
  actionForSequence(sequence: string): string | null;
  /** The shortcuts a gesture is set to, as the effective map has them. */
  gestureShortcuts(gestureId: GestureId): string[];
  /** Whether a press starts this gesture's drag (with the keys held exactly). */
  isGesturePress(gestureId: GestureId, event: MouseEventInput): boolean;
  /** The Qt modifier mask of the drop-switch hold key, `null` when unset. */
  dropSwitchModifier(): number | null;
  /** Forgets a half-turned wheel (a disabled handler, a new cell). */
  resetWheel(): void;
}

/** The gestures a press can start: the settable drags, never the fixed one
 * (moving a video is the drag-and-drop path's, not a press intent). */
const PRESS_GESTURES: readonly GestureId[] = ["gesture:pan", "gesture:zoom_select"];

/** Builds the dispatcher over a live keymap and the two settings. */
export function createMouseGestureDispatcher(
  deps: MouseGestureDispatcherDeps,
): MouseGestureDispatcher {
  const wheel = new WheelNotches();

  const sequenceOf = (
    event: MouseEventInput,
    held: number,
  ): string | null => {
    try {
      if (event.kind === "drag_press") {
        return fromDragPress(event.button ?? "", held).sequence;
      }
      return fromEvent({
        evType:
          event.kind === "press"
            ? "MouseButtonPress"
            : event.kind === "release"
              ? "MouseButtonRelease"
              : event.kind === "dblclick"
                ? "MouseButtonDblClick"
                : "Wheel",
        button: event.button ?? null,
        dx: event.dx ?? 0,
        dy: event.dy ?? 0,
        modifiersMask: held,
      }).sequence;
    } catch (error) {
      if (error instanceof MouseSequenceError) return null;
      throw error;
    }
  };

  const actionForSequence = (sequence: string): string | null => {
    for (const [actionId, chords] of Object.entries(deps.effectiveMap())) {
      if (Object.prototype.hasOwnProperty.call(GESTURES, actionId)) continue;
      if (chords.includes(sequence)) return actionId;
    }
    return null;
  };

  const gestureShortcuts = (gestureId: GestureId): string[] => [
    ...(deps.effectiveMap()[gestureId] ?? []),
  ];

  const heldOf = (event: MouseEventInput, unionQuery: boolean): number =>
    unionQuery ? (event.queryModifiersMask ?? 0) | event.modifiersMask : event.modifiersMask;

  const dispatcher: MouseGestureDispatcher = {
    handleMouseEvent(event) {
      const settings = deps.settings();

      if (event.kind === "wheel" && settings.disableMouseWheelEvents) {
        wheel.reset();
        return [];
      }

      if (event.kind === "drag_press") {
        // A press is not gated by `disable_mouse_click_events`: upstream gates
        // the release and the double click, and a press is what starts a drag.
        const sequence = sequenceOf(event, heldOf(event, true));
        if (sequence === null) return [];
        return PRESS_GESTURES.filter((gestureId) =>
          gestureShortcuts(gestureId).includes(sequence),
        ).map((gestureId) => ({ type: "gesture" as const, gestureId, sequence }));
      }

      const sequence = sequenceOf(event, heldOf(event, false));
      if (sequence === null) return [];

      const isWheel = event.kind === "wheel";
      if (!isWheel && settings.disableMouseClickEvents) return [];

      const actionId = actionForSequence(sequence);
      if (actionId === null) {
        // Still count the turn: upstream resets nothing on an unbound chord,
        // but a `disable` does (handled above), so nothing is left to do.
        return [];
      }

      if (isWheel) {
        const notches = wheel.notches({
          dx: event.dx ?? 0,
          dy: event.dy ?? 0,
          modifiersMask: event.modifiersMask,
          timestampMs: event.timestampMs,
        });
        const intents: MouseIntent[] = [];
        for (let notch = 0; notch < notches; notch += 1) {
          intents.push({ type: "action", actionId, sequence });
        }
        return intents;
      }

      return [{ type: "action", actionId, sequence }];
    },

    isMouseEventBound(event) {
      const sequence = sequenceOf(event, heldOf(event, event.kind === "drag_press"));
      if (sequence === null) return false;
      if (event.kind === "drag_press") {
        return PRESS_GESTURES.some((gestureId) =>
          gestureShortcuts(gestureId).includes(sequence),
        );
      }
      return actionForSequence(sequence) !== null;
    },

    actionForSequence,
    gestureShortcuts,

    isGesturePress(gestureId, event) {
      const sequence = sequenceOf(event, heldOf(event, true));
      if (sequence === null) return false;
      return gestureShortcuts(gestureId).includes(sequence);
    },

    dropSwitchModifier() {
      const held = gestureShortcuts("gesture:drop_switch")[0];
      return held === undefined ? null : (HOLD_MODIFIER_MASKS[held] ?? null);
    },

    resetWheel: () => wheel.reset(),
  };

  return dispatcher;
}
