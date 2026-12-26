// Where the seek bar's marks stand, in percent (P2.5, issue #20).
//
// Pure arithmetic, no signals and no NSH: the bar's layer renders exactly what
// this answers, and a test proves the numbers without a window.
//
// The rules are upstream's drawing rules
// (`gridplayer/widgets/video_overlay_elements.py`):
//
// - **No length, no marks** (`if not self.length: return`), so a video whose
//   duration is unknown draws nothing rather than a division by zero.
// - **A time is a share of the bar** (`_x_at`: `width * time_ms / length`),
//   clamped to the bar so a mark past the end sits at the end rather than
//   outside it.
// - **A segment runs to its own end**, clamped the same way, and is at least
//   nothing wide — a single place has no width to draw.
// - **A chapter's notch is not drawn at the bar's very ends** (`x <= half_width`
//   or `x >= width - half_width`): the bar's own ends already say where 0 % and
//   100 % are. Bookmarks and highlights at the ends are kept: they are places
//   the viewer chose.
//
// **The loop band is not an overlay mark.** `playlist/overlay_marks` and
// `overlay_marks_shown` are the badges drawn over the picture
// (`params/static.py` `OverlayMark`); the band between the loop's A and B is
// drawn on the bar, and is what `loopBand` computes. See ADR `0020`.

import type { LoopBand, MarkPosition, SeekMark } from "./types";

/** A time as a share of the bar, `0..100`, clamped. */
export function percentAt(timeMs: number, durationMs: number): number {
  if (!(durationMs > 0)) return 0;
  const percent = (timeMs / durationMs) * 100;
  if (!Number.isFinite(percent)) return 0;
  return Math.min(100, Math.max(0, percent));
}

/** Whether a mark's place sits at one of the bar's ends (a chapter notch is
 * not drawn there). */
export function isAtBarEnd(percent: number): boolean {
  return percent <= 0 || percent >= 100;
}

/** Every mark's place on the bar, in the order the marks are given. */
export function markPositions(marks: readonly SeekMark[], durationMs: number): MarkPosition[] {
  if (!(durationMs > 0)) return [];

  const positions: MarkPosition[] = [];

  for (const mark of marks) {
    const left = percentAt(mark.timeMs, durationMs);

    if (mark.kind === "CHAPTER" && isAtBarEnd(left)) continue;

    const width =
      mark.kind === "SEGMENT"
        ? Math.max(
            0,
            percentAt(mark.endMs ?? mark.timeMs, durationMs) - left,
          )
        : 0;

    positions.push({
      // A place is marked once per file (`in_order`), so its time names it.
      id: `${mark.kind.toLowerCase()}-${mark.timeMs}`,
      kind: mark.kind,
      label: mark.label,
      timeMs: mark.timeMs,
      leftPercent: left,
      widthPercent: width,
      color: mark.color,
    });
  }

  return positions;
}

/**
 * The loop's band: the stretch that plays over and over.
 *
 * `null` when there is no loop (both sides unset), when the file's length is
 * unknown, or when the two sides leave no stretch at all. The effective bounds
 * are the caller's (`#16`'s `LoopState` already answers `0`/`duration` for an
 * unset side).
 */
export function loopBand(
  loopStartMs: number | null,
  loopEndMs: number | null,
  durationMs: number,
): LoopBand | null {
  if (loopStartMs === null && loopEndMs === null) return null;
  if (!(durationMs > 0)) return null;

  const start = percentAt(loopStartMs ?? 0, durationMs);
  const end = percentAt(loopEndMs ?? durationMs, durationMs);
  const width = end - start;

  if (!(width > 0)) return null;

  return { leftPercent: start, widthPercent: width };
}

/** The always-visible progress line's width (`playlist/overlay_line`). */
export function progressPercent(positionMs: number, durationMs: number): number {
  return percentAt(positionMs, durationMs);
}
