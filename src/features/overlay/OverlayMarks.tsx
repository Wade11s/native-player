// The marks and the line a cell keeps with its controls gone (P1.6, issue
// #12).
//
// Which marks, in which order, is Rust's answer (`marks::active_marks`), and
// whether anything stays at all is Rust's too (`marks::has_trace`); this file
// only draws them. They read as words, not as glyphs: the app has one SVG icon
// family (`src/ui/Icon`, sun/moon/chevron) and the overlay's mark icons are
// not in it, so a mark is a short chip — "Paused", "120%", "1.5x", "Zoom 2x",
// "Loop" — with the percentage and factor texts upstream prints
// (`video_overlay.py:1242-1300`). No emoji, no `▶`/`✕`, nothing a screen
// reader would read out as a symbol.
//
// The line is upstream's `trace_line` (`video_overlay.py:1228-1236`): where
// the video is, drawn along the bottom edge, only when `overlay_line` is on
// and there is a length to be somewhere in.
//
// Both take the cell's state as an **accessor**, never as a value: they are
// components, so their bodies run once, and everything that moves has to be
// read inside the JSX to follow its signal.

import { type Accessor, Text, View } from "nsh";
import type { StatusMark } from "./overlayBridge";
import type { CellOverlayController, CellOverlayState } from "./cellOverlayController";
import { cellTestId } from "./testIds";

/** What a mark with no text of its own says (upstream draws those as icons:
 * a pause bar, a speaker, an effects note). */
export function markLabel(mark: StatusMark): string {
  if (mark.text.length > 0) return mark.text;

  switch (mark.kind) {
    case "paused":
      return "Paused";
    case "sound_on":
      return "Sound on";
    case "effects":
      return "Effects";
    default:
      return mark.kind;
  }
}

export interface OverlayMarksProps {
  controller: CellOverlayController;
  cell: Accessor<CellOverlayState>;
  /** The cell's id, so each mark's test id is its own (`mark-loud-a`). */
  testID?: string;
}

/**
 * The marks strip. Shown only while the overlay is in its trace state (its
 * controls gone) — with the controls up the same information is in the
 * controls themselves, exactly as upstream has it
 * (`_sync_trace`, `video_overlay.py:1301-1322`).
 */
export function OverlayMarks(props: OverlayMarksProps) {
  return (
    <If when={props.controller.isTrace() && props.controller.marks().length > 0}>
      <View class="absolute bottom-1 left-1 flex-row items-center gap-1">
        <Each of={props.controller.marks()} key="index">
          {(mark) => (
            <Text
              testID={cellTestId(`mark-${mark().kind}`, props.testID)}
              class="rounded-(--radius) bg-overlay-surface px-1.5 py-0.5 text-[10px] text-overlay-text"
            >
              {markLabel(mark())}
            </Text>
          )}
        </Each>
      </View>
    </If>
  );
}

export interface OverlayLineProps {
  controller: CellOverlayController;
  cell: Accessor<CellOverlayState>;
  /** The cell's id, so the line's test id is its own (`overlay-line-a`). */
  testID?: string;
}

/**
 * The position line along the bottom edge: the video's place, for a cell whose
 * controls are away. `overlay_line` is off by default (`OVERLAY.md`).
 */
export function OverlayLine(props: OverlayLineProps) {
  return (
    <If
      when={
        props.controller.isTrace() &&
        props.controller.isLine() &&
        props.cell().lengthMs > 0
      }
    >
      <View
        testID={cellTestId("overlay-line", props.testID)}
        class="absolute right-0 bottom-0 left-0 h-0.5 bg-muted"
      >
        <View
          class="h-0.5 bg-overlay-accent"
          style={{
            width: `${lineWidth(props.cell().positionMs, props.cell().lengthMs)}%`,
          }}
        />
      </View>
    </If>
  );
}

/** How much of the line is filled, clamped to 0–100. */
export function lineWidth(positionMs: number, lengthMs: number): number {
  if (!Number.isFinite(positionMs) || !Number.isFinite(lengthMs) || lengthMs <= 0) {
    return 0;
  }

  return Math.min(100, Math.max(0, (positionMs / lengthMs) * 100));
}
