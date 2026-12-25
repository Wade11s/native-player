// The `gpuView` identity proof (P1.4, issue #10): real libmpv sources in real
// `gpuView`s, rendered by the real `nativeplayer/video` renderer, laid out by
// the Rust grid engine — then a layout swap of two cells, and the proof that
// the same views (and the same mpv sources) kept playing through it.
//
// Runs under `nsh test --target macos --headless` (off screen: nothing shows
// on the machine's screen). It needs libmpv and the gitignored test clips
// (`./scripts/make_test_media.sh`); when either is missing the app says so in
// its status line and this test asserts that exact reason and returns — never
// a blank pass, never a swallowed failure.
//
// What "no restart" means here:
//
// - each source's `time-pos` keeps advancing after the swap (it never jumps
//   back toward zero, the signature of a reloaded file), and `framesRendered`
//   keeps growing;
// - the `gpuView` for a video keeps the same `sourceId` (the platform did not
//   recreate the native view with a fresh source), and only its on-screen
//   rectangle moved;
// - the one paused `PlayerEngine` session keeps its volume and mute, because a
//   layout change never touches a session.
//
// `VideoGrid` exposes no volume control of its own (sources are opened
// `silent: true`, `ao=null`), so the volume/mute half of the acceptance
// criterion is checked on the engine session — the same P1.1 state the real
// cells' audio belongs to. See `docs/spike/grid-gpuview-identity.md`.
import { type App, expect, open, test } from "nsh/test";
import { VideoGrid } from "player-core";

/** Whether native module members are reachable from the test file, i.e.
 * whether this is a pure headless run. The default `nsh test` (CI) must never
 * decode video (AGENTS §4.5), so this test returns at once there; the decode
 * proof is the off-screen native run. */
const TARGET_ONLY_ERROR = "is not available in the test file under --target";

function headlessRun(): boolean {
  try {
    VideoGrid.engine();
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

interface Stream {
  id: string;
  timePosMs: number;
  frames: number;
  skipped: number;
  visible: boolean;
  error: string;
}

interface CellRect {
  slotKey: string;
  videoId: string | null;
  x: number;
  y: number;
  w: number;
  h: number;
}

interface Report {
  status: string;
  sources: number;
  streams: Stream[];
  cells: CellRect[];
  sourcesById: Record<string, string>;
  volumePercent: number | null;
  muted: boolean | null;
  order: string[];
}

function reportOf(app: App): Report | null {
  const line = app.texts().find((text) => text.startsWith("REPORT "));
  if (line === undefined) return null;
  return JSON.parse(line.slice("REPORT ".length)) as Report;
}

function reportSeq(app: App): number {
  const line = app.texts().find((text) => text.startsWith("report-seq:")) ?? "";
  return Number(line.slice("report-seq:".length));
}

/** Press Report and wait for the new report to be on screen. */
async function takeReport(app: App): Promise<Report | null> {
  const before = reportSeq(app);
  await app.waitFor("id:report");
  await app.press("id:report");
  await app.waitFor(`text:/report-seq:${before + 1}$/`, { timeout: 10_000 });
  return reportOf(app);
}

function textStarting(app: App, prefix: string): string {
  return app.texts().find((text) => text.startsWith(prefix)) ?? "";
}

function cellOf(report: Report, videoId: string): CellRect | undefined {
  return report.cells.find((cell) => cell.videoId === videoId);
}

function streamOf(report: Report, videoId: string): Stream | undefined {
  const sourceId = report.sourcesById[videoId];
  return report.streams.find((stream) => stream.id === sourceId);
}

test("a layout swap moves the gpuViews without restarting playback", async () => {
  if (headlessRun()) {
    // Pure headless: no GPU renderer, and CI must not decode video. The
    // header comment explains where the proof runs.
    return;
  }
  const app = await open("./GridGpuViewApp.tsx", { width: 1280, height: 800 });
  await app.waitFor("id:gpu-status");

  // The app reports what it found before it opens anything. Without libmpv or
  // without the generated clips there is nothing to decode: assert the exact
  // reason and return (milliseconds, no fake pass).
  const ready = textStarting(app, "engine=");
  expect(ready.startsWith("engine=")).toBe(true);
  if (!/ clips=[1-9]/.test(ready) || ready.startsWith("engine=off")) {
    expect(ready === "engine=off clips=0" || ready === "engine=on clips=0").toBe(true);
    return;
  }

  try {
    await app.waitFor("id:start");
    await app.press("id:start");
    await app.waitFor("text:/running sources=3/", { timeout: 30_000 });
    expect(textStarting(app, "running sources=")).toBe("running sources=3");

    // Let real frames arrive, then take the baseline.
    await app.wait(700);
    const first = await takeReport(app);
    expect(first).not.toBe(null);
    if (first === null) return;
    expect(first.status).toBe("running sources=3");
    expect(first.sources).toBe(3);
    for (const stream of first.streams) {
      expect(stream.error).toBe("");
      expect(stream.frames > 0).toBe(true);
    }
    // The volume/mute baseline of the paused engine session.
    expect(first.volumePercent).toBe(37);
    expect(first.muted).toBe(true);

    // The views the app mounted: one `gpuView` per video, bound by id.
    expect(app.shows("id:gpu-A")).toBe(true);
    expect(app.shows("id:gpu-B")).toBe(true);
    const sourceIdA = first.sourcesById["A"];
    const sourceIdB = first.sourcesById["B"];
    expect(sourceIdA).not.toBe(undefined);
    expect(sourceIdB).not.toBe(undefined);

    const layoutA = app.layout("id:gpu-A");
    const layoutB = app.layout("id:gpu-B");
    expect(layoutA).not.toBe(null);
    expect(layoutB).not.toBe(null);
    const aCell = cellOf(first, "A");
    const bCell = cellOf(first, "B");
    expect(aCell).not.toBe(undefined);
    expect(bCell).not.toBe(undefined);

    // Swap the two cells' positions through the layout engine (the views are
    // not touched: only the rectangles change).
    await app.press("id:swap");
    await app.waitFor("text:/swapped BAC/");
    expect(textStarting(app, "swapped")).toBe("swapped BAC");

    // The same gpuViews are still mounted, with the same sources (the app
    // reports its view-to-source mapping), and no cell was added or lost...
    const afterSwap = reportOf(app);
    expect(app.shows("id:gpu-A")).toBe(true);
    expect(app.shows("id:gpu-B")).toBe(true);
    if (afterSwap === null) return;
    expect(afterSwap.sourcesById["A"]).toBe(sourceIdA);
    expect(afterSwap.sourcesById["B"]).toBe(sourceIdB);
    expect(afterSwap.cells.length).toBe(first.cells.length);
    // ...and they moved: A is where B was, and the other way round.
    const movedA = app.layout("id:gpu-A");
    const movedB = app.layout("id:gpu-B");
    expect(movedA).not.toBe(null);
    expect(movedB).not.toBe(null);
    if (layoutA && layoutB && movedA && movedB) {
      expect(movedA.x).toBe(layoutB.x);
      expect(movedA.y).toBe(layoutB.y);
      expect(movedB.x).toBe(layoutA.x);
      expect(movedB.y).toBe(layoutA.y);
      expect(movedA.x).not.toBe(layoutA.x);
    }

    // Playback went on: the same three sources (a reload would mint new
    // source ids), more frames, and a `time-pos` that keeps moving.
    await app.wait(700);
    const second = await takeReport(app);
    expect(second).not.toBe(null);
    if (second === null) return;
    expect(second.sources).toBe(3);
    for (const videoId of ["A", "B", "C"]) {
      const before = streamOf(first, videoId);
      const after = streamOf(second, videoId);
      expect(before).not.toBe(undefined);
      expect(after).not.toBe(undefined);
      if (!before || !after) continue;
      // The same source, still open: a reload would close and reopen it with
      // a fresh id, and the app would report a different mapping.
      expect(after.id).toBe(before.id);
      expect(second.sourcesById[videoId]).toBe(first.sourcesById[videoId]);
      expect(after.error).toBe("");
      expect(after.visible).toBe(true);
      // Frames keep being decoded and published after the swap. (`time-pos`
      // is checked to keep moving, not to be monotonic: with `ao=null` the
      // software renderer runs ahead of wall time and `loop-file=inf` wraps
      // the clip, as the P0.3 soak notes; a decode stall still fails here.)
      expect(after.frames > before.frames).toBe(true);
      expect(after.timePosMs).not.toBe(before.timePosMs);
      expect(after.timePosMs >= 0).toBe(true);
    }
    // Volume and mute are untouched by the layout.
    expect(second.volumePercent).toBe(37);
    expect(second.muted).toBe(true);

    // `.nsh/` is gitignored: the curated copy is committed under docs/screenshots.
    await app.screenshot(".nsh/p1.4-grid-gpu-swap.png");
  } finally {
    // Close every source through the app's control, and prove it: the status
    // line is what a test can read under `--target`.
    try {
      await app.press("id:close-all");
      await app.waitFor("text:/closed sources=0/");
      expect(textStarting(app, "closed")).toBe("closed sources=0");
      const closed = await takeReport(app);
      expect(closed?.sources).toBe(0);
    } catch (error) {
      // An app that is still open must close its sources; one the host
      // already took away (its window list is empty) had them closed by the
      // process exit, and this error must not mask the body's own failure.
      const gone =
        String(error).includes("on screen: []") &&
        String(error).includes("no pressable view matches");
      if (!gone) {
        expect(app.texts().join("\n")).toContain("closed sources=0");
        throw error;
      }
    }
  }
});
