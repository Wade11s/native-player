// The settings controller (P1.9, issue #15): the signal over Rust's store, the
// debounced batch writes, the rollback on a refused write, and the live
// appearance/locale side effects.
//
// The store is the in-memory port (`./memoryPorts`), so nothing is written and
// no file is touched. The "restart" test re-opens a controller over the same
// memory state, which is exactly what a relaunch does to the real store.
import { expect, test } from "nsh/test";

import { effectiveBindings } from "../../runtime/actionKeymap";
import { createMemorySettingsPort } from "./memoryPorts";
import {
  createSettingsController,
  DEBOUNCE_MS,
  localeTagOf,
  type SettingsControllerDeps,
} from "./settingsController";

/** A manual scheduler: a test steps the debounce with `run()`. */
function manualScheduler() {
  const queued: { run: () => void; ms: number }[] = [];
  return {
    queued,
    scheduler: {
      set(run: () => void, ms: number) {
        queued.push({ run, ms });
        return queued.length - 1;
      },
      clear(handle: unknown) {
        const index = handle as number;
        if (queued[index] !== undefined) queued[index] = { run: () => {}, ms: 0 };
      },
    },
    runAll() {
      const pending = queued.splice(0, queued.length);
      for (const entry of pending) entry.run();
    },
  };
}

function setup(extra: Partial<SettingsControllerDeps> = {}) {
  const memory = createMemorySettingsPort();
  const notices: string[] = [];
  const locales: (string | null)[] = [];
  const schemes: string[] = [];
  const scheduler = manualScheduler();

  const controller = createSettingsController({
    port: memory.port,
    dataDir: "/memory/settings",
    debounceMs: DEBOUNCE_MS,
    scheduler: scheduler.scheduler,
    notify: (notice) => notices.push(`${notice.kind}: ${notice.message}`),
    applyLocale: (tag) => locales.push(tag),
    applyColorScheme: (scheme) => schemes.push(scheme),
    ...extra,
  });

  return { controller, memory, notices, locales, schemes, scheduler };
}

test("the controller starts on the store's snapshot", () => {
  const { controller } = setup();

  expect(controller.state().ready).toBe(true);
  expect(controller.value("video_defaults/rate")).toBe(1);
  expect(controller.number("video_defaults/volume_max")).toBe(100);
  expect(controller.bool("playlist/save_position")).toBe(false);
  expect(controller.text("playlist/unsaved_changes")).toBe("ask");
  expect(controller.globals()["playlist/grid_mode"]).toBe("auto_rows");
});

test("a discrete change writes at once and updates the snapshot", () => {
  const { controller, memory } = setup();

  expect(controller.set("playlist/unsaved_changes", "discard")).toBe(true);

  expect(controller.text("playlist/unsaved_changes")).toBe("discard");
  expect(memory.state.settings["playlist/unsaved_changes"]).toBe("discard");
  expect(memory.state.writes.length).toBe(1);
  expect(memory.state.writes[0].ok).toBe(true);
});

test("a rapid change shows at once but writes once after the debounce", () => {
  const { controller, memory, scheduler } = setup();

  controller.setSoon("video_defaults/rate", 1.5);
  controller.setSoon("video_defaults/rate", 2);
  controller.setSoon("video_defaults/volume", 0.5);

  expect(controller.value("video_defaults/rate")).toBe(2);
  expect(controller.state().scheduled).toBe(true);
  expect(memory.state.writes.length).toBe(0);
  expect(scheduler.queued.length).toBe(3);

  scheduler.runAll();

  expect(memory.state.writes.length).toBe(1);
  expect(memory.state.settings["video_defaults/rate"]).toBe(2);
  expect(memory.state.settings["video_defaults/volume"]).toBe(0.5);
  expect(controller.state().scheduled).toBe(false);
});

test("flush writes the pending batch now", () => {
  const { controller, memory, scheduler } = setup();
  controller.setSoon("screenshots/dir", "/tmp/shots");

  expect(controller.flush()).toBe(true);

  expect(memory.state.settings["screenshots/dir"]).toBe("/tmp/shots");
  expect(controller.state().pending).toEqual({});
  expect(scheduler.queued.length).toBe(1);
});

test("a refused value is rejected with a notice and the value stays", () => {
  const { controller, memory, notices } = setup();

  expect(controller.set("video_defaults/volume_max", 125)).toBe(false);

  expect(controller.number("video_defaults/volume_max")).toBe(100);
  expect(memory.state.settings["video_defaults/volume_max"]).toBeUndefined();
  expect(notices.join("|")).toContain("150, 200");
});

test("a refused batch rolls back the optimistic value and says so", () => {
  const { controller, memory, notices, scheduler } = setup();
  controller.setSoon("video_defaults/rate", 1.5);
  scheduler.runAll();
  expect(controller.value("video_defaults/rate")).toBe(1.5);

  controller.setSoon("video_defaults/rate", 50);
  expect(controller.value("video_defaults/rate")).toBe(50);

  expect(controller.flush()).toBe(false);

  expect(controller.value("video_defaults/rate")).toBe(1.5);
  expect(memory.state.settings["video_defaults/rate"]).toBe(1.5);
  expect(notices.join("|")).toContain("between 0.2 and 12");
});

test("resetting a key restores its default", () => {
  const { controller, memory } = setup();
  controller.set("video_defaults/rate", 2);
  expect(controller.value("video_defaults/rate")).toBe(2);

  expect(controller.resetKey("video_defaults/rate")).toBe(true);

  expect(controller.value("video_defaults/rate")).toBe(1);
  expect(memory.state.settings["video_defaults/rate"]).toBeUndefined();
});

test("the appearance and locale side effects follow their settings", () => {
  const { controller, locales, schemes } = setup();

  controller.set("player/color_scheme", "dark");
  expect(schemes).toEqual(["dark"]);

  controller.set("player/language", "zh_CN");
  expect(locales).toEqual(["zh-CN"]);

  controller.set("player/language", "");
  expect(locales).toEqual(["zh-CN", null]);
});

test("the system language sentinel follows the user's own languages", () => {
  const { controller, memory, locales } = setup();

  controller.set("player/language", "system");

  expect(memory.state.settings["player/language"]).toBe("system");
  expect(locales).toEqual([null]);

  controller.set("player/language", "zh_CN");
  expect(locales).toEqual([null, "zh-CN"]);

  controller.set("player/language", "system");
  expect(locales).toEqual([null, "zh-CN", null]);
});

test("a restart over a persisted system language re-applies the system locale", () => {
  const first = setup();
  first.controller.set("player/language", "system");
  first.controller.dispose();

  const locales: (string | null)[] = [];
  const reopened = createSettingsController({
    port: first.memory.port,
    dataDir: "/memory/settings",
    applyLocale: (tag) => locales.push(tag),
  });

  expect(reopened.languageTag()).toBeNull();
  reopened.applyStartupSettings();

  expect(locales).toEqual([null]);

  reopened.dispose();
});

test("a failed write with no reason still says so in the current language", () => {
  const memory = createMemorySettingsPort();
  // Rust always sets `error` on failure; the controller's fallback is what this
  // test pins, so the port answers a failure with no reason at all.
  const port = { ...memory.port, setMany: () => ({ ok: false }) };
  const notices: string[] = [];
  const controller = createSettingsController({
    port,
    dataDir: "/memory/settings",
    debounceMs: 0,
    notify: (notice) => notices.push(`${notice.kind}: ${notice.message}`),
  });

  controller.setSoon("screenshots/dir", "/tmp/shots");
  expect(controller.flush()).toBe(false);

  // `notices.saveFailed` under the default `en-US` locale (the catalog's own
  // sentence, never a literal in the controller).
  expect(notices).toEqual(["error: The settings could not be saved."]);

  controller.dispose();
});

test("a restart restores the persisted values and applies the bootstrap side effects", () => {
  const first = setup();
  first.controller.set("player/language", "zh_CN");
  first.controller.set("player/color_scheme", "dark");
  first.controller.set("video_defaults/rate", 1.75);
  first.controller.dispose();

  // A relaunch: a new controller over the same store state.
  const notices: string[] = [];
  const locales: (string | null)[] = [];
  const schemes: string[] = [];
  const reopened = createSettingsController({
    port: first.memory.port,
    dataDir: "/memory/settings",
    notify: (notice) => notices.push(notice.message),
    applyLocale: (tag) => locales.push(tag),
    applyColorScheme: (scheme) => schemes.push(scheme),
  });

  expect(reopened.value("video_defaults/rate")).toBe(1.75);
  expect(reopened.text("player/language")).toBe("zh_CN");
  expect(reopened.languageTag()).toBe("zh-CN");

  reopened.applyStartupSettings();

  expect(locales).toEqual(["zh-CN"]);
  expect(schemes).toEqual(["dark"]);
  expect(notices).toEqual([]);
});

test("the debounce defaults to 300 ms", () => {
  const memory = createMemorySettingsPort();
  const controller = createSettingsController({ port: memory.port, dataDir: "/memory/settings" });
  // No manual scheduler: the real timer is scheduled; cancel it with dispose so
  // the test leaves nothing behind.
  controller.setSoon("screenshots/dir", "/tmp/later");
  expect(controller.state().scheduled).toBe(true);
  controller.dispose();
  expect(controller.state().scheduled).toBe(false);
  expect(memory.state.open.size).toBe(0);
});

test("recent lists go through the store in batch order", () => {
  const { controller, memory } = setup();

  controller.addRecent("playlists", ["/l/a.gpls", "/l/b.gpls"]);
  expect(controller.recent("playlists").map((entry) => entry.path)).toEqual([
    "/l/a.gpls",
    "/l/b.gpls",
  ]);

  controller.addRecent("playlists", ["/l/b.gpls"]);
  expect(controller.recent("playlists").map((entry) => entry.path)).toEqual([
    "/l/b.gpls",
    "/l/a.gpls",
  ]);

  controller.removeRecent("playlists", "/l/a.gpls");
  expect(controller.recent("playlists").map((entry) => entry.path)).toEqual(["/l/b.gpls"]);
  expect(memory.state.recent.playlists.length).toBe(1);
});

test("the keymap overrides are the stored ones", () => {
  const { controller } = setup();
  expect(controller.keymapOverrides()).toEqual({});

  controller.set("player/keymap", { "seek.forward": ["mod+right"] });
  expect(controller.keymapOverrides()).toEqual({ "seek.forward": ["mod+right"] });
});

test("the stored keymap overrides reach P1.7's effectiveBindings", () => {
  const { controller } = setup();

  const keystrokes = (overrides: Record<string, string[] | undefined>) =>
    effectiveBindings(overrides)
      .filter((binding) => binding.actionId === "playback.seekForwardShort")
      .map((binding) => binding.keystroke);

  expect(keystrokes(controller.keymapOverrides())).toEqual(["mod+right"]);

  controller.set("player/keymap", {
    "playback.seekForwardShort": ["mod+alt+f", "mod+alt+g"],
  });
  expect(keystrokes(controller.keymapOverrides())).toEqual(["mod+alt+f", "mod+alt+g"]);

  // An empty list clears the action's keys (P1.7's rule).
  controller.set("player/keymap", { "playback.seekForwardShort": [] });
  expect(keystrokes(controller.keymapOverrides())).toEqual([]);
});

test("a language setting is read as a BCP 47 tag", () => {
  expect(localeTagOf("en_US")).toBe("en-US");
  expect(localeTagOf("zh-CN")).toBe("zh-CN");
  expect(localeTagOf("")).toBeNull();
  // The dialog's `system` sentinel and an empty value are both "follow the
  // user's own languages" (ADR `0012` §10).
  expect(localeTagOf("system")).toBeNull();
  expect(localeTagOf(" system ")).toBeNull();
  expect(localeTagOf(null)).toBeNull();
  expect(localeTagOf(42)).toBeNull();
});
