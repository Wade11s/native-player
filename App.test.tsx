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

test("the shell draws a screenshot on a real platform", async () => {
  const app: App = await openShell();
  // Under `--target macos --headless` this is the off-screen AppKit render.
  // Pure headless draws nothing: NSH rejects the screenshot there (a real
  // platform is required), so this test skips itself in that mode.
  try {
    // `.nsh/` always exists (every command refreshes it) and is gitignored;
    // the driver, not the sandboxed app, writes the file.
    const bytes = await app.screenshot(".nsh/p01-shell.png");
    expect(bytes.length).toBeGreaterThan(0);
  } catch (error) {
    if (String(error).includes("needs a real platform")) return;
    throw error;
  }
});
