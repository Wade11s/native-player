// The playlist document session (P1.9, issue #15): the dirty baseline, Save /
// Save As, the dirty-guarded Open and Quit.
//
// Every port is in memory (`./memoryPorts`): no panel opens, no file is
// written, nothing is quit. The tests prove the rules the issue names:
//
// - a 200 ms position tick never makes the document dirty;
// - changing a setting and changing it back is not a change;
// - a cancelled Save Panel (or a failed write) aborts the pending open/quit
//   with the dirty document untouched;
// - a clean open resets the baseline after the document is applied, so a clean
//   file never opens dirty;
// - Quit runs the guard once and calls `Application.quit` (injected) once.
import { expect, test } from "nsh/test";

import { createMemoryPlaylistPort, createMemorySettingsPort, documentWith } from "./memoryPorts";
import { createPlaylistSession, ensureGplsExtension, sanitizeFileName } from "./playlistSession";
import { createSettingsController, type SettingsController } from "./settingsController";
import type { PlaylistPort, SettingsPort } from "./settingsBridge";
import type { PlaylistOpenResult, UnsavedPromptOutcome } from "./types";

/** A scripted prompt with its call count. */
function promptOf(answers: UnsavedPromptOutcome[]) {
  const calls: string[] = [];
  return {
    calls,
    prompt: async (request: { title: string; description: string }) => {
      calls.push(request.title);
      return answers[Math.min(calls.length - 1, answers.length - 1)] ?? "cancel";
    },
  };
}

/** A recording panel. */
function panelOf(answers: { playlist?: (string | null)[]; save?: (string | null)[] }) {
  const playlistCalls: number[] = [];
  const saveCalls: string[] = [];
  return {
    playlistCalls,
    saveCalls,
    panel: {
      async pickPlaylist() {
        const index = playlistCalls.length;
        playlistCalls.push(index);
        const answer = answers.playlist ?? [];
        return answer[Math.min(index, answer.length - 1)] ?? null;
      },
      async savePlaylist(defaultName: string) {
        const index = saveCalls.length;
        saveCalls.push(defaultName);
        const answer = answers.save ?? [];
        return answer[Math.min(index, answer.length - 1)] ?? null;
      },
    },
  };
}

interface Harness {
  settings: SettingsController;
  settingsState: ReturnType<typeof createMemorySettingsPort>["state"];
  playlist: ReturnType<typeof createMemoryPlaylistPort>;
  panel: ReturnType<typeof panelOf>;
  prompt: ReturnType<typeof promptOf>;
  notices: string[];
  quitCalls: number[];
  opened: string[];
  saved: { path: string; isNew: boolean }[];
  session: ReturnType<typeof createPlaylistSession>;
}

function harness(options: {
  documents?: { path: string; result: PlaylistOpenResult }[];
  panelAnswers?: { playlist?: (string | null)[]; save?: (string | null)[] };
  promptAnswers?: UnsavedPromptOutcome[];
  initialSettings?: Record<string, unknown>;
  positions?: Record<string, number>;
  playlistPort?: PlaylistPort;
}): Harness {
  const memory = createMemorySettingsPort();
  const settings = createSettingsController({
    port: memory.port,
    dataDir: "/memory/settings",
    debounceMs: 0,
    notify: () => {},
  });

  for (const [key, value] of Object.entries(options.initialSettings ?? {})) {
    settings.set(key, value);
  }

  const documents = new Map<string, PlaylistOpenResult>();
  for (const document of options.documents ?? []) {
    documents.set(document.path, document.result);
  }

  const playlist = createMemoryPlaylistPort(documents);
  const panel = panelOf(options.panelAnswers ?? {});
  const prompt = promptOf(options.promptAnswers ?? ["cancel"]);
  const notices: string[] = [];
  const quitCalls: number[] = [];
  const opened: string[] = [];
  const saved: { path: string; isNew: boolean }[] = [];

  const session = createPlaylistSession({
    panel: panel.panel,
    playlistPort: options.playlistPort ?? playlist.port,
    settings,
    notify: (notice) => notices.push(`${notice.kind}: ${notice.message}`),
    prompt: prompt.prompt,
    snapshotPositions: () => options.positions ?? {},
    quit: () => quitCalls.push(quitCalls.length),
    onOpened: (path) => opened.push(path),
    onSaved: (path, isNew) => saved.push({ path, isNew }),
  });

  return {
    settings,
    settingsState: memory.state,
    playlist,
    panel,
    prompt,
    notices,
    quitCalls,
    opened,
    saved,
    session,
  };
}

test("playback position ticks do not change the document", async () => {
  const h = harness({
    panelAnswers: { save: ["/lists/new.gpls"] },
  });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);
  expect(await h.session.save()).toMatchObject({ ok: true });
  expect(h.session.isDirty()).toBe(false);

  for (let tick = 0; tick < 50; tick += 1) {
    h.session.notePlaybackTick();
  }

  expect(h.session.isDirty()).toBe(false);
  expect(h.session.state().revision).toBe(h.session.state().savedRevision);
});

test("resetting an override is what returns to the baseline, not writing the default", async () => {
  const h = harness({});
  h.session.setOverride("video_defaults/rate", 1.5);
  expect(h.session.isDirty()).toBe(true);

  // Writing the default value is a real change: the file would then store
  // `video_defaults.rate = 1`, which is not the document as it was opened.
  h.session.setOverride("video_defaults/rate", 1);
  expect(h.session.isDirty()).toBe(true);

  h.session.resetOverride("video_defaults/rate");
  expect(h.session.isDirty()).toBe(false);
});

test("a structural change dirties the document and its revert cleans it", async () => {
  const h = harness({});
  const before = h.session.state().videos;

  h.session.setVideos([{ uri: "/media/a.mp4" }]);
  expect(h.session.isDirty()).toBe(true);

  h.session.setVideos(before);
  expect(h.session.isDirty()).toBe(false);
});

test("a grid change dirties the document", async () => {
  const h = harness({});
  h.session.setGridState({ mode: "fixed", rows: 2 });
  expect(h.session.isDirty()).toBe(true);
  h.session.setGridState({});
  expect(h.session.isDirty()).toBe(false);
});

test("an untitled save asks for a name from the first video and keeps the dirty state on cancel", async () => {
  const h = harness({
    panelAnswers: { save: [null] },
    positions: { "/media/a.mp4": 12_500 },
  });
  h.session.setVideos([{ uri: "/media/a.mp4", title: "Clip: one" }]);
  h.settings.set("playlist/save_position", true);

  const result = await h.session.save();

  expect(result).toEqual({ ok: false, cancelled: true });
  expect(h.panel.saveCalls).toEqual(["Clip- one.gpls"]);
  expect(h.playlist.saves.length).toBe(0);
  expect(h.session.isDirty()).toBe(true);
  expect(h.session.state().currentPath).toBeNull();
});

test("a save writes the document, clears the baseline and reports the path", async () => {
  const h = harness({
    panelAnswers: { save: ["/lists/new.gpls"] },
    positions: { "/media/a.mp4": 9_000 },
  });
  h.session.setVideos([{ uri: "/media/a.mp4" }, { uri: "/media/b.mp4" }]);
  h.session.setOverride("video_defaults/rate", 1.5);
  h.settings.set("playlist/save_position", true);

  const result = await h.session.save();

  expect(result.ok).toBe(true);
  expect(h.panel.saveCalls).toEqual(["a.gpls"]);
  expect(h.playlist.saves.length).toBe(1);
  expect(h.playlist.saves[0].path).toBe("/lists/new.gpls");
  expect(h.playlist.saves[0].session.overrides).toEqual({ "video_defaults/rate": 1.5 });
  expect(h.playlist.saves[0].session.videos[0].current_position).toBe(9_000);
  expect(
    h.playlist.saves[0].session.videos[1].current_position,
  ).toBeUndefined();

  expect(h.session.state().currentPath).toBe("/lists/new.gpls");
  expect(h.session.state().baseDir).toBe("/lists");
  expect(h.session.isDirty()).toBe(false);
  expect(h.saved).toEqual([{ path: "/lists/new.gpls", isNew: true }]);
});

test("positions are not snapshotted when save_position is off", async () => {
  const h = harness({
    panelAnswers: { save: ["/lists/new.gpls"] },
    positions: { "/media/a.mp4": 9_000 },
  });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);

  await h.session.save();

  expect(h.playlist.saves[0].session.videos[0].current_position).toBeUndefined();
});

test("a second save writes to the current path without asking", async () => {
  const h = harness({ panelAnswers: { save: ["/lists/new.gpls"] } });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);
  await h.session.save();

  h.session.setVideos([{ uri: "/media/a.mp4" }, { uri: "/media/b.mp4" }]);
  expect(await h.session.save()).toMatchObject({ ok: true });

  expect(h.panel.saveCalls.length).toBe(1);
  expect(h.playlist.saves[1].path).toBe("/lists/new.gpls");
  expect(h.saved.length).toBe(2);
  expect(h.saved[1].isNew).toBe(false);
});

test("Save As always asks, even with a current path", async () => {
  const h = harness({ panelAnswers: { save: ["/lists/new.gpls", "/lists/copy.gpls"] } });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);
  await h.session.save();

  const result = await h.session.saveAs();

  expect(result.ok).toBe(true);
  expect(h.panel.saveCalls.length).toBe(2);
  expect(h.session.state().currentPath).toBe("/lists/copy.gpls");
});

test("a failed save keeps the document dirty and reports the error", async () => {
  const h = harness({ panelAnswers: { save: ["/lists/new.gpls"] } });
  h.playlist.saveError = "read-only volume";
  h.session.setVideos([{ uri: "/media/a.mp4" }]);

  const result = await h.session.save();

  expect(result.ok).toBe(false);
  expect(result.error).toBe("read-only volume");
  expect(h.session.state().currentPath).toBeNull();
  expect(h.session.isDirty()).toBe(true);
  expect(h.notices.join("|")).toContain("read-only volume");
});

test("opening a clean document asks the panel and resets the baseline after applying", async () => {
  const document = documentWith(
    "/lists/a.gpls",
    [{ uri: "/media/a.mp4" }],
    { "video_defaults/rate": 1.5 },
    { skippedRemoteCount: 2 },
  );
  const h = harness({
    documents: [{ path: "/lists/a.gpls", result: document }],
    panelAnswers: { playlist: ["/lists/a.gpls"] },
  });

  const result = await h.session.open();

  expect(result.ok).toBe(true);
  expect(h.opened).toEqual(["/lists/a.gpls"]);
  expect(h.session.state().currentPath).toBe("/lists/a.gpls");
  expect(h.session.state().overrides).toEqual({ "video_defaults/rate": 1.5 });
  expect(h.session.isDirty()).toBe(false);
  expect(h.notices.join("|")).toContain("2 network/streaming entries");
});

test("a dirty document cancels Open before the panel opens", async () => {
  const h = harness({
    panelAnswers: { playlist: ["/lists/a.gpls"] },
    promptAnswers: ["cancel"],
  });
  h.session.setVideos([{ uri: "/media/unsaved.mp4" }]);

  const result = await h.session.open();

  expect(result).toEqual({ ok: false, cancelled: true });
  expect(h.panel.playlistCalls.length).toBe(0);
  expect(h.session.state().currentPath).toBeNull();
  expect(h.session.isDirty()).toBe(true);
});

test("Discard opens the file: the old document is replaced", async () => {
  const document = documentWith("/lists/a.gpls", [{ uri: "/media/a.mp4" }]);
  const h = harness({
    documents: [{ path: "/lists/a.gpls", result: document }],
    panelAnswers: { playlist: ["/lists/a.gpls"] },
    promptAnswers: ["discard"],
  });
  h.session.setVideos([{ uri: "/media/unsaved.mp4" }]);

  const result = await h.session.open();

  expect(result.ok).toBe(true);
  expect(h.session.state().videos.map((video) => video.uri)).toEqual(["/media/a.mp4"]);
  expect(h.session.isDirty()).toBe(false);
});

test("Save from the prompt completes the open", async () => {
  const document = documentWith("/lists/b.gpls", [{ uri: "/media/b.mp4" }]);
  const h = harness({
    documents: [{ path: "/lists/b.gpls", result: document }],
    panelAnswers: { playlist: ["/lists/b.gpls"], save: ["/lists/unsaved.gpls"] },
    promptAnswers: ["save"],
  });
  h.session.setVideos([{ uri: "/media/unsaved.mp4" }]);

  const result = await h.session.open();

  expect(result.ok).toBe(true);
  expect(h.playlist.saves[0].path).toBe("/lists/unsaved.gpls");
  expect(h.session.state().currentPath).toBe("/lists/b.gpls");
});

test("a cancelled Save Panel aborts the open with nothing written", async () => {
  const document = documentWith("/lists/b.gpls", [{ uri: "/media/b.mp4" }]);
  const h = harness({
    documents: [{ path: "/lists/b.gpls", result: document }],
    panelAnswers: { playlist: ["/lists/b.gpls"], save: [null] },
    promptAnswers: ["save"],
  });
  h.session.setVideos([{ uri: "/media/unsaved.mp4" }]);

  const result = await h.session.open();

  expect(result).toEqual({ ok: false, cancelled: true });
  expect(h.playlist.saves.length).toBe(0);
  expect(h.panel.playlistCalls.length).toBe(0);
  expect(h.session.state().currentPath).toBeNull();
  expect(h.session.state().videos.map((video) => video.uri)).toEqual(["/media/unsaved.mp4"]);
});

test("opening a known path from the recent list is dirty-guarded too", async () => {
  const document = documentWith("/lists/a.gpls", [{ uri: "/media/a.mp4" }]);
  const h = harness({
    documents: [{ path: "/lists/a.gpls", result: document }],
    promptAnswers: ["cancel", "discard"],
  });
  h.session.setVideos([{ uri: "/media/unsaved.mp4" }]);

  const blocked = await h.session.openPath("/lists/a.gpls");
  expect(blocked.ok).toBe(false);
  expect(h.session.state().videos.map((video) => video.uri)).toEqual(["/media/unsaved.mp4"]);

  const allowed = await h.session.openPath("/lists/a.gpls");
  expect(allowed.ok).toBe(true);
  expect(h.session.state().videos.map((video) => video.uri)).toEqual(["/media/a.mp4"]);
});

test("Quit runs the guard once and quits once, and a second signal is a no-op", async () => {
  const h = harness({
    panelAnswers: { save: ["/lists/quit.gpls"] },
    promptAnswers: ["save"],
  });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);

  await h.session.requestQuit();
  await h.session.requestQuit();
  await h.session.requestClose();

  expect(h.quitCalls.length).toBe(1);
  expect(h.prompt.calls.length).toBe(1);
  expect(h.playlist.saves.length).toBe(1);
});

test("Cancel on Quit keeps the app running and the document dirty", async () => {
  const h = harness({ promptAnswers: ["cancel"] });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);

  await h.session.requestQuit();

  expect(h.quitCalls.length).toBe(0);
  expect(h.session.isDirty()).toBe(true);
});

test("the discard mode quits without saving or asking", async () => {
  const h = harness({ initialSettings: { "playlist/unsaved_changes": "discard" } });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);

  await h.session.requestQuit();

  expect(h.quitCalls.length).toBe(1);
  expect(h.prompt.calls.length).toBe(0);
  expect(h.playlist.saves.length).toBe(0);
});

test("auto_save_discard saves a titled dirty document before quitting", async () => {
  const h = harness({
    panelAnswers: { save: ["/lists/auto.gpls"] },
    initialSettings: { "playlist/unsaved_changes": "auto_save_discard" },
  });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);
  await h.session.save();

  h.session.setVideos([{ uri: "/media/a.mp4" }, { uri: "/media/b.mp4" }]);
  await h.session.requestQuit();

  expect(h.playlist.saves.length).toBe(2);
  expect(h.prompt.calls.length).toBe(0);
  expect(h.quitCalls.length).toBe(1);
});

test("closing the playlist with Discard leaves an empty, clean document", async () => {
  const h = harness({ promptAnswers: ["discard"] });
  h.session.setVideos([{ uri: "/media/a.mp4" }]);
  h.session.setOverride("playlist/save_position", true);

  expect(await h.session.closePlaylist()).toBe(true);

  expect(h.session.state().videos).toEqual([]);
  expect(h.session.state().overrides).toEqual({});
  expect(h.session.state().currentPath).toBeNull();
  expect(h.session.isDirty()).toBe(false);
});

test("the save name is built from the first video and made safe", () => {
  const h = harness({});
  h.session.setVideos([{ uri: "/media/holiday/clip.mp4" }]);
  expect(h.session.defaultSaveName()).toBe("clip.gpls");

  h.session.setVideos([{ uri: "/media/a.mp4", title: "A/B: C" }]);
  expect(h.session.defaultSaveName()).toBe("A-B- C.gpls");

  h.session.setVideos([]);
  expect(h.session.defaultSaveName()).toBe("Untitled.gpls");
});

test("file names and extensions are normalized", () => {
  expect(sanitizeFileName("clip.mp4")).toBe("clip");
  expect(sanitizeFileName("a/b:c")).toBe("a-b-c");
  expect(sanitizeFileName("   ")).toBe("Untitled");
  expect(ensureGplsExtension("/lists/a")).toBe("/lists/a.gpls");
  expect(ensureGplsExtension("/lists/a.GPLS")).toBe("/lists/a.GPLS");
});

test("the controller's globals are what the document port receives", async () => {
  const h = harness({ panelAnswers: { save: ["/lists/a.gpls"] } });
  h.settings.set("video_defaults/rate", 1.75);
  h.session.setVideos([{ uri: "/media/a.mp4" }]);

  await h.session.save();

  expect(h.playlist.saves[0].globals["video_defaults/rate"]).toBe(1.75);
});
