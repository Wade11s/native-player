// The root shell's port bundle (`ShellDeps`) and its production factory.
//
// Production rule (ADR `0028` §2): this module and `AppShell.tsx` import ONLY
// real feature bridges and ports — never `memoryPorts.ts`, `fakes.ts`,
// `memoryBookmarkPort.ts`, `memoryPort.ts` or any `Memory*` fake class.
// `createMemoryShellDeps` lives separately in `memoryShellDeps.ts` and is
// imported only by tests and `AppShellPreview.tsx`.

import { Clipboard, setColorScheme } from "nsh";
import { Application, displays } from "nsh/desktop";
import { Diagnostics, Panel, Snapshot } from "player-core";

import { showAlert } from "../../ui";
import { APP_VERSION, NSH_VERSION } from "./appInfo";

import { engineCommands } from "../../runtime/engineStore";
import type { ActionEngine, ActionIntents } from "../../runtime/actionTypes";
import { actionStateSnapshot } from "../../runtime/activeCellStore";

import type { BookmarkFormat, BookmarkStorePort, CellFileState } from "../bookmarks";
import { createRustBookmarkFormat, createRustBookmarkPort } from "../bookmarks";

import type { DecodeControllerDeps, DecodeSessionDriver } from "../decoding";
import { createRustDecodingBridge } from "../decoding";

import type { CheckupControllerDeps } from "../diagnostics";
import type { BookmarkLibraryDialogProps, DeleteActionState } from "../libraryTools";

import { createRustMediaSessionPort, type MediaSessionControllerDeps } from "../mediaSession";
import { addFiles, addFolder, intakeDrop } from "../intake/intakeStore";

import type { GridTemplatePort } from "../gridTemplates";
import { createRustGridTemplatePort } from "../gridTemplates";

import type { KeymapBindingPort } from "../shortcuts";
import type { KeymapFileDialogs } from "../shortcuts/KeymapEditor";
import { createKeymapBindingPort } from "../shortcuts";

import type { LegacyImportControllerDeps } from "../settingsImport";
import { rustLegacyImportPort } from "../settingsImport";

import {
  applyLanguageSetting,
  applyLocaleTag,
} from "../i18n";

import {
  createNshManifestFetcher,
  createNshOpenUrlPort,
  createRustUpdateBridge,
  type UpdateControllerDeps,
} from "../updates";

import type { PlaylistPort, SettingsPort } from "../settings/settingsBridge";
import { rustPlaylistPort, rustSettingsPort } from "../settings/settingsBridge";
import { createNativeUnsavedPrompt } from "../settings/unsavedPrompt";
import type { PlaylistPanelPort, UnsavedPrompt } from "../settings/types";

import { InMemoryPlaybackBridge } from "../playback/InMemoryPlaybackBridge";
import type { PlaybackBridge } from "../playback/PlaybackBridge";
import { RustPlaybackBridge } from "../playback/RustPlaybackBridge";

import type { ShellLaunchOverrides } from "./shellLaunch";
import { readShellLaunchConfig, type ResolvedShellLaunchConfig } from "./shellLaunch";
import {
  createEngineDecodeSessionDriver,
  createNativeKeymapFileDialogs,
  createZipSaveDialog,
  playlistPanelFromPicker,
} from "./shellPorts";

export type IntakeActionsPort = {
  openFiles: () => Promise<unknown>;
  openFolder: () => Promise<unknown>;
  /**
   * Plan and place paths dropped onto the canvas (issue #85, ADR 0033).
   *
   * Optional so an external `ShellDeps` literal keeps compiling; `AppShell`
   * plans the drop itself when it is missing. Unlike `openFiles`/`openFolder`
   * this never opens a panel: it goes straight to the Rust planner
   * (`Library.intakePaths`), which stats and scans on blocking threads.
   */
  openDroppedPaths?: (
    paths: string[],
    options: { targetCellId: string | null; dropAction: "insert" | "replace" },
  ) => Promise<unknown>;
};

export type AudioActionsPort = {
  setMuted: (muted: boolean) => void;
  setVolumePercent: (percent: number) => void;
};

/**
 * The playback canvas's mount-fixed configuration.
 *
 * `silent` is what every automated run passes: `ao=null` + `mute=yes`. A
 * production launch leaves it `false`, so the user hears real audio.
 */
export interface PlaybackConfig {
  /** Open every source inaudibly (`ao=null`, `mute=yes`). */
  silent: boolean;
  /** Open this many generated test clips on launch (`0`: none, no libmpv). */
  autoOpenTestClips: number;
  /** Open this `.gpls` on launch (`null`: none). */
  autoOpenPlaylistPath: string | null;
}

export interface ShellDeps {
  dataDir: string;
  settingsPort: SettingsPort;
  playlistPort: PlaylistPort;
  playlistPanel: PlaylistPanelPort;
  unsavedPrompt: UnsavedPrompt;

  bookmarksPort: BookmarkStorePort;
  bookmarkFormat: BookmarkFormat;
  bookmarkCells: () => CellFileState[];
  bookmarkPositionMs: (cellId: string) => number;

  gridTemplatePort: GridTemplatePort;

  decodeBridge: DecodeControllerDeps["bridge"];
  decodeSessions: DecodeSessionDriver;

  updateBridge: UpdateControllerDeps["bridge"];
  updateSettings?: UpdateControllerDeps["settings"];
  manifestFetcher: UpdateControllerDeps["fetcher"];
  openUrl: UpdateControllerDeps["openUrl"];

  diagnostics: CheckupControllerDeps["diagnostics"];
  checkupClipboard: CheckupControllerDeps["clipboard"];
  checkupSaveDialog: CheckupControllerDeps["saveDialog"];
  checkupFinder: CheckupControllerDeps["finder"];
  checkupFolder: CheckupControllerDeps["folder"];
  checkupDisplays: CheckupControllerDeps["displays"];

  keymapFileDialogs?: KeymapFileDialogs;
  keymapBinding?: KeymapBindingPort;

  mediaSessionPort: MediaSessionControllerDeps["port"];
  mediaSessionNative: boolean;
  mediaSessionApplyEffect?: MediaSessionControllerDeps["applyEffect"];

  legacyImportPort: LegacyImportControllerDeps["port"];
  startLegacyImportOnLaunch: boolean;
  legacyChooseFile?: () => string | null;

  installLogging: (dataDir: string) => void;
  logStartup: (dataDir: string, decodeMode: string) => void;
  intake: IntakeActionsPort;
  /** Optional external subtitle file picker used by `loadExternalSubtitle`. */
  pickExternalSubtitle?: () => Promise<string | null> | string | null;
  /**
   * The playback canvas's bridge. Optional so an external `ShellDeps` literal
   * keeps compiling; a missing one falls back to the in-memory simulation,
   * never to the real bridge (a test must never spawn an mpv core by accident).
   */
  playback?: PlaybackBridge;
  /** The canvas's mount-fixed configuration. */
  playbackConfig?: PlaybackConfig;
  seekAbsolute: (cellId: string, positionMs: number, exact: boolean) => void;
  audio: AudioActionsPort;
  engine: Partial<ActionEngine>;
  closeAllCells: () => void;
  reopenClosedVideo: () => void;
  applyColorScheme: (scheme: "system" | "dark" | "light") => void;
  applyLocale: (tag: string | null) => void;
  applyLanguageSetting: (setting: string) => void;
  quitApp: () => void;

  confirmLibraryDelete: BookmarkLibraryDialogProps["confirmDelete"];
  libraryBackupExport: BookmarkLibraryDialogProps["onExport"];
  libraryBackupImport: BookmarkLibraryDialogProps["onImport"];
  moveToTrash: () => void;
  trashActionState: () => DeleteActionState;

  /** Optional live diagnostic line read in a JSX binding (used by previews/tests). */
  probeText?: () => string;
}

/** Build the extra shell `intents` beyond settings-owned intents. */
export function shellExtraIntents(deps: ShellDeps, checkForUpdates: () => void): Partial<ActionIntents> {
  return {
    openFiles: () => {
      void deps.intake.openFiles();
    },
    openFolder: () => {
      void deps.intake.openFolder();
    },
    closeAllCells: () => deps.closeAllCells(),
    checkForUpdates,
    reportIssue: () => {
      void deps.openUrl.open("https://github.com/Wade11s/native-player/issues");
    },
  };
}

function engineAdapterOverCommands(): Partial<ActionEngine> {
  return {
    play: (id) => engineCommands.play(id),
    pause: (id) => engineCommands.pause(id),
    togglePause: (id) => engineCommands.togglePause(id),
    stop: (id) => engineCommands.stop(id),
    seekRelative: (id, deltaMs) => engineCommands.seekRelative(id, deltaMs, false),
    setVolumePercent: (id, percent) => engineCommands.setVolumePercent(id, percent),
    setVolumeMax: (id, percent) => engineCommands.setVolumeMax(id, percent),
    setMuted: (id, muted) => engineCommands.setMuted(id, muted),
    toggleMute: (id) => engineCommands.toggleMute(id),
    setRate: (id, rate) => engineCommands.setRate(id, rate),
    setLoopRange: (id, startMs, endMs) => engineCommands.setLoopRange(id, startMs, endMs),
    clearLoop: (id) => engineCommands.clearLoop(id),
    setEndAction: (id, action) => engineCommands.setEndAction(id, action),
    selectTrack: (id, kind, trackId) => engineCommands.selectTrack(id, kind, trackId),
  };
}

function resolveDataDirForLaunch(launch: ResolvedShellLaunchConfig): string {
  if (launch.dataDir !== null) return launch.dataDir;
  if (typeof process.dataDir === "string" && process.dataDir.trim() !== "") return process.dataDir;
  return `/tmp/nativeplayer-shell-${Date.now()}-${Math.floor(Math.random() * 1_000_000)}`;
}

/**
 * Production ports. With `overrides` (from `host.params` in an embedding host),
 * only the named OS-global adapters switch to in-process behaviour; every UI
 * controller and component in `AppShell` stays the production one.
 */
export function createProductionShellDeps(
  overrides: ShellLaunchOverrides | ResolvedShellLaunchConfig = {},
): ShellDeps {
  const launch: ResolvedShellLaunchConfig = readShellLaunchConfig(overrides);
  const dataDir = resolveDataDirForLaunch(launch);

  const settingsPort: SettingsPort = rustSettingsPort();
  const realMediaPort = createRustMediaSessionPort();
  const realBookmarkPort = createRustBookmarkPort();
  const realLegacyPort = rustLegacyImportPort();
  const realDiagnostics: CheckupControllerDeps["diagnostics"] = Diagnostics;

  const diagnostics: CheckupControllerDeps["diagnostics"] = launch.nativeDiagnostics
    ? realDiagnostics
    : {
        ...realDiagnostics,
        // Constructing CheckupController restores the debug toggle through
        // `setDebugLogging`; an embedding host keeps ownership of its logger.
        setDebugLogging: (_enabled: boolean) => '{"ok":true}',
      };

  const legacyImportPort: LegacyImportControllerDeps["port"] = launch.nativeLegacyImport
    ? realLegacyPort
    : {
        ...realLegacyPort,
        // Confine all legacy discovery to "nothing found" in an embedded host:
        // `offeredState`/`settingsExists`/`markOffered` only touch `dataDir`.
        discover: () => [],
      };

  const openUrl: UpdateControllerDeps["openUrl"] = launch.nativeOpenUrl
    ? createNshOpenUrlPort()
    : {
        open: (_url: string) => Promise.resolve(),
      };

  // A drop is panel-free, so it is offered in both launches: an embedded host
  // that keeps native panels off still gets the real Rust planner, and a test
  // host can drop real paths without an OS dialog ever opening.
  const openDroppedPaths: NonNullable<IntakeActionsPort["openDroppedPaths"]> = (paths, options) =>
    intakeDrop(paths, options.targetCellId, options.dropAction);

  const intake: IntakeActionsPort = launch.nativeIntake
    ? {
        openFiles: async () => addFiles(),
        openFolder: async () => addFolder(),
        openDroppedPaths,
      }
    : {
        openFiles: () => Promise.resolve(null),
        openFolder: () => Promise.resolve(null),
        openDroppedPaths,
      };

  return {
    dataDir,
    settingsPort,
    playlistPort: rustPlaylistPort(),
    playlistPanel: playlistPanelFromPicker(Panel),
    unsavedPrompt: createNativeUnsavedPrompt(),

    bookmarksPort: realBookmarkPort,
    bookmarkFormat: createRustBookmarkFormat(),
    bookmarkCells: () => [],
    bookmarkPositionMs: () => 0,

    gridTemplatePort: createRustGridTemplatePort(),

    decodeBridge: createRustDecodingBridge(),
    decodeSessions: createEngineDecodeSessionDriver(),

    updateBridge: createRustUpdateBridge(),
    manifestFetcher: createNshManifestFetcher(),
    openUrl,

    diagnostics,
    checkupClipboard: {
      writeText: async (text: string) => {
        await Clipboard.writeText(text);
      },
    },
    checkupSaveDialog: launch.nativeIntake
      ? createZipSaveDialog()
      : { saveZipPath: () => Promise.resolve(null) },
    ...(launch.nativeIntake ? { keymapFileDialogs: createNativeKeymapFileDialogs() } : {}),
    checkupFinder: {
      revealInFinder: (path: string) => {
        Snapshot.revealInFinder(path);
      },
    },
    checkupFolder: {
      openFolder: (path: string) => {
        Snapshot.openFolder(path);
      },
    },
    checkupDisplays: () => displays().map((d) => ({ name: d.name, scaleFactor: d.scaleFactor })),

    mediaSessionPort: realMediaPort,
    mediaSessionNative: launch.nativeMediaSession,

    legacyImportPort,
    startLegacyImportOnLaunch: launch.nativeLegacyImport,
    legacyChooseFile: undefined,

    installLogging: launch.installLogging
      ? (dir: string) => {
          Diagnostics.installLogging(dir);
        }
      : () => {},
    logStartup: launch.installLogging
      ? (dir: string, decodeMode: string) => {
          Diagnostics.logStartup(APP_VERSION, NSH_VERSION, decodeMode, dir);
        }
      : () => {},

    intake,
    ...(launch.nativeIntake
      ? {
          pickExternalSubtitle: async () => (await Panel.pickSubtitle(null))[0] ?? null,
        }
      : {}),
    // The real bridge is chosen by the launch flag only: constructing it loads
    // no libmpv, and an idle shell (zero cells) never opens a source.
    playback: launch.nativePlayback ? new RustPlaybackBridge() : new InMemoryPlaybackBridge(),
    playbackConfig: {
      silent: launch.playbackSilent,
      autoOpenTestClips: launch.autoOpenTestClips,
      autoOpenPlaylistPath: launch.autoOpenPlaylistPath,
    },
    seekAbsolute: (cellId, positionMs, exact) => engineCommands.seekAbsolute(cellId, positionMs, exact),
    audio: {
      setMuted: (muted: boolean) => {
        const activeId = actionStateSnapshot().activeCellId;
        if (activeId !== null) engineCommands.setMuted(activeId, muted);
      },
      setVolumePercent: (percent: number) => {
        const activeId = actionStateSnapshot().activeCellId;
        if (activeId !== null) engineCommands.setVolumePercent(activeId, percent);
      },
    },
    engine: engineAdapterOverCommands(),
    closeAllCells: () => engineCommands.closeAll(),
    reopenClosedVideo: () => {},
    applyColorScheme: (scheme) => setColorScheme(scheme),
    applyLocale: (tag) => applyLocaleTag(tag),
    applyLanguageSetting: (setting) => {
      applyLanguageSetting(setting);
    },
    quitApp: launch.allowQuit
      ? () => Application.quit()
      : () => {},

    confirmLibraryDelete: async () => {
      const outcome = await showAlert({
        title: "Delete selected bookmarks?",
        description: "The confirmed bookmark rows are removed. Undo is available in Bookmarks.",
        confirm: "Delete",
        destructive: true,
      });
      return outcome.confirmed === true;
    },
    libraryBackupExport: () => {},
    libraryBackupImport: () => {},
    moveToTrash: () => {},
    trashActionState: () => ({ isDeletable: false, deleteMode: "trash", isDeleting: false }),
  };
}
