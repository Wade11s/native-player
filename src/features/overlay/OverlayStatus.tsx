// The states a cell shows whatever its overlay settings say (P1.6, issue #12).
//
// Upstream's rule, from `docs/findings/OVERLAY.md`: "the buffering spinner is
// not part of the overlay's settings… it shows whatever they say, Never too,
// as loading and errors do". So these two layers sit *outside* the chrome's
// `overlay_show` gate: a cell set to `never` still says it is loading and still
// says it failed.
//
// Two deliberate departures from upstream, both because of what the app has:
//
// 1. **The spinner is a pulsing status chip, not a rotating arc.** NSH has no
//    arc primitive among `src/ui`'s controls and the app's one icon family has
//    no spinner glyph, so drawing `video_overlay_spinner.py`'s arc would mean
//    a hand-rolled shader for a 12-point indicator. The chip says
//    "Loading…"/"Buffering…" and pulses with NSH's own native `pulse`
//    keyframe, which is switched off under `reduceMotion()` — the state is
//    always legible without motion.
// 2. **The error's details are a callback, not a dialog of its own.** The
//    dialog is the shell's (`src/ui` `Dialog`, as `dialogs/error_details.py`
//    is upstream's); the overlay offers the button and says what the failure
//    said, so it can never lock a cell behind a modal that outlived it.

import { type Accessor, reduceMotion, Text, View } from "nsh";
import { Button } from "../../ui";
import type { CellOverlayController, CellOverlayState } from "./cellOverlayController";
import { cellTestId } from "./testIds";

export interface OverlayStatusProps {
  controller: CellOverlayController;
  cell: Accessor<CellOverlayState>;
  /** The cell's id, so each layer's test id is its own
   * (`overlay-loading-a`, `overlay-error-a`, `overlay-notice-a`). */
  testID?: string;
}

/** Whether the cell is waiting: loading a file, or its time standing still. */
export function isWaitingState(cell: CellOverlayState, isWaiting: boolean): boolean {
  return cell.mode === "loading" || isWaiting;
}

/**
 * The loading / buffering chip, in the middle of the cell. Shown whatever
 * `overlay_show` says, `never` included.
 */
export function OverlayLoading(props: OverlayStatusProps) {
  return (
    <If when={isWaitingState(props.cell(), props.controller.isWaiting())}>
      <View class="absolute inset-0 items-center justify-center" style={{ pointerEvents: "none" }}>
        <View
          testID={cellTestId("overlay-loading", props.testID)}
          class="flex-row items-center gap-2 rounded-(--radius) bg-overlay-surface px-3 py-1.5"
        >
          <View
            class="size-2 rounded-full bg-overlay-accent"
            style={{
              animationName: reduceMotion() ? "none" : "pulse",
              animationDuration: 1_200,
              animationIterationCount: "infinite",
            }}
          />
          <Text class="text-xs text-overlay-text">
            {props.cell().mode === "loading" ? "Loading…" : "Buffering…"}
          </Text>
        </View>
      </View>
    </If>
  );
}

/**
 * The error state: what failed, and what can be done about it — Retry,
 * Details (when the shell has a dialog) and Close. It is a layer over the
 * cell, never a modal, so it cannot outlive the cell or block the grid.
 */
export function OverlayError(props: OverlayStatusProps) {
  return (
    <If when={props.cell().mode === "error"}>
      <View class="absolute inset-0 items-center justify-center p-3" style={{ pointerEvents: "box-none" }}>
        <View
          testID={cellTestId("overlay-error", props.testID)}
          class="max-w-full gap-2 rounded-(--radius) border border-destructive bg-overlay-surface p-3"
        >
          <Text class="text-xs font-bold text-overlay-text">This video could not be played</Text>
          <Text
            testID={cellTestId("overlay-error-reason", props.testID)}
            class="line-clamp-2 text-[10px] text-overlay-text"
          >
            {props.cell().errorMessage ?? "The player did not say why."}
          </Text>
          <View class="flex-row items-center gap-2">
            <If when={props.controller.canRetry()}>
              <Button
                size="sm"
                accessibilityLabel="Retry"
                testID={cellTestId("overlay-retry", props.testID)}
                onPress={() => props.controller.retry()}
              >
                <Text>Retry</Text>
              </Button>
            </If>
            <Button
              size="sm"
              accessibilityLabel="Close"
              testID={cellTestId("overlay-error-close", props.testID)}
              onPress={() => props.controller.close()}
            >
              <Text>Close</Text>
            </Button>
          </View>
        </View>
      </View>
    </If>
  );
}

/**
 * A notice over the cell that does not block it: the local-files-only refusal
 * a dropped streaming link earns (`Library`), or any other warning the shell
 * wants said once. It never opens anything and never takes a press.
 */
export function OverlayNotice(props: OverlayStatusProps) {
  return (
    <If when={(props.cell().notice ?? "").length > 0}>
      <View class="absolute right-1 bottom-1 left-1" style={{ pointerEvents: "none" }}>
        <Text
          testID={cellTestId("overlay-notice", props.testID)}
          class="line-clamp-2 rounded-(--radius) bg-overlay-surface px-2 py-1 text-[10px] text-overlay-text"
        >
          {props.cell().notice ?? ""}
        </Text>
      </View>
    </If>
  );
}
