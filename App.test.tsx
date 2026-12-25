// Cross-mode tests: this file runs green under BOTH pure headless `nsh test`
// and the off-screen native host `nsh test --target macos --headless`
// (no `modules` stand-ins here — those are headless-only; see
// `App.stubs.test.tsx`).
import { type App, expect, open, test } from "nsh/test";

// The app is a desktop app: a desktop `platform` runs under every desktop
// target, and `width`/`height` are honored on desktops.
async function openShell() {
  return open("./App.tsx", {
    platform: "macos",
    width: 1280,
    height: 800,
  });
}

test("renders the shell with the Rust core's version", async () => {
  const app: App = await openShell();
  expect(app.texts()).toContain("NativePlayer");
  // The real `player-core` crate is linked into the runner: the version
  // string crossed the Rust → TSX bridge.
  expect(app.texts()).toContain("player-core 0.1.0");
  expect(app.shows("id:core-version"));
});

test("the theme toggle changes the displayed scheme", async () => {
  const app: App = await openShell();
  // Headless defaults to light; on a target the system's scheme is used, so
  // read the starting label instead of assuming it.
  const startsDark = app.texts().some((text) => text.includes("Appearance: Dark"));
  expect(app.shows("id:scheme-label"));
  await app.press("label:Toggle color scheme");
  await app.waitFor(
    startsDark ? "text:Appearance: Light" : "text:Appearance: Dark",
  );
});

test("the mute switch flips its state", async () => {
  const app: App = await openShell();
  expect(app.texts()).toContain("Off");
  await app.press("label:Mute audio");
  await app.waitFor("text:On");
  expect(app.texts()).not.toContain("Off");
});

test("the volume slider drags to a new value", async () => {
  const app: App = await openShell();
  expect(app.texts()).toContain("80%");
  // A drag lands on the thumb (labelled "Volume") and follows it: dragging
  // left by more than the track's width asks for a value at `min`.
  await app.drag("label:Volume", { x: -400, y: 0 });
  await app.waitFor("id:volume-value");
  expect(app.texts()).not.toContain("80%");
});

test("the shell renders both appearances with real screenshots (on a target)", async () => {
  const app: App = await openShell();
  try {
    // Light and dark through the app's own toggle: `setColorScheme` is
    // app-surface appearance, never the macOS system setting. The test's
    // `open` colorScheme option is deliberately unused — on a target it
    // switches the OS appearance.
    const startsDark = app.texts().some((text) => text.includes("Appearance: Dark"));
    if (startsDark) {
      await app.press("label:Toggle color scheme");
    }
    await app.waitFor("text:Appearance: Light");
    const light = await app.screenshot(".nsh/p0.1-light.png");
    expect(light.length).toBeGreaterThan(0);
    await app.press("label:Toggle color scheme");
    await app.waitFor("text:Appearance: Dark");
    const dark = await app.screenshot(".nsh/p0.1-dark.png");
    expect(dark.length).toBeGreaterThan(0);
  } catch (error) {
    // Pure headless draws nothing: NSH rejects the screenshot there. On a
    // target this test must run, not skip.
    if (String(error).includes("needs a real platform")) return;
    throw error;
  }
});

test("the shell works with reduced motion", async () => {
  // `reducedMotion` is a launch option of the app's engine, not a system
  // setting: animations land at their final values.
  const app: App = await open("./App.tsx", {
    platform: "macos",
    width: 1280,
    height: 800,
    reducedMotion: true,
  });
  expect(app.texts()).toContain("NativePlayer");
  // Every control still works; the entrance motion landed at once.
  expect(app.shows("id:shell-card")).toBe(true);
  const startsDark = app.texts().some((text) => text.includes("Appearance: Dark"));
  await app.press("label:Toggle color scheme");
  await app.waitFor(
    startsDark ? "text:Appearance: Light" : "text:Appearance: Dark",
  );
  await app.press("label:Mute audio");
  await app.waitFor("text:On");
});
