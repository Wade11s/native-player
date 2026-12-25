// The pure input math of a cell's overlay (P1.6, issue #12): what a wheel
// notch, a pinch, a pan or a modifier-drag comes to. No signals, no timers, no
// module calls — everything here is a function of its arguments, so the
// interesting cases (a zoom rung, a seek's sign, a clamped scale) are ordinary
// unit tests as well as app tests.
//
// The bindings themselves are upstream's and live in Rust
// (`ext/player-core/src/overlay/input.rs`), with `params/actions.py` cited per
// sequence. This file only turns the module's answers into the numbers a
// callback takes.

/** The smallest picture zoom: the whole picture (`geometry::view::MIN_SCALE`,
 * which this mirrors — the geometry module is the source of truth, and its
 * own tests pin it). */
export const MIN_ZOOM = 1.0;

/** The largest picture zoom (`geometry::view::MAX_SCALE`). */
export const MAX_ZOOM = 10.0;

/** One zoom step, in percent of the picture (`playlist/zoom_step`'s default,
 * `settings.py:224`). */
export const ZOOM_STEP_PERCENT = 10;

/** Whether zoom steps are a share of what is on show rather than of the whole
 * picture (`playlist/zoom_proportional`, off by default,
 * `settings.py:225`). */
export const ZOOM_PROPORTIONAL = false;

/** Upstream lets the zoom off its rungs (a selection zoom) and rounds the
 * scale to this many decimals (`step_sizes.py:59-65`). */
const SCALE_DECIMALS = 2;

function clamped(scale: number): number {
  const rounded = Math.round(scale * 10 ** SCALE_DECIMALS) / 10 ** SCALE_DECIMALS;
  return Math.min(Math.max(rounded, MIN_ZOOM), MAX_ZOOM);
}

/**
 * The scale one press of zoom in (`direction: 1`) or out (`-1`) takes the
 * picture to, from where it is — upstream's `zoom_stepped`
 * (`utils/step_sizes.py:68-106`).
 *
 * The steps go up from the whole picture in rungs, and a scale off them (a
 * selection zoom) goes from the nearest rung, so zooming in and out again
 * comes back to where it was. A rung the rounding puts back on the scale it is
 * already at is skipped, so one press always moves the picture.
 */
export function zoomStepped(
  scale: number,
  direction: -1 | 1,
  percent: number = ZOOM_STEP_PERCENT,
  isProportional: boolean = ZOOM_PROPORTIONAL,
): number {
  const start = clamped(scale);

  const ratio = 1 + percent / 100;
  let rungs: number;
  let rungScale: (rung: number) => number;

  if (isProportional) {
    rungs = Math.log(start) / Math.log(ratio);
    rungScale = (rung) => ratio ** rung;
  } else {
    const step = percent / 100;
    rungs = start / step;
    rungScale = (rung) => rung * step;
  }

  let rung = direction < 0 && start >= MAX_ZOOM ? Math.floor(rungs - 1e-9) : Math.round(rungs) + direction;
  let stepped = clamped(rungScale(rung));

  // A rung that close to the one it is on that the rounding puts it back
  // there is no press at all: on to the next one.
  while (stepped === start && MIN_ZOOM < stepped && stepped < MAX_ZOOM) {
    rung += direction;
    stepped = clamped(rungScale(rung));
  }

  return stepped;
}

/**
 * How far a whole percentage of the video's length is, in milliseconds —
 * upstream's `seek_shift_percent` (`widgets/video_block.py:2866-2869`):
 * `int(shift_percent / 100 * length)`, truncated toward zero.
 */
export function seekMsForPercent(percent: number, lengthMs: number): number {
  if (!Number.isFinite(lengthMs) || lengthMs <= 0) return 0;
  return Math.trunc((percent / 100) * lengthMs);
}

/** A point in a view's own coordinates (NSH's `Point`). */
export interface Point {
  x: number;
  y: number;
}

/** The window a slider drag counts as "the same place", for the seek bar's
 * scrub preview: a tenth of a second, so a drag does not flood the engine
 * with seeks it will overtake. */
export const SCRUB_PREVIEW_MS = 100;

/** Whether two positions are far enough apart to be a new scrub preview. */
export function isNewScrubPreview(lastMs: number, nextMs: number): boolean {
  return Math.abs(nextMs - lastMs) >= SCRUB_PREVIEW_MS;
}

/** Clamp a volume percentage to what the video allows (`volume_max`: 100, 150
 * or 200, `params/static.py:181`). */
export function clampVolumePercent(percent: number, volumeMax: number): number {
  return Math.min(Math.max(percent, 0), volumeMax);
}
