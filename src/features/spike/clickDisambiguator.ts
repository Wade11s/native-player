// Single-click vs double-click disambiguation for a video cell (P0.4).
//
// NSH reports a press with `PressEvent.clickCount` (`nsh/types.d.ts`): `1` for
// a click, `2` for a double click, and the second click of a double click
// arrives **as its own press** (the documented test step presses twice within
// 500 ms: `nsh test` counts them as a double press). That means a cell that
// runs "Play/Pause" on a single click and "Single Mode" on a double click has
// to wait out the double-click window before running the single-click action,
// or a double click toggles playback twice (and flickers) before it expands.
//
// The window is NSH's/AppKit's own double-click interval: 500 ms. A timer
// shorter than that would fire the single click before the second press
// arrives, so `DOUBLE_CLICK_WINDOW_MS` is exactly that value.

/** How long a single click waits for a second press before it runs: NSH
 * counts a second press of the same view within 500 ms as `clickCount: 2`. */
export const DOUBLE_CLICK_WINDOW_MS = 500;

/** The disambiguator one cell owns. */
export interface ClickDisambiguator {
  /** A press arrived, with NSH's `PressEvent.clickCount`. */
  readonly click: (clickCount: number) => void;
  /** Drops a pending single click (the cell went away, or a drag started). */
  readonly cancel: () => void;
}

export interface ClickDisambiguatorOptions {
  /** Runs once, `delayMs` after the last press of a single click. */
  onSingleClick: () => void;
  /** Runs once per double click (the second press), never after a single. */
  onDoubleClick: () => void;
  /** The window (default `DOUBLE_CLICK_WINDOW_MS`); a manual clock moves it. */
  delayMs?: number;
}

/**
 * A single/double-click splitter over `setTimeout` (the app's clock: a test
 * with `open(..., { clock })` moves it with `app.clock.runFor`, so no test
 * waits in real time):
 *
 * - `clickCount: 1` (re)starts the single-click timer;
 * - `clickCount: 2` cancels it and runs `onDoubleClick` at once;
 * - `clickCount >= 3` is ignored: a triple click is not a second double click
 *   (the platform's own click counter resets after its window).
 */
export function createClickDisambiguator(
  options: ClickDisambiguatorOptions,
): ClickDisambiguator {
  const delayMs = options.delayMs ?? DOUBLE_CLICK_WINDOW_MS;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const cancel = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };

  return {
    click(clickCount: number) {
      if (clickCount === 2) {
        cancel();
        options.onDoubleClick();
        return;
      }
      if (clickCount > 2) return;
      cancel();
      timer = setTimeout(() => {
        timer = null;
        options.onSingleClick();
      }, delayMs);
    },
    cancel,
  };
}
