// The Checkup controller (P3.6, issue #30): the progressive run, the stale-run
// guard, the report, the clipboard and the bundle export.
//
// Every port is a fake, so this file never loads a native module, never touches
// the clipboard, never opens a save panel and never launches anything. The
// controller's clock and timer are fakes too: no test sleeps, and each async
// step is released by hand, so "a slow check" is a promise the test controls
// rather than a race.

import { expect, test } from "nsh/test";

import {
  DEBUG_LOGGING_SETTING_KEY,
  createCheckupController,
  elapsedText,
  rowSummaryText,
  statusTag,
} from "./checkupController";
import {
  DEFAULT_RESULTS,
  FAKE_DISPLAYS,
  fakeClipboard,
  fakeDiagnostics,
  fakeFinder,
  fakeFolder,
  fakeLogSettings,
  fakePlanTitles,
  fakeSaveDialog,
  fakeScheduler,
  gate,
  result,
  rowsByTitle,
} from "./fakes";
import type { CheckupController } from "./checkupController";
import type { CheckResult, LogSettingsPort } from "./types";
import type { Gate } from "./fakes";

/** Let the run's promises settle (each `await` in the controller's chain needs
 * one turn; the gated step stops the chain wherever the test wants it). */
async function settle(turns = 40): Promise<void> {
  for (let index = 0; index < turns; index += 1) await Promise.resolve();
}

/** A controller over fakes, with the ports a test asserts on. */
function controller(options?: {
  gates?: Partial<Record<string, Gate>>;
  results?: Partial<Record<string, CheckResult>>;
  failures?: Partial<Record<string, string>>;
  exportFailure?: string;
  savePath?: string | null;
  playlistPath?: () => string | null;
  playlistName?: () => string | null;
  logSettings?: LogSettingsPort;
}) {
  const { module, records } = fakeDiagnostics({
    results: options?.results,
    gates: options?.gates,
    failures: options?.failures,
    exportFailure: options?.exportFailure,
  });
  const clipboard = fakeClipboard();
  const saveDialog = fakeSaveDialog(options?.savePath === undefined ? "/tmp/out.zip" : options.savePath);
  const finder = fakeFinder();
  const folder = fakeFolder();
  const scheduler = fakeScheduler();
  const control: CheckupController = createCheckupController({
    diagnostics: module,
    clipboard,
    saveDialog,
    finder,
    folder,
    dataDir: "/tmp/np-data",
    screenshotsDir: "/tmp/np-data/screenshots",
    displays: () => FAKE_DISPLAYS,
    playlistPath: options?.playlistPath,
    playlistName: options?.playlistName,
    logSettings: options?.logSettings,
    schedule: scheduler.scheduler,
    now: () => 1_800_000_000_000,
  });
  return { control, records, clipboard, saveDialog, finder, folder, scheduler };
}

test("the plan fills the list and every row starts pending", () => {
  const { control } = controller();
  expect(control.rows().map((row) => row.title)).toEqual([...fakePlanTitles()]);
  expect(control.rows().length).toBe(11);
  for (const row of control.rows()) {
    expect(row.result).toBeNull();
    expect(row.running).toBe(false);
    expect(statusTag(row, control.constants())).toBe("[ -- ]");
    expect(rowSummaryText(row, control.constants())).toBe("Not run");
  }
  expect(control.groupTitles()).toEqual(["Environment", "Playback", "Storage"]);
  expect(control.groupOf("Logs folder")).toBe("Storage");
  expect(control.summary()).toBe("");
  expect(control.elapsedText()).toBe("0/11 - 0:00");
  expect(control.includePlaylist()).toBe(false);
});

test("a run fills every row, ticks the progress text and ends with the summary line", async () => {
  const held = gate();
  const { control, scheduler } = controller({ gates: { checkSelfCheck: held } });

  const run = control.run();
  // The first steps answer at once; the self-check is held.
  await settle();
  const midway = rowsByTitle(control.rows());
  expect(midway["App and hardware"].result?.status).toBe("passed");
  expect(midway["libmpv runtime"].result?.status).toBe("passed");
  expect(control.running()).toBe(true);

  // The elapsed clock ticks while the run is in flight.
  scheduler.fireAll();
  expect(control.elapsedText()).toContain("/11 - ");

  held.open();
  await run;

  expect(control.running()).toBe(false);
  const rows = rowsByTitle(control.rows());
  for (const title of fakePlanTitles()) {
    expect(rows[title].result).not.toBeNull();
    expect(rows[title].running).toBe(false);
  }
  expect(rows["Decode self-check"].result?.summary).toContain("picture and sound decoded");
  expect(rows["VideoToolbox support"].result?.status).toBe("passed");
  // One warning among passes: upstream's own summary line.
  expect(control.summary()).toBe("Nothing failed, 1 to look at");
  expect(control.elapsedSeconds()).toBe(0);
});

test("a stale run never overwrites a newer one", async () => {
  // The first run holds at the runtime probe; the second run answers everything.
  const firstRun = gate();
  let runtimeCalls = 0;
  const { module } = fakeDiagnostics();
  module.checkRuntime = async () => {
    runtimeCalls += 1;
    const answered = runtimeCalls;
    if (answered === 1) await firstRun.promise;
    return JSON.stringify({
      ok: true,
      result: result("passed", `runtime answered ${answered}`),
      data: null,
    });
  };
  const control: CheckupController = createCheckupController({
    diagnostics: module,
    clipboard: fakeClipboard(),
    saveDialog: fakeSaveDialog("/tmp/out.zip"),
    finder: fakeFinder(),
    folder: fakeFolder(),
    dataDir: "/tmp/np-data",
    screenshotsDir: "/tmp/np-data/screenshots",
    displays: () => FAKE_DISPLAYS,
    schedule: fakeScheduler().scheduler,
    now: () => 1_800_000_000_000,
  });

  const runA = control.run();
  await settle();
  // Run A is held at the runtime row; a second run starts and finishes.
  expect(rowsByTitle(control.rows())["libmpv library"].result?.status).toBe("passed");
  expect(rowsByTitle(control.rows())["libmpv runtime"].result).toBeNull();

  const runB = control.run();
  await runB;
  expect(rowsByTitle(control.rows())["libmpv runtime"].result?.summary).toBe("runtime answered 2");
  expect(control.running()).toBe(false);

  // The first run's answer arrives late and is dropped.
  firstRun.open();
  await runA;
  expect(rowsByTitle(control.rows())["libmpv runtime"].result?.summary).toBe("runtime answered 2");
  expect(control.running()).toBe(false);
});

test("a probe that throws becomes a failed row and the run carries on", async () => {
  const { control } = controller({ failures: { checkFilters: "the handle was gone" } });
  await control.run();
  const rows = rowsByTitle(control.rows());
  expect(rows["Filters and effects"].result?.status).toBe("failed");
  expect(rows["Filters and effects"].result?.summary).toContain("the handle was gone");
  // The steps after it still ran.
  expect(rows["Decode self-check"].result?.status).toBe("passed");
  expect(rows["Free disk space"].result?.status).toBe("passed");
});

test("the report is Rust's text and the copy button writes it once", async () => {
  const { control, records, clipboard } = controller();
  await control.run();

  const text = await control.reportText();
  expect(text.startsWith("NativePlayer Checkup - ")).toBe(true);
  expect(text).toContain("[ ok ] App and hardware: 0.1.0");
  // Every row ran, so no row is printed as "Not run".
  expect(text.includes("[ -- ]")).toBe(false);

  const outcome = await control.copyReport();
  expect(outcome.ok).toBe(true);
  expect(clipboard.written.length).toBe(1);
  expect(clipboard.written[0]).toBe(text);
  // The rows crossed the bridge as (title, result) pairs, in plan order.
  const asked = JSON.parse(records.reportsAsked[records.reportsAsked.length - 1]) as [
    string,
    unknown,
  ][];
  expect(asked.length).toBe(11);
  expect(asked[0][0]).toBe("App and hardware");
});

test("a partial run's report keeps the unrun rows as Not run", async () => {
  const { control, clipboard } = controller({ failures: {} });
  // Copy before any run: every row is pending, and the report says so.
  const outcome = await control.copyReport();
  expect(outcome.ok).toBe(true);
  expect(clipboard.written[0]).toContain("[ -- ] App and hardware: Not run");
  expect(clipboard.written[0].match(/\[ -- \]/g)?.length).toBe(11);
});

test("the folder buttons use the paths the storage probe resolved", async () => {
  const { control, folder } = controller();
  await control.run();
  await control.openLogsFolder();
  await control.openDataFolder();
  expect(folder.opened).toEqual(["/tmp/np-data/logs", "/tmp/np-data"]);
});

test("the bundle goes to the panel's path, without the playlist until it is ticked", async () => {
  const { control, records, saveDialog, finder } = controller({
    playlistPath: () => "/tmp/open.gpls",
    playlistName: () => "open.gpls",
  });
  await control.run();

  await control.exportBundle();

  expect(saveDialog.asked).toEqual(["nativeplayer-diagnostics-20261226-013000.zip"]);
  expect(records.requests.length).toBe(1);
  const request = records.requests[0];
  expect(request.destPath).toBe("/tmp/out.zip");
  expect(request.includePlaylist).toBe(false);
  expect(request.playlistPath ?? null).toBeNull();
  expect(request.reportText).toContain("NativePlayer Checkup - ");
  expect(control.bundle().kind).toBe("done");

  // Ticked: the playlist path and name go with the request.
  control.setIncludePlaylist(true);
  expect(control.includePlaylist()).toBe(true);
  await control.exportBundle();
  const second = records.requests[1];
  expect(second.includePlaylist).toBe(true);
  expect(second.playlistPath).toBe("/tmp/open.gpls");
  expect(second.playlistName).toBe("open.gpls");

  await control.revealBundle();
  expect(finder.revealed).toEqual(["/tmp/out.zip"]);
});

test("a cancelled save panel writes nothing and shows no error", async () => {
  const { control, records } = controller({ savePath: null });
  await control.run();
  await control.exportBundle();
  expect(control.bundle().kind).toBe("cancelled");
  expect(records.requests.length).toBe(0);
  // Nothing to reveal, and a reveal press does nothing at all.
  await control.revealBundle();
});

test("a failed export names the reason and the path, and leaves nothing to reveal", async () => {
  const { control, finder } = controller({
    exportFailure: "/tmp/nope/out.zip: No such file or directory",
  });
  await control.run();
  await control.exportBundle();
  const state = control.bundle();
  expect(state.kind).toBe("failed");
  if (state.kind === "failed") {
    expect(state.reason).toContain("No such file or directory");
    expect(state.path).toBe("/tmp/out.zip");
  }
  await control.revealBundle();
  expect(finder.revealed).toEqual([]);
});

test("a fresh run clears the previous summary and bundle line", async () => {
  const { control } = controller();
  await control.run();
  expect(control.summary()).toBe("Nothing failed, 1 to look at");
  await control.exportBundle();
  expect(control.bundle().kind).toBe("done");

  const again = control.run();
  expect(control.rows().every((row) => row.result === null)).toBe(true);
  expect(control.summary()).toBe("");
  expect(control.bundle().kind).toBe("idle");
  await again;
});

test("the elapsed text is upstream's own format", () => {
  expect(elapsedText(0, 11, 0)).toBe("0/11 - 0:00");
  expect(elapsedText(3, 11, 59)).toBe("3/11 - 0:59");
  expect(elapsedText(11, 11, 60)).toBe("11/11 - 1:00");
  expect(elapsedText(5, 11, 125)).toBe("5/11 - 2:05");
});

test("the debug toggle persists the boolean true and false and applies the level", async () => {
  const logSettings = fakeLogSettings({ [DEBUG_LOGGING_SETTING_KEY]: false });
  const { control, records } = controller({ logSettings: logSettings.port });

  // The stored flag is restored on creation, and applied to the logger.
  expect(control.debugLogging()).toBe(false);
  expect(records.debugLogging).toEqual([false]);

  await control.setDebugLogging(true);
  expect(logSettings.values.get(DEBUG_LOGGING_SETTING_KEY)).toBe(true);
  expect(typeof logSettings.values.get(DEBUG_LOGGING_SETTING_KEY)).toBe("boolean");
  expect(control.debugLogging()).toBe(true);
  expect(records.debugLogging[records.debugLogging.length - 1]).toBe(true);
  expect(control.logToggleError()).toBe("");

  await control.setDebugLogging(false);
  expect(logSettings.values.get(DEBUG_LOGGING_SETTING_KEY)).toBe(false);
  expect(typeof logSettings.values.get(DEBUG_LOGGING_SETTING_KEY)).toBe("boolean");
  expect(control.debugLogging()).toBe(false);
  expect(records.debugLogging[records.debugLogging.length - 1]).toBe(false);
});

test("a stored debug flag is restored on a new controller from the same settings", async () => {
  const logSettings = fakeLogSettings({ [DEBUG_LOGGING_SETTING_KEY]: true });

  const first = controller({ logSettings: logSettings.port });
  expect(first.control.debugLogging()).toBe(true);
  expect(first.records.debugLogging[first.records.debugLogging.length - 1]).toBe(true);

  await first.control.setDebugLogging(false);
  expect(logSettings.values.get(DEBUG_LOGGING_SETTING_KEY)).toBe(false);

  // A second controller over the same map opens with the saved choice.
  const second = controller({ logSettings: logSettings.port });
  expect(second.control.debugLogging()).toBe(false);
  expect(second.records.debugLogging[second.records.debugLogging.length - 1]).toBe(false);
});

test("a non-boolean or a failed save never turns debug on", async () => {
  // The key is a `Kind::Bool`: `1`, `10` and `"true"` in a hand-edited file are
  // not boolean `true`, so none of them may enable debug.
  for (const hostileValue of [1, 10, "true", "10"]) {
    const hostile = fakeLogSettings({ [DEBUG_LOGGING_SETTING_KEY]: hostileValue });
    const guarded = controller({ logSettings: hostile.port });
    expect(guarded.control.debugLogging()).toBe(false);
    expect(guarded.records.debugLogging[guarded.records.debugLogging.length - 1]).toBe(false);
  }

  // A settings port whose write fails: the switch keeps the saved value and
  // the dialog says why, instead of claiming a level the file does not hold.
  const failing: LogSettingsPort = {
    get: () => false,
    set: () => {
      throw new Error("the settings store is read-only");
    },
  };
  const { control, records } = controller({ logSettings: failing });
  expect(control.debugLogging()).toBe(false);
  await control.setDebugLogging(true);
  expect(control.debugLogging()).toBe(false);
  expect(control.logToggleError()).toContain("could not be saved");
  expect(records.debugLogging[records.debugLogging.length - 1]).toBe(false);
});

test("the tag and summary predicates read the result, the run and the constants", () => {
  const pending = { title: "a", result: null, running: false };
  expect(statusTag(pending, null)).toBe("[ -- ]");
  expect(rowSummaryText(pending, null)).toBe("Not run");
  expect(statusTag({ ...pending, running: true }, null)).toBe("[ -- ]");
  expect(rowSummaryText({ ...pending, running: true }, null)).toBe("Checking…");
  const failed = { title: "a", result: DEFAULT_RESULTS["Free disk space"], running: false };
  expect(statusTag(failed, null)).toBe("[ ok ]");
  expect(rowSummaryText(failed, null)).toContain("free");
});
