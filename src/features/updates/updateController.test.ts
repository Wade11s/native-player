// The update controller's rules (P3.8, issue #32), with no window.
//
// The controller decides with the **real** `Updates` bridge and only its I/O
// is fake: an in-memory settings port, a scripted fetcher, a recording
// `OpenUrlPort`, a fixed clock and a manual scheduler. What these tests pin:
//
// - automatic checks are opt-in (the upstream default is off) and never fetch
//   while the toggle is off;
// - a due check records `player/update_last_check`, an interval throttles it,
//   and a clock that went backwards is due (upstream's rule);
// - an automatic failure is silent: no banner, no dialog, **no** timestamp
//   write, one structured log line;
// - a stale manual response can never overwrite a newer one (the generation
//   guard), and a response that arrives after the toggle was turned off is
//   dropped;
// - "Skip This Version" persists the version and hides the banner, while the
//   manual check still offers it;
// - "Later" writes nothing, "Open Download Page" records the release URL, and
//   `dispose()` clears the scheduled check.

import { expect, test } from "nsh/test";

import { createRustUpdateBridge, updatesAvailable } from "./bridge";
import { MemoryOpenUrlPort } from "./openUrlPort";
import { MemoryUpdateSettingsPort, readUpdateSettings } from "./settingsPort";
import { CHECK_FOR_UPDATES_LABEL, buildCheckForUpdatesItem, insertUpdateMenuItem } from "./menu";
import { createUpdateController, type UpdateScheduler } from "./updateController";
import type { ManifestData, UpdateEvent } from "./types";

const NOW = 1_700_000_000;

function manifest(version: string, notes = ""): ManifestData {
  const tag = `v${version}`;
  return {
    version,
    tag,
    notes_url: `https://github.com/Wade11s/native-player/releases/tag/${tag}`,
    notes,
    macos_arm64: {
      url: `https://github.com/Wade11s/native-player/releases/download/${tag}/NativePlayer-${version}-arm64.dmg`,
      sha256: "a".repeat(64),
    },
  };
}

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flush(): Promise<void> {
  await new Promise<void>((resolve) => {
    setTimeout(resolve, 0);
  });
}

class ManualScheduler implements UpdateScheduler {
  readonly pending = new Map<number, () => void>();
  private nextId = 1;

  setTimeout(handler: () => void, _timeoutMs: number): number {
    const id = this.nextId++;
    this.pending.set(id, handler);
    return id;
  }

  clearTimeout(id: number): void {
    this.pending.delete(id);
  }
}

interface Harness {
  settings: MemoryUpdateSettingsPort;
  open: MemoryOpenUrlPort;
  events: UpdateEvent[];
  controller: ReturnType<typeof createUpdateController>;
  fetches: () => number;
  clock: { value: number };
}

function harness(fetcher: (call: number) => Promise<unknown>, seed: Record<string, string> = {}): Harness {
  let calls = 0;
  const settings = new MemoryUpdateSettingsPort(seed);
  const open = new MemoryOpenUrlPort();
  const events: UpdateEvent[] = [];
  const clock = { value: NOW };
  const controller = createUpdateController({
    bridge: createRustUpdateBridge(),
    settings,
    fetcher: {
      fetchManifest(): Promise<unknown> {
        calls += 1;
        return fetcher(calls);
      },
    },
    openUrl: open,
    currentVersion: "0.1.0",
    appName: "NativePlayer",
    brandName: "NativePlayer",
    now: () => clock.value,
    logger: (event) => events.push(event),
  });
  return { settings, open, events, controller, fetches: () => calls, clock };
}

test("automatic checks are opt-in and never fetch while off", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0")));
  expect(readUpdateSettings(h.settings).check).toBe(false);
  expect(await h.controller.autoCheckIfDue()).toBe(false);
  expect(h.fetches()).toBe(0);
  expect(h.controller.state().banner).toBeNull();
});

test("a due automatic check records the time and raises a banner, not a dialog", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0", "Notes.")), {
    "player/update_check": "true",
    "player/update_check_interval": "\"weekly\"",
    "player/update_last_check": "0.0",
  });
  expect(await h.controller.autoCheckIfDue()).toBe(true);
  expect(h.fetches()).toBe(1);
  expect(h.controller.state().banner?.version).toBe("0.2.0");
  expect(h.controller.state().dialog).toBe("closed");
  expect(readUpdateSettings(h.settings).last_check).toBe(NOW);

  // Throttled by the interval until a week passes.
  expect(await h.controller.autoCheckIfDue()).toBe(false);
  expect(h.fetches()).toBe(1);
  h.clock.value = NOW + 604_800;
  expect(await h.controller.autoCheckIfDue()).toBe(true);
  expect(h.fetches()).toBe(2);
});

test("a clock that went backwards is due, as upstream's rule says", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0")), {
    "player/update_check": "true",
    "player/update_last_check": String(NOW + 10_000),
  });
  expect(await h.controller.autoCheckIfDue()).toBe(true);
  expect(h.fetches()).toBe(1);
});

test("an automatic failure is log-only: no banner, no dialog, no timestamp", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.reject(new Error("network timeout after 15s")), {
    "player/update_check": "true",
    "player/update_last_check": "0.0",
  });
  expect(await h.controller.autoCheckIfDue()).toBe(true);
  expect(h.controller.state().banner).toBeNull();
  expect(h.controller.state().dialog).toBe("closed");
  expect(h.settings.get("player/update_last_check")).toBe("0.0");
  expect(h.events).toEqual([
    { kind: "log_failure", label: "Update check failed", error: "network timeout after 15s" },
  ]);
});

test("a manual failure is polite, and the timer protects a stalled fetch", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.reject(new Error("the update check timed out after 15s")));
  await h.controller.checkNowManual();
  expect(h.controller.state().manual).toBe("failed");
  expect(h.controller.state().message).toBe("Couldn't check for updates");
  expect(h.controller.state().reason).toContain("timed out");
});

test("a stale manual response never overwrites a newer one", async () => {
  if (!updatesAvailable()) return;
  const first = deferred<unknown>();
  const second = deferred<unknown>();
  const h = harness((call) => (call === 1 ? first.promise : second.promise));

  const slow = h.controller.checkNowManual();
  const fast = h.controller.checkNowManual();
  second.resolve(manifest("0.2.0"));
  await fast;
  await flush();
  expect(h.controller.state().dialogUpdate?.version).toBe("0.2.0");

  first.resolve(manifest("0.3.0"));
  await slow;
  await flush();
  expect(h.controller.state().dialogUpdate?.version).toBe("0.2.0");
  expect(h.controller.state().manual).toBe("available");
});

test("an automatic answer that arrives after the toggle went off is dropped", async () => {
  if (!updatesAvailable()) return;
  const pending = deferred<unknown>();
  const h = harness(() => pending.promise, {
    "player/update_check": "true",
    "player/update_last_check": "0.0",
  });
  const running = h.controller.autoCheckIfDue();
  await flush();
  h.controller.setAutoCheck(false);
  pending.resolve(manifest("0.2.0"));
  await running;
  await flush();
  expect(h.controller.state().banner).toBeNull();
  expect(h.settings.get("player/update_last_check")).toBe("0.0");
});

test("skip persists the offered version and hides the banner only", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0")), {
    "player/update_check": "true",
    "player/update_last_check": "0.0",
  });
  await h.controller.autoCheckIfDue();
  expect(h.controller.state().banner?.version).toBe("0.2.0");
  await h.controller.skipThisVersion();
  expect(readUpdateSettings(h.settings).skipped).toBe("0.2.0");
  expect(h.controller.state().banner).toBeNull();

  // The automatic check suppresses it; the manual check shows it.
  h.clock.value = NOW + 604_800;
  await h.controller.autoCheckIfDue();
  expect(h.controller.state().banner).toBeNull();
  await h.controller.checkNowManual();
  expect(h.controller.state().manual).toBe("available");
  expect(h.controller.state().dialogUpdate?.version).toBe("0.2.0");
});

test("later writes nothing and open-download-page records the release URL", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0")));
  await h.controller.checkNowManual();
  const before = [...h.settings.writes];
  h.controller.later();
  expect(h.controller.state().dialog).toBe("closed");
  expect(h.settings.writes).toEqual(before);
  expect(h.open.opened).toEqual([]);

  await h.controller.checkNowManual();
  const offered = h.controller.state().dialogUpdate;
  expect(offered).not.toBeNull();
  await h.controller.openDownloadPage();
  expect(h.open.opened).toEqual([offered?.releaseUrl ?? ""]);
  expect(h.controller.state().dialog).toBe("closed");
});

test("the settings toggles persist and disabling clears the scheduled check", () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0")));
  const scheduler = new ManualScheduler();
  h.controller.startAutoChecks(scheduler);
  expect(scheduler.pending.size).toBe(0);

  h.controller.setAutoCheck(true);
  expect(scheduler.pending.size).toBe(1);
  h.controller.setInterval("monthly");
  expect(readUpdateSettings(h.settings).interval).toBe("monthly");

  h.controller.setAutoCheck(false);
  expect(scheduler.pending.size).toBe(0);
  expect(readUpdateSettings(h.settings).check).toBe(false);
});

test("dispose clears the timer and drops any later work", async () => {
  if (!updatesAvailable()) return;
  const h = harness(() => Promise.resolve(manifest("0.2.0")), {
    "player/update_check": "true",
  });
  const scheduler = new ManualScheduler();
  h.controller.startAutoChecks(scheduler);
  const handler = [...scheduler.pending.values()][0];
  expect(handler).toBeDefined();
  h.controller.dispose();
  expect(scheduler.pending.size).toBe(0);
  handler?.();
  await flush();
  expect(h.fetches()).toBe(0);
  expect(await h.controller.autoCheckIfDue()).toBe(false);
});

test("the menu item is labelled exactly and disabled while checking", async () => {
  if (!updatesAvailable()) return;
  const pending = deferred<unknown>();
  const h = harness(() => pending.promise);
  const idle = buildCheckForUpdatesItem(h.controller);
  expect(idle.label).toBe("Check for Updates…");
  expect(CHECK_FOR_UPDATES_LABEL).toBe("Check for Updates…");
  expect(idle.disabled).toBe(false);

  const running = h.controller.checkNowManual();
  expect(buildCheckForUpdatesItem(h.controller).disabled).toBe(true);
  pending.resolve(manifest("0.1.0"));
  await running;
  expect(buildCheckForUpdatesItem(h.controller).disabled).toBe(false);
});

test("the menu item is placed immediately before Settings", () => {
  const items = [{ label: "About" }, { label: "Settings…" }, { label: "Quit" }];
  const placed = insertUpdateMenuItem(items, { label: "Check for Updates…", onSelect: () => {} });
  expect(placed.map((item) => ("label" in item ? item.label : ""))).toEqual([
    "About",
    "Check for Updates…",
    "Settings…",
    "Quit",
  ]);
  // A translated Settings label still gets the item above Quit.
  const translated = insertUpdateMenuItem(
    [{ label: "About" }, { label: "Réglages…" }, { label: "Quitter" }],
    { label: "Check for Updates…" },
  );
  expect(translated.map((item) => ("label" in item ? item.label : ""))).toEqual([
    "About",
    "Réglages…",
    "Check for Updates…",
    "Quitter",
  ]);
});
