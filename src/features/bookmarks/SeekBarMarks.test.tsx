// The seek bar's marks on the headless host (P2.5, issue #20).
//
// The real `SeekBarMarks` over a real `src/ui` `Slider`, in
// `./BookmarksPreview.tsx`, with no window on screen and no `--target`.
//
// What it proves:
//
// - the chapters' notches, the loop's band and the progress line are laid out
//   where the percentages say (measured, not guessed);
// - a bookmark added in the app becomes a tick on the bar;
// - the visibility toggles remove them;
// - **the slider still drags**: the mark layer takes no pointer events, so the
//   drag goes through it and changes the value — the acceptance criterion.
import { type App, expect, open, test } from "nsh/test";

/** Open the preview (a 1000 × 820 viewport, headless). */
async function openPreview(): Promise<App | null> {
  try {
    return await open("./BookmarksPreview.tsx", {
      platform: "macos",
      width: 1_000,
      height: 820,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") return null;
    throw error;
  }
}

/** One diagnostic line's value, by its `prefix=`. */
function lineOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(`${prefix}=`));
  if (line === undefined) throw new Error(`no ${prefix}= diagnostic line`);
  return line.slice(prefix.length + 1);
}

test("the chapters' notches stand at their own shares of the bar", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    // No chapters are read yet: the harness reads them on a press, so the first
    // ticks appear with the read.
    await app.press("id:probe-refresh-chapters");

    const track = app.layout("id:seek-track-row");
    expect(track).not.toBeNull();
    if (track === null) return;

    // A chapter at 0 % is not drawn: the bar's own end already says where that
    // is (`upstream _draw_chapter_notches` skips both ends).
    expect(app.shows("id:seek-bar-mark-chapter-0")).toBe(false);

    const main = app.layout("id:seek-bar-mark-chapter-40000");
    const end = app.layout("id:seek-bar-mark-chapter-80000");
    expect(main).not.toBeNull();
    expect(end).not.toBeNull();
    if (main === null || end === null) return;

    expect(Math.abs(main.x - track.x - track.width * 0.4)).toBeLessThan(2);
    expect(Math.abs(end.x - track.x - track.width * 0.8)).toBeLessThan(2);
  } finally {
    app?.dispose();
  }
});

test("the loop's band covers the stretch it plays", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    const track = app.layout("id:seek-track-row");
    const band = app.layout("id:seek-bar-loop-band");
    expect(track).not.toBeNull();
    expect(band).not.toBeNull();
    if (track === null || band === null) return;

    // The harness loops 0..80 s of a 100 s file.
    expect(Math.abs(band.x - track.x)).toBeLessThan(2);
    expect(Math.abs(band.width / track.width - 0.8)).toBeLessThan(0.01);
  } finally {
    app?.dispose();
  }
});

test("the progress line follows the playhead", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    // The harness starts at 5 s of 100 s.
    const track = app.layout("id:seek-track-row");
    const line = app.layout("id:seek-bar-progress-line");
    expect(track).not.toBeNull();
    expect(line).not.toBeNull();
    if (track === null || line === null) return;

    expect(Math.abs(line.width / track.width - 0.05)).toBeLessThan(0.01);
  } finally {
    app?.dispose();
  }
});

test("a bookmark added becomes a tick on the bar", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    expect(app.shows("id:seek-bar-mark-bookmark-10000")).toBe(false);
    await app.press("id:probe-add");
    expect(app.shows("id:seek-bar-mark-bookmark-10000")).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("the marks and the band can be turned off", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-refresh-chapters");
    expect(app.shows("id:seek-bar-mark-chapter-40000")).toBe(true);
    expect(app.shows("id:seek-bar-loop-band")).toBe(true);

    await app.press("id:probe-toggle-marks");
    expect(app.shows("id:seek-bar-mark-chapter-40000")).toBe(false);
    expect(app.shows("id:seek-bar-loop-band")).toBe(true);

    await app.press("id:probe-toggle-band");
    expect(app.shows("id:seek-bar-loop-band")).toBe(false);

    // And back, so the toggles are not one-way.
    await app.press("id:probe-toggle-marks");
    expect(app.shows("id:seek-bar-mark-chapter-40000")).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("dragging the slider goes through the marks and changes the value", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-add");
    await app.press("id:probe-refresh-chapters");
    expect(app.shows("id:seek-bar-loop-band")).toBe(true);

    expect(lineOf(app, "position")).toBe("10000");

    // A drag is the slider's own (its thumb, `role:adjustable`): the mark layer
    // above the track takes no pointer events, so this reaches the slider.
    await app.drag("label:Seek", { x: 120, y: 0 });

    const landed = Number(lineOf(app, "position"));
    expect(Number.isFinite(landed)).toBe(true);
    expect(landed).not.toBe(10_000);
    expect(landed).toBeGreaterThan(0);
    expect(landed).toBeLessThanOrEqual(100_000);

    // The bar followed the drag: the progress line is wider than it was.
    const track = app.layout("id:seek-track-row");
    const line = app.layout("id:seek-bar-progress-line");
    if (track !== null && line !== null) {
      expect(line.width / track.width).toBeGreaterThan(0.05);
    }
  } finally {
    app?.dispose();
  }
});
