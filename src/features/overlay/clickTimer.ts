// Single-click vs double-click for a video cell (P1.6, issue #12).
//
// This is the overlay's own copy of the splitter the P0.4 spike measured, not
// an import from it: `src/features/spike/` is verification code and never
// reaches production (`AGENTS.md` §4, Issue #12's brief). The behaviour is the
// one the spike proved on NSH 0.10.1
// (`docs/spike/p0.4-input-and-overlay.md` §3-4):
//
// - `PressEvent.clickCount` is `1` for a click and `2` for a double click;
// - the second press of a double click arrives as **its own press**, so a cell
//   that plays/pauses on one click and enters Single Mode on two has to wait
//   the window out or it toggles playback twice and flickers;
// - NSH/AppKit's double-click window is 500 ms, which is why the timer is
//   exactly that: a shorter one fires before the second press can arrive;
// - a third click in a row is ignored — the platform's own click counter
//   starts again after its window, so it is not a second double click.
//
// Everything is `setTimeout`, so `open(..., { clock })` moves it with
// `app.clock.runFor` and no test ever waits in real time. `cancel()` is called
// on close, on drag start and on dispose, because NSH's TSX has no unmount
// hook: a pending click that outlived its cell would play the next video.

/** How long a single click waits for a second press: NSH counts a second
 * press of the same view within 500 ms as `clickCount: 2`. */
export const DOUBLE_CLICK_WINDOW_MS = 500;

/** The splitter one cell owns. */
export interface ClickTimer {
  /** A press arrived, with NSH's `PressEvent.clickCount`. */
  readonly press: (clickCount: number) => void;
  /** Drops a pending single click (the cell went away, or a drag started). */
  readonly cancel: () => void;
  /** Whether a single click is waiting out its window. */
  readonly isPending: () => boolean;
}

export interface ClickTimerOptions {
  /** Runs once, `delayMs` after the last press of a single click. */
  onSingleClick: () => void;
  /** Runs once per double click (the second press), never after a single. */
  onDoubleClick: () => void;
  /** The window (default `DOUBLE_CLICK_WINDOW_MS`); a manual clock moves it. */
  delayMs?: number;
}

/**
 * A single/double-click splitter over `setTimeout`.
 *
 * - `clickCount: 1` (re)starts the single-click timer;
 * - `clickCount: 2` cancels it and runs the double-click action at once;
 * - `clickCount >= 3` is ignored;
 * - `clickCount: 0` (a keyboard press or an assistive technology's default
 *   action) runs the single-click action at once: nothing is coming after it,
 *   and making a keyboard user wait 500 ms would be a bug.
 */
export function createClickTimer(options: ClickTimerOptions): ClickTimer {
  const delayMs = options.delayMs ?? DOUBLE_CLICK_WINDOW_MS;
  let timer: number | null = null;

  const cancel = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };

  return {
    press(clickCount: number) {
      if (clickCount === 2) {
        cancel();
        options.onDoubleClick();
        return;
      }

      if (clickCount > 2) return;

      if (clickCount === 0) {
        cancel();
        options.onSingleClick();
        return;
      }

      cancel();
      timer = setTimeout(() => {
        timer = null;
        options.onSingleClick();
      }, delayMs);
    },
    cancel,
    isPending: () => timer !== null,
  };
}
