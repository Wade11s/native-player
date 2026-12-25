// Pure picture-zoom math for the input spike (P0.4): trackpad pinch and
// wheel-modifier zoom, the two gestures P1.5/P1.6 wire to mpv.
//
// `onPinch`'s payload (`.nsh/types/nsh/types.d.ts`) gives `delta` as "how much
// the scale changed since the last event, as a fraction: 0.1 is 10 % bigger,
// negative smaller", with `phase` `"start" | "move" | "end"`. That is a
// *multiplicative* step, not an absolute scale, so the picture zoom is
// `zoom * (1 + delta)` clamped once at the end — applying deltas additively
// would drift at high zoom.
//
// `onWheel`'s `deltaMode` says what `delta` counts: `"lines"` for a mouse
// wheel's notches, `"points"` for a trackpad (or Magic Mouse) whose deltas
// arrive per frame, modifiers included. NSH reports both; the exact
// points-per-notch ratio of the user's device is a P1.6 calibration task
// (it differs per device and per acceleration setting), so the spike only
// records the raw values and provides this deliberately simple factor.

/** The picture zoom range (SPEC §7: 1.0 is fit, 10.0 the clamp). */
export const MIN_PICTURE_ZOOM = 1;
export const MAX_PICTURE_ZOOM = 10;

function clampZoom(value: number): number {
  if (!Number.isFinite(value)) return MIN_PICTURE_ZOOM;
  return Math.min(MAX_PICTURE_ZOOM, Math.max(MIN_PICTURE_ZOOM, value));
}

/**
 * The zoom after a pinch event's fractional `delta`: `zoom * (1 + delta)`,
 * clamped to `MIN_PICTURE_ZOOM..MAX_PICTURE_ZOOM`. A pinch delta that would
 * take the picture past 1.0 (zooming out of fit) stops at 1.0, as upstream
 * does; a negative delta at 1.0 leaves it there.
 */
export function applyPinchZoom(zoom: number, delta: number): number {
  if (!Number.isFinite(zoom)) return MIN_PICTURE_ZOOM;
  if (!Number.isFinite(delta)) return clampZoom(zoom);
  return clampZoom(zoom * (1 + delta));
}

/**
 * The zoom after a wheel turn, for the Ctrl/Command-wheel zoom mapping: a
 * wheel line (`deltaMode: "lines"`) is 10 % zoom per notch; a trackpad's
 * point delta is 1 % per point (a typical two-finger swipe reports tens of
 * points). P1.6 calibrates both against the user's devices.
 */
export function applyWheelZoom(
  zoom: number,
  delta: number,
  deltaMode: "lines" | "points",
): number {
  const perUnit = deltaMode === "lines" ? 0.1 : 0.01;
  return applyPinchZoom(zoom, delta * perUnit);
}
