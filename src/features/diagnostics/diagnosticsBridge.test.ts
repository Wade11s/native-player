// The bridge to `player-core`'s real `Diagnostics` module (P3.6, issue #30).
//
// Everything here is a call the module answers **without libmpv**: the plan,
// the constants, the app and hardware facts, the data directory parity, the
// storage rows on a temporary directory, the report text, the default bundle
// name and a real bundle export. The libmpv probes (`checkRuntime`,
// `checkFilters`, `checkSelfCheck`) are deliberately absent: GitHub's `macos-15`
// runners have no libmpv, so a headless test that called them would fail there.
// Those three are proved against the real library in `cargo test`
// (`tests/diagnostics_probe.rs`), with the repo's canonical self-skip guards;
// the controller's tests drive them through fakes.
//
// The temporary directory is this test's own (`/tmp/np-i30-bridge-<pid>-…`),
// created and removed here: no test reads or writes the user's data directory.

import { expect, test } from "nsh/test";
import { mkdir, readdir, readFile, rmdir, stat, unlink, writeFile } from "fs/promises";

import { Diagnostics } from "player-core";

import { CHECKUP_ROW_TITLES } from "./checkupController";
import {
  bundleSummaryFrom,
  constantsFrom,
  fileNameFrom,
  planFrom,
  probeAnswerFrom,
  reportAnswerFrom,
  storageAnswerFrom,
} from "./diagnosticsBridge";
import { checkResultFrom, expectEnvelope, parseEnvelope } from "./diagnosticsBridge";

/** A fresh scratch directory this test owns: a subdirectory of the app's own
 * data directory (the NSH test host gives each `open` a fresh one), never the
 * user's profile. */
let scratchCounter = 0;
async function scratch(name: string): Promise<string | null> {
  const base = process.dataDir;
  if (base === null) return null;
  scratchCounter += 1;
  const path = `${base}/np-i30-bridge-${scratchCounter}-${name}`;
  if (await exists(path)) await removeTree(path);
  await mkdir(path, { recursive: true });
  return path;
}

/** Whether a path exists (`fs/promises.exists`). */
async function exists(path: string): Promise<boolean> {
  try {
    await stat(path);
    return true;
  } catch {
    return false;
  }
}

/** Remove a directory tree this test made. */
async function removeTree(path: string): Promise<void> {
  for (const entry of await readdir(path, { withFileTypes: true })) {
    const child = `${path}/${entry.name}`;
    if (entry.isDirectory()) {
      await removeTree(child);
    } else {
      await unlink(child);
    }
  }
  await rmdir(path);
}

test("the real plan names the rows the controller fills", () => {
  const plan = planFrom(Diagnostics.plan());
  expect(plan.title).toBe("NativePlayer Checkup");
  expect(plan.groups.map((group) => group.title)).toEqual([
    "Environment",
    "Playback",
    "Storage",
  ]);
  expect(plan.groups.flatMap((group) => group.checks.map((check) => check.title))).toEqual([
    ...CHECKUP_ROW_TITLES,
  ]);
  expect(plan.intro).toContain("Nothing leaves your Mac");
});

test("the real constants are the strings the dialog shows", () => {
  const constants = constantsFrom(Diagnostics.constants());
  expect(constants.reportTitle).toBe("NativePlayer Checkup");
  expect(constants.includePlaylistLabel).toBe(
    "Include current playlist (contains local file paths)",
  );
  expect(constants.privacyNotice).toContain("local file paths");
  expect(constants.statusTags.pending).toBe("[ -- ]");
  expect(constants.statusTags.passed).toBe("[ ok ]");
  expect(constants.pendingSummary).toBe("Not run");
  expect(constants.maxLogFiles).toBe(3);
  expect(constants.selfCheckTimeoutMs).toBe(10_000);
});

test("the app and storage probes answer real values for this machine", async () => {
  const app = probeAnswerFrom(
    Diagnostics.checkAppInfo(JSON.stringify([{ name: "Built-in", scaleFactor: 2 }])),
    "App and hardware",
  );
  expect(app.result.status).toBe("passed");
  expect(app.result.summary).toContain(process.arch);
  expect(app.result.summary).toContain("NSH 0.10.1");
  expect(app.result.summary).toContain("1 display at 2x");

  const dir = await scratch("storage");
  if (dir === null) return;
  try {
    const dataDir = probeAnswerFrom(Diagnostics.checkDataDirectory(dir), "Data directory");
    expect(dataDir.result.status).toBe("passed");
    expect(dataDir.result.summary).toContain(dir);

    const storage = storageAnswerFrom(Diagnostics.checkStorage(dir, dir));
    expect(storage.rows.length).toBe(4);
    expect(storage.rows[0].title).toBe("Settings file");
    expect(storage.rows[3].title).toBe("Free disk space");
    expect(storage.rows[0].result.status).toBe("passed");
    // The logs directory is not created yet, which is not a failure.
    expect(storage.rows[1].result.status).toBe("passed");
    const facts = storage.data as { logsDir?: string; freeBytes?: number };
    expect(facts.logsDir).toBe(`${dir}/logs`);
    expect((facts.freeBytes ?? 0) > 0).toBe(true);
  } finally {
    await removeTree(dir);
  }
});

test("the report is the row list under the title, and a bundle is really written", async () => {
  const dir = await scratch("bundle");
  if (dir === null) return;
  try {
    // A data directory the bundle can read: settings with a token, two logs.
    await mkdir(`${dir}/logs`, { recursive: true });
    await writeFile(
      `${dir}/settings.json`,
      '{"player/language":"en_US","api_key":"zzKey9","player/decode_mode":"auto"}',
    );
    await writeFile(`${dir}/logs/nativeplayer.log`, "2026-12-26T01:30:00.000Z [INFO] [diagnostics] one\n");
    await writeFile(`${dir}/logs/nativeplayer.log.1`, "2026-12-26T01:29:00.000Z [INFO] [diagnostics] two\n");

    const rows = JSON.stringify([
      ["App and hardware", { status: "passed", summary: "0.1.0", hint: "" }],
      ["libmpv library", null],
    ]);
    const report = reportAnswerFrom(Diagnostics.report(rows));
    expect(report.text.startsWith("NativePlayer Checkup - ")).toBe(true);
    expect(report.text).toContain("[ ok ] App and hardware: 0.1.0");
    expect(report.text).toContain("[ -- ] libmpv library: Not run");
    expect(report.summary).toBe("All good");
    expect(report.ran).toBe(1);

    const name = fileNameFrom(Diagnostics.defaultBundleFilename());
    expect(/^nativeplayer-diagnostics-\d{8}-\d{6}\.zip$/.test(name)).toBe(true);

    const dest = `${dir}/${name}`;
    const summary = bundleSummaryFrom(
      await Diagnostics.exportSupportBundle(
        JSON.stringify({
          destPath: dest,
          dataDir: dir,
          reportText: report.text,
          includePlaylist: false,
        }),
      ),
    );
    expect(summary.zipPath).toBe(dest);
    expect(summary.filesAdded).toBeGreaterThan(0);
    expect(summary.playlistIncluded).toBe(false);
    expect(await exists(dest)).toBe(true);
    const info = await stat(dest);
    expect(info.size).toBeGreaterThan(0);

    const settings = await readFile(`${dir}/settings.json`, "utf8");
    // The settings file itself is untouched: redaction happens inside the zip.
    expect(settings).toContain("zzKey9");
  } finally {
    await removeTree(dir);
  }
});

test("a bridge failure is an error, not a silent empty answer", () => {
  expect(() => expectEnvelope('{"ok":false,"error":"nope"}')).toThrow();
  expect(() => parseEnvelope("not json")).toThrow();
  expect(() => checkResultFrom({ status: "exploded" }, "row")).toThrow();
  expect(() => checkResultFrom(null, "row")).toThrow();
  // A row that never ran is `null`, which is a value, not an error.
  expect(checkResultFrom({ status: "skipped", summary: "", hint: "" }, "row").status).toBe(
    "skipped",
  );
});
