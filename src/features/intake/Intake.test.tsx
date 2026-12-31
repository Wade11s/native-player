// The intake store and panel, with `player-core` stand-ins (headless only).
//
// `open`'s `modules` replaces the Rust exports, so these tests prove the
// TSX side alone: the panel asks for a pick, the store posts the plan, and
// the notice and counts the panel shows are the plan's. Under
// `nsh test --target …` the `modules` option is rejected with
// `ERR_NSH_TEST_UNSUPPORTED`, so this file skips itself there — the real
// `Library` is exercised by `Intake.native.test.tsx` on the native host.
// The skip pattern is the one `App.stubs.test.tsx` verified.
import { type App, expect, open, type OpenOptions, test } from "nsh/test";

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

type ModuleStandIns = NonNullable<OpenOptions["modules"]>;

/** One shared call the stand-in holds open, for the stale-response tests. */
interface PendingCall {
  kind: "scan" | "intake";
  isRecursive: boolean;
  resolve: (answer: string) => void;
  reject: (error: Error) => void;
}

let pendingCalls: PendingCall[] = [];

/** A scan of `count` files (the panel counts them). */
function scanJson(count: number): string {
  return JSON.stringify({ ...SCAN, files: SCAN.files.slice(0, count), count });
}

/**
 * The `player-core` stand-ins. With `isDeferred`, the scan and intake calls
 * do not answer until the test resolves them (`pendingCalls`), so two calls
 * can be settled in any order — which is what an older, slower request
 * answering after a newer one looks like.
 */
function standIns(isDeferred: boolean): ModuleStandIns {
  pendingCalls = [];

  const hold = (kind: PendingCall["kind"], isRecursive: boolean): Promise<string> =>
    new Promise<string>((resolve, reject) => {
      pendingCalls.push({ kind, isRecursive, resolve, reject });
    });

  return {
    "player-core": {
      "Panel.pickVideos": async () => [
        "/media/clip.mp4",
        "https://example.com/live.m3u8",
      ],
      "Panel.pickFolder": async () => [],
      "Library.intakePaths": (_paths: string[], _optionsJson: string | null) =>
        isDeferred ? hold("intake", false) : Promise.resolve(JSON.stringify(PLAN)),
      "Library.scanFolder": (
        _root: string,
        isRecursive: boolean,
        _skipHidden: boolean | null,
        _maxEntries: number | null,
      ) =>
        isDeferred
          ? hold("scan", isRecursive)
          : Promise.resolve(JSON.stringify(SCAN)),
      "Library.classifyPaths": () => JSON.stringify({ local: [], rejected: [] }),
      "Library.applyEffects": () => '{"applied":0,"notices":[],"schedules":[]}',
      // The real export is a synchronous function, so the stand-in is too.
      "Library.mediaKind": () => "video",
    },
  };
}

async function openPreview(isDeferred = false): Promise<App | null> {
  try {
    return await open("./IntakePreview.tsx", {
      platform: "macos",
      width: 900,
      height: 700,
      modules: standIns(isDeferred),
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
  try {
    if (app === null) return;

    await app.press("label:Clear intake");
    await app.waitFor("text:Nothing to add yet");

    expect(app.shows("id:intake-panel")).toBe(true);
    expect(app.shows("text:Media intake")).toBe(true);
  } finally {
    app?.dispose();
  }
});

test("adding files shows the cells ready and the refused link", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("label:Clear intake");
    await app.press("label:Add files");

    await app.waitFor("text:1 cell ready");
    await app.waitFor(`text:Warning: ${STREAMING_MESSAGE}`);
    // The refused link is named, and the local file beside it still counted.
    await app.waitFor("text:Not added: https://example.com/live.m3u8");
    expect(app.texts()).toContain("1 cell ready");
  } finally {
    app?.dispose();
  }
});

test("dismissing the notice clears it and the plan stays", async () => {
  const app = await openPreview();
  try {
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
  } finally {
    app?.dispose();
  }
});

test("a folder scan shows how many files it found", async () => {
  const app = await openPreview();
  try {
    if (app === null) return;

    await app.press("label:Clear intake");
    await app.press("label:Scan fixture folder");

    await app.waitFor("text:3 files");
    expect(app.shows("id:intake-status")).toBe(true);
  } finally {
    app?.dispose();
  }
});

// These deferred-race tests drive overlapping native-bridge calls and assert
// exact state-store semantics. `app.press` and `app.waitUntil` resolve on the
// app's step/quiescence cadence, so stacking `await app.press` calls while
// earlier press promises are still open serialises on the host's ~2 s poll
// and stalls past 60 s when many headless engines finish together (observed
// on CI run 51929414588 and reproduced locally under parallel test processes).
// Instead, start the presses without awaiting them, settle the stand-ins
// from here, and poll the synchronous `app.texts()`/`app.shows()` reads on a
// local timer whose deadline never depends on the busy host's poll. Every
// state assertion is unchanged.
async function untilLocal(
  app: App,
  cond: () => boolean,
  ms: number,
  label: string,
): Promise<void> {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) {
      throw new Error(
        `timed out after ${ms}ms waiting for ${label} (on screen: ${JSON.stringify(app.texts())})`,
      );
    }
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

const localPause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const settlePresses = (presses: readonly Promise<unknown>[]) =>
  Promise.race([
    Promise.allSettled(presses),
    localPause(2_000),
  ]);

test("a slower scan cannot overwrite a newer one", async () => {
  const app = await openPreview(true);
  try {
    if (app === null) return;

    // A freshly opened store is already idle.
    expect(app.shows("text:Nothing to add yet")).toBe(true);

    const scan1 = app.press("label:Scan fixture folder").catch(() => {});
    await untilLocal(app, () => pendingCalls.length === 1, 15_000, "first scan call");
    const scan2 = app.press("label:Scan fixture folder recursively").catch(() => {});
    await untilLocal(app, () => pendingCalls.length === 2, 15_000, "second scan call");
    expect(pendingCalls.map((call) => call.isRecursive)).toEqual([false, true]);

    // The newer scan answers first: three files.
    pendingCalls[1].resolve(scanJson(3));
    await untilLocal(app, () => app.texts().includes("3 files"), 15_000, "newer scan (3 files)");

    // The older one answers afterwards. Its answer belongs to its own caller;
    // the store must not go back to it, so the panel keeps the newer count.
    pendingCalls[0].resolve(scanJson(1));
    await localPause(100);

    expect(app.texts()).toContain("3 files");
    expect(app.shows("text:1 file")).toBe(false);
    expect(app.shows("text:The intake could not finish")).toBe(false);
    await settlePresses([scan1, scan2]);
  } finally {
    app?.dispose();
  }
}, 60_000);

test("a slower failure cannot overwrite a newer plan or undo a dismissal", async () => {
  const app = await openPreview(true);
  try {
    if (app === null) return;

    // A freshly opened store is already idle.
    expect(app.shows("text:Nothing to add yet")).toBe(true);

    const label = "label:Intake demo with a link";
    const press1 = app.press(label).catch(() => {});
    await untilLocal(app, () => pendingCalls.length === 1, 15_000, "first intake call");
    const press2 = app.press(label).catch(() => {});
    await untilLocal(app, () => pendingCalls.length === 2, 15_000, "second intake call");
    expect(pendingCalls.map((call) => call.kind)).toEqual(["intake", "intake"]);

    pendingCalls[1].resolve(JSON.stringify(PLAN));
    await untilLocal(app, () => app.texts().includes("1 cell ready"), 15_000, "newer plan on screen");

    const dismissPress = app.press("label:Dismiss notices").catch(() => {});
    await untilLocal(
      app,
      () => !app.shows(`text:Warning: ${STREAMING_MESSAGE}`),
      15_000,
      "notice dismissed",
    );

    // The older call fails after the newer one succeeded and the notice was
    // dismissed: no failure state, and the notice stays dismissed.
    pendingCalls[0].reject(new Error("the older intake failed"));
    await localPause(100);

    expect(app.texts()).toContain("1 cell ready");
    expect(app.shows("text:The intake could not finish")).toBe(false);
    expect(app.shows("id:intake-notice")).toBe(false);
    await settlePresses([press1, press2, dismissPress]);
  } finally {
    app?.dispose();
  }
}, 60_000);
