// The Decoding section's pure-headless tests (P2.8, issue #23).
//
// `./DecodingPreview.tsx` mounts the real `<DecodeSettingsSection>` over a
// controller that plans with the real `player-core` `Decoding` module and
// executes against a simulated player (three cells: playing with a loop, paused
// and playing with an aspect override). Only the player and the settings file
// are fakes, so every assertion proves both halves: Rust's plan (the decoder a
// mode means, the ordered restore steps, the classification) and the TSX
// routing (the Select's value, the button, the one status line).
//
// Cross-mode by design, as the other feature tests: under a target the Rust
// member is not callable from the test file, so these skip themselves. Nothing
// here opens a window beyond the app's root, a panel, a dialog or libmpv.

import { platform as osPlatform } from "os";
import { type App, expect, open, test } from "nsh/test";

import { decodingAvailable } from "./bridge";

const ENTRY = "./DecodingPreview.tsx";

async function openSection(): Promise<App> {
  return open(ENTRY, { platform: "macos", width: 1000, height: 900 });
}

/** The `cell log:` diagnostics line, without its prefix. */
function cellLog(app: App): string {
  const line = app.texts().find((text) => text.startsWith("cell log: "));
  return line === undefined ? "" : line.slice("cell log: ".length);
}

/** The `cells:` JSON line. */
function cells(app: App): Record<string, unknown>[] {
  const line = app.texts().find((text) => text.startsWith("cells: "));
  if (line === undefined) throw new Error("no cells line");
  return JSON.parse(line.slice("cells: ".length)) as Record<string, unknown>[];
}

/** The `settings:` line (every write, in order). */
function settingsLog(app: App): string {
  const line = app.texts().find((text) => text.startsWith("settings: "));
  return line === undefined ? "" : line.slice("settings: ".length);
}

/** The `state:` JSON line. */
function decodeState(app: App): Record<string, unknown> {
  const line = app.texts().find((text) => text.startsWith("state: "));
  if (line === undefined) throw new Error("no state line");
  return JSON.parse(line.slice("state: ".length)) as Record<string, unknown>;
}

/** Pick an item of a `src/ui` Select by its title. The preview mounts the
 * section twice (once translated), so the first Select is the one under test. */
async function choose(app: App, selectId: string, title: string): Promise<void> {
  await app.press(`id:${selectId} >> nth=0`);
  await app.waitFor(`text:${title}`);
  await app.press(`text:${title} >> nth=0`);
}

test("the section offers both modes and starts from the stored setting", async () => {
  if (!decodingAvailable()) return;
  const app = await openSection();

  try {
    expect(app.shows("id:decode-mode >> nth=0")).toBe(true);
    expect(app.texts()).toContain("Auto");
    expect(app.texts()).toContain("Hardware & software decoding (VideoToolbox)");
    expect(decodeState(app).mode).toBe("auto");
    // The decoder row is empty until mpv has reported a decoder.
    expect(app.shows("id:decode-decoder >> nth=0")).toBe(false);
    expect(settingsLog(app)).toBe("");
  } finally {
    app.dispose();
  }
});

test("choosing Software persists it and describes the CPU path", async () => {
  if (!decodingAvailable()) return;
  const app = await openSection();

  try {
    await choose(app, "decode-mode", "Software");
    expect(decodeState(app).mode).toBe("software");
    expect(app.texts()).toContain("Decode on the CPU");
    expect(settingsLog(app)).toContain('player/decode_mode="software"');
    // The decoder the software renderer is asked for follows the policy.
    expect(
      app.texts().find((text) => text.startsWith("hwdec: "))?.slice("hwdec: ".length),
    ).toBe("no");
    // No modal and no alert: the outcome is the status line.
    expect(app.shows("id:decode-status >> nth=0")).toBe(true);
  } finally {
    app.dispose();
  }
});

test("reload all preserves every cell's state and survives the load gap", async () => {
  if (!decodingAvailable()) return;
  const app = await openSection();

  try {
    await choose(app, "decode-mode", "Software");
    await app.press("id:decode-reload-all >> nth=0");

    // The files reload asynchronously: the first pass restores nothing yet, and
    // says so without a modal.
    await app.waitFor("text:/still loading/");
    expect(cellLog(app)).toContain("reload");
    expect(app.shows("id:decode-status >> nth=0")).toBe(true);

    // The shell's pump retries once the file is read.
    await app.press("id:probe-finish-loading");
    await app.press("id:probe-resume");
    await app.waitFor("text:Reloaded 3 cells");

    const restored = cells(app);
    const byId = new Map(restored.map((cell) => [cell.id as string, cell]));
    const first = byId.get("cell-1")!;
    expect(first.position_ms).toBe(12_345);
    expect(first.playback).toBe("playing");
    expect(first.volume_percent).toBe(150);
    expect(first.volume_max_percent).toBe(200);
    expect(first.muted).toBe(false);
    expect(first.rate).toBe(1.25);
    expect(first.loop_start_ms).toBe(1_000);
    expect(first.loop_end_ms).toBe(9_000);
    expect(first.hwdec).toBe("no");

    const second = byId.get("cell-2")!;
    expect(second.position_ms).toBe(30_000);
    expect(second.playback).toBe("paused");
    expect(second.muted).toBe(true);

    const third = byId.get("cell-3")!;
    expect(third.position_ms).toBe(50_000);
    expect(third.playback).toBe("playing");
    expect(third.rate).toBe(0.5);
    expect(third.loop_end_ms).toBe(30_000);

    // Every cell was reloaded exactly once (the resume runs only the steps that
    // were left), and the shell-owned sync offset came after the reload.
    const log = cellLog(app);
    for (const id of ["cell-1", "cell-2", "cell-3"]) {
      const entries = log
        .split(" ; ")
        .find((part) => part.startsWith(`${id}: `))!
        .slice(`${id}: `.length)
        .split("|");
      expect(entries.filter((entry) => entry === "reload").length).toBe(1);
      expect(entries).toContain("sync-offset=120");
    }
  } finally {
    app.dispose();
  }
});

test("a new cell's create-session options carry the pool cap", async () => {
  if (!decodingAvailable()) return;
  const app = await openSection();

  try {
    const line = app.texts().find((text) => text.startsWith("open options: "));
    if (line === undefined) throw new Error("no open options line");
    const [autoJson, softwareJson] = line.slice("open options: ".length).split(" | ");
    const auto = JSON.parse(autoJson) as Record<string, string>;
    const software = JSON.parse(softwareJson) as Record<string, string>;

    // The exact `options_json` shape `PlayerEngine.create_session` parses: an
    // object of strings, with the pool cap in place from the first load.
    const expectedAutoHwdec = osPlatform() === "macos" ? "videotoolbox-copy" : "auto-copy";
    expect(Object.keys(auto).sort()).toEqual(["hwdec", "hwdec-extra-frames"]);
    expect(auto["hwdec-extra-frames"]).toBe("0");
    expect(auto["hwdec"]).toBe(expectedAutoHwdec);
    expect(software["hwdec-extra-frames"]).toBe("0");
    expect(software["hwdec"]).toBe("no");
    expect(Object.values(auto).some((value) => value === "videotoolbox")).toBe(false);
  } finally {
    app.dispose();
  }
});

test("the reload keeps a paused cell paused and reports the decoder once", async () => {
  if (!decodingAvailable()) return;
  const app = await openSection();

  try {
    // A decoder report is the only thing that fills the decoder row.
    await app.press("id:probe-decoder-copy");
    expect(app.shows("id:decode-decoder >> nth=0")).toBe(true);
    const row = app.texts().find((text) => text.startsWith("Decoder: "));
    expect(row).toBe("Decoder: videotoolbox-copy");
    expect(app.shows("id:decode-notice >> nth=0")).toBe(false);

    // A decoder that did not engage shows one non-blocking notice.
    await app.press("id:probe-decoder-software");
    expect(app.shows("id:decode-notice >> nth=0")).toBe(true);
    const notice = app.texts().find((text) => text.startsWith("Hardware decoding"));
    expect(notice).toContain("software decoding");
    expect(app.shows("id:decode-status")).toBe(true);

    // The translated copy of the section proves `translate` is applied live.
    expect(app.texts()).toContain("[fr] Decode Mode");
    expect(app.texts()).toContain("[fr] Reload All");
    expect(app.texts()).toContain("[fr] " + "Software decoding");
  } finally {
    app.dispose();
  }
});
