// The Parameters panel's pure-headless tests (P2.2, issue #17).
//
// `./ParametersPreview.tsx` mounts the real `ParametersPanelContent` over a
// real `ParametersController` and the real `player-core` `AudioSubParams`
// planner. Only `execute` is recorded (there is no libmpv session in a pure
// headless run), so every assertion below proves both halves: the Rust plan
// (exact `audio-delay`/`sub-delay`/`af`/`sub-*` values and track ids) and the
// TS scope routing. No window beyond the app's root is opened, no panel, no
// modal, no sound.
//
// Cross-mode by design, as `actionCommands.test.ts`: under `--target` the Rust
// member is not callable from the test file, so these skip themselves.
import { type App, expect, open, test } from "nsh/test";
import { bridgeAvailable } from "./audioSubBridge";
import { tabForContext } from "./intents";

const ENTRY = "./ParametersPreview.tsx";

async function openPanel(): Promise<App> {
  return open(ENTRY, { platform: "macos", width: 1280, height: 1000 });
}

/** The diagnostics line, without its prefix. */
function recorded(app: App): string {
  const line = app.texts().find((text) => text.startsWith("recorded: "));
  return line === undefined ? "" : line.slice("recorded: ".length);
}

/** The text of the diagnostics line starting with `prefix`. */
function lineStarting(app: App, prefix: string): string {
  return app.texts().find((text) => text.startsWith(prefix)) ?? "";
}

/** Scroll the panel to reach a control below the fold. */
async function scrollPanel(app: App, distance = 260): Promise<void> {
  await app.scroll("id:parameters-scroll", distance);
}

test("the panel opens on Audio with the scope, Copy/Paste and the four tabs", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  expect(app.texts()).toContain("Video Parameters");
  expect(app.texts()).toContain("Apply to: This cell");
  expect(app.texts()).toContain("Audio Delay: 0 ms");
  expect(lineStarting(app, "recorded:")).toBe("recorded: none");
  // Paste is disabled until something is copied (the issue's predicate).
  expect(app.enabled("id:parameters-paste")).toBe(false);
  await app.press("id:parameters-copy-audio");
  expect(app.texts()).toContain("Audio parameters copied");
  expect(app.enabled("id:parameters-paste")).toBe(true);

  // Playback and View are clearly labelled for P2.3.
  await app.press("id:parameters-tab-playback");
  expect(app.texts()).toContain("Playback parameters arrive in P2.3.");
  await app.press("id:parameters-tab-view");
  expect(app.texts()).toContain("View parameters arrive in P2.3.");
  await app.press("id:parameters-tab-audio");
  expect(app.texts()).toContain("Audio Delay: 0 ms");
});

test("audio delay buttons send seconds and clamp at -60000 ms", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  await app.press("label:+50 ms");
  await app.waitFor("text:Audio Delay: +50 ms");
  expect(recorded(app)).toContain("s1: set audio-delay 0.05");

  await app.press("label:-500 ms");
  await app.waitFor("text:Audio Delay: -450 ms");
  expect(recorded(app)).toContain("s1: set audio-delay -0.45");

  // The clamp: 60 s sooner than the bound lands on it exactly.
  await app.press("id:probe-audio-delay-min");
  await app.waitFor("text:Audio Delay: -60000 ms");
  expect(recorded(app)).toContain("s1: set audio-delay -60.0");

  await app.press("id:audio-delay-reset");
  await app.waitFor("text:Audio Delay: 0 ms");
  expect(recorded(app)).toContain("s1: set audio-delay 0.0");
});

test("audio track Select, Off and Cycle pick the right ids", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  await app.press("id:audio-track-select");
  await app.waitFor("text:Track 2 — Japanese (ac3, 6 ch)");
  await app.press("text:Track 2 — Japanese (ac3, 6 ch)");
  await app.waitFor("text:Track: Track 2 — Japanese (ac3, 6 ch)");
  expect(recorded(app)).toContain("s1: audio 3");

  await app.press("id:audio-track-off");
  expect(recorded(app)).toContain("s1: audio off");

  // From Off, Cycle starts at the first audio track.
  await app.press("id:audio-track-cycle");
  expect(recorded(app)).toContain("s1: audio 2");
});

test("external audio attaches once, selects its track and removes by id", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  await app.press("id:probe-add-audio");
  expect(recorded(app)).toContain("audio-add /tmp/parameters/Movie.en.ac3");
  expect(recorded(app)).toContain("s1: audio 7");
  expect(app.texts()).toContain("/tmp/parameters/Movie.en.ac3");

  // The file was already attached: a second Add must not add it twice.
  const before = recorded(app).split("audio-add").length - 1;
  await app.press("id:probe-add-audio");
  expect(recorded(app).split("audio-add").length - 1).toBe(before);

  await app.press("label:Remove /tmp/parameters/Movie.en.ac3");
  expect(recorded(app)).toContain("s1: audio-remove 7");
  expect(app.texts()).not.toContain("/tmp/parameters/Movie.en.ac3");
});

test("equalizer, night mode and levelling rebuild the af graph; Headphones degrades", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  await app.press("id:audio-eq-preset");
  await app.waitFor("text:Rock");
  await app.press("text:Rock");
  expect(recorded(app)).toContain("gp-eq");
  expect(recorded(app)).toContain("gain_entry");

  await app.press("id:audio-eq-off");
  expect(recorded(app)).toContain("s1: set af ");

  await scrollPanel(app);
  await app.press("id:audio-night-mode");
  expect(recorded(app)).toContain("acompressor=threshold=-30dB");

  await scrollPanel(app, 300);
  await app.press("id:audio-levelling");
  await app.waitFor("text:Strong");
  await app.press("text:Strong");
  expect(recorded(app)).toContain("dynaudnorm=f=150:g=15");

  // A pan mode goes through the same chain option.
  await scrollPanel(app, 300);
  await app.press("id:audio-channel-mode");
  await app.waitFor("text:Left");
  await app.press("text:Left");
  expect(recorded(app)).toContain("pan=stereo|c0=c0|c1=c0");

  // Homebrew's libmpv has no sofalizer: the fallback is the plain mix, with
  // the explanatory note, and never the room filter.
  await app.press("id:probe-headphones");
  await app.waitFor("id:audio-degraded-note");
  expect(app.texts()).toContain(
    "This libmpv has no sofalizer filter; playing the plain stereo mix.",
  );
  expect(app.texts().some((text) => text.includes("sofalizer=sofa="))).toBe(false);
});

test("volume, its cap and mute go through the typed session methods", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  // The cap first: 120% of a 100% cap is 100%, as the session holds it.
  await app.press("label:Volume Limit");
  await app.waitFor("text:200%");
  await app.press("text:200%");
  expect(recorded(app)).toContain("s1: volume-max 200");

  await app.press("id:probe-volume");
  expect(recorded(app)).toContain("s1: volume 120");
  await app.waitFor("text:Volume: 120%");

  await app.press("id:audio-mute");
  expect(recorded(app)).toContain("s1: mute true");
});

test("subtitle delay steps and clamps; the encoding warp sends the codepage", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  await app.press("id:parameters-tab-subtitles");

  await app.press("label:+50 ms");
  await app.waitFor("text:Subtitle Delay: +50 ms");
  expect(recorded(app)).toContain("s1: set sub-delay 0.05");

  await app.press("label:-500 ms");
  await app.waitFor("text:Subtitle Delay: -450 ms");
  expect(recorded(app)).toContain("s1: set sub-delay -0.45");

  await app.press("id:subtitle-delay-reset");
  await app.press("id:probe-subtitle-delay-max");
  await app.waitFor("text:Subtitle Delay: +300000 ms");
  expect(recorded(app)).toContain("s1: set sub-delay 300.0");

  await app.press("id:subtitle-delay-reset");
  await app.waitFor("text:Subtitle Delay: 0 ms");

  // The Select opens and a choice is a real action…
  await app.press("id:subtitle-encoding");
  await app.waitFor("text:Universal (UTF-8)");
  await app.press("text:Universal (UTF-8)");
  expect(recorded(app)).toContain("s1: set sub-codepage UTF-8");
  expect(recorded(app)).toContain("s1: sub-reload");
  // …and the GB18030 codepage (upstream's Chinese entry) is the same path.
  await app.press("id:probe-encoding");
  expect(recorded(app)).toContain("s1: set sub-codepage GB18030");
});

test("subtitle tracks, external files and the style controls send sub-* options", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  await app.press("id:parameters-tab-subtitles");

  await app.press("id:subtitle-track-select");
  await app.waitFor("text:Track 2 — French (ass)");
  await app.press("text:Track 2 — French (ass)");
  expect(recorded(app)).toContain("s1: subtitle 6");

  await scrollPanel(app, 200);
  await app.press("id:probe-add-subtitle");
  expect(recorded(app)).toContain("sub-add /tmp/parameters/Movie.en.srt");
  expect(recorded(app)).toContain("s1: subtitle 9");

  await app.press("label:Remove /tmp/parameters/Movie.en.srt");
  expect(recorded(app)).toContain("s1: sub-remove 9");

  // Style probes: the Rust map turns the style into mpv's options.
  await app.press("id:probe-size");
  expect(app.texts()).toContain(
    "size 150 · raise 0 · #ffffff · default font · bold off · outline normal · shadow on · box off",
  );
  expect(recorded(app)).toContain("s1: set sub-scale 1.5000");

  await app.press("id:probe-raise");
  expect(recorded(app)).toContain("s1: set sub-pos 90.74");

  await app.press("id:probe-color");
  expect(app.texts()).toContain(
    "size 150 · raise 100 · #00ff88 · default font · bold off · outline normal · shadow on · box off",
  );

  await app.press("id:probe-font");
  expect(app.texts()).toContain(
    "size 150 · raise 100 · #00ff88 · JetBrains Mono · bold off · outline normal · shadow on · box off",
  );

  await app.press("id:probe-outline");
  expect(app.texts()).toContain(
    "size 150 · raise 100 · #00ff88 · JetBrains Mono · bold off · outline thick · shadow on · box off",
  );

  await app.press("id:subtitle-bold");
  expect(app.texts()).toContain(
    "size 150 · raise 100 · #00ff88 · JetBrains Mono · bold on · outline thick · shadow on · box off",
  );
  expect(recorded(app)).toContain("s1: set sub-bold yes");

  await app.press("id:subtitle-shadow");
  expect(app.texts()).toContain(
    "size 150 · raise 100 · #00ff88 · JetBrains Mono · bold on · outline thick · shadow off · box off",
  );
  expect(recorded(app)).toContain("s1: set sub-shadow-offset 0");

  await app.press("id:subtitle-background");
  expect(app.texts()).toContain(
    "size 150 · raise 100 · #00ff88 · JetBrains Mono · bold on · outline thick · shadow off · box on",
  );
  expect(recorded(app)).toContain("s1: set sub-border-style background-box");
  expect(recorded(app)).toContain("s1: set sub-back-color #FF000000");

  await app.press("id:subtitle-reset-style");
  expect(app.texts()).toContain(
    "size 100 · raise 0 · #ffffff · default font · bold off · outline normal · shadow on · box off",
  );
  // The layout line keeps the retina-consistency formula visible.
  expect(lineStarting(app, "pos ")).not.toBe("");
});

test("scope All sends to every open session, and Paste carries the copied subset", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  await app.press("id:parameters-copy-audio");
  await app.press("id:parameters-paste");
  expect(recorded(app)).toContain("s1: set af");
  // Still "This cell": the other session heard nothing.
  expect(recorded(app)).not.toContain("s2:");

  await app.press("id:parameters-scope-all");
  expect(lineStarting(app, "scope:")).toBe("scope: all");
  await app.press("id:parameters-paste");
  expect(recorded(app)).toContain("s2:");

  await app.press("id:parameters-scope-cell");
  expect(lineStarting(app, "scope:")).toBe("scope: cell");
});

test("the context helper maps each entry point to its tab", () => {
  expect(tabForContext("audio")).toBe("audio");
  expect(tabForContext("subtitles")).toBe("subtitles");
  expect(tabForContext("view")).toBe("view");
  expect(tabForContext("general")).toBe("playback");
});
