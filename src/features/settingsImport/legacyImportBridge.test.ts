// The LegacyImport JSON bridge (issue #24).
//
// The production adapter only translates the Rust module's JSON envelopes. A
// fake module of the same shape proves every branch without the native module:
// a good plan, an error envelope, malformed JSON, a missing kind and a refused
// decision. `cargo test` proves the Rust side, including real temp directories
// (`ext/player-core/tests/settings_import_pipeline.rs`).
import { expect, test } from "nsh/test";

import { rustLegacyImportPort, type LegacyImportModule } from "./legacyImportBridge";

/** A fake module recording its calls. */
function fakeModule(answers: Partial<Record<keyof LegacyImportModule, string | boolean>>) {
  const calls: { method: string; args: unknown[] }[] = [];

  const record = (method: string, args: unknown[], answer: string | boolean) => {
    calls.push({ method, args });
    return answer;
  };

  const module: LegacyImportModule = {
    discover: (home, userData, env, portable) =>
      record("discover", [home, userData, env, portable], answers.discover ?? '{"ok":true,"candidates":[]}') as string,
    analyze: (path) => record("analyze", [path], answers.analyze ?? '{"ok":false,"error":"boom"}') as string,
    applyImport: (dataDir, patchJson, keymapJson, sourcePath) =>
      record("applyImport", [dataDir, patchJson, keymapJson, sourcePath], answers.applyImport ?? '{"ok":false}') as string,
    markOffered: (dataDir, decision, sourcePath) =>
      record(
        "markOffered",
        [dataDir, decision, sourcePath],
        answers.markOffered ?? '{"ok":true,"offered":true}',
      ) as string,
    offeredState: (dataDir) =>
      record("offeredState", [dataDir], answers.offeredState ?? '{"ok":true,"offered":false}') as string,
    settingsExists: (dataDir) => record("settingsExists", [dataDir], answers.settingsExists ?? false) as boolean,
  };

  return { module, calls };
}

test("discover maps the candidate envelopes and passes the path overrides through", () => {
  const { module, calls } = fakeModule({
    discover:
      '{"ok":true,"candidates":[{"path":"/Users/x/Library/Application Support/GridPlayer/settings.ini","kind":"ini","origin":"macOS application support"},{"path":"/Users/x/Library/Preferences/vzhd1701.GridPlayer.plist","kind":"plist","origin":"macOS preferences plist"}]}',
  });
  const port = rustLegacyImportPort(module, { userDataDir: "/usb/gp", envUserDataDir: "/tmp/gp-env" });

  expect(port.discover()).toEqual([
    {
      path: "/Users/x/Library/Application Support/GridPlayer/settings.ini",
      kind: "ini",
      origin: "macOS application support",
    },
    { path: "/Users/x/Library/Preferences/vzhd1701.GridPlayer.plist", kind: "plist", origin: "macOS preferences plist" },
  ]);
  expect(calls[0].args).toEqual(["", "/usb/gp", "/tmp/gp-env", ""]);
});

test("discover answers an empty list for an error envelope or malformed JSON", () => {
  for (const answer of ['{"ok":false,"error":"no home"}', "not json", '{"ok":true}']) {
    const { module } = fakeModule({ discover: answer });
    expect(rustLegacyImportPort(module).discover()).toEqual([]);
  }
});

test("analyze maps the full plan envelope", () => {
  const { module } = fakeModule({
    analyze: JSON.stringify({
      ok: true,
      source: { path: "/tmp/settings.ini", kind: "ini", origin: "chosen file" },
      parsedEntries: 9,
      migratedEntries: 8,
      settings: { "playlist/grid_rows": 2 },
      settingsImported: 1,
      legacyKeymap: { "Play / Pause": ["Ctrl+Space"] },
      ignored: [{ category: "network and proxy", count: 1, keys: ["network/proxy_mode"] }],
      ignoredCount: 1,
      unmapped: [{ key: "last_playlist", reason: "a GridPlayer playlist path" }],
      skippedValues: [],
      warnings: [],
    }),
  });

  const result = rustLegacyImportPort(module).analyze("/tmp/settings.ini");

  expect(result.ok).toBe(true);
  if (!result.ok) return;
  expect(result.plan.sourcePath).toBe("/tmp/settings.ini");
  expect(result.plan.sourceKind).toBe("ini");
  expect(result.plan.settingsImported).toBe(1);
  expect(result.plan.settings).toEqual({ "playlist/grid_rows": 2 });
  expect(result.plan.legacyKeymap).toEqual({ "Play / Pause": ["Ctrl+Space"] });
  expect(result.plan.ignoredCount).toBe(1);
  expect(result.plan.unmapped).toEqual([{ key: "last_playlist", reason: "a GridPlayer playlist path" }]);
});

test("analyze answers the Rust error instead of throwing", () => {
  const { module } = fakeModule({ analyze: '{"ok":false,"error":"not a readable property list"}' });
  expect(rustLegacyImportPort(module).analyze("/tmp/x.plist")).toEqual({
    ok: false,
    error: "not a readable property list",
  });

  const broken = fakeModule({ analyze: "not json" });
  const result = rustLegacyImportPort(broken.module).analyze("/tmp/x.plist");
  expect(result.ok).toBe(false);
  if (result.ok) return;
  expect(result.error).toContain("answered no JSON");
});

test("an unknown source kind falls back to ini instead of reaching the UI undefined", () => {
  const { module } = fakeModule({
    analyze: '{"ok":true,"source":{"path":"/x","kind":"toml","origin":"x"},"settings":{}}',
  });
  const result = rustLegacyImportPort(module).analyze("/x");
  expect(result.ok).toBe(true);
  if (!result.ok) return;
  expect(result.plan.sourceKind).toBe("ini");
});

test("apply serializes the patch and the keymap and reports the backup", () => {
  const { module, calls } = fakeModule({
    applyImport:
      '{"ok":true,"backupPath":"/data/settings.json.pre-import-backup","settingsImported":2}',
  });

  const result = rustLegacyImportPort(module).apply(
    "/data",
    { "playlist/grid_rows": 2 },
    { "playback.playPause": ["mod+space"] },
    "/tmp/settings.ini",
  );

  expect(result).toEqual({
    ok: true,
    backupPath: "/data/settings.json.pre-import-backup",
    settingsImported: 2,
  });
  expect(calls[0].args).toEqual([
    "/data",
    '{"playlist/grid_rows":2}',
    '{"playback.playPause":["mod+space"]}',
    "/tmp/settings.ini",
  ]);
});

test("apply answers the Rust error and never throws", () => {
  const { module } = fakeModule({ applyImport: '{"ok":false,"error":"unknown setting: x"}' });
  expect(rustLegacyImportPort(module).apply("/data", {}, {}, "")).toEqual({
    ok: false,
    error: "unknown setting: x",
    // No `applied` in the envelope: the settings were not written.
    applied: false,
  });
});

test("apply carries the applied flag of a failure that happened after the write", () => {
  // Rust answers `"applied": true` when only the one-time record failed, which
  // is what the error step of the dialog keys its wording on (review L1).
  const { module } = fakeModule({
    applyImport:
      '{"ok":false,"applied":true,"error":"the settings were imported, but the one-time import record could not be saved: no space","backupPath":"/data/settings.json.pre-import-backup"}',
  });

  expect(rustLegacyImportPort(module).apply("/data", { "playlist/grid_rows": 2 }, {}, "/tmp/s.ini")).toEqual({
    ok: false,
    error: "the settings were imported, but the one-time import record could not be saved: no space",
    applied: true,
  });
});

test("offered state and decisions parse their envelopes", () => {
  const { module } = fakeModule({
    markOffered: '{"ok":true,"offered":true,"decision":"start_fresh","source":null}',
    offeredState: '{"ok":true,"offered":true,"decision":"imported","source":"/tmp/settings.ini"}',
    settingsExists: true,
  });
  const port = rustLegacyImportPort(module);

  expect(port.markOffered("/data", "start_fresh", null)).toBe(true);
  expect(port.offeredState("/data")).toEqual({
    offered: true,
    decision: "imported",
    source: "/tmp/settings.ini",
  });
  expect(port.settingsExists("/data")).toBe(true);
});

test("an unreadable offered state counts as not offered, so the prompt can show", () => {
  const { module } = fakeModule({
    offeredState: '{"ok":false,"error":"no data directory"}',
    markOffered: '{"ok":false,"error":"unknown decision"}',
  });
  const port = rustLegacyImportPort(module);

  expect(port.offeredState("/data")).toEqual({ offered: false, decision: null, source: null });
  expect(port.markOffered("/data", "dismissed", null)).toBe(false);
});
