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
  const state = app.texts().find((text) => text.startsWith("cursor:"));
  expect(state).toBeDefined();
  return state ?? "";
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
