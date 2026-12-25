// The bridge to `player-core`'s settings modules (P1.9, issue #15): the JSON
// translation, with an injected module object.
//
// The Rust modules answer JSON envelopes (`ext/player-core/src/settings/bridge.rs`);
// these tests feed the bridge the exact shapes that Rust produces and read the
// port's answers, including the ones that must never throw: a malformed answer
// and an `ok: false` envelope both become a readable failure.
import { expect, test } from "nsh/test";

import {
  emptyOpenResult,
  resolveDataDir,
  rustPlaylistPort,
  rustSettingsPort,
  type PlaylistSettingsModule,
  type SettingsStoreModule,
} from "./settingsBridge";
import type { PlaylistOpenResult } from "./types";

/** An in-memory `SettingsStore` module answering Rust's JSON. */
function fakeStore(defaults: Record<string, unknown> = { "video_defaults/rate": 1 }) {
  const stores = new Map<string, { settings: Record<string, unknown>; recent: Record<string, { path: string; opened_at: number }[]> }>();
  let next = 1;
  const snapshot = (handle: string): string => {
    const state = stores.get(handle);
    if (state === undefined) {
      return JSON.stringify({ ok: false, error: `no store ${handle}` });
    }
    return JSON.stringify({
      ok: true,
      dataDir: "/memory",
      path: "/memory/settings.json",
      settings: { ...defaults, ...state.settings },
      warning: null,
      recoveredFromCorrupt: false,
      corruptBackup: null,
    });
  };

  const module: SettingsStoreModule = {
    create(dataDir) {
      const handle = `fake-${next}`;
      next += 1;
      stores.set(handle, { settings: {}, recent: { videos: [], playlists: [] } });
      return handle;
    },
    snapshot,
    get(handle, key) {
      const state = stores.get(handle);
      return JSON.stringify({ ok: true, value: state?.settings[key] ?? defaults[key] ?? null });
    },
    set(handle, key, valueJson) {
      const state = stores.get(handle);
      if (state === undefined) return JSON.stringify({ ok: false, error: "no store" });
      state.settings[key] = JSON.parse(valueJson);
      return JSON.stringify({ ok: true, snapshot: JSON.parse(snapshot(handle)), error: null });
    },
    setMany(handle, patchJson) {
      const state = stores.get(handle);
      if (state === undefined) return JSON.stringify({ ok: false, error: "no store" });
      Object.assign(state.settings, JSON.parse(patchJson) as Record<string, unknown>);
      return JSON.stringify({ ok: true, snapshot: JSON.parse(snapshot(handle)), error: null });
    },
    reset(handle) {
      return JSON.stringify({ ok: true, snapshot: JSON.parse(snapshot(handle)), error: null });
    },
    recent(handle, kind) {
      return JSON.stringify({ ok: true, entries: stores.get(handle)?.recent[kind] ?? [] });
    },
    addRecent(handle, kind, itemsJson) {
      const items = JSON.parse(itemsJson) as { path: string; opened_at: number }[];
      stores.get(handle)?.recent[kind].unshift(...items);
      return JSON.stringify({ ok: true, entries: stores.get(handle)?.recent[kind] ?? [] });
    },
    removeRecent(handle, kind, path) {
      const state = stores.get(handle);
      if (state !== undefined) state.recent[kind] = state.recent[kind].filter((entry) => entry.path !== path);
      return JSON.stringify({ ok: true, entries: state?.recent[kind] ?? [] });
    },
    keymapOverrides(handle) {
      return JSON.stringify({ ok: true, overrides: stores.get(handle)?.settings["player/keymap"] ?? {} });
    },
    languageTag(handle) {
      const language = stores.get(handle)?.settings["player/language"];
      const followSystem = typeof language !== "string" || language === "" || language === "system";
      return JSON.stringify({ ok: true, tag: followSystem ? null : language.replace(/_/g, "-") });
    },
    resolveDataDir(explicit, env, host) {
      return explicit ?? env ?? host ?? "";
    },
    destroy(handle) {
      return stores.delete(handle);
    },
  };

  return module;
}

test("the snapshot is read as the object Rust answers", () => {
  const port = rustSettingsPort(fakeStore());
  const handle = port.create("/memory");
  const snapshot = port.snapshot(handle);

  expect(snapshot.dataDir).toBe("/memory");
  expect(snapshot.path).toBe("/memory/settings.json");
  expect(snapshot.settings["video_defaults/rate"]).toBe(1);
  expect(snapshot.warning).toBeNull();
  expect(snapshot.recoveredFromCorrupt).toBe(false);
  expect(port.get(handle, "video_defaults/rate")).toBe(1);
});

test("a write answers the new snapshot, and a rejected one the old", () => {
  const port = rustSettingsPort(fakeStore());
  const handle = port.create("/memory");

  const ok = port.set(handle, "video_defaults/rate", 2);
  expect(ok.ok).toBe(true);
  expect(ok.snapshot?.settings["video_defaults/rate"]).toBe(2);

  // Rust refuses the value and answers the unchanged snapshot.
  const refusing = fakeStore();
  refusing.set = (storeHandle) =>
    JSON.stringify({
      ok: false,
      snapshot: JSON.parse(refusing.snapshot(storeHandle)),
      error: "video_defaults/rate must be a number between 0.2 and 12",
    });
  const refusingPort = rustSettingsPort(refusing);
  const refusingHandle = refusingPort.create("/memory");
  const refused = refusingPort.set(refusingHandle, "video_defaults/rate", "fast");
  expect(refused.ok).toBe(false);
  expect(refused.error).toContain("between 0.2 and 12");
  expect(refused.snapshot?.settings["video_defaults/rate"]).toBe(1);
});

test("a malformed answer never throws: it reads as a warning snapshot", () => {
  const module = fakeStore();
  module.snapshot = () => "not json at all";
  const port = rustSettingsPort(module);
  const handle = port.create("/memory");

  const snapshot = port.snapshot(handle);
  expect(snapshot.warning).not.toBeNull();
  expect(snapshot.settings).toEqual({});
  expect(snapshot.recoveredFromCorrupt).toBe(false);

  module.set = () => "not json either";
  const failed = port.set(handle, "video_defaults/rate", 2);
  expect(failed.ok).toBe(false);
  expect(typeof failed.error).toBe("string");
});

test("recent entries translate opened_at to openedAt and back", () => {
  const module = fakeStore();
  const port = rustSettingsPort(module);
  const handle = port.create("/memory");

  const added = port.addRecent(handle, "playlists", [
    { path: "/l/a.gpls", openedAt: 11 },
    { path: "/l/b.gpls", openedAt: 22 },
  ]);

  expect(added).toEqual([
    { path: "/l/a.gpls", openedAt: 11 },
    { path: "/l/b.gpls", openedAt: 22 },
  ]);
  expect(port.recent(handle, "playlists")).toEqual(added);

  expect(port.removeRecent(handle, "playlists", "/l/a.gpls")).toEqual([
    { path: "/l/b.gpls", openedAt: 22 },
  ]);
});

test("the keymap overrides and the language tag default safely", () => {
  const port = rustSettingsPort(fakeStore());
  const handle = port.create("/memory");

  expect(port.keymapOverrides(handle)).toEqual({});
  expect(port.languageTag(handle)).toBeNull();

  port.set(handle, "player/keymap", { "seek.forward": ["mod+right"] });
  port.set(handle, "player/language", "zh_CN");

  expect(port.keymapOverrides(handle)).toEqual({ "seek.forward": ["mod+right"] });
  expect(port.languageTag(handle)).toBe("zh-CN");

  // The `system` sentinel means "follow the user's own languages", like "".
  port.set(handle, "player/language", "system");
  expect(port.languageTag(handle)).toBeNull();
});

test("the data directory precedence is explicit, then env, then host", () => {
  const module = fakeStore();

  expect(resolveDataDir("/cli", "/env", "/host", module)).toBe("/cli");
  expect(resolveDataDir(null, "/env", "/host", module)).toBe("/env");
  expect(resolveDataDir(null, null, "/host", module)).toBe("/host");
  expect(resolveDataDir(null, null, null, module)).toBeNull();
  expect(resolveDataDir("", "", "", module)).toBeNull();
});

test("opening a playlist reads Rust's pieces, and a failure answers an empty result", () => {
  const document: PlaylistOpenResult = {
    ...emptyOpenResult("/lists/a.gpls"),
    videos: [{ uri: "/media/a.mp4" }],
    overrides: { "video_defaults/rate": 1.5 },
    skippedRemoteCount: 1,
  };

  const module: PlaylistSettingsModule = {
    open: () => JSON.stringify(document),
    save: () => JSON.stringify({ ok: true, path: "/lists/a.gpls", baseDir: "/lists" }),
  };
  const port = rustPlaylistPort(module);

  const opened = port.open("/lists/a.gpls", {});
  expect(opened.ok).toBe(true);
  expect(opened.videos[0].uri).toBe("/media/a.mp4");
  expect(opened.skippedRemoteCount).toBe(1);

  const failing: PlaylistSettingsModule = {
    open: () => JSON.stringify({ ok: false, error: "invalid playlist" }),
    save: () => JSON.stringify({ ok: false, error: "read-only" }),
  };
  const failingPort = rustPlaylistPort(failing);

  const failed = failingPort.open("/lists/b.gpls", {});
  expect(failed.ok).toBe(false);
  expect(failed.error).toBe("invalid playlist");
  expect(failed.videos).toEqual([]);

  expect(failingPort.save("/lists/b.gpls", { videos: [], overrides: {}, gridState: {}, preserved: [], bookmarks: [], lists: [], windowState: null, snapshots: null }, {})).toEqual({
    ok: false,
    error: "read-only",
  });
});

test("saving sends the session and the globals as JSON", () => {
  const seen: { path: string; sessionJson: string; globalsJson: string }[] = [];
  const module: PlaylistSettingsModule = {
    open: () => "{}",
    save(path, sessionJson, globalsJson) {
      seen.push({ path, sessionJson, globalsJson });
      return JSON.stringify({ ok: true, path, baseDir: "/lists" });
    },
  };

  const result = rustPlaylistPort(module).save(
    "/lists/a.gpls",
    { videos: [{ uri: "/media/a.mp4" }], overrides: {}, gridState: {}, preserved: [], bookmarks: [], lists: [], windowState: null, snapshots: null },
    { "video_defaults/rate": 1.5 },
  );

  expect(result.ok).toBe(true);
  expect(seen.length).toBe(1);
  expect(JSON.parse(seen[0].sessionJson).videos[0].uri).toBe("/media/a.mp4");
  expect(JSON.parse(seen[0].globalsJson)["video_defaults/rate"]).toBe(1.5);
});
