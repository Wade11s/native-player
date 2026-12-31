// The per-cell playlist view on the headless host (P3.5, issue #29).
//
// The real dialog over the real view controller, no window on screen and no
// `--target`: a pure headless run that proves the acceptance criterion that
// matters most — 5,000 items stay smooth because NSH's `List` is virtualized —
// plus Play Selected and Remove from List doing exactly what their labels say.
//
// Probes that set the harness up are pressed before the dialog opens (a modal
// dialog covers the window behind it); everything else is a press on the
// dialog's own controls, as a user would.
import { type App, expect, open, test } from "nsh/test";

async function openPreview(): Promise<App | null> {
  try {
    return await open("./previews/CellPlaylistPreview.tsx", {
      platform: "macos",
      width: 1_000,
      height: 860,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") return null;
    throw error;
  }
}

function lineOf(app: App, prefix: string): string {
  const line = app.texts().find((text) => text.startsWith(`${prefix}=`));
  if (line === undefined) throw new Error(`no ${prefix}= diagnostic line`);
  return line.slice(prefix.length + 1);
}

/** The row numbers the accessibility tree actually holds. */
function renderedNumbers(app: App): string[] {
  return app.texts().filter((text) => /^#\d{4,5}$/.test(text));
}

/** Press a row by the name it shows (the row itself takes the press). */
async function selectRow(app: App, name: string): Promise<void> {
  await app.press(`text:${name}`);
}

test("5,000 items stay virtualized: a window of rows, not the whole list", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    // The jump is set up before the dialog opens (a modal dialog covers the
    // window behind it); its stays apply to the list the dialog draws.
    await app.press("id:probe-large");
    await app.waitFor("text:requested=5000");
    await app.press("id:probe-select-last");
    await app.press("id:probe-play");
    await app.waitUntil(() => lineOf(app, "played").includes("clip 5000.mp4"), { timeout: 5_000 });

    await app.press("id:probe-open");
    await app.waitFor("id:playlist-list");

    const numbers = renderedNumbers(app);

    expect(numbers.length).toBeGreaterThan(0);
    expect(numbers.length).toBeLessThan(500);
    expect(numbers).toContain("#0001");
    // The last item exists on the list but is nowhere in the rendered tree.
    expect(numbers).not.toContain("#5000");
    expect(lineOf(app, "count")).toBe("5000");

    // Play Selected on the last item loads it: the playback port gets the
    // original index (4999) and the exact URI.
    const played = JSON.parse(lineOf(app, "played")) as string[];
    expect(played).toEqual(["cell-1@4999@/tmp/np-i29-playlist/clip 5000.mp4"]);
    expect(lineOf(app, "playing")).toBe("/tmp/np-i29-playlist/clip 5000.mp4#4999");
  } finally {
    app?.dispose();
  }
});

test("Play Selected loads the original item through the list", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:count=3");

    await selectRow(app, "clip 3.mp4");
    await app.press("id:playlist-play-selected");

    const played = JSON.parse(lineOf(app, "played")) as string[];
    expect(played).toEqual(["cell-1@2@/tmp/np-i29-playlist/clip 3.mp4"]);
    expect(lineOf(app, "playing")).toBe("/tmp/np-i29-playlist/clip 3.mp4#2");
    await app.waitFor("text:Playing");
    expect(app.shows("text:Playing")).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("Remove from List takes the item off the list, and its caption says it is not a file delete", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:count=3");

    expect(app.texts()).toContain(
      "Removes from playlist list only — does not delete the file on disk.",
    );
    expect(app.shows("id:playlist-remove-caption")).toBe(true);

    await selectRow(app, "clip 2.mp4");
    await app.press("id:playlist-remove");

    await app.waitFor("text:count=2");
    expect(lineOf(app, "notices")).toContain("removed:1");
    expect(lineOf(app, "first")).toBe("/tmp/np-i29-playlist/clip 1.mp4");
    expect(lineOf(app, "last")).toBe("/tmp/np-i29-playlist/clip 3.mp4");
  } finally {
    app?.dispose();
  }
});

test("Reveal in Finder goes through the injected callback", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:count=3");
    await selectRow(app, "clip 1.mp4");
    await app.press("id:playlist-reveal");

    expect(JSON.parse(lineOf(app, "revealed"))).toEqual(["/tmp/np-i29-playlist/clip 1.mp4"]);
  } finally {
    app?.dispose();
  }
});

test("the order controls put the list in the chosen order", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-open");
    await app.waitFor("text:count=3");

    await app.press("id:playlist-order");
    await app.waitFor("text:Sort by Name");
    await app.press("text:Sort by Name");

    await app.waitUntil(() => lineOf(app, "order-calls").includes("name"), { timeout: 5_000 });
    expect(lineOf(app, "order")).toBe("name");

    // The harness's name order is the reverse of the loaded order.
    await app.waitUntil(() => lineOf(app, "first").includes("clip 3.mp4"), { timeout: 5_000 });

    await app.press("id:playlist-restore-original");
    expect(lineOf(app, "first")).toBe("/tmp/np-i29-playlist/clip 1.mp4");
  } finally {
    app?.dispose();
  }
});
