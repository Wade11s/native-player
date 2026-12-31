// Local `.m3u` import/export on the headless host (P3.5, issue #29).
//
// The **real Rust** `MediaLists.parse_m3u_local` / `.export_m3u` behind a memory
// panel and file port: no native panel, no real file. What is proved here is the
// acceptance criteria as a user meets them — the notice for skipped links, kept
// missing files, the HLS refusal, the drop filter, the `.m3u` default name and
// the two labels that keep `.m3u` and `.gpls` apart.
import { type App, expect, open, test } from "nsh/test";

async function openPreview(): Promise<App | null> {
  try {
    return await open("./previews/TransferPreview.tsx", {
      platform: "macos",
      width: 960,
      height: 700,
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

interface State {
  name: string | null;
  items: number;
  notice: string;
  networkSkipped: number;
  missing: number;
  error: string | null;
}

function stateOf(app: App): State {
  return JSON.parse(lineOf(app, "state")) as State;
}

test("three local files and two links import the three and report the notice", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-import-mixed");
    await app.waitUntil(() => stateOf(app).items === 3, { timeout: 10_000 });

    const state = stateOf(app);

    expect(state.name).toBe("Mixed");
    expect(state.networkSkipped).toBe(2);
    expect(state.notice).toBe("2 network URLs skipped");
    expect(state.error).toBeNull();
    expect(JSON.parse(lineOf(app, "item-uris"))).toEqual([
      "/tmp/np-i29-transfer/one.mp4",
      "/tmp/np-i29-transfer/two.mp4",
      "/tmp/np-i29-transfer/three.mp4",
    ]);
    expect(lineOf(app, "notices")).toContain("2 network URLs skipped");

    // The dialog says it, too.
    await app.press("id:probe-open");
    await app.waitFor("id:transfer-notice");
    expect(app.texts()).toContain("2 network URLs skipped");
  } finally {
    app?.dispose();
  }
});

test("a missing local file is kept and counted", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-import-missing");
    await app.waitUntil(() => stateOf(app).items === 2, { timeout: 10_000 });

    const state = stateOf(app);

    expect(state.items).toBe(2);
    // Neither path exists on this machine: both are kept and flagged, never
    // stripped (the point is that a missing file does not shorten the list).
    expect(state.missing).toBe(2);
    expect(JSON.parse(lineOf(app, "item-uris"))).toContain("/tmp/np-i29-transfer/gone.mp4");
  } finally {
    app?.dispose();
  }
});

test("an HLS playlist is refused with a clear notice, not imported", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-import-hls");
    await app.waitUntil(() => stateOf(app).error !== null, { timeout: 10_000 });

    expect(stateOf(app).error).toBe("This is an HLS stream playlist, not a list of videos.");
    expect(stateOf(app).items).toBe(0);
  } finally {
    app?.dispose();
  }
});

test("a drop imports the .m3u paths and leaves the rest to the intake", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-drop");
    await app.waitUntil(() => stateOf(app).items === 3, { timeout: 10_000 });

    expect(JSON.parse(lineOf(app, "dropped-others"))).toEqual([
      "/tmp/np-i29-transfer/clip.mp4",
      "/tmp/np-i29-transfer/notes.txt",
    ]);
    expect(stateOf(app).name).toBe("Mixed");
  } finally {
    app?.dispose();
  }
});

test("the dialog distinguishes .m3u from .gpls and exports through the save panel", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("id:probe-import-mixed");
    await app.waitUntil(() => stateOf(app).items === 3, { timeout: 10_000 });

    await app.press("id:probe-open");
    await app.waitFor("text:Local Playlist Files");

    expect(app.texts()).toContain(
      "Export .m3u (paths & order only — loops, volume, layout and bookmarks are not saved)",
    );
    expect(app.texts()).toContain(
      "Save .gpls (full fidelity: layout, loops, volume, aspect and bookmarks)",
    );

    await app.press("id:transfer-export-cell");
    await app.waitUntil(() => lineOf(app, "panel-calls").includes("save:"), { timeout: 10_000 });

    // The save panel was asked for a `.m3u` name.
    expect(lineOf(app, "panel-calls")).toBe('["save:Mixed.m3u"]');
    expect(lineOf(app, "saved")).toContain("/tmp/np-i29-transfer/exported.m3u:");

    // The written text is the Rust writer's: a header, then relative paths.
    expect(lineOf(app, "saved")).toContain("#EXTM3U");
    expect(lineOf(app, "saved")).toContain("one.mp4");
  } finally {
    app?.dispose();
  }
});
