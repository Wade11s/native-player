// The intake store and panel, with `player-core` stand-ins (headless only).
//
// `open`'s `modules` replaces the Rust exports, so these tests prove the
// TSX side alone: the panel asks for a pick, the store posts the plan, and
// the notice and counts the panel shows are the plan's. Under
// `nsh test --target …` the `modules` option is rejected with
// `ERR_NSH_TEST_UNSUPPORTED`, so this file skips itself there — the real
// `Library` is exercised by `Intake.native.test.tsx` on the native host.
// The skip pattern is the one `App.stubs.test.tsx` verified.
import { type App, expect, open, test } from "nsh/test";

const STREAMING_MESSAGE =
  "Streaming URLs are not supported in this version — local video files only.";

const PLAN = {
  placements: [
    {
      cellId: null,
      replacesTarget: false,
      uri: "/media/clip.mp4",
      title: "clip",
      kind: "video",
      isList: false,
      listIndex: 0,
      groupIndex: 0,
    },
  ],
  intent: "apply",
  options: ["cell_each"],
  skipped: [],
  notices: [
    {
      severity: "warning",
      code: "streaming-unsupported",
      message: STREAMING_MESSAGE,
      rejected: ["https://example.com/live.m3u8"],
    },
  ],
  isEmpty: false,
};

const SCAN = {
  root: "/media/fixtures",
  isRecursive: false,
  files: [
    { path: "/media/fixtures/clip2.mp4", name: "clip2.mp4", title: "clip2", kind: "video" },
    { path: "/media/fixtures/clip10.mp4", name: "clip10.mp4", title: "clip10", kind: "video" },
    { path: "/media/fixtures/clip 1.mp4", name: "clip 1.mp4", title: "clip 1", kind: "video" },
  ],
  count: 3,
  isTruncated: false,
  notice: null,
};

async function openPreview(): Promise<App | null> {
  try {
    return await open("./IntakePreview.tsx", {
      platform: "macos",
      width: 900,
      height: 700,
      modules: {
        "player-core": {
          "Panel.pickVideos": async () => [
            "/media/clip.mp4",
            "https://example.com/live.m3u8",
          ],
          "Panel.pickFolder": async () => [],
          "Library.intakePaths": async () => JSON.stringify(PLAN),
          "Library.scanFolder": async () => JSON.stringify(SCAN),
          "Library.classifyPaths": () => JSON.stringify({ local: [], rejected: [] }),
          "Library.applyEffects": () => '{"applied":0,"notices":[],"schedules":[]}',
          "Library.mediaKind": "video",
        },
      },
    });
  } catch (error) {
    if ((error as { code?: string }).code === "ERR_NSH_TEST_UNSUPPORTED") {
      // On a native target; the real module is proven by the native test.
      return null;
    }
    throw error;
  }
}

test("the panel starts idle and returns to it when cleared", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("label:Clear intake");
  await app.waitFor("text:Nothing to add yet");

  expect(app.shows("id:intake-panel")).toBe(true);
  expect(app.shows("text:Media intake")).toBe(true);
});

test("adding files shows the cells ready and the refused link", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("label:Clear intake");
  await app.press("label:Add files");

  await app.waitFor("text:1 cell ready");
  await app.waitFor(`text:Warning: ${STREAMING_MESSAGE}`);
  // The refused link is named, and the local file beside it still counted.
  await app.waitFor("text:Not added: https://example.com/live.m3u8");
  expect(app.texts()).toContain("1 cell ready");
});

test("dismissing the notice clears it and the plan stays", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("label:Clear intake");
  await app.press("label:Add files");
  await app.waitFor(`text:Warning: ${STREAMING_MESSAGE}`);

  await app.press("label:Dismiss notices");
  // The count is the plan's, not the notice's: it stays while the notice
  // goes (pressing Dismiss cannot undo the plan).
  await app.waitFor("text:1 cell ready");
  await app.waitUntil(
    () => !app.shows(`text:Warning: ${STREAMING_MESSAGE}`),
    { timeout: 5_000 },
  );

  expect(app.shows("id:intake-notice")).toBe(false);
  expect(app.texts()).toContain("1 cell ready");
});

test("a folder scan shows how many files it found", async () => {
  const app = await openPreview();
  if (app === null) return;

  await app.press("label:Clear intake");
  await app.press("label:Scan fixture folder");

  await app.waitFor("text:3 files");
  expect(app.shows("id:intake-status")).toBe(true);
});
