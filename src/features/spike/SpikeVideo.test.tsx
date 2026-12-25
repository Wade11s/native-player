// P0.4 native-host verification (issue #5): four **real** local clips decoded
// by libmpv into `gpuView` surfaces, with the overlay controls, the native
// context menu, a Dialog and drops exercised on top of the moving picture.
//
// This file runs under both `nsh test` and `nsh test --target macos
// --headless`, and skips itself honestly where the run cannot do the job:
//
// - pure headless draws nothing (no `app.screenshot`, and the default `nsh
//   test` must never decode video), so it returns before opening sources;
// - a machine without libmpv or without `testdata/clip-*.mp4`
//   (`scripts/make_test_media.sh`) reports `videoAvailable=no` and the test
//   asserts that instead of failing (GitHub's macOS runners have no libmpv).
//
// Everything it opens is silent (`VideoGrid.openSource(path, true)` sets
// `ao=null`), and it closes every source before it ends.
import { type App, expect, open, test } from "nsh/test";
import { pathToFileURL } from "url";

const ENTRY = "./SpikeApp.tsx";

async function openSpike(): Promise<App> {
  return open(ENTRY, { platform: "macos", width: 1280, height: 800 });
}

type Stats = Record<string, string | number | boolean>;

function statsOf(app: App, id: string): Stats {
  const prefix = `${id}|`;
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no stats line for ${id}`);
  return JSON.parse(line.slice(prefix.length)) as Stats;
}

function readLine(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(prefix));
  if (line === undefined) throw new Error(`no text starting with ${prefix}`);
  return line;
}

/** `frames=N pos=MS errors=N loaded=N` → the frame count. */
function framesOf(app: App): number {
  const match = /frames=(\d+)/.exec(readLine(app, "frames="));
  return match === null ? 0 : Number(match[1]);
}

/** Only a real platform draws a screenshot; a headless run rejects. */
async function isNativeHost(app: App): Promise<boolean> {
  try {
    await app.screenshot();
    return true;
  } catch {
    return false;
  }
}

test("four real clips play under the overlays and the off-screen host draws them", async () => {
  const app = await openSpike();
  // The engine/clip prerequisite, asserted rather than assumed.
  const plan = readLine(app, "videoAvailable=");
  if (plan.startsWith("videoAvailable=no")) {
    // Nothing to decode here (a CI runner without libmpv or a checkout
    // without generated clips): say so as a passing, explicit skip.
    expect(readLine(app, "engine=")).toContain("engine=");
    return;
  }
  // Pure headless draws nothing and must never decode video.
  if (!(await isNativeHost(app))) return;

  try {
    await app.press("id:open-videos");
    await app.waitFor("text:/videos=4/");
    // Real frames cross libmpv → software renderer → wgpu → gpuView; sample
    // until they do (decode starts on the sources' own threads).
    await app.waitUntil(() => framesOf(app) > 0, { timeout: 20_000 });
    const status = readLine(app, "frames=");
    expect(/errors=0/.test(status)).toBe(true);
    expect(/loaded=4/.test(status)).toBe(true);
    const timePos = /pos=(\d+)/.exec(status);
    expect(timePos === null ? 0 : Number(timePos[1]) > 0).toBe(true);

    // Overlay controls are above the playing picture and still work there.
    await app.press("id:play-2");
    expect(app.shows("label:Play cell 2")).toBe(true);
    expect(app.shows("label:Pause cell 1")).toBe(true);
    expect(Number(statsOf(app, "2").hit)).toBe(0);
    await app.press("id:play-2");

    // The hit layer above the video receives clicks; the single click runs
    // after NSH's 500 ms double-click window.
    await app.press("id:hit-1");
    await app.waitUntil(() => Number(statsOf(app, "1").single) >= 1, { timeout: 5_000 });
    expect(Number(statsOf(app, "1").hit)).toBeGreaterThanOrEqual(1);

    // The control experiment: a container **under** the gpuView, with no hit
    // layer, still hears a press (recorded in the report).
    const probeBefore = Number(statsOf(app, "probe").press);
    await app.press("id:probe");
    await app.waitUntil(() => Number(statsOf(app, "probe").press) > probeBefore, { timeout: 5_000 });
    // The same container opens a context menu from its own onContextMenu
    // while video plays above it — `gpuView` consumes neither.
    await app.rightClick("id:probe");
    expect(app.menu()).not.toBeNull();
    await app.closeMenu();
    await app.waitUntil(() => Number(statsOf(app, "probe").ctx) >= 1, { timeout: 5_000 });

    // The native context menu opens over playing video, targets that cell,
    // and its chosen action runs (asynchronously on the native host).
    await app.rightClick("id:hit-2");
    expect(app.menu()).not.toBeNull();
    await app.chooseMenuItem("Mute");
    await app.waitFor("text:/PLAYING · MUTED/");
    expect(app.texts().filter((text) => text === "PLAYING · MUTED").length).toBe(1);

    // A real local file dropped from Finder onto a cell decodes to its
    // absolute path, with spaces and `#` in the name if the clip has them.
    const clip = readLine(app, "clip=").slice("clip=".length);
    await app.dropFiles("id:hit-3", [pathToFileURL(clip).href]);
    await app.waitUntil(() => Number(statsOf(app, "3").fileDrop) >= 1, { timeout: 5_000 });
    expect(statsOf(app, "3").filePaths).toBe(clip);

    // Evidence: hide the diagnostics, capture the window with the video
    // playing under the overlay controls, then with a Dialog above it.
    const framesBeforeEvidence = framesOf(app);
    await app.press("id:toggle-stats");
    expect(app.shows("id:diagnostics")).toBe(false);
    const overlay = await app.screenshot(".nsh/p0.4-overlay-video.png");
    expect(overlay.length).toBeGreaterThan(10_000);

    await app.press("id:open-dialog");
    await app.waitFor("id:spike-dialog");
    const dialog = await app.screenshot(".nsh/p0.4-dialog-video.png");
    expect(dialog.length).toBeGreaterThan(10_000);
    await app.keyboard.press("escape");
    await app.waitFor("id:spike-dialog", { state: "gone" });

    // The picture kept playing while all of the above happened: show the
    // diagnostics again and wait for the frame counter to pass what it was.
    await app.press("id:toggle-stats");
    await app.waitUntil(() => framesOf(app) > framesBeforeEvidence, { timeout: 20_000 });
    expect(framesOf(app)).toBeGreaterThan(framesBeforeEvidence);
  } finally {
    // Never leave mpv sessions (or decoding threads) behind.
    await app.press("id:close-videos").catch(() => undefined);
    await app.waitFor("text:/videos=0/");
  }
}, 120_000);
