// The window behaviors on the **real** window: a title the app sets only when
// it changed, Always on Top through `WindowRef.set`, a real minimize that the
// window reports back, real silent `PlayerEngine` sessions driving
// `pause_minimized` and the display-sleep modes, a real render source whose
// visibility the controller drives, and the cursor policy's AppKit call proven
// to have run on the main thread.
//
// No `modules` here on purpose: this file runs against the real `player-core`
// and the real off-screen host under `nsh test --target macos --headless`
// (`AGENTS.md` §4). Nothing appears on the machine's screen, nothing is left
// running, and the app's theme is switched with `setColorScheme` — never the
// macOS system appearance.
//
// **Cleanup is part of every test** (review H2): the body runs inside a
// `try/finally` that presses "Normalize" (restore the window, come back from
// away, close the sessions and the render source, show the cursor, cancel the
// timers) and awaits `minimized: no` before the test ends. A failed assertion
// therefore never leaves the pointer hidden or the window minimized, and a
// failing cleanup fails an otherwise-passing test loudly instead of being
// swallowed. Every test reads the counters **relative to what it found**, so
// the suite also passes when it runs twice in one process (the Rust module's
// state is process-wide).
//
// Full screen is covered by the pure policy and the controller's unit test,
// not here: a native full-screen transition starts a Space animation, and the
// policy forbids putting a window on the user's screen for a check. Minimize
// is safe in the off-screen host and is exercised below, read back through
// `window.state()`.
import { type App, expect, open, test } from "nsh/test";

async function openPreview() {
  return open("./WindowPreview.tsx", {
    platform: "macos",
    width: 900,
    height: 760,
  });
}

type Preview = Awaited<ReturnType<typeof openPreview>>;

/**
 * Whether this run has a real platform host behind the window. A pure headless
 * run draws nothing, so `app.screenshot` rejects with the runner's own "needs a
 * real platform" error; every test below then skips itself (only the probe,
 * never an assertion, is inside the `try`). The `--target macos --headless`
 * run is where they do their work.
 */
async function nativeHost(app: Preview): Promise<boolean> {
  try {
    const probe = await app.screenshot();
    return probe.length > 0;
  } catch (error) {
    const message = String((error as { message?: string }).message ?? error);
    if (message.includes("needs a real platform") || message.includes("ERR_NSH_TEST_UNSUPPORTED")) {
      return false;
    }
    throw error;
  }
}

/**
 * Presses a control, bringing it into view first: the preview is taller than
 * the off-screen window, and its content is one scroll view. A press alone
 * only works on what is on screen, so this scrolls back and forth until the
 * control is reachable and then presses it (a real user scrolls the same way).
 */
async function press(app: Preview, label: string): Promise<void> {
  const selector = `label:${label}`;
  let lastError: unknown = null;
  for (const distance of [0, -1200, -600, 600, 1200, -2400, 2400]) {
    if (distance !== 0) {
      try {
        // The preview's one scroll view (`testID: preview-scroll`), by its id:
        // dragging a control would press it instead of scrolling.
        await app.scroll("id:preview-scroll", distance);
      } catch {
        // No scroll view: just try to press.
      }
    }
    try {
      await app.press(selector);
      return;
    } catch (error) {
      lastError = error;
    }
  }
  throw lastError ?? new Error(`no pressable view matches ${selector}`);
}

/**
 * Puts the app back to a neutral state: the window restored and not away, all
 * sessions closed, the render source closed, the cursor shown, the timers
 * cancelled. Bounded: a window that will not come back fails the test instead
 * of hanging it.
 */
async function normalize(app: Preview): Promise<void> {
  await press(app, "Normalize the window and the app");
  // The read-out is at the top of the screen (a short window would otherwise
  // have to scroll to read it) and states every part of the cleanup: the
  // window is not minimized, the cursor is shown in the policy *and* in AppKit,
  // **the preview's own** sessions are gone from the roster (counted from every
  // id it opened, review N5/R3-M2 — `in roster 0` with a non-zero `tracked` is
  // the assertion, never `0` out of `0`), the bridge no longer holds this
  // window's per-window state (review R3-M1: `window in bridge no`) and no
  // power assertion is held.
  await app.waitFor(
    "text:/cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked \\d+ · in roster 0 · window in bridge no · power none/",
    { timeout: 15_000 },
  );
}

/** Runs one native test body with the mandatory cleanup around it. */
async function withPreview(body: (app: Preview) => Promise<void>): Promise<void> {
  const app: App = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }
  let bodyFailed = false;
  try {
    await body(app);
  } catch (error) {
    bodyFailed = true;
    throw error;
  } finally {
    try {
      await normalize(app);
    } catch (cleanupError) {
      // A cleanup failure must fail loudly — unless the body already threw, in
      // which case the original error is the one worth reporting.
      if (!bodyFailed) {
        throw cleanupError;
      }
    }
  }
}

/** The cursor read-out's numbers, so assertions can be relative. */
function cursorCounters(app: Preview): { hides: number; unhides: number } {
  const text = app.texts().find((entry) => entry.startsWith("Cursor:"));
  expect(text).toBeDefined();
  const hides = /\bhide (\d+)/.exec(text ?? "");
  const unhides = /\bunhide (\d+)/.exec(text ?? "");
  expect(hides).not.toBe(null);
  expect(unhides).not.toBe(null);
  return { hides: Number(hides?.[1] ?? 0), unhides: Number(unhides?.[1] ?? 0) };
}

/**
 * Waits for on-screen text with a generous budget: the off-screen host runs
 * real mpv sessions and a real renderer, and this machine may be busy, so a
 * fixed 5 s is not enough for a frame that has to be committed under load
 * (review R3 runs saw a 5 s wait expire while the host was still catching up).
 */
async function waitForText(app: Preview, selector: string): Promise<void> {
  await app.waitFor(selector, { timeout: 15_000 });
}

/** The render source read-out's counters. */
function renderCounters(app: Preview): {
  rendered: number;
  skipped: number;
  visible: boolean;
} {
  const text = app.texts().find((entry) => entry.startsWith("render source: rendered"));
  expect(text).toBeDefined();
  const rendered = /rendered (\d+)/.exec(text ?? "");
  const skipped = /skipped (\d+)/.exec(text ?? "");
  const visible = /visible: (yes|no)/.exec(text ?? "");
  return {
    rendered: Number(rendered?.[1] ?? 0),
    skipped: Number(skipped?.[1] ?? 0),
    visible: visible?.[1] === "yes",
  };
}

test("the window title follows the grid and the playlist, change only", async () => {
  await withPreview(async (app) => {
    await press(app, "Sync title with one cell");
    await app.waitFor("text:/Title: Sunset - NativePlayer$/");

    await press(app, "Sync title with two cells");
    await app.waitFor("text:/Title: NativePlayer$/");

    await press(app, "Sync title with a playlist");
    await app.waitFor("text:/Title: preview\\.gpls$/");

    await press(app, "Mark the playlist modified");
    await app.waitFor("text:/Title: preview\\.gpls\\*$/");

    // One cell again: the playlist keeps its marker and the cell its name.
    await press(app, "Sync title with one cell");
    await app.waitFor("text:/Title: Sunset - preview\\.gpls\\*$/");

    // Turning the video's name off leaves the playlist's name and marker.
    await press(app, "Toggle the video title");
    await app.waitFor("text:/Title: preview\\.gpls\\*$/");

    // And back on: the single cell's name returns.
    await press(app, "Toggle the video title");
    await app.waitFor("text:/Title: Sunset - preview\\.gpls\\*$/");

    // The window survived every title push (the title was set, not replaced)
    // and still reports its state.
    await app.waitFor("text:/Mode: normal/");
  });
});

test("Always on Top and a playlist's window state go through the window", async () => {
  await withPreview(async (app) => {
    await app.waitFor("text:/Always on top: off/");
    await press(app, "Toggle always on top");
    await app.waitFor("text:/Always on top: on/");
    await press(app, "Toggle always on top");
    await app.waitFor("text:/Always on top: off/");

    // The saved state here is the windowed one, so no Space or zoom happens on
    // the user's screen; the mode is a real request the window reports back.
    await press(app, "Apply a playlist window state");
    await app.waitFor("text:/Mode: normal/");
    // The fullscreen note is the windowed mode the window is in.
    await app.waitFor("text:/Fullscreen returns to: normal/");
  });
});

test("real sessions: minimizing pauses the playing cell and restore resumes only it", async () => {
  await withPreview(async (app) => {
    await press(app, "Load a playing session");
    await press(app, "Load a paused session");
    // The baseline, before minimizing: this is what the window owns (review
    // N5). Every count below is filtered to the ids this preview opened, so a
    // session another window (or another run in the same process) holds cannot
    // disturb the assertions.
    await app.waitFor("text:/owned sessions 2 · playing 1 · paused 1/");

    await app.waitFor("text:/minimized: no/");
    await app.waitFor("text:/away: no/");

    // One press minimizes and comes back on the controller's own timer: a
    // minimized window's own controls cannot be pressed from outside, so the
    // return trip is scheduled inside the app and both states are read off the
    // real window (`scheduleRestore`, not an uncancelled `setTimeout`).
    await press(app, "Minimize and restore the window");
    await app.waitFor("text:/minimized: yes/");
    // The window going away is what pauses the cells and holds only the system
    // awake (upstream `away_changed`), reported by the real policy.
    await app.waitFor("text:/away: yes/");
    // The playing cell really paused; the user-paused one stayed paused; the
    // app remembers exactly one cell to resume.
    await app.waitFor("text:/owned sessions 2 · playing 0 · paused 2/");
    await app.waitFor("text:/auto-paused: 1/");

    // Back: only the auto-paused cell plays again, and nothing is left to
    // resume.
    await app.waitFor("text:/minimized: no/");
    await app.waitFor("text:/away: no/");
    await app.waitFor("text:/owned sessions 2 · playing 1 · paused 1/");
    await app.waitFor("text:/auto-paused: 0/");
  });
});

test("closing the preview's sessions then normalizing keeps the proof they are gone", async () => {
  await withPreview(async (app) => {
    // The bridge holds this window's per-window state while the window lives
    // (review R3-M1), reported without asking a second time.
    await app.waitFor("text:/window in bridge: yes/");

    await press(app, "Load a playing session");
    await press(app, "Load a paused session");
    // Two real ids opened, both still in the engine's roster.
    await app.waitFor(
      "text:/owned sessions 2 · playing 1 · paused 1 · tracked 2 · in roster 2/",
      { timeout: 15_000 },
    );
    // Let the two silent sessions settle before closing them: a close is
    // cheapest (and the read-out most deterministic) once mpv has loaded the
    // clip, and this test is about the proof of absence, not about teardown
    // during load.
    await app.wait(300);

    // Close, then let the mandatory cleanup close again with nothing open: the
    // ids the preview opened survive both cleanups, so `in roster 0` filters a
    // non-empty list — a `closeSession` that did nothing would answer `2` here,
    // and a cleanup that erased the list would report `tracked 0` (review
    // R3-M2).
    await press(app, "Close this preview's sessions");
    await app.waitFor(
      "text:/owned sessions 0 · playing 0 · paused 0 · tracked 2 · in roster 0/",
      { timeout: 15_000 },
    );
    await press(app, "Normalize the window and the app");
    await app.waitFor(
      "text:/cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked 2 · in roster 0 · window in bridge no · power none/",
      { timeout: 15_000 },
    );

    // Repeated cleanup and late window events after disposal must never
    // re-register the window in live bridge windowIds() (review round 4 R3-M1).
    await press(app, "Re-check window in bridge");
    await press(app, "Simulate late window mode event");
    await press(app, "Re-check window in bridge");
    await press(app, "Normalize the window and the app");
    await press(app, "Re-check window in bridge");
    await app.waitFor("text:/window in bridge: no/", { timeout: 15_000 });
    await app.waitFor(
      "text:/cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked 2 · in roster 0 · window in bridge no · power none/",
      { timeout: 15_000 },
    );
  });
});

test("the display sleep mode follows real playback and the window state", async () => {
  await withPreview(async (app) => {
    // Nothing plays: no assertion is held (the engine has no sessions here).
    await app.waitFor("text:/Power now: none/");
    const matrix = app.texts().find((text) => text.includes("Mode matrix"));
    expect(matrix).toContain("2 playing in sight: screen");
    expect(matrix).toContain("2 playing away: sleep");
    expect(matrix).toContain("nothing playing: none");
    expect(matrix).toContain("setting off: none");

    // A real, silent session plays: the screen (and the system) stay awake.
    await press(app, "Load a playing session");
    await press(app, "Refresh the display sleep policy");
    await app.waitFor("text:/Power now: screen/");

    // With `pause_minimized` off the playing session keeps playing while the
    // window is away, so only the system stays awake (`SLEEP`), not the screen.
    await press(app, "Toggle pause minimized");
    await app.waitFor("text:/pause_minimized: off/");
    await press(app, "Minimize and restore the window");
    await app.waitFor("text:/minimized: yes/");
    await app.waitFor("text:/away: yes/");
    await app.waitFor("text:/owned sessions 1 · playing 1 · paused 0/");
    await app.waitFor("text:/Power now: sleep/");

    // Back in sight: the screen is held again.
    await app.waitFor("text:/minimized: no/");
    await app.waitFor("text:/away: no/");
    await app.waitFor("text:/Power now: screen/");

    // Nothing plays any more: the assertion is released.
    await press(app, "Close this preview's sessions");
    await app.waitFor("text:/Power now: none/");
    await app.waitFor("text:/owned sessions 0 · playing 0 · paused 0/");

    // Restore the setting for the next test in this process.
    await press(app, "Toggle pause minimized");
    await app.waitFor("text:/pause_minimized: on/");
  });
});

test("the cursor hides over a playing video and shows again at once", async () => {
  await withPreview(async (app) => {
    await press(app, "Show the cursor now");
    await app.waitFor("text:/Cursor: visible/");
    const baseline = cursorCounters(app);

    // A playing video with the pointer over it: the idle tick hides the cursor
    // and the AppKit call runs on the **main thread** (the native proof).
    await press(app, "A video is playing");
    await press(app, "The pointer is over the video");
    await press(app, "Run the cursor idle tick");
    await app.waitFor("text:/Cursor: hidden/");
    await app.waitFor("text:/main thread: yes/");
    await app.waitFor("text:/appkit: hidden/");
    const hidden = cursorCounters(app);
    expect(hidden.hides - baseline.hides).toBe(1);
    expect(hidden.unhides - baseline.unhides).toBe(0);

    // Any activity shows it again, once.
    await press(app, "Note pointer activity");
    await app.waitFor("text:/Cursor: visible/");
    await app.waitFor("text:/appkit: visible/");
    const shown = cursorCounters(app);
    expect(shown.hides - baseline.hides).toBe(1);
    expect(shown.unhides - baseline.unhides).toBe(1);
    await press(app, "Note pointer activity");
    await app.waitFor("text:/Cursor: visible/");
    expect(cursorCounters(app).unhides - baseline.unhides).toBe(1);

    // Hidden again, then the window loses the focus: it must show at once,
    // with a balanced unhide (the AppKit call ran on the main thread).
    await press(app, "Run the cursor idle tick");
    await app.waitFor("text:/Cursor: hidden/");
    await press(app, "Lose the window focus");
    await app.waitFor("text:/Cursor: visible/");
    const blurred = cursorCounters(app);
    expect(blurred.hides - blurred.unhides).toBe(baseline.hides - baseline.unhides);
    await press(app, "Regain the window focus");
    expect(cursorCounters(app).hides - cursorCounters(app).unhides).toBe(
      baseline.hides - baseline.unhides,
    );
  });
});

/** Presses the refresh control until `condition` holds, bounded. */
async function waitForRender(
  app: Preview,
  description: string,
  condition: () => boolean,
  timeoutMs: number,
): Promise<void> {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    await press(app, "Refresh render state");
    if (condition()) {
      return;
    }
    await app.wait(50);
  }
  throw new Error(`render source: ${description} never happened within ${timeoutMs} ms`);
}

/**
 * Presses the refresh control until the source's `rendered` counter stops
 * moving, and answers it: the steady state of a visibility change (the
 * controller's answer, the `gpuView` prop and the renderer's `set_visible` all
 * have to agree before "nothing is drawn while hidden" means anything).
 */
async function settleRendered(app: Preview): Promise<number> {
  let last = renderCounters(app).rendered;
  for (let attempt = 0; attempt < 40; attempt += 1) {
    await app.wait(100);
    await press(app, "Refresh render state");
    const current = renderCounters(app).rendered;
    if (current === last) {
      return current;
    }
    last = current;
  }
  return last;
}

test("the controller's cell visibility drives the real renderer", async () => {
  await withPreview(async (app) => {
    await press(app, "Open a render source");
    // The per-cell `gpuView` really mounted, bound to the opened source and to
    // the controller's `visible` answer (review N6). The renderer sends that
    // prop to the source on every frame, so a prop that does not follow
    // `setCellVisible` would show up as frames that keep being drawn.
    await app.waitFor("id:preview-cell-view");
    expect(app.shows("id:preview-stage")).toBe(true);
    // The first frame really decoded and was published (no fake counters).
    await waitForRender(
      app,
      "a first drawn frame",
      () => renderCounters(app).rendered > 0,
      20_000,
    );
    expect(renderCounters(app).visible).toBe(true);
    expect(app.texts()).toContain("cell in the layout: shown · visible: yes");

    // The layout hides it: frames are drained (skipped) and none is drawn or
    // uploaded. The controller called `Windowing.setCellVisibility`, which
    // called the renderer's existing `set_visible` — no test-side registry.
    await press(app, "Hide the cell in the layout");
    await app.waitFor("text:/cell in the layout: hidden · visible: no/");
    // The controller's answer, the `gpuView` `visible` prop and the renderer's
    // `set_visible` settle a frame or two later (the renderer sends the prop on
    // every frame): wait for the counters to stop moving, then assert the
    // steady state — a prop that did not follow the controller would keep the
    // cell drawing, so `rendered` would keep growing here.
    const hiddenRendered = await settleRendered(app);
    const hiddenSkipped = renderCounters(app).skipped;
    await waitForRender(
      app,
      "drained frames while hidden",
      () => renderCounters(app).skipped > hiddenSkipped,
      10_000,
    );
    expect(renderCounters(app).visible).toBe(false);
    expect(renderCounters(app).rendered).toBe(hiddenRendered);

    // Shown again: a frame is drawn again. The 50 ms policy is measured
    // through this same bridge call in
    // `ext/player-core/tests/windowing_hidden_cells.rs` (median ~6 ms); here
    // the native path is allowed the UI round trip of the press itself.
    await press(app, "Show the cell in the layout");
    await app.waitFor("text:/cell in the layout: shown · visible: yes/");
    await waitForRender(
      app,
      "a frame drawn again on show",
      () => renderCounters(app).rendered > hiddenRendered,
      1_000,
    );
    expect(renderCounters(app).visible).toBe(true);

    // And the window going away hides the cell whose layout still shows it:
    // the same steady-state assertion, through the same `visible` prop the
    // window's away state feeds (`controller.cellVisible`), so a frame already
    // in flight is not counted as "drawn while away" and a cell that kept
    // drawing would still fail.
    await press(app, "Hide the window and its cells");
    await app.waitFor("text:/cell in the layout: shown · visible: no/");
    const awayRendered = await settleRendered(app);
    const awaySkipped = renderCounters(app).skipped;
    await waitForRender(
      app,
      "drained frames while the window is away",
      () => renderCounters(app).skipped > awaySkipped,
      10_000,
    );
    expect(renderCounters(app).visible).toBe(false);
    expect(renderCounters(app).rendered).toBe(awayRendered);

    await press(app, "Show the window and its cells");
    await app.waitFor("text:/cell in the layout: shown · visible: yes/");
    await waitForRender(
      app,
      "a frame drawn again on return",
      () => renderCounters(app).rendered > awayRendered,
      1_000,
    );
  });
}, 60_000);

test("every control on the screen acts when it is pressed", async () => {
  // Review N10: the finishing checklist claimed "every control", so this test
  // presses every visible control by its accessibility label (the label is the
  // control's accessible name, so this is also how a screen-reader or keyboard
  // user reaches it) and asserts the state change the press causes. The only
  // exceptions are named where they are skipped: a minimized window's controls
  // cannot be pressed from outside, so "Minimize the window" and "Restore the
  // window" are driven as the one "Minimize and restore the window" round
  // trip.
  await withPreview(async (app) => {
    // Window title: one cell, two cells, a playlist, the unsaved marker and the
    // video title's switch, both ways.
    await press(app, "Sync title with one cell");
    await app.waitFor("text:/Title: Sunset - NativePlayer$/");
    await press(app, "Sync title with two cells");
    await app.waitFor("text:/Title: NativePlayer$/");
    await press(app, "Sync title with a playlist");
    await app.waitFor("text:/Title: preview\\.gpls$/");
    await press(app, "Mark the playlist modified");
    await app.waitFor("text:/Title: preview\\.gpls\\*$/");
    // One cell again (with two cells the title names no video at all), so the
    // video-title switch has something to hide and show.
    await press(app, "Sync title with one cell");
    await app.waitFor("text:/Title: Sunset - preview\\.gpls\\*$/");
    await press(app, "Toggle the video title");
    await app.waitFor("text:/Title: preview\\.gpls\\*$/");
    await press(app, "Toggle the video title");
    await app.waitFor("text:/Title: Sunset - preview\\.gpls\\*$/");

    // Chrome and mode: Always on Top both ways, a playlist's window state, and
    // the minimize/restore round trip on the controller's own timer.
    await press(app, "Toggle always on top");
    await app.waitFor("text:/Always on top: on/");
    await press(app, "Toggle always on top");
    await app.waitFor("text:/Always on top: off/");
    await press(app, "Apply a playlist window state");
    await app.waitFor("text:/Mode: normal/");
    await app.waitFor("text:/Fullscreen returns to: normal/");
    await press(app, "Minimize and restore the window");
    await app.waitFor("text:/minimized: yes/");
    await app.waitFor("text:/minimized: no/");

    // Display sleep: the refresh, and the simulated away/back pair.
    await press(app, "Refresh the display sleep policy");
    await app.waitFor("text:/Power now: none/");
    await press(app, "Simulate the window going away");
    await app.waitFor("text:/away: yes/");
    await press(app, "Simulate the window coming back");
    await app.waitFor("text:/away: no/");

    // Playback sessions: two real silent sessions, the `pause_minimized`
    // switch both ways, the manual pause and the preview's own close.
    await press(app, "Load a playing session");
    await press(app, "Load a paused session");
    await app.waitFor("text:/owned sessions 2 · playing 1 · paused 1/");
    await press(app, "Toggle pause minimized");
    await app.waitFor("text:/pause_minimized: off/");
    await press(app, "Toggle pause minimized");
    await app.waitFor("text:/pause_minimized: on/");
    await press(app, "Pause the auto-paused cell (manual)");
    await app.waitFor("text:/owned sessions 2 · playing 0 · paused 2/");
    // Closing proves the sessions left the **roster**, counted from the ids the
    // preview opened (`tracked 2` stays after the close, so `in roster 0` is
    // not `0` out of `0`, review R3-M2).
    await press(app, "Close this preview's sessions");
    await app.waitFor(
      "text:/owned sessions 0 · playing 0 · paused 0 · tracked 2 · in roster 0/" ,
    );

    // Cell visibility: the real source mounts a real `gpuView`, and every
    // visibility control changes the cell's state.
    await press(app, "Open a render source");
    await app.waitFor("id:preview-cell-view");
    await press(app, "Hide the cell in the layout");
    await app.waitFor("text:/cell in the layout: hidden · visible: no/");
    await press(app, "Show the cell in the layout");
    await app.waitFor("text:/cell in the layout: shown · visible: yes/");
    await press(app, "Refresh render state");
    await app.waitFor("text:/render source: rendered/");
    await press(app, "Hide the window and its cells");
    await app.waitFor("text:/cell in the layout: shown · visible: no/");
    await press(app, "Show the window and its cells");
    await app.waitFor("text:/cell in the layout: shown · visible: yes/");

    // Cursor: both switches and every button, each with its **own**
    // precondition and its **own** outcome (review R3-M3). The read-out carries
    // the idle timer's state and the policy's modal input, so a press that did
    // nothing would be caught: no-op handlers leave the previous line intact.
    await press(app, "A video is playing");
    await press(app, "The pointer is over the video");
    // An eligible context (playing + pointer over the video + focused) arms the
    // idle deadline; nothing is hidden yet and no modal is up.
    await waitForText(app, "text:/Cursor: visible/");
    await waitForText(app, "text:/timer: armed/");
    await waitForText(app, "text:/modal: no/");

    // Idle tick from the eligible context: hides the pointer, the AppKit call
    // ran on the main thread, and the settled timer is off.
    await press(app, "Run the cursor idle tick");
    await waitForText(app, "text:/Cursor: hidden/");
    await waitForText(app, "text:/appkit: hidden/");
    await waitForText(app, "text:/timer: off/");

    // Show cursor from the **hidden** state: exactly one balanced unhide, no
    // extra hide, and the eligible context re-arms the deadline. A no-op
    // handler would fail the visible state and both counts.
    const hiddenCounters = cursorCounters(app);
    await press(app, "Show the cursor now");
    await waitForText(app, "text:/Cursor: visible/");
    await waitForText(app, "text:/appkit: visible/");
    const shownCounters = cursorCounters(app);
    expect(shownCounters.unhides - hiddenCounters.unhides).toBe(1);
    expect(shownCounters.hides).toBe(hiddenCounters.hides);
    await waitForText(app, "text:/timer: armed/");

    // Pointer activity from a hidden pointer: the other way to show it, and it
    // restarts the deadline (one more balanced unhide, no extra hide).
    await press(app, "Run the cursor idle tick");
    await waitForText(app, "text:/Cursor: hidden/");
    const beforeActivity = cursorCounters(app);
    await press(app, "Note pointer activity");
    await waitForText(app, "text:/Cursor: visible/");
    await waitForText(app, "text:/timer: armed/");
    const afterActivity = cursorCounters(app);
    expect(afterActivity.unhides - beforeActivity.unhides).toBe(1);
    expect(afterActivity.hides).toBe(beforeActivity.hides);

    // Blur from a hidden pointer: the window losing the focus shows it at once
    // (one balanced unhide) and disarms auto-hiding (`mayHide` is false while
    // the window is unfocused).
    await press(app, "Run the cursor idle tick");
    await waitForText(app, "text:/Cursor: hidden/");
    const beforeBlur = cursorCounters(app);
    await press(app, "Lose the window focus");
    await waitForText(app, "text:/Cursor: visible/");
    await waitForText(app, "text:/timer: off/");
    expect(cursorCounters(app).unhides - beforeBlur.unhides).toBe(1);

    // Focus again with the pointer over a playing video: the ineligible→
    // eligible edge arms a fresh deadline (the timer was off, so a no-op
    // handler would leave it off).
    await press(app, "Regain the window focus");
    await waitForText(app, "text:/timer: armed/");
    await waitForText(app, "text:/modal: no/");

    // A modal disarms the timer and leaves the pointer shown; closing it
    // re-arms the deadline. Both directions are exact, distinct transitions.
    await press(app, "Open a modal");
    await waitForText(app, "text:/modal: yes/");
    await waitForText(app, "text:/timer: off/");
    await waitForText(app, "text:/Cursor: visible/");
    await press(app, "Close the modal");
    await waitForText(app, "text:/modal: no/");
    await waitForText(app, "text:/timer: armed/");

    // The two cursor switches, each pressed both ways with its own outcome:
    // playback off disarms, playback on (pointer still over the video) arms,
    // then the pointer leaving disarms and coming back arms.
    await press(app, "A video is playing");
    await waitForText(app, "text:/timer: off/");
    await press(app, "A video is playing");
    await waitForText(app, "text:/timer: armed/");
    await press(app, "The pointer is over the video");
    await waitForText(app, "text:/timer: off/");
    await press(app, "The pointer is over the video");
    await waitForText(app, "text:/timer: armed/");

    // Appearance: exact, before and after each press, through the app's own
    // theme (`setColorScheme`), never the macOS system appearance.
    const before = app.texts().find((text) => text.startsWith("Appearance: "));
    expect(before).toBeDefined();
    const opposite = (before ?? "").includes("Light")
      ? "Appearance: Dark"
      : "Appearance: Light";
    await press(app, "Toggle appearance");
    await app.waitFor(`text:${opposite}`);
    await press(app, "Toggle appearance");
    await app.waitFor(`text:${before ?? ""}`);

    // Normalize: the window restored, not away, this preview's sessions gone,
    // the cursor shown.
    await press(app, "Normalize the window and the app");
    await waitForText(
      app,
      "text:/cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked 2 · in roster 0 · window in bridge no · power none/",
    );
  });
}, 120_000);

test("the preview stays usable at larger text and the minimum window size", async () => {
  // The app's own `fontScale` launch option (larger text) and `nsh.json`'s
  // `minSize` (640 × 420): the screen is one scroll view with wrapping rows, so
  // nothing is clipped away and every control stays reachable. No macOS system
  // setting is touched — `fontScale` is the test harness's own text scale.
  const app: App = await open("./WindowPreview.tsx", {
    platform: "macos",
    width: 640,
    height: 420,
    fontScale: 1.6,
  });
  let bodyFailed = false;
  try {
    if (!(await nativeHost(app))) {
      return;
    }
    expect(app.shows("text:Window behaviors")).toBe(true);
    expect(app.shows("id:preview-title")).toBe(true);

    // The title control still works at this size and with this text scale.
    await press(app, "Sync title with one cell");
    await app.waitFor("text:/Title: Sunset - NativePlayer$/");

    // The bottom of the screen is reachable by scrolling, and its control
    // works (the theme is the app's own `setColorScheme`, never the system's).
    // The appearance is asserted **exactly** before and after each toggle: the
    // old `(Light|Dark)` pattern accepted either value and proved nothing
    // (review N10).
    await app.scroll("id:preview-scroll", 1_200);
    if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
      await press(app, "Toggle appearance");
    }
    await app.waitFor("text:/Appearance: Light$/");
    await press(app, "Toggle appearance");
    await app.waitFor("text:/Appearance: Dark$/");
    await press(app, "Toggle appearance");
    await app.waitFor("text:/Appearance: Light$/");

    // And the cleanup control at the top is reachable again.
    await press(app, "Normalize the window and the app");
    await waitForText(
      app,
      "text:/cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked \\d+ · in roster 0 · window in bridge no · power none/",
    );
  } catch (error) {
    bodyFailed = true;
    throw error;
  } finally {
    try {
      await normalize(app);
    } catch (cleanupError) {
      if (!bodyFailed) {
        throw cleanupError;
      }
    }
  }
});

test("the preview keeps working with reduced motion", async () => {
  // The app's own `reducedMotion` launch option (the proven API in
  // `App.test.tsx`): this screen adds no motion of its own, so the check is
  // that every control still works with animations landing at once.
  const app: App = await open("./WindowPreview.tsx", {
    platform: "macos",
    width: 900,
    height: 760,
    reducedMotion: true,
  });
  let bodyFailed = false;
  try {
    if (!(await nativeHost(app))) {
      return;
    }
    await press(app, "Sync title with one cell");
    await app.waitFor("text:/Title: Sunset - NativePlayer$/");
    await press(app, "Toggle always on top");
    await app.waitFor("text:/Always on top: on/");
    await press(app, "Toggle always on top");
    await app.waitFor("text:/Always on top: off/");
    // The cursor's state transitions are not animations and reach the same
    // end states with Reduce Motion on (the exact fact `DESIGN.md` claims).
    await press(app, "A video is playing");
    await press(app, "The pointer is over the video");
    await press(app, "Run the cursor idle tick");
    await app.waitFor("text:/Cursor: hidden/");
    await press(app, "Note pointer activity");
    await app.waitFor("text:/Cursor: visible/");
    await press(app, "A video is playing");
    await press(app, "The pointer is over the video");
    await press(app, "Normalize the window and the app");
    await waitForText(
      app,
      "text:/cleanup: cursor visible · appkit visible · minimized no · owned sessions 0 · tracked \\d+ · in roster 0 · window in bridge no · power none/",
    );
  } catch (error) {
    bodyFailed = true;
    throw error;
  } finally {
    try {
      await normalize(app);
    } catch (cleanupError) {
      if (!bodyFailed) {
        throw cleanupError;
      }
    }
  }
});

test("the preview renders in light and dark with real screenshots", async () => {
  const app: App = await open("./WindowPreview.tsx", {
    platform: "macos",
    width: 900,
    height: 760,
  });
  let bodyFailed = false;
  try {
    if (!(await nativeHost(app))) {
      return;
    }

    // A sliver of state so both screenshots show more than an empty shell.
    await press(app, "Sync title with a playlist");
    await press(app, "Toggle always on top");
    // Back to the very top of the screen: the captures show it from its
    // title (the content is taller than the off-screen window, so the drag is
    // clamped at both ends).


    // The app's own appearance (`setColorScheme`), never the system's.
    if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
      await press(app, "Toggle appearance");
    }
    await app.waitFor("text:/Appearance: Light/");

    // Pressing a control scrolls it into view, and the appearance toggle is at
    // the bottom: press the first title control again (a no-op: the title is
    // already this one) so the capture starts at the screen's title.
    await press(app, "Sync title with a playlist");

    // The capture is the host's own 2× pixels (1800 × 1520); the curated
    // copies under `docs/screenshots/p1.8/` are downscaled with
    // `sips -Z 1200` (see `docs/spike/p1.8-windowing-verification.md`), so
    // the committed PNGs stay inside the 1200 px maximum (review L1).
    const light = await app.screenshot(".nsh/p1.8-light.png");
    expect(light.length).toBeGreaterThan(0);

    await press(app, "Toggle appearance");
    await app.waitFor("text:/Appearance: Dark/");
    await press(app, "Sync title with a playlist");

    const dark = await app.screenshot(".nsh/p1.8-dark.png");
    expect(dark.length).toBeGreaterThan(0);

    // The two appearances are different pictures, not the same file twice.
    const identical =
      light.length === dark.length && light.every((byte, index) => byte === dark[index]);
    expect(identical).toBe(false);
  } catch (error) {
    bodyFailed = true;
    throw error;
  } finally {
    try {
      await normalize(app);
    } catch (cleanupError) {
      if (!bodyFailed) {
        throw cleanupError;
      }
    }
  }
});
