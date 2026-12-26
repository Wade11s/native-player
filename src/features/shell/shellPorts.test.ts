import { expect, test } from "nsh/test";

import { createMemorySettingsPort } from "../settings/memoryPorts";

import { createEngineDecodeSessionDriver, jsonSettingsPort, playlistPanelFromPicker } from "./shellPorts";

test("jsonSettingsPort round-trips JSON text through SettingsPort typed values and handles refusals", () => {
  const base = createMemorySettingsPort().port;
  const handle = base.create("/tmp/np-shell-ports-test");
  const jp = jsonSettingsPort(base, handle);

  try {
    jp.set("player/decode_mode", JSON.stringify("software"));
    expect(jp.get("player/decode_mode")).toBe(JSON.stringify("software"));
    // Decode port expects JSON text; raw value from SettingsPort was the string.
    expect(base.get(handle, "player/decode_mode")).toBe("software");

    expect(jp.get("player/nonexistent_key_xyz")).toBe(null);

    const refusing = {
      ...base,
      get: () => {
        throw new Error("store closed");
      },
      set: () => {
        throw new Error("store closed");
      },
    };
    const bad = jsonSettingsPort(refusing, "");
    expect(bad.get("player/decode_mode")).toBe(null);
    expect(bad.set("player/decode_mode", JSON.stringify("auto"))).toBe(false);
  } finally {
    base.destroy(handle);
  }
});

test("playlistPanelFromPicker returns first path or null and forwards save name", async () => {
  const calls: string[] = [];
  const port = playlistPanelFromPicker({
    pickPlaylist: async () => ["/tmp/a.gpls", "/tmp/b.gpls"],
    savePlaylist: async (name) => {
      calls.push(name);
      return null;
    },
  });
  expect(await port.pickPlaylist()).toBe("/tmp/a.gpls");
  expect(await port.savePlaylist("Untitled.gpls")).toBe(null);
  expect(calls).toEqual(["Untitled.gpls"]);

  const empty = playlistPanelFromPicker({
    pickPlaylist: async () => [],
    savePlaylist: async () => null,
  });
  expect(await empty.pickPlaylist()).toBe(null);
});

test("production engine decode session driver handles empty plans without touching mpv", () => {
  const driver = createEngineDecodeSessionDriver();
  const snaps = driver.snapshots();
  expect(Array.isArray(snaps)).toBe(true);
  const run = driver.applyReloadPlan({ cells: [], extra_restore: [] });
  expect(run.cells).toEqual([]);
  expect(run.pending).toEqual([]);
});
