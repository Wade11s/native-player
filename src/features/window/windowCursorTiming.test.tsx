// The cursor's idle timer, driven by a **manual clock** (review M3).
//
// The rule (upstream `mouse_hide.py` `show_cursor`/`hide_cursor`): activity
// resets the timer; a context that becomes eligible again (playback starts,
// the pointer enters the video, the window regains the focus, a modal closes,
// the controls are no longer kept up for the pointer, the setting is turned
// back on) arms a **fresh full timeout**; an ineligible context stops it. The
// bug this covers: an idle tick with no eligible video stopped the timer, and
// nothing re-armed it, so a video that started playing later never hid the
// pointer without further activity.
//
// `open(..., { clock: {} })` gives the app a manual clock, so the test moves
// time itself (`clock.runFor`) instead of sleeping: the assertions below are
// exact (< timeout: shown, ≥ timeout: hidden) and the suite takes milliseconds.
//
// Pure headless: the real `Windowing` module runs, the AppKit call is refused
// (no main thread), and the policy's answer is what the read-out shows.
import { Windowing } from "player-core";
import { type App, expect, open, test } from "nsh/test";

const TIMEOUT_MS = 5_000;

/**
 * Whether native module members are reachable from this test file. Under
 * `--target` they are not, and these tests then skip themselves: the timing
 * they drive is the *policy's*, and a native run would also really hide the
 * developer's pointer while the manual clock moves.
 */
function pureHeadless(): boolean {
  try {
    return Windowing.displayTitle("probe-timing").length >= 0;
  } catch (error) {
    const message = String((error as { message?: string }).message ?? error);
    if (message.includes("not available in the test file under --target")) {
      return false;
    }
    throw error;
  }
}

async function openHost() {
  return open("./WindowCursorHost.tsx", {
    platform: "macos",
    width: 800,
    height: 600,
    clock: {},
  });
}

/** Runs the clock for `ms` and reads the controller's state. */
async function advance(app: App, ms: number): Promise<string> {
  const clock = app.clock;
  if (clock === null) {
    throw new Error("the host was opened without a manual clock");
  }
  await clock.runFor(ms);
  await app.press("label:Read state");
  return cursorLine(app);
}

/** The controller's read-out line, after the last action. */
function cursorLine(app: App): string {
  const state = app.texts().find((text) => text.startsWith("cursor:"));
  expect(state).toBeDefined();
  return state ?? "";
}

/** The `hide N` counter in the read-out. */
function hideCount(line: string): number {
  return Number(/hide (\d+)/.exec(line)?.[1] ?? -1);
}

test("a fresh full timeout is armed when playback starts later", async () => {
  if (!pureHeadless()) {
    return;
  }
  const app = await openHost();
  try {
    // The pointer is over the video, but nothing plays: no timer, no hide,
    // however long the clock runs.
    await app.press("label:The pointer is over the video");
    await app.press("label:A video is playing");
    await app.press("label:A video is playing");
    await app.press("label:Read state");
    expect(await advance(app, TIMEOUT_MS * 2)).toContain("cursor: visible");
    expect(await advance(app, TIMEOUT_MS * 2)).toContain("armed no");

    // Playback starts with the pointer already over the video: the fresh
    // timeout is armed and hides exactly after it passes.
    await app.press("label:A video is playing");
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    const hidden = await advance(app, 2);
    expect(hidden).toContain("cursor: hidden");
    expect(hidden).toContain("armed no");

    // Activity shows it again, once, and re-arms the timer.
    await app.press("label:Note activity");
    const shown = await advance(app, 0);
    expect(shown).toContain("cursor: visible");
    expect(shown).toContain("armed yes");

    // A second full timeout hides it again: re-arming really restarts it.
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    expect(await advance(app, 2)).toContain("cursor: hidden");
  } finally {
    // The module is process-wide: never leave the policy hid for the next
    // test. A failed step must not mask the original assertion error.
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});

test("regaining the focus re-arms the timer that losing it stopped", async () => {
  if (!pureHeadless()) {
    return;
  }
  const app = await openHost();
  try {
    await app.press("label:A video is playing");
    await app.press("label:The pointer is over the video");
    expect(await advance(app, TIMEOUT_MS + 1)).toContain("cursor: hidden");

    // Losing the focus shows the cursor at once and stops the timer: a long
    // time with no focus hides nothing.
    await app.press("label:The window has the focus");
    const blurred = await advance(app, 0);
    expect(blurred).toContain("cursor: visible");
    expect(blurred).toContain("armed no");
    expect(await advance(app, TIMEOUT_MS * 3)).toContain("cursor: visible");

    // Regaining it arms a fresh timeout, and the pointer hides at the end.
    await app.press("label:The window has the focus");
    const focused = await advance(app, 0);
    expect(focused).toContain("armed yes");
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    expect(await advance(app, 2)).toContain("cursor: hidden");
  } finally {
    // The module is process-wide: never leave the policy hid for the next
    // test. A failed step must not mask the original assertion error.
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});

test("closing a modal re-arms the timer the modal stopped", async () => {
  if (!pureHeadless()) {
    return;
  }
  const app = await openHost();
  try {
    await app.press("label:A video is playing");
    await app.press("label:The pointer is over the video");
    await app.press("label:A modal is open");
    // A modal must never hide the pointer: no timer, no hide, however long.
    expect(await advance(app, TIMEOUT_MS * 2)).toContain("cursor: visible");
    expect(await advance(app, TIMEOUT_MS * 2)).toContain("armed no");

    await app.press("label:A modal is open");
    expect(await advance(app, 0)).toContain("armed yes");
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    expect(await advance(app, 2)).toContain("cursor: hidden");
  } finally {
    // The module is process-wide: never leave the policy hid for the next
    // test. A failed step must not mask the original assertion error.
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});

test("the controls kept up for the pointer restart the timer instead of hiding", async () => {
  if (!pureHeadless()) {
    return;
  }
  const app = await openHost();
  try {
    await app.press("label:A video is playing");
    await app.press("label:The pointer is over the video");
    await app.press("label:The pointer is over the video's controls");

    // `is_overlay_kept_by_pointer`: every elapsed timeout restarts the timer,
    // so the pointer stays visible while the controls are in use.
    expect(await advance(app, TIMEOUT_MS + 1)).toContain("cursor: visible");
    expect(await advance(app, TIMEOUT_MS + 1)).toContain("cursor: visible");
    expect(await advance(app, TIMEOUT_MS + 1)).toContain("cursor: visible");

    // The controls are left: the next full timeout hides it.
    await app.press("label:The pointer is over the video's controls");
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    expect(await advance(app, 2)).toContain("cursor: hidden");
  } finally {
    // The module is process-wide: never leave the policy hid for the next
    // test. A failed step must not mask the original assertion error.
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});

test("turning the setting back on arms the timer again", async () => {
  if (!pureHeadless()) {
    return;
  }
  const app = await openHost();
  try {
    await app.press("label:A video is playing");
    await app.press("label:The pointer is over the video");
    await app.press("label:Turn the cursor setting off");
    expect(await advance(app, TIMEOUT_MS * 2)).toContain("cursor: visible");
    expect(await advance(app, 0)).toContain("armed no");

    await app.press("label:Turn the cursor setting on");
    expect(await advance(app, 0)).toContain("armed yes");
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    expect(await advance(app, 2)).toContain("cursor: hidden");
  } finally {
    // The module is process-wide: never leave the policy hid for the next
    // test. A failed step must not mask the original assertion error.
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});

test("unchanged playback ticks never postpone the hide deadline", async () => {
  if (!pureHeadless()) {
    return;
  }
  // Review N2: the shell reports `playing: true` from the engine roster on
  // every refresh (and the roster ticks on progress). Those identical updates
  // used to re-arm the timer, so continuous playback never hid the cursor.
  const app = await openHost();
  const clock = app.clock;
  if (clock === null) {
    throw new Error("the host was opened without a manual clock");
  }
  try {
    // Eligible at t = 0: a video plays and the pointer rests on it.
    await app.press("label:The pointer is over the video");
    await app.press("label:A video is playing");
    expect(cursorLine(app)).toContain("armed yes");

    // The same `playing: true` arrives every 200 ms, from t = 0.2 s to t = 4.8 s.
    for (let elapsed = 200; elapsed <= 4_800; elapsed += 200) {
      await clock.runFor(200);
      await app.press("label:Report an unchanged playback tick");
    }
    await clock.runFor(0);
    await app.press("label:Read state");
    // t = 4.8 s: still before the deadline the *first* eligible moment set.
    expect(cursorLine(app)).toContain("cursor: visible");
    expect(cursorLine(app)).toContain("armed yes");

    // Past t = 5 s from t = 0 with no real activity: hidden, because none of
    // the ticks moved the deadline. A resetting timer would still be visible.
    await clock.runFor(201);
    await app.press("label:Read state");
    const hidden = cursorLine(app);
    expect(hidden).toContain("cursor: hidden");
    expect(hidden).toContain("armed no");

    // Ticks keep arriving while it is hidden: no second hide, no re-arm.
    const hides = hideCount(hidden);
    for (let tick = 0; tick < 5; tick += 1) {
      await clock.runFor(200);
      await app.press("label:Report an unchanged playback tick");
    }
    await app.press("label:Read state");
    const stillHidden = cursorLine(app);
    expect(stillHidden).toContain("cursor: hidden");
    expect(stillHidden).toContain("armed no");
    expect(hideCount(stillHidden)).toBe(hides);
  } finally {
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});

test("leaving and re-entering the eligible context arms a fresh deadline", async () => {
  if (!pureHeadless()) {
    return;
  }
  // The other half of review N2: an ineligible→eligible edge *does* arm a fresh
  // full timeout, measured from the edge rather than from the first moment.
  const app = await openHost();
  const clock = app.clock;
  if (clock === null) {
    throw new Error("the host was opened without a manual clock");
  }
  try {
    await app.press("label:The pointer is over the video");
    await app.press("label:A video is playing");
    // The video pauses at t = 4 s: ineligible, timer stopped, no hide.
    await clock.runFor(4_000);
    await app.press("label:A video is playing");
    await app.press("label:Read state");
    expect(cursorLine(app)).toContain("cursor: visible");
    expect(cursorLine(app)).toContain("armed no");
    // Four more seconds change nothing (no timer, no hide).
    expect(await advance(app, 4_000)).toContain("cursor: visible");
    expect(cursorLine(app)).toContain("armed no");

    // Playback returns at t = 8 s: the fresh deadline is t = 8 s + timeout.
    await app.press("label:A video is playing");
    await app.press("label:Read state");
    expect(cursorLine(app)).toContain("armed yes");
    expect(await advance(app, TIMEOUT_MS - 1)).toContain("cursor: visible");
    expect(await advance(app, 2)).toContain("cursor: hidden");
  } finally {
    await app.press("label:Show the cursor now").catch(() => undefined);
  }
});
