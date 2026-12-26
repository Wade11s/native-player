// The seek bar's marks: chapter notches, bookmark ticks, segments, and the
// loop's band (P2.5, issue #20).
//
// The layer is drawn **over** the seek `<Slider>`, absolutely, and takes no
// pointer events at all (`pointerEvents: "none"`), so the slider underneath is
// dragged exactly as it would be without it. That is the acceptance criterion,
// and `SeekBarMarks.test.tsx` proves it by dragging the slider with the marks
// on.
//
// **These are not the overlay's marks.** `playlist/overlay_marks` and
// `overlay_marks_shown` (`params/static.py` `OverlayMark`: paused, muted, speed,
// loop…) are badges drawn over the picture; the bar's ticks are `SeekMark`s,
// drawn from the file's chapters, the viewer's bookmarks and any segments
// (`models/seek_mark.py`, `widgets/video_overlay_elements.py`). The visibility
// props here are the bar's own, and the loop band is what `#16` answers.

import { View } from "nsh";

import type { LoopBand, MarkPosition } from "./types";

export interface SeekBarMarksProps {
  /** Where each mark stands, from `markPositions`. */
  marks: readonly MarkPosition[];
  /** The loop's band, from `loopBand`, or `null` for no loop. */
  band: LoopBand | null;
  /** Whether the ticks are drawn. */
  showMarks?: boolean;
  /** Whether the loop's band is drawn. */
  showLoopRange?: boolean;
  /** Whether the always-visible progress line is drawn
   * (`playlist/overlay_line`). */
  showProgressLine?: boolean;
  /** The playhead's share of the bar, for the progress line. */
  positionPercent?: number;
  /** The bar's height the marks sit on (the slider's own track). */
  height?: number;
  /** A stable id for tests. */
  testID?: string;
}

/** A mark's colour: the viewer's own where it has one, else a token. */
function markStyle(mark: MarkPosition, height: number): Record<string, string | number> {
  const style: Record<string, string | number> = {
    left: `${mark.leftPercent}%`,
  };

  if (mark.kind === "SEGMENT") {
    style.width = `${mark.widthPercent}%`;
    style.height = height;
  } else {
    // Two points wide, tall enough to be seen and never wide enough to hide
    // its neighbour: the bar's own ends say where 0 % and 100 % are.
    style.width = 2;
    style.height = Math.max(4, Math.round(height * 0.6));
  }

  return style;
}

/** The class of one tick, by kind: a token colour unless the mark has its own. */
function markClass(mark: MarkPosition): string {
  const base = "absolute top-0 rounded-full";
  if (mark.color !== null) return base;

  switch (mark.kind) {
    case "SEGMENT":
      return `${base} bg-primary/20`;
    case "HIGHLIGHT":
      return `${base} bg-foreground/70`;
    case "BOOKMARK":
      return `${base} bg-primary`;
    case "CHAPTER":
    default:
      return `${base} bg-muted-foreground/70`;
  }
}

/** The mark layer's own colour style: data, not presentation, when set. */
function colorStyle(mark: MarkPosition): Record<string, string> | undefined {
  return mark.color === null ? undefined : { backgroundColor: mark.color };
}

/**
 * The marks over a seek bar.
 *
 * Every element carries a `testID` naming its kind and place
 * (`seek-bar-mark-chapter-10000`, `seek-bar-loop-band`), and its position is a
 * percentage of the bar — `left`/`width` accept a percentage in NSH's
 * `ViewStyle`, which is what makes the marks follow a resize without a measure
 * pass.
 */
export function SeekBarMarks(props: SeekBarMarksProps) {
  // Only the height is fixed at mount; the visibility flags are read in the
  // JSX below, so a toggle on the caller's side re-renders the layer.
  const height = props.height ?? 20;

  return (
    <View
      class="absolute inset-0"
      style={{ pointerEvents: "none" }}
      testID={props.testID ?? "seek-bar-marks"}
    >
      <If when={props.showProgressLine === true}>
        <View
          class="absolute top-0 bottom-0 bg-primary/60"
          style={{ left: "0%", width: `${props.positionPercent ?? 0}%` }}
          testID="seek-bar-progress-line"
        />
      </If>

      <If when={props.showLoopRange !== false && props.band !== null}>
        <View
          class="absolute top-0 bottom-0 rounded-full bg-primary/25"
          style={{
            left: `${props.band?.leftPercent ?? 0}%`,
            width: `${props.band?.widthPercent ?? 0}%`,
          }}
          testID="seek-bar-loop-band"
          accessibilityLabel="Loop range"
        />
      </If>

      <If when={props.showMarks !== false}>
        <Each of={props.marks}>
          {(mark) => (
            <View
              class={markClass(mark())}
              style={{ ...markStyle(mark(), height), ...colorStyle(mark()) }}
              testID={`seek-bar-mark-${mark().kind.toLowerCase()}-${mark().timeMs}`}
              accessibilityLabel={mark().label}
            />
          )}
        </Each>
      </If>
    </View>
  );
}
