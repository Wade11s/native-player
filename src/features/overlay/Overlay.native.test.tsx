// The adaptive overlay on screen (P1.6, issue #12), under **both** plain
// headless `nsh test` and the off-screen macOS host
// `nsh test --target macos --headless`.
//
// It opens `./OverlayPreview.tsx`, which mounts the production `CellOverlay`
// with a real `CellOverlayController` over the real `player-core`
// `OverlayEngine`, and simulated cell state instead of a video — no clip, no
// decoder, no sound (`ao=null` is irrelevant here: no session is opened at
// all). Every timing assertion moves a **manual clock** (`app.wait`), so the
// 300 ms show delay, the 3 s timeout and the 500 ms leave are proved without
// one real sleep.
//
// Readiness discipline (the brief's rule): every press is preceded by a
// `waitFor` on the control it aims at, and every press that opens something is
// followed by a `waitFor` on what it opened. That is what stops a cold native
// launch from racing the first step.
//
// The chrome is mounted whether it is up or away (that is what makes the fade
// a real transition), so "is the overlay showing?" is read as the chrome's
// effective opacity — `0` away, `overlay_opacity / 100` up — never as the mere
// presence of a view.
import { type App, expect, open, test } from "nsh/test";

const ENTRY = "./OverlayPreview.tsx";

/** The preview's `overlay_opacity` (upstream's default 70). */
const UP_OPACITY = 0.7;

/** The chrome's effective opacity: how the overlay shows, or does not. */
function chromeOpacity(app: App, cell: string): number {
  const style = app.viewStyle(`id:overlay-chrome-${cell}`);
  return style === null ? -1 : Math.round(style.effectiveOpacity * 100) / 100;
}

/** Open the stage on a manual clock, ready for the first step. */
async function openPreview(): Promise<App> {
  const app = await open(ENTRY, {
    platform: "macos",
    width: 1280,
    height: 800,
    clock: {},
  });

  await app.waitFor("id:hit-a");
  return app;
}

/**
 * Bring a cell's overlay up: park the pointer on the cell's label (outside the
 * cell), then hover its hit layer.
 *
 * The neutral stop is not decoration. Measured: a `hover` that follows a
 * `press` elsewhere in the same app does not deliver `onMouseEnter` to the new
 * view, because the pointer never left it as far as the host is concerned;
 * hovering something else first makes the move a real leave-then-enter. The
 * same step is what a user does by moving the mouse across the grid.
 */
async function showOverlay(app: App, cell: string): Promise<void> {
  await app.waitFor(`id:hit-${cell}`);
  await app.hover(`id:tier-${cell}`);
  await app.hover(`id:hit-${cell}`);
  // The preview sets `overlay_delayed: false`, so no delay to wait out; one
  // frame is enough for the state to be applied.
  await app.wait(20);
}

/**
 * Bring cell `a`'s overlay up with the stage's own action, for a screenshot.
 *
 * A `press` moves the harness's pointer onto the pressed control and leaves it
 * captured there, so a `hover` right after one does not reach another view
 * (measured on NSH 0.10.1, both modes). The stage's "Overlay up" action asks
 * the controller directly instead, which is also what a screenshot needs: the
 * overlay stays up while the clock does not move.
 */
async function raiseOverlay(app: App): Promise<void> {
  await app.waitFor("id:preview-overlay-up");
  await app.press("id:preview-overlay-up");
}

/** The last action the stage recorded, e.g. `"play_pause"`. */
function lastAction(app: App): string {
  const line = app
    .texts()
    .find((text) => text.startsWith("Last action: "));
  if (line === undefined) return "";
  return line.slice("Last action: ".length).split(" x")[0] ?? "";
}

/** The number the last action carried (a seek position, a volume percentage,
 * a seek delta), or `null` when it carried none. */
function lastDetail(app: App): number | null {
  const line = app
    .texts()
    .find((text) => text.startsWith("Last action: "));
  const match = line === undefined ? null : /\((-?\d+(?:\.\d+)?)\)$/.exec(line);
  return match === null ? null : Number(match[1]);
}

/** The probe host's entry: a test-only stage with diagnostics, so the
 * screenshot stage (`OverlayPreview.tsx`) keeps the shape its committed
 * evidence shows. */
const PROBE_ENTRY = "./OverlayProbe.tsx";

/** Open the probe host on a manual clock. */
async function openProbe(): Promise<App> {
  const app = await open(PROBE_ENTRY, {
    platform: "macos",
    width: 1280,
    height: 800,
    clock: {},
  });
  await app.waitFor("id:probe-arm");
  return app;
}

/** How many times an action ran, read from the probe host's totals line. */
function countOf(app: App, action: string): number {
  const line = app
    .texts()
    .find((text) => text.startsWith("Actions: "));
  if (line === undefined) return -1;
  const match = new RegExp(`(?:^| )${action}=(\\d+)`).exec(line);
  return match === null ? 0 : Number(match[1]);
}

test("every tier is in its own layout", async () => {
  const app = await openPreview();

  try {
    // Sizes picked so each tier is represented: 600×320 Full, 300×180 Compact,
    // 200×100 Strip, 140×80 Mini.
    for (const cell of ["a", "b", "c", "d"]) {
      await app.waitFor(`id:cell-${cell}`);
      expect(chromeOpacity(app, cell)).toBe(0);
    }

    // Hovering one cell brings up that one only.
    await showOverlay(app, "a");
    expect(chromeOpacity(app, "a")).toBe(UP_OPACITY);
    for (const other of ["b", "c", "d"]) {
      expect(chromeOpacity(app, other)).toBe(0);
    }
  } finally {
    app.dispose();
  }
});

test("the transport controls act once each and never on the cell behind them", async () => {
  const app = await openPreview();
  try {
    await showOverlay(app, "a");

    await app.waitFor("id:overlay-play-pause-a");
    await app.press("id:overlay-play-pause-a");
    await app.waitFor("text:/Last action: play_pause x1/");
    expect(lastAction(app)).toBe("play_pause");

    await app.waitFor("id:overlay-previous-a");
    await app.press("id:overlay-previous-a");
    await app.waitFor("text:/Last action: previous x1/");

    await app.waitFor("id:overlay-next-a");
    await app.press("id:overlay-next-a");
    await app.waitFor("text:/Last action: next x1/");

    await app.waitFor("id:overlay-mute-a");
    await app.press("id:overlay-mute-a");
    await app.waitFor("text:/Last action: mute x1/");

    await app.waitFor("id:overlay-parameters-a");
    await app.press("id:overlay-parameters-a");
    await app.waitFor("text:/Last action: parameters x1/");

    await app.waitFor("id:overlay-size-a");
    await app.press("id:overlay-size-a");
    await app.waitFor("text:/Last action: size_step x1/");

    await app.waitFor("id:overlay-close-a");
    await app.press("id:overlay-close-a");
    await app.waitFor("text:/Last action: close x1/");

    // The controls are siblings *after* the hit layer (P0.4 §6): a press on one
    // never reaches the cell's own click, so no second play/pause arrived.
    expect(app.texts()).not.toContain("Last action: play_pause x2");
  } finally {
    app.dispose();
  }
});

test("a double click enters Single Mode and never pauses first", async () => {
  const app = await openPreview();

  try {
    await app.waitFor("id:hit-a");
    // Two presses within the 500 ms window: NSH reports the second as
    // `clickCount: 2` (P0.4 §4).
    await app.press("id:hit-a");
    await app.press("id:hit-a");

    await app.waitFor("text:/Last action: single_mode x1/");
    // The single click waited out its window and was cancelled: playback never
    // toggled, so a double click cannot flicker.
    await app.wait(600);
    expect(app.texts()).not.toContain("Last action: play_pause x1");
    expect(lastAction(app)).toBe("single_mode");
  } finally {
    app.dispose();
  }
});

test("a single click plays or pauses after its window", async () => {
  const app = await openPreview();

  try {
    await app.waitFor("id:hit-a");
    await app.press("id:hit-a");

    // Nothing yet: the window has not passed.
    await app.wait(200);
    expect(app.texts()).not.toContain("Last action: play_pause x1");

    await app.wait(400);
    await app.waitFor("text:/Last action: play_pause x1/");
  } finally {
    app.dispose();
  }
});

test("the overlay goes after its timeout and leaves its marks and line", async () => {
  const app = await openPreview();
  try {
    await showOverlay(app, "a");
    expect(chromeOpacity(app, "a")).toBe(UP_OPACITY);

    // Nothing stays while the controls are up.
    expect(app.shows("id:mark-loud-a")).toBe(false);

    // The timeout is 3 s, and the pointer is over the cell but not over the
    // controls, so `overlay_keep_pointed` does not hold it.
    await app.wait(3_100);
    expect(chromeOpacity(app, "a")).toBe(0);

    // What stays: the marks (`overlay_marks` on) and the line (`overlay_line`
    // on, with a length to be somewhere in).
    await app.waitFor("id:mark-loud-a");
    await app.waitFor("id:mark-zoomed-a");
    await app.waitFor("id:overlay-line-a");
  } finally {
    app.dispose();
  }
});

test("the error state says what failed and offers Retry and Close", async () => {
  const app = await openPreview();

  try {
    await app.waitFor("id:preview-error");
    await app.press("id:preview-error");

    await app.waitFor("id:overlay-error-a");
    await app.waitFor("id:overlay-error-reason-a");
    expect(app.texts()).toContain("This video could not be played");

    await app.waitFor("id:overlay-retry-a");
    await app.press("id:overlay-retry-a");
    await app.waitFor("text:/Last action: retry x1/");
  } finally {
    app.dispose();
  }
});

test("the loading chip shows with the overlay itself away", async () => {
  const app = await openPreview();

  try {
    // Never shown: no hover, so the chrome stays away…
    expect(chromeOpacity(app, "a")).toBe(0);

    await app.waitFor("id:preview-loading");
    await app.press("id:preview-loading");

    // …and the loading chip shows anyway, as `OVERLAY.md` says it must.
    await app.waitFor("id:overlay-loading-a");
    expect(app.texts()).toContain("Loading…");
    expect(chromeOpacity(app, "a")).toBe(0);
  } finally {
    app.dispose();
  }
});

test("a paused cell kept pointed at holds the overlay, and a click lets it go", async () => {
  const app = await openPreview();

  try {
    // Cell `b` starts paused in the stage (it is its `isPlaying: false`), so
    // its "Paused" mark is there from the first frame.
    await app.hover("id:tier-b");
    await app.hover("id:hit-b");
    await app.wait(20);
    expect(chromeOpacity(app, "b")).toBe(UP_OPACITY);

    // Resting on the controls keeps it up past its timeout
    // (`overlay_keep_pointed`, `video_block.py:1666-1677`).
    await app.waitFor("id:overlay-mute-b");
    await app.hover("id:overlay-mute-b");
    await app.wait(3_500);
    expect(chromeOpacity(app, "b")).toBe(UP_OPACITY);

    // A click spends the pointer's rest: the next timeout takes it.
    await app.press("id:overlay-mute-b");
    await app.wait(3_100);
    expect(chromeOpacity(app, "b")).toBe(0);
  } finally {
    app.dispose();
  }
});

test("each cell's marks and status chips carry their own id", async () => {
  const app = await openPreview();

  try {
    // Cell `a` plays, and the stage reports no new position: a second of its
    // own time standing still is upstream's buffering rule, and its chip is its
    // own (`overlay-loading-a`), not every cell's.
    expect(app.shows("id:overlay-loading-a")).toBe(false);
    await app.wait(1_100);
    await app.waitFor("id:overlay-loading-a");
    expect(app.texts()).toContain("Buffering…");
    expect(app.shows("id:overlay-loading-b")).toBe(false);

    // The marks are per cell too: `a`'s loud mark must not answer for `b`'s
    // paused one, and each keeps its own id.
    await app.waitFor("id:mark-loud-a");
    await app.waitFor("id:mark-paused-b");
    expect(app.shows("id:mark-loud-b")).toBe(false);
    expect(app.shows("id:mark-paused-a")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("a paused cell never shows the buffering chip", async () => {
  const app = await openPreview();

  try {
    // Cell `b` is paused in the stage, so its time standing still is not a
    // wait (`_is_watched`: not paused). Several seconds of it change nothing.
    await app.wait(4_000);
    expect(app.shows("id:overlay-loading-b")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("a playing cell whose time moves never shows the buffering chip", async () => {
  const app = await openProbe();

  try {
    for (let step = 0; step < 2; step += 1) {
      await app.press("id:probe-move");
      await app.wait(600);
      expect(app.shows("id:overlay-loading-probe")).toBe(false);
    }
  } finally {
    app.dispose();
  }
});

test("a playing cell whose first report is position 0 still arms the stall watch", async () => {
  const app = await openProbe();
  try {
    await app.waitFor("id:probe-zero-start");

    // Brand-new controller whose very first setCell reports position 0.
    await app.press("id:probe-zero-start");
    expect(app.shows("id:overlay-loading-zero")).toBe(false);

    await app.wait(600);
    expect(app.shows("id:overlay-loading-zero")).toBe(false);

    // Repeating position 0 is not a move: it must NOT restart the 1 s deadline
    // (so at ~1.15 s from the first report the chip is already due).
    await app.press("id:probe-zero-repeat");
    expect(app.shows("id:overlay-loading-zero")).toBe(false);
    await app.wait(550);

    await app.waitFor("id:overlay-loading-zero", { timeout: 5_000 });
    expect(app.shows("id:overlay-loading-zero")).toBe(true);
    expect(app.texts()).toContain("Buffering…");

    // Position moving again clears the stall chip immediately.
    await app.press("id:probe-zero-move");
    await app.waitFor("id:overlay-loading-zero", { state: "gone", timeout: 5_000 });
    expect(app.shows("id:overlay-loading-zero")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("a wheel over the hit layer seeks forward and back by the bound percentage", async () => {
  const app = await openPreview();
  try {
    await app.waitFor("id:hit-a");

    try {
      // 50 points is one notch (`POINTS_PER_NOTCH`), and NSH's positive `y` is
      // down, which is upstream's `Wheel-Down`: +1 % of the cell's 4 minutes.
      await app.wheel("id:hit-a", { y: 50 });
    } catch (error) {
      // `app.wheel` is documented headless-only; the native host rejects it —
      // and ONLY that code means "unsupported", never a real failure.
      expect((error as { code?: string }).code).toBe("ERR_NSH_TEST_UNSUPPORTED");
      return;
    }

    await app.waitUntil(() => lastDetail(app) === 2_400);
    expect(lastAction(app)).toBe("seek_relative");

    // The other way is the other direction, not the same number again.
    await app.wheel("id:hit-a", { y: -50 });
    await app.waitUntil(() => lastDetail(app) === -2_400);
    expect(lastAction(app)).toBe("seek_relative");
  } finally {
    app.dispose();
  }
});

test("dragging the seek bar previews while it moves and lands on the release", async () => {
  const app = await openPreview();
  try {
    await showOverlay(app, "a");
    await app.waitFor("id:overlay-chrome-a >> label:Seek");

    // A drag lands on the thumb and follows it; far left asks for the minimum.
    await app.drag("id:overlay-chrome-a >> label:Seek", { x: -1_000, y: 0 });
    await app.waitUntil(() => lastAction(app) === "seek");
    // The far-left drag asks for the minimum; the preview callback it carries
    // while moving is throttled and proved at the controller level.
    expect(lastDetail(app)).toBe(0);
  } finally {
    app.dispose();
  }
});

test("a disposed controller's timers never call back, and disposing twice is safe", async () => {
  const app = await openProbe();
  try {
    await app.waitFor("id:probe-dispose");
    await app.press("id:probe-dispose");

    // The probe armed the show delay, the click window, the buffering deadline
    // and the hide timeout, then disposed, and was called into again. None of
    // those calls may reach the shell — not at once, and not later.
    expect(countOf(app, "probe_disposed_play_pause")).toBe(0);
    expect(countOf(app, "probe_disposed_seek")).toBe(0);
    expect(countOf(app, "probe_disposed_pan")).toBe(0);
    expect(countOf(app, "probe_disposed_seek_relative")).toBe(0);

    await app.wait(5_000);
    expect(countOf(app, "probe_disposed_play_pause")).toBe(0);
    expect(countOf(app, "probe_disposed_seek")).toBe(0);
    expect(countOf(app, "probe_disposed_pan")).toBe(0);
  } finally {
    app.dispose();
  }
});

test("the same probe without dispose does call back, so that check is not vacuous", async () => {
  const app = await openProbe();
  try {
    await app.waitFor("id:probe-live");
    await app.press("id:probe-live");

    // Its click window is out 500 ms later and plays/pauses the probe's cell.
    await app.waitUntil(() => countOf(app, "probe_live_play_pause") === 1);
  } finally {
    app.dispose();
  }
});

test("light and dark screenshots of the overlay over a cell", async () => {
  const app = await openPreview();
  try {
    await showOverlay(app, "a");

    try {
      // The app's own scheme, never the OS's (`setColorScheme`, not
      // `open({ colorScheme })` and never `defaults write`).
      const current = app.texts().find((text) => text.startsWith("Appearance: "));
      if (current === "Appearance: Dark") {
        await app.waitFor("id:preview-appearance-toggle");
        await app.press("id:preview-appearance-toggle");
      }
      await app.waitFor("text:Appearance: Light");
      await raiseOverlay(app);
      const light = await app.screenshot(".nsh/p1.6-overlay-light.png");
      expect(light.length).toBeGreaterThan(0);

      await app.waitFor("id:preview-appearance-toggle");
      await app.press("id:preview-appearance-toggle");
      await app.waitFor("text:Appearance: Dark");
      await raiseOverlay(app);
      const dark = await app.screenshot(".nsh/p1.6-overlay-dark.png");
      expect(dark.length).toBeGreaterThan(0);

      // And the error state, dark, as the issue asks for evidence of a failure.
      await app.waitFor("id:preview-error");
      await app.press("id:preview-error");
      await app.waitFor("id:overlay-error-a");
      const error = await app.screenshot(".nsh/p1.6-overlay-error-dark.png");
      expect(error.length).toBeGreaterThan(0);
    } catch (error) {
      // Pure headless draws nothing: NSH rejects the screenshot there with a
      // message (no code) that names the missing platform. Anything else is a
      // real failure and must not be swallowed.
      const message = String(error);
      if (
        !message.includes("a screenshot needs a real platform") &&
        !message.includes("ERR_NSH_TEST_UNSUPPORTED")
      ) {
        throw error;
      }
      expect(await screenshotRejection(app)).toContain("real platform");
    }
  } finally {
    app.dispose();
  }
});

/** The documented headless rejection, as a value the test can assert. */
async function screenshotRejection(app: App): Promise<string> {
  try {
    await app.screenshot();
    return "";
  } catch (error) {
    return String(error);
  }
}
