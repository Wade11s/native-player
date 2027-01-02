// The `Snapshot` bridge (P2.6, issue #21): the pure Rust naming rules TSX
// previews, and the JSON translation of the platform intents.
//
// The first tests call the **real** `player-core` module under plain headless
// `nsh test` (the same cross-mode pattern as `ActionCommands.test.ts`: under
// `--target macos --headless` the member is not callable from the test file,
// so the file skips itself there with the runner's own message). The rest feed
// the port a fake module and check the translation, so a malformed answer is a
// readable failure and never an exception.

import { expect, test } from "nsh/test";
import { Snapshot } from "player-core";

import {
  nowFields,
  parseSnapshotEnvelope,
  rustSnapshotPorts,
  type SnapshotModule,
  type SnapshotNow,
} from "./snapshotBridge";
import { SNAPSHOT_DEFAULTS } from "./types";

const TARGET_ONLY_ERROR = "is not available in the test file under --target";

/** Whether this is a pure headless run where the module is callable. */
function moduleReachable(): boolean {
  try {
    Snapshot.hasCounter("%n");
    return true;
  } catch (error) {
    expect(String(error)).toContain(TARGET_ONLY_ERROR);
    return false;
  }
}

const NOW: SnapshotNow = {
  year: 2026,
  month: 9,
  day: 24,
  hour: 13,
  minute: 5,
  second: 9,
};

test("the real Rust naming port matches the oracle's reference names", () => {
  if (!moduleReachable()) return;

  const naming = rustSnapshotPorts(Snapshot).naming;

  const stem = naming.renderFilename({
    template: "%F_%P",
    title: "clip.mkv",
    positionMs: 3_723_456,
    number: 1,
    now: NOW,
  });
  expect(stem.ok).toBe(true);
  expect(stem.stem).toBe("clip_01-02-03.456");

  const counted = naming.renderFilename({
    template: "shot%n",
    title: "clip.mkv",
    positionMs: 0,
    number: 42,
    now: NOW,
  });
  expect(counted.stem).toBe("shot0042");

  // The URL title is sanitized after substitution, exactly as upstream does.
  const url = naming.renderFilename({
    template: "%f",
    title: "https://example.com/live?id=1",
    positionMs: 0,
    number: 1,
    now: NOW,
  });
  expect(url.stem).toBe("https___example.com_live_id=1");
});

test("the real Rust folder and specifier rules answer upstream's values", () => {
  if (!moduleReachable()) return;

  const naming = rustSnapshotPorts(Snapshot).naming;

  expect(naming.screenshotsDir("", "/mock/appdata").replace(/\\/g, "/")).toBe("/mock/appdata/screenshots");
  expect(naming.screenshotsDir("   ", "/mock/appdata").replace(/\\/g, "/")).toBe("/mock/appdata/screenshots");
  expect(naming.screenshotsDir("/custom/shots dir", "/mock/appdata")).toBe(
    "/custom/shots dir",
  );
  expect(naming.screenshotsDir("/tmp/nonascii_截图", "/mock/appdata")).toBe(
    "/tmp/nonascii_截图",
  );

  expect(naming.unknownSpecifiers("a%xb%tQc")).toEqual(["%x", "%tQ"]);
  expect(naming.hasCounter("shot%n")).toBe(true);
  expect(naming.hasCounter("shot")).toBe(false);
  expect(naming.positionTxt(3_723_456, true)).toBe("01-02-03.456");
  expect(naming.positionTxt(3_723_456, false)).toBe("01-02-03");
  expect(naming.positionTxt(-5, true)).toBe("00-00-00.000");
});

test("the real Rust defaults and constants are upstream's numbers", () => {
  if (!moduleReachable()) return;

  const naming = rustSnapshotPorts(Snapshot).naming;

  expect(naming.defaults()).toEqual({
    dir: "",
    filenameTemplate: "%F_%P",
    format: "png",
    jpgQuality: 90,
  });

  const constants = naming.constants();
  expect(constants.screenshotsDirName).toBe("screenshots");
  expect(constants.defaultStem).toBe("screenshot");
  expect(constants.maxExtensionLength).toBe(5);
  expect(constants.maxStemLength).toBe(150);
  expect(constants.maxTitleLength).toBe(100);
  expect(constants.maxNameTries).toBe(100_000);
  expect(constants.formats).toEqual(["png", "jpg"]);
  expect(constants.formatExtensions).toEqual({ png: "png", jpg: "jpg" });
  expect(constants.pixelFormats).toEqual(["bgr0", "bgra", "rgb0", "rgba"]);
  expect(constants.captureMode).toBe("video");
  expect(constants.captureBudgetMs).toBeGreaterThanOrEqual(1000);
});

/** A fake `Snapshot` module: every member answers a fixed envelope. */
function stubModule(overrides: Partial<SnapshotModule> = {}): SnapshotModule {
  return {
    renderFilename: () => '{"ok":true,"value":"clip"}',
    // The same rule Rust applies: empty or blank means the data folder's
    // `screenshots` subfolder.
    screenshotsDir: (settingValue: string, defaultBase: string) => {
      const trimmed = settingValue.trim();
      const resolved =
        trimmed.length === 0 ? `${defaultBase}/screenshots` : trimmed;
      return JSON.stringify({ ok: true, value: resolved });
    },
    unknownSpecifiers: () => [],
    hasCounter: () => false,
    positionTxt: () => "",
    defaults: () => "{}",
    constants: () => "{}",
    captureToFile: async () => '{"ok":false,"error":"unused"}',
    writeClipboardFile: async () => '{"ok":true}',
    revealInFinder: () => '{"ok":true}',
    openFolder: () => '{"ok":true}',
    ...overrides,
  };
}

test("the bridge maps a malformed Rust answer to a failure, never a throw", async () => {
  const broken: SnapshotModule = stubModule({
    renderFilename: () => "{",
    screenshotsDir: () => '{"ok":false,"error":"the data folder is empty"}',
    defaults: () => "{",
    constants: () => "{",
    writeClipboardFile: async () => '{"ok":false,"error":"no such file"}',
    revealInFinder: () => '{"ok":false,"error":"open exited with 1"}',
    openFolder: () => '{"ok":false,"error":"open exited with 1"}',
  });

  const ports = rustSnapshotPorts(broken);

  const stem = ports.naming.renderFilename({
    template: "%f",
    title: "clip.mkv",
    positionMs: 0,
    now: NOW,
  });
  expect(stem.ok).toBe(false);
  expect(stem.error).toBeDefined();

  // A refused folder answers "" rather than throwing: the caller shows the
  // failure through the toast, not through an exception.
  expect(ports.naming.screenshotsDir("", "/x")).toBe("");
  expect(ports.naming.defaults()).toEqual({
    dir: "",
    filenameTemplate: "%F_%P",
    format: "png",
    jpgQuality: 90,
  });

  const written = await ports.clipboard.writePngFile("/tmp/x.png");
  expect(written.ok).toBe(false);
  expect(written.error).toContain("no such file");

  let threw = false;
  try {
    ports.finder.revealInFinder("/tmp/x.png");
  } catch (error) {
    threw = true;
    expect(String(error)).toContain("open exited");
  }
  expect(threw).toBe(true);
});

test("the real capture port asks Rust for the session's frame", async () => {
  const requests: { session: string; body: Record<string, unknown> }[] = [];
  const module = stubModule({
    captureToFile: async (session, json) => {
      requests.push({ session, body: JSON.parse(json) });
      return JSON.stringify({
        ok: true,
        value: {
          path: "/tmp/我的 shots/clip_00-00-01.000.png",
          width: 160,
          height: 120,
          format: "png",
        },
      });
    },
  });

  const ports = rustSnapshotPorts(module, {
    sessionId: (cellId) => (cellId === "cell-a" ? "session-7" : null),
    dataDir: () => "/mock/appdata",
    now: () => new Date(2026, 8, 24, 13, 5, 9),
  });

  const result = await ports.capture.captureToFile("cell-a", { ...SNAPSHOT_DEFAULTS });
  expect(result.ok).toBe(true);
  expect(result.path).toBe("/tmp/我的 shots/clip_00-00-01.000.png");
  expect(result.width).toBe(160);
  expect(result.height).toBe(120);

  expect(requests.length).toBe(1);
  expect(requests[0].session).toBe("session-7");
  expect(requests[0].body.template).toBe("%F_%P");
  // An empty `screenshots/dir` goes to the data folder's `screenshots`, as
  // upstream's default does.
  expect(String(requests[0].body.directory).replace(/\\/g, "/")).toBe("/mock/appdata/screenshots");
  expect(requests[0].body.format).toBe("png");
  expect(requests[0].body.jpg_quality).toBe(90);
  expect(requests[0].body.now).toEqual({
    year: 2026,
    month: 9,
    day: 24,
    hour: 13,
    minute: 5,
    second: 9,
  });

  // A cell with no session never reaches Rust: the port answers the readable
  // failure the controller shows.
  const missing = await ports.capture.captureToFile("cell-z", { ...SNAPSHOT_DEFAULTS });
  expect(missing.ok).toBe(false);
  expect(missing.error).toContain("no playing session");
  expect(requests.length).toBe(1);
});

test("a refused capture, or a rejected one, is a failure result", async () => {
  const refused = rustSnapshotPorts(
    stubModule({
      captureToFile: async () => '{"ok":false,"error":"there is no video frame"}',
    }),
    { dataDir: () => "/mock/appdata" },
  );
  const answer = await refused.capture.captureToFile("cell-a", { ...SNAPSHOT_DEFAULTS });
  expect(answer.ok).toBe(false);
  expect(answer.error).toContain("no video frame");

  const rejected = rustSnapshotPorts(
    stubModule({
      captureToFile: () => Promise.reject(new Error("the blocking pool is gone")),
    }),
    { dataDir: () => "/mock/appdata" },
  );
  const failed = await rejected.capture.captureToFile("cell-a", { ...SNAPSHOT_DEFAULTS });
  expect(failed.ok).toBe(false);
  expect(failed.error).toContain("blocking pool is gone");

  // Without a data folder an empty setting cannot resolve, so the port refuses
  // instead of writing somewhere unknown.
  const noDataDir = rustSnapshotPorts(stubModule());
  const empty = await noDataDir.capture.captureToFile("cell-a", { ...SNAPSHOT_DEFAULTS });
  expect(empty.ok).toBe(false);
  expect(empty.error).toContain("could not be resolved");
});

test("nowFields is the request's clock shape", () => {
  const fields = nowFields(new Date(2026, 8, 24, 13, 5, 9));
  expect(fields.year).toBe(2026);
  expect(fields.month).toBe(9);
  expect(fields.second).toBe(9);
});
