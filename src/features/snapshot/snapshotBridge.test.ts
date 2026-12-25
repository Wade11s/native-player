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

  expect(naming.screenshotsDir("", "/mock/appdata")).toBe("/mock/appdata/screenshots");
  expect(naming.screenshotsDir("   ", "/mock/appdata")).toBe("/mock/appdata/screenshots");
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

test("the bridge maps a malformed Rust answer to a failure, never a throw", () => {
  const broken: SnapshotModule = {
    renderFilename: () => "{",
    screenshotsDir: () => '{"ok":false,"error":"the data folder is empty"}',
    unknownSpecifiers: () => [],
    hasCounter: () => false,
    positionTxt: () => "",
    defaults: () => "{",
    constants: () => "{",
    writeClipboardFile: () => '{"ok":false,"error":"no such file"}',
    revealInFinder: () => '{"ok":false,"error":"open exited with 1"}',
    openFolder: () => '{"ok":false,"error":"open exited with 1"}',
  };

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

  const written = ports.clipboard.writePngFile("/tmp/x.png");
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

test("nowFields is the request's clock shape", () => {
  const fields = nowFields(new Date(2026, 8, 24, 13, 5, 9));
  expect(fields.year).toBe(2026);
  expect(fields.month).toBe(9);
  expect(fields.second).toBe(9);
});
