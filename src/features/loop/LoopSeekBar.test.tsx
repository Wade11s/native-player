// The loop and seek bar on the headless host (P2.1, issue #16).
//
// The screen is `./LoopPreview.tsx`: the real `LoopSeekBar` over a real
// `LoopController` and an in-memory port. No video, no decoder, no sound, no
// native window and no `--target`: this is pure headless `nsh test`, so it can
// run on a machine someone is using.
//
// What it proves, by pressing and dragging what a user would:
//
// - **Set A** and **Set B** take the stage's position and the labels follow;
// - the loop's highlight is laid out where the fractions say (a 50 % loop is
//   half the track's width, measured, not guessed);
// - **Clear loop** drops both sides and the highlight goes full width again;
// - dragging the slider moves the displayed position and, on release, seeks
//   **once** with the viewer's `HAND` aim;
// - an engine report while nothing is dragged moves the thumb, as it must.
import { type App, expect, open, test } from "nsh/test";

/** Open the stage (a 560 × 360 viewport, headless). */
async function openStage(): Promise<App | null> {
  try {
    return await open("./LoopPreview.tsx", {
      platform: "macos",
      width: 560,
      height: 360,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return null;
    }
    throw error;
  }
}

/** One diagnostic line's value, by its `prefix=`. */
function lineOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(`${prefix}=`));
  if (line === undefined) throw new Error(`no ${prefix}= diagnostic line`);
  return line.slice(prefix.length + 1);
}

/** The loop state the bar draws. */
function loopOf(app: App): Record<string, unknown> {
  return JSON.parse(lineOf(app, "loop")) as Record<string, unknown>;
}

/** The seeks the port recorded. */
function seeksOf(app: App): unknown[] {
  return JSON.parse(lineOf(app, "seek")) as unknown[];
}

test("Set A and Set B take the stage's position and the labels follow", async () => {
  const app = await openStage();
  try {
    if (app === null) return;

    // The bar starts with no loop: the highlight covers the whole track.
    expect(app.texts()).toContain("A --");
    expect(app.texts()).toContain("B --");

    await app.press("id:cell-a-set-a");
    expect(app.texts()).toContain("A 0:00.000");
    expect(loopOf(app).loopStartMs).toBe(0);

    await app.press("id:cell-a-set-b");
    expect(app.texts()).toContain("B 0:05.000");
    expect(loopOf(app).loopEndMs).toBe(5000);
    expect(loopOf(app).isEndALoop).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("the highlight is laid out where the loop's fractions say", async () => {
  const app = await openStage();
  try {
    if (app === null) return;

    await app.press("id:cell-a-set-a");
    await app.press("id:cell-a-set-b");

    const track = app.layout("id:cell-a-track");
    const highlight = app.layout("id:cell-a-highlight");
    expect(track).not.toBeNull();
    expect(highlight).not.toBeNull();
    if (track === null || highlight === null) return;

    // A 0..5 s loop of a 10 s file: half the track, measured in points.
    expect(track.width).toBeGreaterThan(0);
    const share = highlight.width / track.width;
    expect(share).toBeGreaterThan(0.45);
    expect(share).toBeLessThan(0.55);
    // The segment starts at the left: there is no gap before it.
    expect(highlight.x - track.x).toBeLessThan(1);
  } finally {
    app?.dispose();
  }
});

test("Clear loop drops both sides and the highlight covers the track", async () => {
  const app = await openStage();
  try {
    if (app === null) return;

    await app.press("id:cell-a-set-a");
    await app.press("id:cell-a-set-b");
    expect(loopOf(app).loopStartMs).toBe(0);

    await app.press("id:cell-a-clear");
    expect(app.texts()).toContain("A --");
    expect(app.texts()).toContain("B --");
    expect(loopOf(app).loopStartMs).toBeNull();
    expect(loopOf(app).loopEndMs).toBeNull();

    const track = app.layout("id:cell-a-track");
    const highlight = app.layout("id:cell-a-highlight");
    if (track !== null && highlight !== null) {
      expect(highlight.width).toBeGreaterThan(track.width * 0.95);
    }
  } finally {
    app?.dispose();
  }
});

test("dragging the slider moves the display and seeks once on release", async () => {
  const app = await openStage();
  try {
    if (app === null) return;

    // The stage's thumb starts in the middle (5 s of a 10 s file).
    expect(lineOf(app, "pos")).toBe("5000");

    // The slider is dragged by its accessibility label: `nsh/base`'s slider puts
    // `testID` on the view around its track, and the gesture belongs to the
    // control that carries the label (which is also what a screen reader uses).
    expect(app.shows("id:cell-a-slider")).toBe(true);
    await app.drag("label:Seek", { x: 60, y: 0 });

    const position = Number(lineOf(app, "pos"));
    expect(position).toBeGreaterThan(5_000);
    expect(position).toBeLessThan(8_000);

    const seeks = seeksOf(app) as { targetMs: number; aim: string }[];
    expect(seeks.length).toBe(1);
    expect(seeks[0]?.targetMs).toBe(position);
    expect(seeks[0]?.aim).toBe("HAND");
  } finally {
    app?.dispose();
  }
});

test("an engine report with nothing dragged moves the thumb", async () => {
  const app = await openStage();
  try {
    if (app === null) return;

    expect(lineOf(app, "pos")).toBe("5000");
    await app.press("id:tick");
    expect(lineOf(app, "pos")).toBe("5200");
    await app.press("id:tick");
    expect(lineOf(app, "pos")).toBe("5400");

    // The engine's burst lands where the controller puts it, with no drag active.
    await app.press("id:burst");
    expect(Number(lineOf(app, "pos"))).toBeGreaterThan(5400);
  } finally {
    app?.dispose();
  }
});

test("the bar's own state line shows the precision and the order", async () => {
  const app = await openStage();
  try {
    if (app === null) return;

    expect(app.texts()).toContain("ready · exact · in order");
    expect(loopOf(app).precision).toBe("exact");
  } finally {
    app?.dispose();
  }
});
