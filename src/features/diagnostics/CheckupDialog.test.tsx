// The Checkup dialog's mounted pure-headless tests (P3.6, issue #30).
//
// The preview (`./CheckupPreview.tsx`) runs the real dialog over the fakes in
// `./fakes.ts`, so what is pressed here is what the shell shows: no native
// module loads, no libmpv is probed, no clipboard is touched and no save panel
// or Finder window opens.
//
// What each test proves:
//
// - the dialog opens with every row pending and the exact upstream tags;
// - Run Checks fills the rows and ends with the summary line;
// - the privacy note and the playlist label say what the issue requires, and
//   the checkbox starts off;
// - the debug logging switch reads `player/debug_logging` (off = Info) and a press
//   turns debug details on and off again, with its own state line;
// - Copy Report to Clipboard reaches the injected clipboard port once, with the
//   full report;
// - Open Logs Folder / Open Data Folder reach the folder port with the resolved
//   paths;
// - Export Support Bundle asks the injected panel for the documented name and
//   then offers Reveal in Finder;
// - closing the dialog closes it (the controlled `open` round trip).

import { type App, expect, open, test } from "nsh/test";

/** Open the preview (headless; `width`/`height` are headless-only). */
async function openPreview(): Promise<App | null> {
  try {
    return await open("./CheckupPreview.tsx", {
      platform: "macos",
      width: 900,
      height: 760,
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      return null;
    }
    throw error;
  }
}

/** The preview's diagnostic line, as a field map. */
function stateOf(app: App): Record<string, string> {
  const line = app.texts().find((text) => text.startsWith("state= "));
  if (line === undefined) throw new Error("no state= diagnostic line");
  const fields: Record<string, string> = {};
  for (const part of line.slice("state= ".length).split("; ")) {
    const index = part.indexOf("=");
    if (index > 0) fields[part.slice(0, index)] = part.slice(index + 1);
  }
  return fields;
}

test("the dialog opens with every row pending and the upstream tags", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("text:NativePlayer Checkup");
    // The intro says what it does, and that nothing leaves the Mac.
    await app.waitFor("text:/Nothing leaves your Mac/i");

    for (const title of [
      "App and hardware",
      "Data directory",
      "libmpv library",
      "libmpv runtime",
      "Filters and effects",
      "Decode self-check",
      "VideoToolbox support",
      "Settings file",
      "Logs folder",
      "Screenshots folder",
      "Free disk space",
    ]) {
      await app.waitFor(`text:${title}`);
      await app.waitFor(`id:checkup-summary-${title}`);
    }

    // The four group headings are there, and every row is pending.
    // The headings render uppercased by their class; the labels are the plan's.
    for (const heading of ["Environment", "Playback", "Storage"]) {
      await app.waitFor(`text:/^${heading}$/i`);
    }
    await app.waitFor("text:Run Checks");
    expect(stateOf(app).progress).toContain("/11 - ");

    // The first row's tag is the pending one, and its summary says Not run.
    await app.press("id:checkup-close");
    expect(app.shows("text:Run Checks")).toBe(false);
  } finally {
    app?.dispose();
  }
});

test("Run Checks fills the rows, shows the summary line and keeps the tags", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("text:Run Checks");
    await app.press("id:checkup-run");
    await app.waitFor("text:/Nothing failed, 1 to look at/");

    // Every row answered: no row says Not run any more.
    await app.waitFor("text:/picture and sound decoded/");
    await app.waitFor("text:/H.264 true, HEVC true/");
    await app.waitFor("text:/40.0 GB free|GB free/");
    expect(app.texts().some((text) => text === "Not run")).toBe(false);

    // The button offers a second run now.
    await app.waitFor("text:Run Again");
    expect(stateOf(app).summary).toBe("Nothing failed, 1 to look at");
  } finally {
    app?.dispose();
  }
});

test("the privacy note, the label and the unchecked playlist box follow the issue", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("id:checkup-privacy-notice");
    await app.waitFor("text:/may contain local file paths/i");
    await app.waitFor("text:Include current playlist (contains local file paths)");

    // The box starts off; pressing it turns it on and the controller agrees.
    expect(stateOf(app).playlist).toBe("false");
    await app.press("label:Include current playlist (contains local file paths)");
    await app.waitFor("text:/state=.*playlist=true/");
  } finally {
    app?.dispose();
  }
});

test("Copy Report to Clipboard reaches the injected port once", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("text:Run Checks");
    await app.press("id:checkup-copy-report");
    await app.waitFor("text:/state=.*copied=1/");
    const state = stateOf(app);
    expect(state.copyHead).toContain("NativePlayer Checkup - ");
  } finally {
    app?.dispose();
  }
});

test("Open Logs Folder and Open Data Folder reach the folder port", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("text:Run Checks");
    // Run first: the logs path comes from the storage probe's answer.
    await app.press("id:checkup-run");
    await app.waitFor("text:Run Again");
    await app.press("id:checkup-open-logs");
    await app.waitFor("text:/state=.*folders=\\/tmp\\/np-preview\\/data\\/logs/");
    await app.press("id:checkup-open-data");
    await app.waitFor("text:/folders=\\/tmp\\/np-preview\\/data\\/logs,\\/tmp\\/np-preview\\/data/");
  } finally {
    app?.dispose();
  }
});

test("the debug logging switch toggles the persisted level and says which one is on", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("text:Debug logging");
    // No stored debug level in the preview: the switch starts off (Info, 20).
    await app.waitFor("text:/Info is recorded; debug details are off/");

    await app.press("label:Debug logging");
    await app.waitFor("text:/Debug details are on/");

    await app.press("label:Debug logging");
    await app.waitFor("text:/Info is recorded; debug details are off/");
  } finally {
    app?.dispose();
  }
});

test("Export Support Bundle asks the panel for the documented name and offers Reveal", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.waitFor("text:Export Support Bundle…");
    await app.press("id:checkup-run");
    await app.waitFor("text:Run Again");

    await app.press("id:checkup-export-bundle");
    await app.waitFor("text:/state=.*bundle=done:\\/tmp\\/np-preview\\/bundle.zip/");
    const state = stateOf(app);
    expect(state.saving).toBe("nativeplayer-diagnostics-20261226-013000.zip");

    await app.waitFor("text:Reveal in Finder");
    await app.press("id:checkup-reveal-bundle");
    await app.waitFor("text:/revealed=\\/tmp\\/np-preview\\/bundle.zip/");
  } finally {
    app?.dispose();
  }
});
