// The window behaviors on the **real** window: a title the app sets only when
// it changed, Always on Top through `WindowRef.set`, a real minimize that the
// window reports back, and the cursor policy's AppKit call proven to have run
// on the main thread.
//
// No `modules` here on purpose: this file runs against the real `player-core`
// and the real off-screen host under `nsh test --target macos --headless`
// (`AGENTS.md` §4). Nothing appears on the machine's screen, nothing is left
// running, and the app's theme is switched with `setColorScheme` — never the
// macOS system appearance.
//
// Full screen is covered by the pure policy and the controller's unit test,
// not here: a native full-screen transition starts a Space animation, and the
// policy forbids putting a window on the user's screen for a check. Minimize
// is safe in the off-screen host and is exercised below, read back through
// `window.state()`.
import { expect, open, test } from "nsh/test";

async function openPreview() {
  return open("./WindowPreview.tsx", {
    platform: "macos",
    width: 900,
    height: 760,
  });
}

/**
 * Whether this run has a real platform host behind the window. A pure headless
 * run draws nothing, so `app.screenshot` rejects with the runner's own "needs a
 * real platform" error; every test below then skips itself (only the probe,
 * never an assertion, is inside the `try`). The `--target macos --headless`
 * run is where they do their work.
 */
async function nativeHost(app: Awaited<ReturnType<typeof openPreview>>): Promise<boolean> {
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

test("the window title follows the grid and the playlist, change only", async () => {
  const app = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }

  await app.press("label:Sync title with one cell");
  await app.waitFor("text:/Title: Sunset - NativePlayer$/");

  await app.press("label:Sync title with two cells");
  await app.waitFor("text:/Title: NativePlayer$/");

  await app.press("label:Sync title with a playlist");
  await app.waitFor("text:/Title: preview\\.gpls$/");

  await app.press("label:Mark the playlist modified");
  await app.waitFor("text:/Title: preview\\.gpls\\*$/");

  // One cell again: the playlist keeps its marker and the cell its name.
  await app.press("label:Sync title with one cell");
  await app.waitFor("text:/Title: Sunset - preview\\.gpls\\*$/");

  // Turning the video's name off leaves the playlist's name and marker.
  await app.press("label:Toggle the video title");
  await app.waitFor("text:/Title: preview\\.gpls\\*$/");

  // And back on: the single cell's name returns.
  await app.press("label:Toggle the video title");
  await app.waitFor("text:/Title: Sunset - preview\\.gpls\\*$/");

  // The window survived every title push (the title was set, not replaced) and
  // still reports its state.
  await app.waitFor("text:/Mode: normal/");
});

test("Always on Top and a playlist's window state go through the window", async () => {
  const app = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }

  await app.waitFor("text:/Always on top: off/");
  await app.press("label:Toggle always on top");
  await app.waitFor("text:/Always on top: on/");
  await app.press("label:Toggle always on top");
  await app.waitFor("text:/Always on top: off/");

  // The saved state here is the windowed one, so no Space or zoom happens on
  // the user's screen; the mode is a real request the window reports back.
  await app.press("label:Apply a playlist window state");
  await app.waitFor("text:/Mode: normal/");
});

test("minimizing the window pauses the app and restoring brings it back", async () => {
  const app = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }

  await app.waitFor("text:/minimized: no/");
  await app.waitFor("text:/away: no/");

  // One press minimizes and comes back a moment later: a minimized window's
  // own controls cannot be pressed from outside, so the return trip is
  // scheduled inside the app and both states are read off the real window.
  await app.press("label:Minimize and restore the window");
  await app.waitFor("text:/minimized: yes/");
  // The window going away is what pauses the cells and holds only the system
  // awake (upstream `away_changed`), reported by the real policy.
  await app.waitFor("text:/away: yes/");

  await app.waitFor("text:/minimized: no/");
  await app.waitFor("text:/away: no/");
});

test("the cursor hides over a playing video and shows again at once", async () => {
  const app = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }

  await app.waitFor("text:/Cursor: visible · hide 0 · unhide 0/");

  // A playing video with the pointer over it: the idle tick hides the cursor
  // and the AppKit call runs on the **main thread** (the native proof).
  await app.press("label:A video is playing");
  await app.press("label:The pointer is over the video");
  await app.press("label:Run the cursor idle tick");
  await app.waitFor("text:/Cursor: hidden · hide 1 · unhide 0/");
  await app.waitFor("text:/main thread: yes/");

  // Any activity shows it again, once.
  await app.press("label:Note pointer activity");
  await app.waitFor("text:/Cursor: visible · hide 1 · unhide 1/");
  await app.press("label:Note pointer activity");
  expect(app.texts().some((text) => text.includes("unhide 2"))).toBe(false);

  // Hidden again, then the window loses the focus: it must show at once.
  await app.press("label:Run the cursor idle tick");
  await app.waitFor("text:/Cursor: hidden · hide 2 · unhide 1/");
  await app.press("label:Lose the window focus");
  await app.press("label:Note pointer activity");
  await app.waitFor("text:/Cursor: visible · hide 2 · unhide 2/");
});

test("the display sleep policy follows playback and the window state", async () => {
  const app = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }

  // Nothing plays: no assertion is held (the engine has no sessions here).
  await app.waitFor("text:/Power now: none/");
  const matrix = app.texts().find((text) => text.includes("Mode matrix"));
  expect(matrix).toContain("2 playing in sight: screen");
  expect(matrix).toContain("2 playing away: sleep");
  expect(matrix).toContain("nothing playing: none");
  expect(matrix).toContain("setting off: none");

  await app.press("label:Refresh the display sleep policy");
  await app.waitFor("text:/Power now: none/");
  // Going away moves the policy to the system-only mode, and back.
  await app.press("label:Simulate the window going away");
  await app.waitFor("text:/away: yes/");
  await app.press("label:Simulate the window coming back");
  await app.waitFor("text:/away: no/");
});

test("the preview renders in light and dark with real screenshots", async () => {
  const app = await openPreview();
  if (!(await nativeHost(app))) {
    return;
  }

  // A sliver of state so both screenshots show more than an empty shell.
  await app.press("label:Sync title with a playlist");
  await app.press("label:Toggle always on top");

  try {
    // The app's own appearance (`setColorScheme`), never the system's.
    if (app.texts().some((text) => text.includes("Appearance: Dark"))) {
      await app.press("label:Toggle appearance");
    }
    await app.waitFor("text:/Appearance: Light/");

    const light = await app.screenshot("docs/screenshots/p1.8/light.png");
    expect(light.length).toBeGreaterThan(0);

    await app.press("label:Toggle appearance");
    await app.waitFor("text:/Appearance: Dark/");

    const dark = await app.screenshot("docs/screenshots/p1.8/dark.png");
    expect(dark.length).toBeGreaterThan(0);

    // The two appearances are different pictures, not the same file twice.
    const identical =
      light.length === dark.length && light.every((byte, index) => byte === dark[index]);
    expect(identical).toBe(false);
  } catch (error) {
    // Pure headless draws nothing: NSH rejects the screenshot there. The
    // native run is where this test does its work.
    if (String(error).includes("ERR_NSH_TEST_UNSUPPORTED")) {
      return;
    }
    throw error;
  }
});
