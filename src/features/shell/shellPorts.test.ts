import { expect, test } from "nsh/test";

import { createMemorySettingsPort } from "../settings/memoryPorts";

import {
  createEngineDecodeSessionDriver,
  createNativeKeymapFileDialogs,
  createZipSaveDialog,
  jsonSettingsPort,
  playlistPanelFromPicker,
} from "./shellPorts";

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

test("createZipSaveDialog preserves or appends .zip, returns null on cancel, and propagates errors", async () => {
  const calls: unknown[] = [];
  const dialog = createZipSaveDialog({
    saveFile: async (opts) => {
      calls.push(opts);
      return "/tmp/bundle";
    },
  });
  expect(await dialog.saveZipPath("support.zip")).toBe("/tmp/bundle.zip");
  expect(calls[0]).toMatchObject({
    title: "Save Support Bundle",
    fileName: "support.zip",
    filters: [{ name: "ZIP Archive", extensions: ["zip"] }],
  });

  const alreadyUpper = createZipSaveDialog({ saveFile: async () => "/tmp/report.ZIP" });
  expect(await alreadyUpper.saveZipPath("support.zip")).toBe("/tmp/report.ZIP");

  const cancelled = createZipSaveDialog({ saveFile: async () => null });
  expect(await cancelled.saveZipPath("support.zip")).toBe(null);

  const failing = createZipSaveDialog({ saveFile: async () => { throw new Error("denied"); } });
  await expect(failing.saveZipPath("support.zip")).rejects.toThrow("denied");
});

test("createNativeKeymapFileDialogs round-trips JSON text and handles cancel and fs errors", async () => {
  const files = new Map<string, string>();
  const dialogs = createNativeKeymapFileDialogs({
    fileDialog: {
      saveFile: async () => "/tmp/my-keymap",
      openFile: async () => "/tmp/my-keymap.json",
    },
    fs: {
      writeFile: async (path, data) => {
        files.set(path, data);
      },
      readFile: async (path) => {
        const text = files.get(path);
        if (text === undefined) throw new Error("ENOENT");
        return text;
      },
    },
  });

  const saved = await dialogs.saveTextFile("keymap.json", '{"format":"nativeplayer-keymap"}');
  expect(saved).toEqual({ ok: true, path: "/tmp/my-keymap.json" });
  expect(await dialogs.openTextFile()).toEqual({
    ok: true,
    path: "/tmp/my-keymap.json",
    text: '{"format":"nativeplayer-keymap"}',
  });

  const cancelled = createNativeKeymapFileDialogs({
    fileDialog: {
      saveFile: async () => null,
      openFile: async () => null,
    },
    fs: {
      writeFile: async () => { throw new Error("should not write"); },
      readFile: async () => { throw new Error("should not read"); },
    },
  });
  expect(await cancelled.saveTextFile("keymap.json", "{}")).toEqual({ ok: false });
  expect(await cancelled.openTextFile()).toEqual({ ok: false });

  const brokenFs = createNativeKeymapFileDialogs({
    fileDialog: {
      saveFile: async () => "/tmp/fail.json",
      openFile: async () => "/tmp/missing.json",
    },
    fs: {
      writeFile: async () => { throw new Error("disk full"); },
      readFile: async () => { throw new Error("ENOENT"); },
    },
  });
  const saveErr = await brokenFs.saveTextFile("keymap.json", "{}");
  expect(saveErr.ok).toBe(false);
  expect(saveErr.error).toContain("disk full");
  const openErr = await brokenFs.openTextFile();
  expect(openErr.ok).toBe(false);
  expect(openErr.error).toContain("ENOENT");
});
