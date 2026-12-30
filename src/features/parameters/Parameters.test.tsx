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
import { bridgeAvailable, rustParametersBridge } from "./audioSubBridge";
import { tabForContext } from "./intents";
import { createParametersController, defaultParams, describeCommand } from "./parametersController";
import type { AvSnapshot } from "./types";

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

/** How many times `needle` appears in the diagnostics line. */
function count(haystack: string, needle: string): number {
  return haystack.split(needle).length - 1;
}

/** The percent the Volume line shows. */
function volumeShown(app: App): number {
  const line = app.texts().find((text) => text.startsWith("Volume:"));
  if (line === undefined) return Number.NaN;
  return Number(line.replace("Volume: ", "").replace("%", ""));
}

/** The dB the given band's line shows. */
function bandShown(app: App, hz: string): number {
  const line = app.texts().find((text) => text.startsWith(`Band ${hz}:`));
  if (line === undefined) return Number.NaN;
  return Number(line.split(": ")[1].replace(" dB", ""));
}

/** The percent the Text Size line shows, from the style summary. */
function sizeShown(app: App): number {
  const line = app.texts().find((text) => text.startsWith("size "));
  if (line === undefined) return Number.NaN;
  return Number(line.split(" ")[1]);
}

test("the panel opens on Audio with the scope, Copy/Paste and the four tabs", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
    expect(app.texts()).toContain("Video Parameters");
    expect(app.texts()).toContain("Apply to: This cell");
    expect(app.texts()).toContain("Audio Delay: 0 ms");
    expect(lineStarting(app, "recorded:")).toBe("recorded: none");
    // Paste is disabled until something is copied (the issue's predicate).
    expect(app.enabled("id:parameters-paste")).toBe(false);
    await app.press("id:parameters-copy-audio");
    expect(app.texts()).toContain("Audio parameters copied");
    expect(app.enabled("id:parameters-paste")).toBe(true);

    // Playback and View are the real tabs now (P2.3).
    await app.press("id:parameters-tab-playback");
    expect(app.texts()).toContain("Speed: 1x");
    expect(app.shows("id:playback-rate-slider")).toBe(true);
    await app.press("id:parameters-tab-view");
    expect(app.shows("id:view-summary")).toBe(true);
    expect(app.shows("id:view-scale")).toBe(true);
    await app.press("id:parameters-tab-audio");
    expect(app.texts()).toContain("Audio Delay: 0 ms");
  } finally {
    app.dispose();
  }
});

test("audio delay buttons send seconds and clamp at -60000 ms", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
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
  } finally {
    app.dispose();
  }
});

test("audio track Select, Off and Cycle pick the right ids", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
    await app.press("id:audio-track-select");
    await app.waitFor("text:Track 2 — Japanese (ac3, 6 ch)");
    await app.press("text:Track 2 — Japanese (ac3, 6 ch)");
    await app.waitFor("text:Track: Track 2 — Japanese (ac3, 6 ch)");
    expect(recorded(app)).toContain("s1: audio 3");

    await app.press("id:audio-track-off");
    expect(recorded(app)).toContain("s1: audio off");

    // mpv's `cycle audio` order: the file's tracks **including the attached
    // external one**, then Off, then round again (mpv's `no` is part of the
    // cycle, not a wrap past it).
    await app.press("id:audio-track-cycle");
    expect(recorded(app)).toContain("s1: audio 2");
    await app.press("id:audio-track-cycle");
    expect(recorded(app)).toContain("s1: audio 3");
    await app.press("id:audio-track-cycle");
    expect(recorded(app)).toContain("s1: audio 7");
    await app.press("id:audio-track-cycle");
    expect(count(recorded(app), "s1: audio off")).toBe(2);
    // …and round again to the first track.
    await app.press("id:audio-track-cycle");
    expect(count(recorded(app), "s1: audio 2")).toBe(2);
  } finally {
    app.dispose();
  }
});

test("external audio attaches once, selects its track and removes by id", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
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
  } finally {
    app.dispose();
  }
});

test("equalizer, night mode and levelling rebuild the af graph; Headphones degrades", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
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
  } finally {
    app.dispose();
  }
});

test("volume, its cap and mute go through the typed session methods", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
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
  } finally {
    app.dispose();
  }
});

test("subtitle delay steps and clamps; the encoding warp sends the codepage", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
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

    // With no subtitle showing, mpv would refuse `sub-reload`: the codepage is
    // set alone, and the change is never reported as a refusal.
    await app.press("id:subtitle-encoding");
    await app.waitFor("text:Universal (UTF-8)");
    await app.press("text:Universal (UTF-8)");
    expect(recorded(app)).toContain("s1: set sub-codepage UTF-8");
    expect(recorded(app)).not.toContain("s1: sub-reload");

    // A subtitle is selected now: the same change also reloads it.
    await app.press("id:subtitle-track-select");
    await app.waitFor("text:Track 1 — English (subrip)");
    await app.press("text:Track 1 — English (subrip)");
    // …and the GB18030 codepage (upstream's Chinese entry) is the same path.
    await app.press("id:probe-encoding");
    expect(recorded(app)).toContain("s1: set sub-codepage GB18030");
    expect(recorded(app)).toContain("s1: sub-reload");
  } finally {
    app.dispose();
  }
});

test("subtitle tracks, external files and the style controls send sub-* options", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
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
  } finally {
    app.dispose();
  }
});

test("scope All sends to every open session, and Paste carries the copied subset", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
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
  } finally {
    app.dispose();
  }
});

test("the context helper maps each entry point to its tab", () => {
  expect(tabForContext("audio")).toBe("audio");
  expect(tabForContext("subtitles")).toBe("subtitles");
  expect(tabForContext("view")).toBe("view");
  expect(tabForContext("general")).toBe("playback");
});

test("a first external add sends the add alone, then selects the real id once", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
    // mpv has not attached anything yet: this is the list a first add plans
    // against, and no plan may follow the add (`review F1`).
    await app.press("id:probe-tracks-before-add");
    expect(recorded(app)).toBe("none");

    await app.press("id:probe-add-subtitle");
    // The whole batch, exactly: `sub-add` on its own. A `sid=no` here would
    // override mpv's own `select` flag and hide the subtitle.
    expect(recorded(app)).toBe("s1: sub-add /tmp/parameters/Movie.en.srt");

    await app.press("id:probe-add-audio");
    expect(recorded(app)).toBe(
      "s1: sub-add /tmp/parameters/Movie.en.srt | s1: audio-add /tmp/parameters/Movie.en.ac3",
    );

    // mpv now reports both files: the re-plan selects their real ids, once.
    await app.press("id:probe-refresh-tracks");
    expect(count(recorded(app), "s1: subtitle 9")).toBe(1);
    expect(count(recorded(app), "s1: audio 7")).toBe(1);

    // A periodic refresh of the same list re-issues nothing.
    await app.press("id:probe-refresh-tracks");
    await app.press("id:probe-refresh-tracks");
    expect(count(recorded(app), "s1: subtitle 9")).toBe(1);
    expect(count(recorded(app), "s1: audio 7")).toBe(1);
    // …and the subtitle was never turned off along the way.
    expect(recorded(app)).not.toContain("subtitle off");
  } finally {
    app.dispose();
  }
});

test("the volume slider drags to a new value and sends it", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
    expect(volumeShown(app)).toBe(100);

    // A slider's drag is its thumb's (`role:adjustable`): the label names it.
    await app.drag("label:Volume", { x: -120, y: 0 });
    const landed = volumeShown(app);
    expect(Number.isFinite(landed)).toBe(true);
    expect(landed).not.toBe(100);
    expect(recorded(app)).toContain(`s1: volume ${landed}`);
    // A drag never takes the value out of the slider's own range.
    expect(landed).toBeGreaterThanOrEqual(0);
    expect(landed).toBeLessThanOrEqual(100);
  } finally {
    app.dispose();
  }
});

test("an EQ band drag moves the graph and flushes it on release", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
    // The equalizer has to be on for a band to move in place (`eq_commands`).
    await app.press("id:audio-eq-preset");
    await app.waitFor("text:Rock");
    await app.press("text:Rock");
    const before = count(recorded(app), "gain_entry");

    // Held down: the burst is coalesced to the planner's rate, so nothing is
    // sent while the pointer is still down (the thumb shows the drag's value).
    await app.dragAndHold("label:Band 60", { x: 60, y: 0 });
    expect(count(recorded(app), "gain_entry")).toBe(before);

    // Released: `onChangeEnd` flushes the value the drag landed on.
    await app.drop();
    expect(count(recorded(app), "gain_entry")).toBe(before + 1);
    const landed = bandShown(app, "60");
    expect(Number.isFinite(landed)).toBe(true);
    expect(landed).not.toBe(8);
    expect(recorded(app)).toContain(`entry(60,${landed.toFixed(1)})`);
  } finally {
    app.dispose();
  }
});

test("the preamp and the subtitle size sliders drag too", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
    await scrollPanel(app, 120);
    await app.drag("label:Preamp", { x: 80, y: 0 });
    const preamp = app
      .texts()
      .find((text) => text.startsWith("Preamp:"))
      ?.replace("Preamp: ", "")
      .replace(" dB", "");
    expect(preamp).toBeDefined();
    expect(Number(preamp)).not.toBe(0);
    // The clamp instead of a drag past the bound: -99 dB lands on the minimum.
    await app.press("id:probe-preamp-clamp");
    await app.waitFor("text:Preamp: -20.0 dB");
    expect(recorded(app)).toContain("s1: af-command gp-preamp volume -20.0dB");

    await app.press("id:parameters-tab-subtitles");
    expect(sizeShown(app)).toBe(100);
    await app.drag("label:Text Size", { x: 90, y: 0 });
    const size = sizeShown(app);
    expect(Number.isFinite(size)).toBe(true);
    expect(size).not.toBe(100);
    expect(recorded(app)).toContain(`s1: set sub-scale ${(size / 100).toFixed(4)}`);
  } finally {
    app.dispose();
  }
});

test("a capability answer that lacks a filter greys its row out", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
    expect(app.shows("id:audio-unavailable-eq")).toBe(false);
    expect(app.shows("id:audio-unavailable-levelling")).toBe(false);
    expect(app.shows("id:audio-unavailable-night-mode")).toBe(false);

    // This libmpv has no dynaudnorm, acompressor, firequalizer or volume filter.
    await app.press("id:probe-caps-missing");
    await app.waitFor("id:audio-unavailable-eq");
    expect(app.texts()).toContain("Equalizer: Unavailable on this libmpv");
    expect(app.texts()).toContain("Volume Levelling: Unavailable on this libmpv");
    expect(app.texts()).toContain("Night Mode: Unavailable on this libmpv");

    // A probe that answers the other way clears them again.
    await app.press("id:probe-caps-present");
    await app.waitFor("text:Preamp: 0.0 dB");
    expect(app.shows("id:audio-unavailable-eq")).toBe(false);
    expect(app.shows("id:audio-unavailable-levelling")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("Copy/Paste carries the look and the effects, never the delay", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
    await app.press("id:parameters-tab-subtitles");

    // A look value and an effects value, plus a delay that must not travel.
    await app.press("id:probe-outline");
    await app.press("id:subtitle-shadow");
    await app.press("label:+500 ms");
    await app.waitFor("text:Subtitle Delay: +500 ms");
    await app.press("id:parameters-copy-subtitles");

    await app.press("id:subtitle-reset-style");
    expect(app.texts()).toContain(
      "size 100 · raise 0 · #ffffff · default font · bold off · outline normal · shadow on · box off",
    );
    const delays = count(recorded(app), "sub-delay");

    await app.press("id:parameters-paste");
    await app.waitFor("text:Parameters pasted");
    // Both cards came across: `SUBTITLE_LOOK` and `SUBTITLE_EFFECTS`.
    expect(app.texts()).toContain(
      "size 100 · raise 0 · #ffffff · default font · bold off · outline thick · shadow off · box off",
    );
    expect(recorded(app)).toContain("s1: set sub-outline-size 3");
    expect(recorded(app)).toContain("s1: set sub-shadow-offset 0");
    // `SUBTITLE_DELAY` is out of upstream's default copy groups.
    expect(count(recorded(app), "sub-delay")).toBe(delays);
    await app.waitFor("text:Subtitle Delay: +500 ms");
  } finally {
    app.dispose();
  }
});

test("the channel modes and outlines are named, not raw enum values", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();

  try {
    await scrollPanel(app, 400);
    await app.press("id:audio-channel-mode");
    await app.waitFor("text:Dolby Surround");
    expect(app.texts()).toContain("Reverse Stereo");
    expect(app.texts()).toContain("Original");
    expect(app.texts()).not.toContain("Dolbys");
    await app.press("text:Dolby Surround");
    await app.waitFor("text:Dolby Surround");

    await app.press("id:parameters-tab-subtitles");
    await scrollPanel(app, 260);
    await app.press("id:subtitle-outline");
    await app.waitFor("text:Thick");
    await app.press("text:Thick");
    expect(recorded(app)).toContain("s1: set sub-outline-size 3");
  } finally {
    app.dispose();
  }
});

test("cycle on the subtitles lands on Off too", async () => {
  if (!bridgeAvailable()) return;
  const app = await openPanel();
  try {
    await app.press("id:parameters-tab-subtitles");

    await app.press("id:subtitle-track-select");
    await app.waitFor("text:Track 2 — French (ass)");
    await app.press("text:Track 2 — French (ass)");
    expect(recorded(app)).toContain("s1: subtitle 6");

    // The cycle order is mpv's: every subtitle track, then Off, then round
    // again (the external file is a track of the list too).
    await app.press("id:subtitle-track-cycle");
    expect(recorded(app)).toContain("s1: subtitle 9");
    await app.press("id:subtitle-track-cycle");
    expect(recorded(app)).toContain("s1: subtitle off");
    await app.press("id:subtitle-track-cycle");
    expect(recorded(app)).toContain("s1: subtitle 5");
  } finally {
    app.dispose();
  }
});

// The pre-playback plan (`review F3`): the controller resolves the model's
// saved choice against the session's own track list and runs it through the
// same `execute` path every other change uses. Driven directly, with the Rust
// planner, because a pure headless run has no session to ask.
test("applySelectionPlan restores a saved selection and is idempotent", () => {
  if (!bridgeAvailable()) return;
  const executed: string[] = [];
  let tracks: string | null = JSON.stringify([
    { id: 1, type: "video", codec: "h264", default: true },
    { id: 2, type: "audio", lang: "eng", codec: "aac", channels: 2 },
    { id: 3, type: "audio", lang: "jpn", codec: "ac3", channels: 6 },
  ]);
  const base = rustParametersBridge();
  const saved: AvSnapshot = {
    ...defaultParams(),
    audioSelection: { kind: "track" as const, id: 3 },
    // The plan of a `Default` subtitle choice asks mpv nothing.
    subtitleSelection: { kind: "default" as const },
  };

  const make = (params: AvSnapshot | null) =>
    createParametersController({
      bridge: {
        ...base,
        trackList: (sessionId) => (sessionId === "s1" ? tracks : null),
        execute: (sessionId, commands) => {
          const lines = commands.map((command) => `${sessionId}: ${describeCommand(command)}`);
          executed.push(...lines);
          return { ok: true, executed: lines };
        },
      },
      targets: { primary: () => "s1", open: () => ["s1"] },
      paramsForSession: (sessionId) =>
        params !== null && sessionId === "s1" ? params : defaultParams(),
    });

  const controller = make(saved);
  const first = controller.applySelectionPlan("s1");
  expect(first.ok).toBe(true);
  expect(first.commands).toEqual(["audio 3"]);
  expect(executed).toEqual(["s1: audio 3"]);

  // The same plan again runs nothing (a periodic refresh is idempotent).
  const again = controller.applySelectionPlan("s1");
  expect(again.ok).toBe(true);
  expect(again.commands).toEqual([]);
  expect(executed).toEqual(["s1: audio 3"]);

  // A closed/unknown session answers cleanly instead of throwing.
  tracks = null;
  const unknown = controller.applySelectionPlan("gone");
  expect(unknown.ok).toBe(false);
  expect(unknown.error).toBe("unknown session");

  // A selection of `Default` on both kinds asks mpv nothing at all: no
  // `audio off` is ever sent by a plan that resolved nothing.
  tracks = JSON.stringify([{ id: 1, type: "video", codec: "h264", default: true }]);
  executed.length = 0;
  const defaults = {
    ...defaultParams(),
    subtitleSelection: { kind: "default" as const },
  };
  const nothing = make(defaults).applySelectionPlan("s1");
  expect(nothing.ok).toBe(true);
  expect(nothing.commands).toEqual([]);
  expect(executed).toEqual([]);
});
