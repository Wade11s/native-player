// The recent lists (P1.9, issue #15): existence answers, pruning, and the
// click routes.
//
// Existence is injected, so no test stats the real filesystem: a path is "there"
// only if the test says so.
import { expect, test } from "nsh/test";
import { setLocale } from "nsh/i18n";

import { createMemoryPlaylistPort, createMemorySettingsPort, documentWith } from "./memoryPorts";
import { createRecentLists } from "./recentLists";
import { createPlaylistSession } from "./playlistSession";
import { createSettingsController } from "./settingsController";
import type { PlaylistOpenResult } from "./types";

function setup(existing: string[]) {
  const memory = createMemorySettingsPort();
  const settings = createSettingsController({
    port: memory.port,
    dataDir: "/memory/settings",
    debounceMs: 0,
  });

  const notices: string[] = [];
  const opened: string[] = [];

  const lists = createRecentLists({
    settings,
    fileExists: (path) => existing.includes(path),
    notify: (notice) => notices.push(`${notice.kind}: ${notice.message}`),
    openVideoPath: (path) => {
      opened.push(path);
    },
  });

  return { lists, settings, notices, opened, memory };
}

test("the lists start empty and add newest first", () => {
  const { lists } = setup(["/media/a.mp4", "/media/b.mp4"]);

  expect(lists.state().videos).toEqual([]);

  lists.add("videos", "/media/a.mp4");
  lists.add("videos", "/media/b.mp4");

  expect(lists.state().videos.map((entry) => entry.path)).toEqual([
    "/media/b.mp4",
    "/media/a.mp4",
  ]);
  expect(lists.state().videos[0].exists).toBe(true);
});

test("a batch keeps the batch's order at the front and deduplicates", () => {
  const { lists } = setup(["/media/a.mp4", "/media/b.mp4", "/media/c.mp4"]);

  lists.addBatch("videos", ["/media/a.mp4", "/media/b.mp4"]);
  expect(lists.state().videos.map((entry) => entry.path)).toEqual([
    "/media/a.mp4",
    "/media/b.mp4",
  ]);

  lists.addBatch("videos", ["/media/c.mp4", "/media/a.mp4"]);
  expect(lists.state().videos.map((entry) => entry.path)).toEqual([
    "/media/c.mp4",
    "/media/a.mp4",
    "/media/b.mp4",
  ]);
});

test("a missing entry is shown dimmed, never pruned by a render", () => {
  const { lists } = setup(["/media/a.mp4"]);

  lists.addBatch("videos", ["/media/a.mp4", "/media/gone.mp4"]);

  expect(lists.state().videos.map((entry) => [entry.path, entry.exists])).toEqual([
    ["/media/a.mp4", true],
    ["/media/gone.mp4", false],
  ]);
});

test("picking a missing entry prunes it and says so instead of opening it", async () => {
  const { lists, notices, opened } = setup(["/media/a.mp4"]);
  lists.addBatch("videos", ["/media/a.mp4", "/media/gone.mp4"]);

  await lists.activate("videos", "/media/gone.mp4");

  expect(opened).toEqual([]);
  expect(notices.join("|")).toContain("File missing: /media/gone.mp4");
  expect(lists.state().videos.map((entry) => entry.path)).toEqual(["/media/a.mp4"]);
});

test("the missing-entry notice is translated, not a compiled-in English string", async () => {
  const { lists, notices, opened } = setup(["/media/a.mp4"]);
  lists.addBatch("videos", ["/media/a.mp4", "/media/gone.mp4"]);

  try {
    setLocale("zh-CN");
    await lists.activate("videos", "/media/gone.mp4");

    // `notices.missingFile` in `locales/zh-CN.yml`.
    expect(notices.join("|")).toContain("文件不存在: /media/gone.mp4");
    expect(opened).toEqual([]);
    expect(lists.state().videos.map((entry) => entry.path)).toEqual(["/media/a.mp4"]);
  } finally {
    setLocale("en-US");
  }
});

test("the missing-entry notice can be supplied as a port", async () => {
  const memory = createMemorySettingsPort();
  const settings = createSettingsController({
    port: memory.port,
    dataDir: "/memory/settings",
    debounceMs: 0,
  });
  const notices: string[] = [];
  const lists = createRecentLists({
    settings,
    fileExists: () => false,
    notify: (notice) => notices.push(notice.message),
    texts: { missingFile: (path) => `Gone: ${path}` },
  });

  lists.add("videos", "/media/gone.mp4");
  await lists.activate("videos", "/media/gone.mp4");

  expect(notices).toEqual(["Gone: /media/gone.mp4"]);
});

test("picking an existing video opens it through the shell's intake", async () => {
  const { lists, opened } = setup(["/media/a.mp4"]);
  lists.add("videos", "/media/a.mp4");

  await lists.activate("videos", "/media/a.mp4");

  expect(opened).toEqual(["/media/a.mp4"]);
});

test("pruneMissing drops every missing entry and answers the count", () => {
  const { lists } = setup(["/media/a.mp4"]);
  lists.addBatch("videos", ["/media/a.mp4", "/media/gone.mp4", "/media/also-gone.mp4"]);

  expect(lists.pruneMissing("videos")).toBe(2);
  expect(lists.state().videos.map((entry) => entry.path)).toEqual(["/media/a.mp4"]);
});

test("a recent playlist goes through the dirty-guarded document session", async () => {
  const memory = createMemorySettingsPort();
  const settings = createSettingsController({
    port: memory.port,
    dataDir: "/memory/settings",
    debounceMs: 0,
  });

  const documents = new Map<string, PlaylistOpenResult>([
    ["/lists/a.gpls", documentWith("/lists/a.gpls", [{ uri: "/media/a.mp4" }])],
  ]);
  const playlist = createMemoryPlaylistPort(documents);
  const session = createPlaylistSession({
    panel: { pickPlaylist: async () => null, savePlaylist: async () => null },
    playlistPort: playlist.port,
    settings,
    prompt: async () => "discard",
  });

  const lists = createRecentLists({
    settings,
    fileExists: (path) => path.endsWith(".gpls"),
    session,
  });

  lists.add("playlists", "/lists/a.gpls");
  await lists.activate("playlists", "/lists/a.gpls");

  expect(session.state().currentPath).toBe("/lists/a.gpls");
  expect(session.state().videos.map((video) => video.uri)).toEqual(["/media/a.mp4"]);
  expect(session.isDirty()).toBe(false);
});
