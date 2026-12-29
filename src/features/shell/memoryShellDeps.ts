// In-memory `ShellDeps` for headless tests and `AppShellPreview.tsx` ONLY.
//
// Never imported by `App.tsx`, `AppShell.tsx` or `shellDeps.ts` (ADR `0028` §2).
// Every OS-global port (settings, panels, bookmarks, Checkup probes, clipboard,
// finder, folder, update fetcher/openUrl, Now Playing native centers, legacy
// scan, intake panels, engine commands, Trash, process quit) is a memory port or
// recording spy. `probeText()` reads signals so `<Text>` bindings in the app VM
// redraw with the exact call log — tests never rely on cross-VM spy objects.

import { setColorScheme, signal } from "nsh";

import { createRustBookmarkFormat } from "../bookmarks";
import { createMemoryBookmarkPort } from "../bookmarks/memoryBookmarkPort";

import { createRustDecodingBridge, MemorySessionDriver } from "../decoding";
import type { SessionSnapshotWire } from "../decoding";

import { FAKE_DISPLAYS, fakeDiagnostics } from "../diagnostics/fakes";

import { createMemoryMediaSessionPort } from "../mediaSession/memoryMediaSessionPort";

import { createRustGridTemplatePort } from "../gridTemplates";

import { createMemoryLegacyImportPort } from "../settingsImport/memoryPort";

import { createMemoryPlaylistPort, createMemorySettingsPort } from "../settings/memoryPorts";
import type { SettingsPort } from "../settings/settingsBridge";

import { createRustUpdateBridge, MemoryOpenUrlPort, MemoryUpdateSettingsPort } from "../updates";

import { InMemoryPlaybackBridge } from "../playback/InMemoryPlaybackBridge";

import type { KeymapBindingPort, KeymapFileDialogs } from "../shortcuts";

import type { ShellDeps } from "./shellDeps";

const DEMO_CELLS = [
  { cell: "cell-a", uri: "/tmp/np-shell-demo/movie-a.mp4" },
  { cell: "cell-b", uri: "/tmp/np-shell-demo/movie-b.mp4" },
];

const MEM_SESSIONS: SessionSnapshotWire[] = [
  {
    id: "cell-a",
    position_ms: 12_000,
    duration_ms: 120_000,
    playback: "playing",
    volume_percent: 100,
    volume_max_percent: 100,
    muted: false,
    rate: 1,
    loop_start_ms: null,
    loop_end_ms: null,
    aspect_override: null,
  },
];

export function createMemoryShellDeps(): ShellDeps {
  const revision = signal(0);
  const log: string[] = [];
  let openHandles = 0;

  const record = (entry: string): void => {
    log.push(entry);
    if (log.length > 60) log.shift();
    revision.update((r) => r + 1);
  };

  const innerSettings: SettingsPort = createMemorySettingsPort().port;
  const trackingSettings: SettingsPort = {
    ...innerSettings,
    create(dataDir: string): string {
      const h = innerSettings.create(dataDir);
      openHandles += 1;
      return h;
    },
    destroy(handle: string): void {
      innerSettings.destroy(handle);
      openHandles = Math.max(0, openHandles - 1);
    },
  };

  const playlistMem = createMemoryPlaylistPort(new Map());
  const bookmarkMem = createMemoryBookmarkPort();
  const mediaPort = createMemoryMediaSessionPort();
  const legacyMem = createMemoryLegacyImportPort({ candidates: [], settingsExists: true });
  const { module: fakeDiag } = fakeDiagnostics();
  const updateSettings = new MemoryUpdateSettingsPort();
  const openUrlMem = new MemoryOpenUrlPort();
  let fetches = 0;

  let keymapBound = false;
  let keymapSize = 0;

  const keymapBinding: KeymapBindingPort = {
    bind() {
      keymapBound = true;
      keymapSize = 37;
      record("keymap:bind");
    },
    unbind() {
      keymapBound = false;
      keymapSize = 0;
      record("keymap:unbind");
    },
    resume() {
      keymapBound = true;
      record("keymap:resume");
    },
    isBound: () => keymapBound,
    size: () => keymapSize,
  };

  const keymapFileDialogs: KeymapFileDialogs = {
    saveTextFile: async (_defaultName: string, text: string) => {
      record(`keymapSave:${text.length}`);
      return { ok: true, path: "/tmp/np-shell-memory/keymap.json" };
    },
    openTextFile: async () => {
      record("keymapOpen");
      return { ok: false, error: "no file chosen in memory shell" };
    },
  };

  const deps: ShellDeps = {
    dataDir: `/tmp/np-shell-mem-${crypto.randomUUID()}`,
    settingsPort: trackingSettings,
    playlistPort: playlistMem.port,
    playlistPanel: {
      pickPlaylist: async () => {
        record("panel:pickPlaylist");
        return null;
      },
      savePlaylist: async (name: string) => {
        record(`panel:savePlaylist:${name}`);
        return null;
      },
    },
    unsavedPrompt: async () => {
      record("unsavedPrompt:cancel");
      return "cancel";
    },

    bookmarksPort: bookmarkMem.port,
    bookmarkFormat: createRustBookmarkFormat(),
    bookmarkCells: () => DEMO_CELLS,
    bookmarkPositionMs: () => 15_000,

    gridTemplatePort: createRustGridTemplatePort(),

    decodeBridge: createRustDecodingBridge(),
    decodeSessions: new MemorySessionDriver(MEM_SESSIONS),

    updateBridge: createRustUpdateBridge(),
    updateSettings,
    manifestFetcher: {
      fetchManifest: () => {
        fetches += 1;
        record(`update:fetch#${fetches}`);
        return Promise.resolve({
          version: "0.2.0",
          tag: "v0.2.0",
          notes_url: "https://github.com/Wade11s/native-player/releases/tag/v0.2.0",
          notes: "## Added\n\n- Shell integration.",
          macos_arm64: {
            url: "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-arm64.dmg",
            sha256: "a".repeat(64),
          },
        });
      },
    },
    openUrl: {
      open: async (url: string) => {
        openUrlMem.open(url);
        record(`openUrl:${url}`);
      },
    },

    diagnostics: fakeDiag,
    checkupClipboard: {
      writeText: (text: string) => {
        record(`checkupCopy:${text.length}`);
      },
    },
    checkupSaveDialog: {
      saveZipPath: async (defaultName: string) => {
        record(`checkupSave:${defaultName}`);
        return "/tmp/np-shell-memory/support-bundle.zip";
      },
    },
    checkupFinder: {
      revealInFinder: (path: string) => {
        record(`reveal:${path}`);
      },
    },
    checkupFolder: {
      openFolder: (path: string) => {
        record(`openFolder:${path}`);
      },
    },
    checkupDisplays: () => FAKE_DISPLAYS,

    keymapBinding,
    keymapFileDialogs,

    mediaSessionPort: {
      ...mediaPort,
      create: (config) => {
        record("media:create");
        return mediaPort.create(config);
      },
      setEnabled: (handle, enabled) => {
        record(`media:setEnabled:${enabled}`);
        return mediaPort.setEnabled(handle, enabled);
      },
      refresh: (handle) => {
        record("media:refresh");
        return mediaPort.refresh(handle);
      },
    },
    mediaSessionNative: false,

    legacyImportPort: legacyMem.port,
    startLegacyImportOnLaunch: false,

    installLogging: () => {
      record("installLogging");
    },
    logStartup: () => {
      record("logStartup");
    },
    intake: {
      openFiles: async () => {
        record("intake:files");
        return { placements: [{ uri: DEMO_CELLS[0].uri }], notices: [] };
      },
      openFolder: async () => {
        record("intake:folder");
        return { placements: [{ uri: DEMO_CELLS[0].uri }, { uri: DEMO_CELLS[1].uri }], notices: [] };
      },
      // A canvas drop (issue #85): the same synthetic placement shape the Rust
      // planner writes, recorded with where it would land and how. No file is
      // stat-ed and no mpv source is created — the memory bridge only simulates.
      openDroppedPaths: async (paths, options) => {
        record(`intake:drop:${paths.length}:${options.targetCellId ?? "none"}:${options.dropAction}`);
        return {
          placements: paths
            .filter((path) => !/^https?:/i.test(path))
            .map((uri) => ({ uri })),
          notices: [],
          skipped: [],
        };
      },
    },
    // The canvas's simulation: no `player-core` import, no file, no mpv.
    playback: new InMemoryPlaybackBridge(),
    playbackConfig: { silent: true, autoOpenTestClips: 0, autoOpenPlaylistPath: null },
    seekAbsolute: (cellId: string, positionMs: number, exact: boolean) => {
      record(`seek:${cellId}@${positionMs}:${exact ? "exact" : "fast"}`);
    },
    audio: {
      setMuted: (muted: boolean) => {
        record(`audio:muted=${muted}`);
      },
      setVolumePercent: (percent: number) => {
        record(`audio:volume=${percent}`);
      },
    },
    engine: {
      play: (id: string) => record(`engine:play:${id}`),
      pause: (id: string) => record(`engine:pause:${id}`),
      togglePause: (id: string) => record(`engine:togglePause:${id}`),
      seekRelative: (id: string, deltaMs: number) => record(`engine:seek:${id}:${deltaMs}`),
    },
    closeAllCells: () => record("closeAllCells"),
    reopenClosedVideo: () => record("reopenClosedVideo"),
    applyColorScheme: (scheme) => setColorScheme(scheme),
    applyLocale: (tag: string | null) => {
      record(`applyLocale:${tag ?? "null"}`);
    },
    applyLanguageSetting: (setting: string) => {
      record(`applyLanguage:${setting}`);
    },
    quitApp: () => {
      record("quitApp");
    },

    confirmLibraryDelete: async () => {
      record("confirmLibraryDelete:false");
      return false;
    },
    libraryBackupExport: (rows) => {
      record(`libraryExport:${rows.length}`);
    },
    libraryBackupImport: () => {
      record("libraryImport");
    },
    moveToTrash: () => {
      record("moveToTrash:spy");
    },
    trashActionState: () => ({ isDeletable: true, deleteMode: "trash", isDeleting: false }),

    probeText: () => {
      revision();
      return [
        `fetches=${fetches}`,
        `openSettingsHandles=${openHandles}`,
        `bookmarksOpen=${bookmarkMem.calls.filter((c) => c.startsWith("create(")).length}`,
        `urlCount=${openUrlMem.opened.length}`,
        `events=${log.slice(-14).join(" | ")}`,
      ].join(" ; ");
    },
  };

  return deps;
}
