/**
 * The app's motion tokens (see `DESIGN.md` "Motion tokens").
 *
 * These constants are the single source for durations and distances used by
 * motions and animated values; `src/ui` components write the same values as
 * Tailwind classes (`duration-[180ms]`, `active:scale-[0.97]`). Reduced
 * motion collapses every token to instant (`motion-reduce:transition-none`,
 * motions gated on `reduceMotion()`).
 */
export const motion = {
  /** A hover wash, a color-only change. */
  instant: 120,
  /** A press, a control's state change. */
  fast: 180,
  /** Moving into place: a glyph swap, a selection sliding. */
  base: 240,
  /** Reveals: the shell card, menus opening. */
  slow: 360,
  /** The scale a whole control presses to. */
  pressScale: 0.97,
  /** The scale an icon button presses to. */
  pressScaleIcon: 0.95,
  /** How far an entering view rises (points). */
  enterRise: 8,
  /** The scale an entering view starts from. */
  enterScale: 0.97,
  /** A soft settle for presses (AffectUI's curve). */
  settle: [0.22, 1, 0.36, 1] as [number, number, number, number],
} as const;
