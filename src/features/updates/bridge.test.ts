// The real `Updates` bridge (P3.8, issue #32).
//
// These tests call the **real** `player-core` module from a pure headless run:
// no network, no browser, no libmpv, no user settings. They prove the envelope
// parsing and the production rules the UI depends on — the issue's four
// SemVer examples, the manifest schema, the due gate, the manual/automatic
// outcomes and the click model — so a Rust-side regression cannot pass the
// TSX suite silently.
//
// Under a native target the Rust member is not callable from the test file, so
// these tests skip themselves (the same pattern as the other bridge tests).

import { expect, test } from "nsh/test";

import { createRustUpdateBridge, updatesAvailable } from "./bridge";
import {
  UPDATE_SETTINGS_DEFAULTS,
  type FetchAnswer,
  type ManifestData,
  type UpdateSettings,
} from "./types";

const bridge = createRustUpdateBridge();

function manifest(version: string, tag: string, notes?: string): ManifestData {
  const data: ManifestData = {
    version,
    tag,
    notes_url: `https://github.com/Wade11s/native-player/releases/tag/${tag}`,
    macos_arm64: {
      url: `https://github.com/Wade11s/native-player/releases/download/${tag}/NativePlayer-${version}-arm64.dmg`,
      sha256: "a".repeat(64),
    },
  };
  if (notes !== undefined) {
    data.notes = notes;
  }
  return data;
}

function settings(patch: Partial<UpdateSettings> = {}): UpdateSettings {
  return { ...UPDATE_SETTINGS_DEFAULTS, ...patch };
}

test("the bridge is callable and reports the five settings keys", () => {
  if (!updatesAvailable()) return;
  const info = bridge.settingKeys();
  expect(info.keys).toEqual([
    "player/update_check",
    "player/update_check_dev",
    "player/update_check_interval",
    "player/update_last_check",
    "player/update_skipped",
  ]);
  expect(info.intervals).toEqual(["daily", "weekly", "monthly"]);
  expect(bridge.delayMs()).toBe(5_000);
  expect(bridge.intervalMs("weekly")).toBe(604_800_000);
});

test("the four issue SemVer examples compare by precedence", () => {
  if (!updatesAvailable()) return;
  expect(bridge.isNewer("0.1.10", "0.2.0")).toBe(true);
  expect(bridge.isNewer("0.99.99", "1.0.0")).toBe(true);
  expect(bridge.isNewer("0.2.0", "0.2.0-rc.1")).toBe(false);
  expect(bridge.isNewer("0.2.0-rc.1", "0.2.0")).toBe(true);
  expect(bridge.isNewer("0.2.0", "0.2.0")).toBe(false);
  expect(bridge.semverCompare("0.1.10", "0.2.0")).toBe(1);
  expect(bridge.semverCompare("0.2.0-rc.1", "0.2.0")).toBe(1);
  // A tag prefix is not a version; the bridge refuses rather than guesses.
  expect(() => bridge.isNewer("v0.2.0", "0.3.0")).toThrow();
});

test("a valid latest.json parses and a malformed one is refused", () => {
  if (!updatesAvailable()) return;
  const parsed = bridge.parseManifest(JSON.stringify(manifest("0.2.0", "v0.2.0", "Notes.")));
  expect(parsed.manifest.version).toBe("0.2.0");
  expect(parsed.manifest.notes).toBe("Notes.");
  expect(parsed.is_prerelease).toBe(false);

  expect(() => bridge.parseManifest(JSON.stringify(manifest("0.2.0", "v0.2.1")))).toThrow();
  expect(() =>
    bridge.parseManifest(
      JSON.stringify({
        ...manifest("0.2.0", "v0.2.0"),
        macos_arm64: { url: "http://insecure.invalid/x.dmg", sha256: "a".repeat(64) },
      }),
    ),
  ).toThrow();
  expect(() => bridge.parseManifest("not json")).toThrow();
});

test("the due gate follows the interval and the clock", () => {
  if (!updatesAvailable()) return;
  expect(bridge.isDue(0, "weekly", 1_700_000_000)).toBe(true);
  expect(bridge.isDue(1_700_000_000, "weekly", 1_700_000_000 + 3_600)).toBe(false);
  expect(bridge.isDue(1_700_000_000, "weekly", 1_700_000_000 + 604_800)).toBe(true);
  expect(bridge.isDue(1_700_000_000, "weekly", 1_600_000_000)).toBe(true);
  expect(() => bridge.isDue(0, "never", 1)).toThrow();
});

test("the automatic plan is opt-in and the manual plan always runs", () => {
  if (!updatesAvailable()) return;
  expect(bridge.autoPlan(settings(), 1_700_000_000)).toBeNull();
  const due = bridge.autoPlan(settings({ check: true }), 1_700_000_000);
  expect(due).toEqual({ what: "update_check", include_dev: false });
  const manual = bridge.manualPlan(settings({ check: false, check_dev: true }));
  expect(manual).toEqual({ what: "update_check", include_dev: false });
  expect(bridge.manualPlan(settings({ check: true, check_dev: true })).include_dev).toBe(true);
});

test("the automatic outcome is silent on failure and records success", () => {
  if (!updatesAvailable()) return;
  const failure: FetchAnswer = { kind: "error", error: "network unreachable" };
  const failed = bridge.autoOutcome(settings({ check: true }), "0.1.0", "NativePlayer", "NativePlayer", 1_700_000_500, failure);
  expect(failed.last_check_write).toBeNull();
  expect(failed.dialog).toBeNull();
  expect(failed.events).toEqual([
    { kind: "log_failure", label: "Update check failed", error: "network unreachable" },
  ]);

  const release: FetchAnswer = {
    kind: "release",
    release: { version: "0.2.0", is_dev: false, url: "https://example.invalid/releases/tag/v0.2.0" },
  };
  const offered = bridge.autoOutcome(settings({ check: true }), "0.1.0", "NativePlayer", "NativePlayer", 1_700_000_500, release);
  expect(offered.last_check_write).toBe(1_700_000_500);
  expect(offered.dialog?.text).toBe("NativePlayer 0.2.0 is out");
  expect(offered.dialog?.informative).toBe("You have 0.1.0.");
  expect(offered.offered_version).toBe("0.2.0");
});

test("the manual outcome shows a skipped version and a polite failure", () => {
  if (!updatesAvailable()) return;
  const release: FetchAnswer = {
    kind: "release",
    release: { version: "0.2.0", is_dev: false, url: "https://example.invalid/tag" },
  };
  expect(bridge.manualOutcome("0.1.0", "NativePlayer", "NativePlayer", release).dialog).not.toBeNull();
  const failure = bridge.manualOutcome("0.1.0", "NativePlayer", "NativePlayer", {
    kind: "error",
    error: "network timeout",
  });
  expect(failure.static_notice?.kind).toBe("warning");
  expect(failure.static_notice?.text).toBe("Couldn't check for updates");
  const upToDate = bridge.manualOutcome("0.1.0", "NativePlayer", "NativePlayer", { kind: "none" });
  expect(upToDate.static_notice?.text).toBe("You have the latest version");
});

test("clicks open the release page, persist a skip or write nothing", () => {
  if (!updatesAvailable()) return;
  expect(bridge.applyOfferClick("download", "0.2.0", "https://example.invalid/tag", "")).toEqual({
    open_url: "https://example.invalid/tag",
    skipped_write: null,
  });
  expect(bridge.applyOfferClick("skip", "0.2.0", "https://example.invalid/tag", "").skipped_write).toBe("0.2.0");
  for (const choice of ["later", "close"] as const) {
    expect(bridge.applyOfferClick(choice, "0.2.0", "https://example.invalid/tag", "")).toEqual({
      open_url: null,
      skipped_write: null,
    });
  }
});

test("a prerelease manifest needs the dev opt-in to be offered", () => {
  if (!updatesAvailable()) return;
  const rc = manifest("0.2.0-rc.1", "v0.2.0-rc.1");
  expect(bridge.offerable(rc, "0.1.0", false)).toBe(false);
  expect(bridge.offerable(rc, "0.1.0", true)).toBe(true);
  expect(bridge.offerable(manifest("0.2.0", "v0.2.0"), "0.1.0", false)).toBe(true);
});

test("the tag rules mirror the release job", () => {
  if (!updatesAvailable()) return;
  expect(bridge.tagInfo("v0.2.0")).toEqual({
    valid: true,
    version: "0.2.0",
    is_prerelease: false,
    updates_latest_json: true,
  });
  expect(bridge.tagInfo("v0.2.0-rc.1").updates_latest_json).toBe(false);
  expect(bridge.tagInfo("vv0.2.0")).toEqual({
    valid: false,
    version: null,
    is_prerelease: null,
    updates_latest_json: false,
  });
});
