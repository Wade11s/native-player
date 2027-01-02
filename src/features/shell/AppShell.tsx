// The integrated root shell content (`src/features/shell/AppShell.tsx`).
//
// Mounted once inside root `App.tsx`'s `<Window id="main">` (production deps)
// or inside `AppShellPreview.tsx` (memory deps). It renders content only — it
// never creates its own `<Window>`.
//
// Ownership rules (ADR `0028`):
// - Controllers are created once in this component body and released in
//   `cleanup` (`settings.dispose()`, `keymapStore.dispose()`, `bookmarks.dispose()`,
//   `media.dispose()`, `checkup.dispose()`, `updateController.dispose()`).
// - ONE `effect` owns `Menu.setApplicationMenu` (cleared to `null` on cleanup).
// - ONE `KeymapStore` owns live keymap bindings via `KeymapBindingPort` (we never
//   mount `<ActionRoot>` or call `bindActionKeymap` separately).

import { cleanup, colorScheme, effect, host, signal, Text, View } from "nsh";
import { Menu } from "nsh/desktop";
import { PlayerCore, Windowing } from "player-core";

import { dispatchAction } from "../../runtime/actions";
import { actionStateSnapshot, setActionUiState } from "../../runtime/activeCellStore";
import { keystrokeLabel } from "../../runtime/actionKeymap";
import { showCellContextMenu } from "../../runtime/actionMenus";
import type { ActionContext, ActionEngine } from "../../runtime/actionTypes";

import {
  BookmarksDialog,
  createBookmarkController,
  type BookmarkController,
} from "../bookmarks";
import { createDecodeController } from "../decoding";
import { CheckupDialog, createCheckupController } from "../diagnostics";
import {
  TranslationsCredits,
  createLocalizedActionContext,
  initializeI18n,
  tSource,
} from "../i18n";
import { InMemoryPlaybackBridge } from "../playback/InMemoryPlaybackBridge";
import { PlaybackCanvasStage } from "../playback/PlaybackCanvas";
import { createPlaybackController, type PlaybackController } from "../playback/PlaybackController";
import { CanvasDropOverlay } from "../playback/CanvasDropOverlay";
import {
  createCanvasDropController,
  fallbackDropPlan,
  isDropSwitchModifierHeld,
  resolveDropAction,
} from "../playback/canvasDrop";
import { BookmarkLibraryDialog, deleteActionEnabled } from "../libraryTools";
import { createMediaSessionController } from "../mediaSession";
import { GridTemplateManagerDialog, createGridTemplatesController } from "../gridTemplates";
import type { GridSession } from "../gridTemplates";
import {
  KeymapEditor,
  createKeymapBindingPort,
  createKeymapStore,
  qtChordLabel,
} from "../shortcuts";
import {
  createSettingsActionIntents,
  createSettingsController,
  createPlaylistSession,
  sessionTexts,
  unsavedPromptText,
} from "../settings";
import type { PlaylistSession } from "../settings/playlistSession";
import { createLegacyImportController, LegacyImportDialog, LegacyImportPrompt } from "../settingsImport";
import {
  UpdateAvailableBanner,
  UpdateNoticeDialog,
  buildCheckForUpdatesItem,
  createUpdateController,
  type UpdateController,
} from "../updates";

import { AboutDialog } from "./AboutDialog";
import { APP_VERSION, NSH_VERSION } from "./appInfo";
import { createProductionShellDeps, shellExtraIntents, type ShellDeps } from "./shellDeps";
import { jsonSettingsPort } from "./shellPorts";
import { readShellLaunchConfig } from "./shellLaunch";
import { buildShellApplicationMenuItems, type ShellMenuActions } from "./shellMenus";
import {
  clearHubSearch,
  SettingsHubDialog,
  showHubPage,
  type HubPageId,
  type SettingsHubContext,
} from "./SettingsHubDialog";

const CORE_VERSION = PlayerCore.version();

export interface AppShellProps {
  /** Fixed for the lifetime of one mount. Default: production `ShellDeps`. */
  deps?: ShellDeps;
  /**
   * Fixed for the lifetime of one mount. Default `false` (ADR 0029).
   *
   * When `true` the footer renders the nine `<Text testID="shell-*">`
   * developer probe lines inside `shell-diagnostics`; test hosts
   * (`AppShellPreview.tsx`) opt in so their probe assertions stay
   * non-vacuous. Production `App.tsx` never passes it, so the shipped window
   * shows only the single human-readable `shell-footer-status` line.
   */
  showDiagnostics?: boolean;
  /**
   * Height (points) of a hidden title bar owned by the host `<Window>` (ADR 0036).
   * Production `App.tsx` passes its hidden bar's height; preview hosts with a
   * normal system title bar omit it (default `0`), so the canvas mounts no
   * window-drag strip over cells (issue #91 review L1).
   */
  windowDragStripPt?: number;
  /** Optional window control hooks from root `App.tsx` (omitted in headless previews). */
  windowControls?: {
    setFullscreen?: (enabled: boolean) => void;
    setAlwaysOnTop?: (enabled: boolean) => void;
    minimize?: () => void;
    toggleMaximize?: () => void;
  };
  /** Registers the shell's dirty-guarded close handler for `<Window onClosePress>`. */
  registerCloseHandler?: (handler: ((closeWindow: () => void) => void) | null) => void;
}

function describeIntakeOutcome(outcome: unknown): string {
  if (outcome === null || outcome === undefined) return "cancelled (no plan)";
  if (typeof outcome === "object" && "placements" in outcome) {
    const p = (outcome as { placements?: unknown }).placements;
    if (Array.isArray(p)) return `plan with ${p.length} placement${p.length === 1 ? "" : "s"}`;
  }
  if (typeof outcome === "object" && "items" in outcome) {
    const items = (outcome as { items?: unknown }).items;
    if (Array.isArray(items)) return `scanned ${items.length} item${items.length === 1 ? "" : "s"}`;
  }
  return String(outcome).slice(0, 80);
}

function initialGridSession(): GridSession {
  const ids = ["v1", "v2", "v3"];
  const cells = ids.map((video_id, index) => ({
    video_id,
    row: Math.floor(index / 3),
    col: index % 3,
    rowspan: 1,
    colspan: 1,
  }));
  return {
    grid_state: { mode: "fixed", rows: 3, cols: 3, preallocate: false, cells, video_order: [...ids] },
    is_fixed: true,
    mode: "fixed",
    video_ids: [...ids],
    flow_order: [...ids],
    active_id: "v1",
    templates: [],
  };
}

export function AppShell(props: AppShellProps) {
  // Fixed for this mount's lifetime (read once intentionally, ADR 0028).
  const deps = props.deps ?? createProductionShellDeps(readShellLaunchConfig(host.params));
  // Fixed for this mount's lifetime too (read once intentionally, ADR 0029):
  // only test hosts pass it, so the shipped footer stays free of probe dumps.
  const showDiagnostics = props.showDiagnostics ?? false;

  initializeI18n();

  const settingsOpen = signal(false);
  const checkupOpen = signal(false);
  const shortcutsOpen = signal(false);
  const bookmarksOpen = signal(false);
  const libraryOpen = signal(false);
  const templatesOpen = signal(false);
  const creditsOpen = signal(false);
  const aboutOpen = signal(false);

  const statusNotice = signal("ready");
  const lastIntent = signal("none");
  const intakeSummary = signal("none");
  const lastUrl = signal("none");
  const lastPlaylistPath = signal("none");
  const muted = signal(false);
  const volume = signal(80);
  const appliedLanguage = signal("system");

  const note = (text: string): void => {
    statusNotice.set(text);
  };

  // 1. Settings controller (owns its SettingsStore handle; dispose destroys it).
  const settings = createSettingsController({
    port: deps.settingsPort,
    dataDir: deps.dataDir,
    notify: (n) => note(`${n.kind}: ${n.message}`),
    applyColorScheme: deps.applyColorScheme,
    applyLocale: deps.applyLocale,
  });

  // 2. Decoding controller: its policy is what the canvas opens a source with
  //    (`hwdec`, `hwdec-extra-frames`), the same values a `PlayerEngine`
  //    session gets, so a cell decodes exactly as the options dialog says.
  const decodeController = createDecodeController({
    bridge: deps.decodeBridge,
    settings: jsonSettingsPort(deps.settingsPort, settings.state().handle),
    sessions: deps.decodeSessions,
  });

  // 3. The playback canvas's controller: the ONE owner of the root window's
  //    cells (issue #79). Created before the playlist session, which applies an
  //    opened `.gpls` to it; the action context it dispatches from is assigned
  //    late (`actionContextRef`), because the context itself needs this
  //    controller's engine adapter.
  let actionContextRef: ActionContext | null = null;
  const playbackConfig = deps.playbackConfig ?? {
    silent: false,
    autoOpenTestClips: 0,
    autoOpenPlaylistPath: null,
  };
  const decodePolicy = readDecodePolicy(decodeController);
  // Every video starts muted (issue #87): GridPlayer's `video_defaults/muted`
  // default, which the Settings Hub keeps editable. Only an explicit stored
  // `false` asks for audible playback, so a fresh store (no value yet) mutes.
  // The controller asks this LIVE for every cell it creates, so toggling
  // *Start new videos muted* takes effect on the videos opened afterwards in
  // this session (review M1) instead of only after a restart.
  const defaultMuted = (): boolean => settings.value("video_defaults/muted") !== false;
  const closedHistory: Array<{ uri: string; title: string }> = [];
  const reopenClosed = (): void => {
    const entry = closedHistory.pop();
    if (entry !== undefined) {
      playback.openLocalPaths([entry.uri]);
      note(`Reopened closed video: ${entry.title}`);
      return;
    }
    deps.reopenClosedVideo();
  };
  const playback: PlaybackController = createPlaybackController({
    // A `ShellDeps` without a bridge gets the simulation, never the real one:
    // a test host must never spawn an mpv core through a missing field.
    bridge: deps.playback ?? new InMemoryPlaybackBridge(),
    config: {
      silent: playbackConfig.silent,
      volumePercent: Math.round(settings.number("video_defaults/volume", 1) * 100),
      volumeMaxPercent: settings.number("video_defaults/volume_max", 100),
      muted: defaultMuted(),
      defaultMuted,
      defaultVolumePercent: () => Math.round(settings.number("video_defaults/volume", 1) * 100),
      defaultVolumeMaxPercent: () => settings.number("video_defaults/volume_max", 100),
      getDecodePolicy: () => readDecodePolicy(decodeController),
      ...decodePolicy,
    },
    onContextMenu: (cellId, at) => {
      const context = actionContextRef;
      if (context !== null) showCellContextMenu(cellId, at, context);
    },
    onCellClosedRecord: (info) => {
      if (info.uri !== "") {
        closedHistory.push({ uri: info.uri, title: info.title });
        if (closedHistory.length > 10) closedHistory.shift();
      }
    },
    onDocumentChange: () => syncPlaylistDocument(),
    notify: (message) => note(message),
  });
  cleanup(() => playback.dispose());

  // 4. Playlist document session (dirty guard, Open/Save/Save As intents).
  const playlistSession: PlaylistSession = createPlaylistSession({
    panel: deps.playlistPanel,
    playlistPort: deps.playlistPort,
    settings,
    notify: (n) => note(`${n.kind}: ${n.message}`),
    prompt: deps.unsavedPrompt,
    promptText: unsavedPromptText,
    texts: sessionTexts(),
    applyPlaylist: (result) => {
      lastPlaylistPath.set(result.path);
      note(`Playlist opened: ${result.path}`);
      // The canvas adopts the file's grid state and opens its local videos;
      // a remote entry is skipped, never handed to mpv (SPEC §10.5).
      playback.loadPlaylist(result);
    },
    snapshotPositions: () => playback.positionByUri(),
    quit: () => deps.quitApp(),
  });

  // Register the main window close handler so the red traffic light runs the
  // unsaved-playlist dirty guard before closing the window.
  if (props.registerCloseHandler !== undefined) {
    const register = props.registerCloseHandler;
    register((closeWindow) => {
      if (!playlistSession.isDirty()) {
        closeWindow();
        return;
      }
      void playlistSession.requestClose();
    });
    cleanup(() => {
      register(null);
    });
  }

  // 4b. Native file drop onto the canvas (issue #85, ADR 0033): ONE listener
  //     set mounted on the `playback-canvas` wrapper below, and the overlay it
  //     drives. The wrapper's origin is captured by its `onLayout` (a plain
  //     local: a drop reads it at drop time, so no re-render is needed).
  let canvasOrigin = { x: 0, y: 0 };
  let getDropSwitchKeys: () => readonly string[] = () => ["Hold Shift"];
  const drop = createCanvasDropController({
    getDropAction: () => resolveDropAction(settings.value("playlist/drop_action_external")),
    isDropSwitchHeld: (modifiers) => isDropSwitchModifierHeld(getDropSwitchKeys(), modifiers),
    getActiveCellId: () => actionStateSnapshot().activeCellId,
    getGrid: () => playback.view().grid,
    getCanvasOrigin: () => canvasOrigin,
    hasCell: (cellId) => playback.hasCell(cellId),
    dropPaths: (paths, options) => {
      const openDropped = deps.intake.openDroppedPaths;
      if (openDropped !== undefined) return openDropped(paths, options);
      // An embedding `ShellDeps` without the port still gets the files in: the
      // canvas plans the drop itself and opens it through `applyIntakePlan`.
      return Promise.resolve(fallbackDropPlan(paths, options));
    },
    applyPlan: (plan) => {
      intakeSummary.set(describeIntakeOutcome(plan));
      playback.applyIntakePlan(plan);
    },
    // The session speaks for the outcome itself (`Playlist opened: …`, or the
    // error notice a missing document produces): no second message here.
    openPlaylist: (path) => {
      void playlistSession.openPath(path);
    },
    notify: (text) => note(text),
    onIntent: (intent) => lastIntent.set(intent),
  });
  cleanup(() => drop.dispose());

  // 3. Updates controller (real Rust policy bridge; settings/fetcher/openUrl ports).
  const updateSettings = deps.updateSettings ?? jsonSettingsPort(deps.settingsPort, settings.state().handle);
  const updateController: UpdateController = createUpdateController({
    bridge: deps.updateBridge,
    settings: updateSettings,
    fetcher: deps.manifestFetcher,
    openUrl: deps.openUrl,
    currentVersion: APP_VERSION,
  });
  updateController.startAutoChecks();
  cleanup(() => updateController.dispose());

  // 5. One ActionContext (state, engine adapter, settings + shell intents,
  //    canvas intents, i18n). Canvas cells win over `deps.engine`; anything
  //    else still reaches the injected engine adapter unchanged.
  const localizedActionContext: ActionContext = createLocalizedActionContext({
    state: actionStateSnapshot,
    engine: routeEngine(playback, deps.engine),
    seekStepsMs: () => ({
      short: Math.max(1, settings.number("player/seek_step_short", 5)) * 1000,
      medium: Math.max(1, settings.number("player/seek_step_medium", 15)) * 1000,
      long: Math.max(1, settings.number("player/seek_step_long", 30)) * 1000,
    }),
    intents: {
      ...createSettingsActionIntents({
        session: playlistSession,
        // One entrance to every option: the menu's Settings… (⌘,) and any
        // dispatched settings action open the Hub on General with a cleared
        // search, never whatever page the last visit left behind (ADR 0032
        // §2.2). The gear button takes the same path.
        openSettings: () => {
          lastIntent.set("menu:settings");
          openSettingsHub("general");
        },
      }),
      ...shellExtraIntents(deps, () => {
        lastIntent.set("checkForUpdates");
        settingsOpen.set(false);
        void updateController.checkNowManual();
      }),
      openFiles: () => void openFiles(),
      openFolder: () => void openFolder(),
      openAbout: () => aboutOpen.set(true),
      // The canvas intents come last: they own the cells that are playing.
      closeCell: (cellId) => playback.closeCell(cellId),
      closeAllCells: () => {
        deps.closeAllCells();
        playback.closeAll();
      },
      nextFile: (cellId) => playback.nextFile(cellId),
      previousFile: (cellId) => playback.previousFile(cellId),
      applyLayout: (actionJson) => playback.applyLayout(actionJson),
      setSingleMode: (cellId) => playback.setSingleMode(cellId),
      setCellPicture: (cellId, patch) => playback.setPicture(cellId, patch),
      setViewSetting: (setting, value) => {
        switch (setting) {
          case "showOverlayBorder":
            setActionUiState({ showOverlayBorder: value === true });
            settings.set("overlay/show_border", value === true);
            break;
          case "showGridLines":
            setActionUiState({ showGridLines: value === true });
            settings.set("grid/show_lines", value === true);
            break;
          case "overlayShow":
            if (value === "pointer" || value === "always" || value === "never") {
              setActionUiState({ overlayShow: value });
              settings.set("overlay/show", value);
            }
            break;
          case "pauseSync":
            setActionUiState({ pauseSync: value === true });
            settings.set("playlist/pause_sync", value === true);
            break;
          case "rateSync":
            setActionUiState({ rateSync: value === true });
            settings.set("playlist/rate_sync", value === true);
            break;
          case "viewSync":
            setActionUiState({ viewSync: value === true });
            settings.set("playlist/view_sync", value === true);
            break;
          case "seekSyncMode":
            if (typeof value === "string") {
              setActionUiState({ seekSyncMode: value as "disabled" | "percent" | "timecode" });
              settings.set("playlist/seek_sync_mode", value);
            }
            break;
        }
      },
      setFullscreen: (enabled) => {
        setActionUiState({ fullscreen: enabled });
        props.windowControls?.setFullscreen?.(enabled);
      },
      setAlwaysOnTop: (enabled) => {
        setActionUiState({ alwaysOnTop: enabled });
        props.windowControls?.setAlwaysOnTop?.(enabled);
      },
      minimizeWindow: () => {
        props.windowControls?.minimize?.();
      },
      zoomWindow: () => {
        props.windowControls?.toggleMaximize?.();
      },
      openParameters: (cellId) => {
        lastIntent.set(`parameters:${cellId ?? "none"}`);
        openSettingsHub("audio");
      },
      loadExternalSubtitle: (cellId) => {
        if (deps.pickExternalSubtitle === undefined) {
          note("External subtitle picker is unavailable in this environment");
          return;
        }
        void Promise.resolve(deps.pickExternalSubtitle()).then((picked) => {
          if (typeof picked === "string" && picked !== "") {
            playback.loadExternalSubtitle(cellId, picked);
            note(`Loaded subtitle: ${picked}`);
          }
        });
      },
    },
  });
  actionContextRef = localizedActionContext;

  // 5. Keymap store: the ONLY live keymap binding owner.
  const keymapStore = createKeymapStore({
    port: deps.settingsPort,
    handle: settings.state().handle,
    binding: deps.keymapBinding ?? createKeymapBindingPort({ reopenClosedVideo: reopenClosed }),
    dispatchContext: () => localizedActionContext,
    autoApplyBindings: true,
    labelOf: (chord) => qtChordLabel(chord, keystrokeLabel),
  });
  keymapStore.load();
  keymapStore.applyLive();
  getDropSwitchKeys = () => keymapStore.effectiveMap()["gesture:drop_switch"] ?? [];

  const anyModalOpen = (): boolean =>
    settingsOpen() ||
    checkupOpen() ||
    shortcutsOpen() ||
    bookmarksOpen() ||
    libraryOpen() ||
    templatesOpen() ||
    creditsOpen() ||
    updateController.state().dialog !== "closed" ||
    legacyImport.state().phase !== "idle";

  // Suspend global keymap bindings while any shell modal dialog is open so
  // single-key shortcuts (`f`, `c`, `x`, `z`, `,`, `.`, etc.) do not mutate
  // background playback behind a dialog. Defer the transition off the effect
  // run to avoid NSH's debug warning for signal writes inside an effect.
  let wasModalOpen = false;
  let disposed = false;
  cleanup(() => {
    disposed = true;
  });
  effect(() => {
    const open = anyModalOpen();
    if (open === wasModalOpen) return;
    wasModalOpen = open;
    queueMicrotask(() => {
      if (disposed) return;
      if (open) {
        keymapStore.beginRecording();
      } else {
        keymapStore.endRecording();
      }
    });
  });

  // Never stack UpdateNoticeDialog on top of SettingsHubDialog (e.g. when
  // clicking "Check Now" inside Language & Updates).
  effect(() => {
    if (updateController.state().dialog !== "closed" && settingsOpen()) {
      queueMicrotask(() => {
        if (!disposed) settingsOpen.set(false);
      });
    }
  });

  // 7. Media session controller (the decoding controller was created with the
  //    playback stage, which reads its policy).
  const media = createMediaSessionController({
    port: deps.mediaSessionPort,
    native: deps.mediaSessionNative,
    config: { dataDir: deps.dataDir, targetPolicy: "active" },
    applyEffect: deps.mediaSessionApplyEffect ?? ((effectItem) => {
      switch (effectItem.kind) {
        case "triggerAction":
          dispatchAction(effectItem.actionId, localizedActionContext);
          return;
        case "seekAbsolute":
          if (playback.hasCell(effectItem.cellId)) {
            playback.seekAbsolute(effectItem.cellId, effectItem.positionMs, true);
          } else {
            deps.seekAbsolute(effectItem.cellId, effectItem.positionMs, true);
          }
          return;
        case "forgetMinimizePause":
          try {
            Windowing.forgetMinimizePause("main");
          } catch {
            // Optional on non-native / mock hosts.
          }
          return;
        case "activateWindow":
          return;
      }
    }),
  });

  // Push live canvas cells & playback state into MediaSession (issue #99).
  // Deferred out of the effect via `queueMicrotask` so updating `media`'s
  // snapshot signal never writes a signal synchronously inside an effect.
  let shellDisposed = false;
  let lastMediaSignature = "";
  cleanup(() => {
    shellDisposed = true;
  });
  effect(() => {
    const view = playback.view();
    const activeCellId = actionStateSnapshot().activeCellId;
    const anyUnpaused = view.cells.some((c) => !c.paused);
    const context = {
      cells: view.cells.map((c) => ({
        id: c.cellId,
        title: c.title,
        uriName: c.title,
        positionMs: c.positionMs,
        durationMs: c.durationMs,
      })),
      activeCellId,
      anyUnpaused,
    };
    const sig = JSON.stringify(context);
    if (sig === lastMediaSignature) return;
    lastMediaSignature = sig;
    queueMicrotask(() => {
      if (shellDisposed) return;
      try {
        media.setContext(context);
      } catch {
        // Ignore if host media session port is disposed or unavailable.
      }
    });
  });

  // Keep macOS display-sleep assertion synchronized with live playback (issue #99).
  effect(() => {
    if (deps.playback?.nativeViews !== true) return;
    const inhibit = settings.value("player/inhibit_screensaver") !== false;
    // Read `playback.view()` so play/pause transitions re-evaluate the assertion.
    void playback.view().cells.some((c) => !c.paused);
    try {
      Windowing.powerRefresh(inhibit);
    } catch {
      // Guard against hosts where Windowing is unavailable.
    }
  });

  // 1 Hz pump only while `timerActive`; effect cleanup clears the interval.
  effect(() => {
    if (!media.snapshot()?.timerActive) return;
    const intervalMs = media.refreshIntervalMs;
    const timer = setInterval(() => {
      media.refresh();
      media.tick();
    }, intervalMs);
    return () => clearInterval(timer);
  });
  cleanup(() => media.dispose());

  // 7. Bookmarks controller (one per shell; shared by Bookmarks & Library dialogs).
  const liveBookmarkCells = () => {
    const override = deps.bookmarkCells();
    if (override.length > 0) return override;
    return playback.view().cells.map((c) => ({
      cell: c.cellId,
      uri: c.uri,
      title: c.title,
      fileName: c.title,
    }));
  };
  const bookmarks: BookmarkController = createBookmarkController({
    port: deps.bookmarksPort,
    format: deps.bookmarkFormat,
    dataDir: deps.dataDir,
    cells: liveBookmarkCells,
    playback: (cellId) => {
      const cell = playback.cellView(cellId);
      if (cell !== undefined) {
        return {
          positionMs: cell.positionMs,
          durationMs: cell.durationMs,
          loopStartMs: 0,
          loopEndMs: 0,
        };
      }
      return {
        positionMs: deps.bookmarkPositionMs(cellId),
        durationMs: 120_000,
        loopStartMs: 0,
        loopEndMs: 0,
      };
    },
    seek: {
      seekAbsolute: (cellId, ms, exact) => {
        if (playback.hasCell(cellId)) playback.seekAbsolute(cellId, ms, exact);
        else deps.seekAbsolute(cellId, ms, exact);
      },
    },
    settings: { bookmarksShared: true, overlayLine: true, overlayMarks: true },
    persistShared: () => note("Playlist bookmark sharing updated in playlist settings"),
    activeCell: () => actionStateSnapshot().activeCellId ?? liveBookmarkCells()[0]?.cell ?? null,
    onSetLoopRange: (startMs, endMs) => {
      const activeId = actionStateSnapshot().activeCellId;
      if (activeId === null) return;
      if (playback.hasCell(activeId)) playback.setLoopRange(activeId, startMs, endMs);
      else deps.engine.setLoopRange?.(activeId, startMs, endMs);
    },
    notify: (message) => note(message),
  });
  bookmarks.attach();

  // 8. Grid templates controller (pure planner over Rust port).
  const templatesController = createGridTemplatesController({
    port: deps.gridTemplatePort,
    session: initialGridSession(),
    onTemplates: () => note("Grid templates updated"),
    onPlaylistSettings: () => note("Playlist grid settings updated"),
    onCloseVideos: (ids) => {
      for (const id of ids) {
        if (playback.hasCell(id)) playback.closeCell(id);
      }
      note(`Grid template closed ${ids.length} cell(s)`);
    },
  });
  const templatesSuggested = signal<string | null>(null);
  const templateApplyResult = signal("not-run");
  const syncTemplates = (): void => {
    templatesSuggested.set(deps.gridTemplatePort.newTemplateName(templatesController.session()).name);
  };
  syncTemplates();

  // 9. Legacy import controller.
  const legacyImport = createLegacyImportController({
    port: deps.legacyImportPort,
    dataDir: deps.dataDir,
    ...(deps.legacyChooseFile !== undefined ? { chooseFile: deps.legacyChooseFile } : {}),
    applySettings: () => {
      settings.reload();
      keymapStore.load();
      keymapStore.applyLive();
      note("Legacy settings imported");
    },
    onNotice: (_kind, message) => note(message),
  });
  if (deps.startLegacyImportOnLaunch) legacyImport.start();

  // A launch that asked for test clips or a playlist opens it once, after the
  // first layout pass. An idle mount (both empty) schedules nothing at all, so
  // no clip is enumerated and libmpv is never loaded (the lazy rule).
  if (playbackConfig.autoOpenTestClips > 0 || playbackConfig.autoOpenPlaylistPath !== null) {
    const startup = setTimeout(() => {
      playback.runStartupAutoOpen({
        testClips: playbackConfig.autoOpenTestClips,
        playlistPath: playbackConfig.autoOpenPlaylistPath,
        openPlaylist: (path) => {
          void playlistSession.openPath(path);
        },
      });
    }, 0);
    cleanup(() => clearTimeout(startup));
  }

  // 10. Checkup controller (never runs probes until user presses Run).
  const checkup = createCheckupController({
    diagnostics: deps.diagnostics,
    clipboard: deps.checkupClipboard,
    saveDialog: deps.checkupSaveDialog,
    finder: deps.checkupFinder,
    folder: deps.checkupFolder,
    dataDir: deps.dataDir,
    screenshotsDir: `${deps.dataDir}/screenshots`,
    displays: deps.checkupDisplays,
    logSettings: {
      get: (key) => deps.settingsPort.get(settings.state().handle, key),
      set: (key, value) => {
        const answer = deps.settingsPort.set(settings.state().handle, key, value);
        if (!answer.ok) throw new Error(answer.error ?? "debug setting rejected");
      },
    },
  });

  // Startup settings + logging (per-port policies applied by deps).
  settings.applyStartupSettings();
  deps.installLogging(deps.dataDir);
  deps.logStartup(deps.dataDir, decodeController.state().mode);

  // Disposal order: keymap unbinds first (uses settings handle only via live
  // store callbacks which it never calls on dispose), then controllers, then
  // settings closes its store handle and destroys it.
  cleanup(() => {
    keymapStore.dispose();
    checkup.dispose();
    bookmarks.dispose();
    settings.dispose();
    settingsOpen.set(false);
  });

  // ONE application-menu effect owner.
  const menuActions: ShellMenuActions = {
    openCheckup: () => {
      lastIntent.set("menu:checkup");
      checkupOpen.set(true);
    },
    openBookmarks: () => {
      lastIntent.set("menu:bookmarks");
      bookmarksOpen.set(true);
    },
    openBookmarkLibrary: () => {
      lastIntent.set("menu:bookmarkLibrary");
      libraryOpen.set(true);
    },
    openGridTemplates: () => {
      lastIntent.set("menu:gridTemplates");
      syncTemplates();
      templatesOpen.set(true);
    },
    openShortcuts: () => {
      lastIntent.set("menu:shortcuts");
      shortcutsOpen.set(true);
    },
    openPlaybackDecoding: () => {
      lastIntent.set("menu:playbackDecoding");
      openSettingsHub("decoding");
    },
    openLanguageUpdates: () => {
      lastIntent.set("menu:languageUpdates");
      openSettingsHub("language");
    },
    openCredits: () => {
      lastIntent.set("menu:credits");
      creditsOpen.set(true);
    },
    openLegacyImport: () => {
      lastIntent.set("menu:legacyImport");
      legacyImport.openManual();
    },
    moveToTrash: () => {
      if (!deleteActionEnabled(deps.trashActionState())) return;
      lastIntent.set("menu:moveToTrash");
      deps.moveToTrash();
    },
  };

  effect(() => {
    const state = actionStateSnapshot();
    const lctx = createLocalizedActionContext(localizedActionContext);
    const updateItem = buildCheckForUpdatesItem(updateController);
    const items = buildShellApplicationMenuItems(state, lctx, {
      updateItem,
      trash: deps.trashActionState(),
      actions: menuActions,
      translate: tSource,
    });
    Menu.setApplicationMenu(items);
  });
  cleanup(() => {
    Menu.setApplicationMenu(null);
  });

  const dark = () => colorScheme() === "dark";

  const trackedOpenUrl = (url: string): void => {
    lastUrl.set(url);
    void deps.openUrl.open(url).catch(() => {
      note("The download or link URL could not be opened");
    });
  };

  const openFiles = async (): Promise<void> => {
    lastIntent.set("toolbar:addFiles");
    const outcome = await deps.intake.openFiles();
    intakeSummary.set(describeIntakeOutcome(outcome));
    // A cancelled plan (`null`) is a no-op; a real one becomes cells on the
    // canvas, opened one per tick by the controller (issue #79).
    playback.applyIntakePlan(outcome);
    // The shipped footer shows `statusNotice()` only, so intake outcomes are
    // surfaced as one clean human sentence (ADR 0029 §2.1), never a key=value dump.
    note(`Open files: ${describeIntakeOutcome(outcome)}`);
  };

  const openFolder = async (): Promise<void> => {
    lastIntent.set("toolbar:addFolder");
    const outcome = await deps.intake.openFolder();
    intakeSummary.set(describeIntakeOutcome(outcome));
    playback.applyIntakePlan(outcome);
    note(`Open folder: ${describeIntakeOutcome(outcome)}`);
  };

  const scopeContext = () => ({
    currentUri: null,
    openCells: deps.bookmarkCells(),
    playlistUris: playlistSession.state().videos.map((v) => v.uri),
  });

  const settingsLabels = () => settings.text("player/language");

  /** Open the Settings Hub on one page: the ONE place every option lives. */
  const openSettingsHub = (page: HubPageId): void => {
    clearHubSearch();
    showHubPage(page);
    settingsOpen.set(true);
  };

  /** Close the Hub first, so only one modal dialog is ever on screen.
   *
   * The flush is the same one the Hub's own close path runs: a slider still
   * inside its 300 ms debounce must be written before the dialog that shows it
   * goes away (ADR 0032 §3). */
  const closeHubThen = (open: () => void): void => {
    settings.flush();
    settingsOpen.set(false);
    open();
  };

  // Built once (NSH components run once): every member is a stable closure,
  // and the signal reads inside them happen where a page reads a row.
  const hubContext: SettingsHubContext = {
    settings,
    decode: decodeController,
    media,
    update: updateController,
    coreVersion: CORE_VERSION,
    dark: () => dark(),
    toggleColorScheme: () => setSchemeDirect(dark() ? "light" : "dark"),
    languageValue: () => languageValueFromSettings(),
    applyLanguage: (value) => {
      appliedLanguage.set(value);
      deps.applyLanguageSetting(value);
      settings.set("player/language", value);
      note(`Language set to ${value}`);
    },
    openUrl: (url) => trackedOpenUrl(url),
    openFiles: () => void openFiles(),
    openFolder: () => void openFolder(),
    openPlaylist: () => {
      lastIntent.set("toolbar:openPlaylist");
      void playlistSession.open();
    },
    muted: () => muted(),
    setMuted: (value) => {
      muted.set(value);
      settings.set("video_defaults/muted", value);
      deps.audio.setMuted(value);
      playback.setActiveMuted(value);
    },
    volume: () => volume(),
    setVolume: (value) => {
      volume.set(value);
      settings.set("video_defaults/volume", Math.max(0, Math.min(2, value / 100)));
      deps.audio.setVolumePercent(value);
      playback.setActiveVolume(value);
    },
    trashEnabled: () => deleteActionEnabled(deps.trashActionState()),
    moveToTrash: () => {
      if (!deleteActionEnabled(deps.trashActionState())) return;
      lastIntent.set("toolbar:moveToTrash");
      deps.moveToTrash();
    },
    addBookmark: () => {
      lastIntent.set("toolbar:addBookmark");
      bookmarks.addBookmark();
    },
    openBookmarks: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:bookmarks");
        bookmarksOpen.set(true);
      }),
    openBookmarkLibrary: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:library");
        libraryOpen.set(true);
      }),
    openTemplates: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:templates");
        syncTemplates();
        templatesOpen.set(true);
      }),
    openShortcuts: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:shortcuts");
        shortcutsOpen.set(true);
      }),
    openCheckup: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:checkup");
        checkupOpen.set(true);
      }),
    openLegacyImport: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:legacy");
        legacyImport.openManual();
      }),
    openCredits: () =>
      closeHubThen(() => {
        lastIntent.set("toolbar:credits");
        creditsOpen.set(true);
      }),
  };

  return (
    <View class="relative h-full flex-1 bg-video-bg">
      {/* The player column: the canvas fills the window (issue #87 — no bottom
          strip). The dialogs below are mounted in a zero-sized region, so a
          closed dialog (or a component keeping a `flex-1` wrapper) never changes
          the measured canvas size (ADR 0030 §8, ADR 0032 §4). */}
      <View
        testID="shell-main-column"
        class="relative h-full flex-1 overflow-hidden bg-video-bg"
      >
        {/* The video stage: the whole window. No border, no rounded corner, no
            card padding — GridPlayer's player fills its window. */}
        <View
          testID="playback-canvas"
          class="relative flex-1 overflow-hidden bg-video-bg"
          style={{ flexGrow: 1, flexShrink: 1, flexBasis: 0, width: "100%" }}
          onLayout={(event) => {
            canvasOrigin = { x: event.bounds.origin.x, y: event.bounds.origin.y };
            playback.setContainerSize(event.bounds.size.width, event.bounds.size.height);
          }}
          onFileDragEnter={(event) => drop.handleDragEnter(event)}
          onFileDragOver={(event) => drop.handleDragOver(event)}
          onFileDragLeave={() => drop.handleDragLeave()}
          onFileDrop={(event) => {
            void drop.handleDrop(event);
          }}
        >
          <PlaybackCanvasStage
            controller={playback}
            nativeViews={playback.nativeViews}
            windowDragStripPt={props.windowDragStripPt ?? 0}
            onOpenFiles={() => void openFiles()}
            onOpenFolder={() => void openFolder()}
            onOpenPlaylist={() => void playlistSession.open()}
            onOpenSettings={() => {
              lastIntent.set("toolbar:settings");
              openSettingsHub("general");
            }}
            onToggleAllPause={() => dispatchAction("playback.playPauseAll", localizedActionContext)}
            onToggleAllMute={() => playback.toggleAllMuted()}
          />
          {/* Drag-over feedback above the stage (per-cell bars are zIndex 50);
              `pointerEvents: none`, so it never takes a press or the drop. */}
          <CanvasDropOverlay view={drop.view} />
        </View>

        {/* The status sentence, floating over the canvas instead of a bar
            (issue #87). `bottom: 44` puts it just above the per-cell bottom
            bars (32 pt tall at `bottom-1`), and `pointerEvents: "none"` keeps
            it out of the way of every press and every drop. */}
        {showDiagnostics ? null : (
          <View
            testID="shell-footer-status-pill"
            style={{
              position: "absolute",
              bottom: 44,
              left: 0,
              right: 0,
              alignItems: "center",
              zIndex: 70,
              pointerEvents: "none",
            }}
          >
            <View
              class="max-w-[560px] rounded-(--radius) bg-overlay-surface px-3 py-1"
              style={{ pointerEvents: "none" }}
            >
              <Text testID="shell-footer-status" class="line-clamp-1 text-xs text-overlay-text">
                {statusNotice()}
              </Text>
            </View>
          </View>
        )}

        {/* Developer probes: an overlay on the canvas, never a flex row, so
            the test host measures the same canvas a user sees (ADR 0029). */}
        {showDiagnostics ? (
          <View
            testID="shell-diagnostics"
            class="absolute bottom-12 left-2 w-96 gap-1 rounded-(--radius) border border-border bg-card px-3 py-2"
            style={{ pointerEvents: "none", zIndex: 70 }}
          >
            <Text testID="shell-status" class="text-xs text-muted-foreground">
              {`notice=${statusNotice()} · intent=${lastIntent()} · intake=${intakeSummary()}`}
            </Text>
            <Text testID="shell-state-details" class="text-xs text-muted-foreground">
              {`dialogs=${openDialogSummary()} · lang=${appliedLanguage()}/${settingsLabels()} · url=${lastUrl()} · mediaEnabled=${media.isEnabled()}`}
            </Text>
            <Text testID="shell-decode-options" class="text-xs text-muted-foreground">
              {`decodeOptions=${decodeOptionsLine()}`}
            </Text>
            <Text testID="shell-grid-view" class="text-xs text-muted-foreground">
              {`grid=${templatesController.view().rows}x${templatesController.view().cols} big=${JSON.stringify(templatesController.view().templateNow?.big ?? null)} err=${templatesController.error() ?? "none"} applyRes=${templateApplyResult()}`}
            </Text>
            <Text testID="shell-bookmark-count" class="text-xs text-muted-foreground">
              {`bookmarks=${bookmarks.state().rows.length}`}
            </Text>
            <Text testID="shell-checkup-summary" class="text-xs text-muted-foreground">
              {`checkup=${checkup.summary()}`}
            </Text>
            <Text testID="shell-update-state" class="text-xs text-muted-foreground">
              {`updateMsg=${updateController.state().message} · updateOffer=${updateOfferVersion()}`}
            </Text>
            <Text testID="shell-probe" class="text-xs text-muted-foreground">
              {deps.probeText ? deps.probeText() : "probe=off"}
            </Text>
            <Text testID="shell-media-notice" class="text-xs text-muted-foreground">
              {`mediaNotice=${media.notice() ?? "none"} · handle=${media.handle() ?? "none"}`}
            </Text>
            <Text testID="shell-active-cell" class="text-xs text-muted-foreground">
              {`active=${actionStateSnapshot().activeCellId ?? "none"} · cells=${actionStateSnapshot().order.length}`}
            </Text>
            <If when={playback.view().cells.length > 0}>
              <Text testID="playback-engine-status" class="text-xs text-muted-foreground">
                {playback.view().engineStatus}
              </Text>
            </If>
          </View>
        ) : null}
      </View>

      {/* Every dialog is a sibling of the player column, never a flex child of
          it, and lives in a zero-sized region: a closed dialog is not mounted
          at all (`ui` Dialog) and a component that keeps a layout wrapper (the
          keymap editor's `flex-1`) cannot take half the window from the canvas
          (ADR 0030 §8, ADR 0032 §4). */}
      <View style={{ width: 0, height: 0 }}>
        <SettingsHubDialog
          open={settingsOpen()}
          onOpenChange={({ open }) => {
            if (!open) settings.flush();
            settingsOpen.set(open);
          }}
          context={hubContext}
        />
        <CheckupDialog
          open={checkupOpen()}
          onOpenChange={({ open }) => checkupOpen.set(open)}
          controller={checkup}
          translate={tSource}
          disposeOnUnmount={false}
        />
        <KeymapEditor
          open={shortcutsOpen()}
          onOpenChange={({ open }) => shortcutsOpen.set(open)}
          store={keymapStore}
          labelOf={(chord) => qtChordLabel(chord, keystrokeLabel)}
          {...(deps.keymapFileDialogs !== undefined ? { fileDialogs: deps.keymapFileDialogs } : {})}
        />
        <BookmarksDialog
          open={bookmarksOpen()}
          onOpenChange={(open) => bookmarksOpen.set(open)}
          isShared={bookmarks.state().isShared}
          rows={bookmarks.state().rows}
          format={deps.bookmarkFormat}
          warning={bookmarks.state().warning}
          undoLabel={bookmarks.state().undo === null ? null : "Bookmark removed"}
          onGoTo={(row) => bookmarks.goTo(row)}
          onRename={(row, name) => bookmarks.renameBookmark(row, name)}
          onDelete={(row) => bookmarks.deleteBookmark(row)}
          onUndo={() => bookmarks.undoDelete()}
          onShareRequest={(target) => bookmarks.sharePrompt(target)}
          onShareApply={(target) => bookmarks.requestShare(target)}
          testID="shell-bookmarks-dialog"
        />
        <BookmarkLibraryDialog
          open={libraryOpen()}
          onOpenChange={(open) => libraryOpen.set(open)}
          rows={() => bookmarks.state().rows}
          context={scopeContext}
          timeLabel={(ms) => deps.bookmarkFormat.msTimeTxt(ms, null, true, 3)}
          onGoTo={(row) => bookmarks.goTo(row)}
          onRename={(row, name) => bookmarks.renameBookmark(row, name)}
          onDelete={(rows) => {
            for (const row of rows) bookmarks.deleteBookmark(row);
          }}
          confirmDelete={deps.confirmLibraryDelete}
          onExport={(rows) => {
            deps.libraryBackupExport(rows);
            note(`Bookmark library export requested (${rows.length} rows)`);
          }}
          onImport={() => {
            deps.libraryBackupImport();
            note("Bookmark library import requested");
          }}
        />
        <GridTemplateManagerDialog
          open={templatesOpen()}
          onOpenChange={(open) => templatesOpen.set(open)}
          view={templatesController.view()}
          builtIns={templatesController.builtIns()}
          suggestedName={templatesSuggested()}
          error={templatesController.error()}
          onApplyBuiltIn={(name) => {
            templateApplyResult.set(`running:${name}`);
            void templatesController
              .applyBuiltIn(name)
              .then((ok) => {
                templateApplyResult.set(`${name}=${String(ok)}`);
                if (ok && playback.view().cells.length > 0) {
                  playback.applyGridState(templatesController.session().grid_state);
                }
                syncTemplates();
              })
              .catch((e: unknown) => templateApplyResult.set(`threw:${String(e)}`));
          }}
          onApplyOwn={(index) => {
            void templatesController.applyOwn(index).then((ok) => {
              if (ok && playback.view().cells.length > 0) {
                playback.applyGridState(templatesController.session().grid_state);
              }
              syncTemplates();
            });
          }}
          onSave={(name) => {
            void templatesController.saveCurrent(name).then(syncTemplates);
          }}
          onRename={(index, name) => {
            void templatesController.renameOwn(index, name).then(syncTemplates);
          }}
          onDelete={(index) => {
            void templatesController.deleteOwn(index).then(syncTemplates);
          }}
          onDeleteAll={() => {
            void templatesController.deleteAll().then(syncTemplates);
          }}
        />
        <LegacyImportPrompt controller={legacyImport} canChooseFile={deps.legacyChooseFile !== undefined} />
        <LegacyImportDialog controller={legacyImport} canChooseFile={deps.legacyChooseFile !== undefined} />
        <AboutDialog
          open={aboutOpen()}
          onOpenChange={(open) => aboutOpen.set(open)}
          appVersion={APP_VERSION}
          coreVersion={CORE_VERSION}
          nshVersion={NSH_VERSION}
          translate={tSource}
          onOpenCredits={() => {
            aboutOpen.set(false);
            creditsOpen.set(true);
          }}
        />
        <TranslationsCredits
          open={creditsOpen()}
          onOpenChange={({ open }) => creditsOpen.set(open)}
          onOpenUrl={(url) => trackedOpenUrl(url)}
        />
        <UpdateNoticeDialog
          state={updateController.state()}
          translate={tSource}
          onOpenChange={(open) => {
            if (!open) updateController.later();
          }}
          onOpenDownloadPage={() => {
            void updateController.openDownloadPage();
          }}
          onLater={() => updateController.later()}
          onSkip={() => {
            void updateController.skipThisVersion();
          }}
        />
      </View>
      <If when={updateController.state().banner !== null && !anyModalOpen()}>
        <View style={{ position: "absolute", right: 16, bottom: 16, zIndex: 50 }}>
          <UpdateAvailableBanner
            update={updateController.state().banner ?? { version: "", releaseUrl: "", notes: "" }}
            appName="NativePlayer"
            translate={tSource}
            onView={() => {
              settingsOpen.set(false);
              updateController.viewUpdate();
            }}
            onSkip={() => {
              void updateController.skipThisVersion();
            }}
            onDismiss={() => updateController.dismissBanner()}
          />
        </View>
      </If>
    </View>
  );

  /** Mirror the canvas into the playlist document, so Save writes what plays.
   *
   * An idle shell writes nothing: with no cells and no open file there is no
   * document to change. Opening a `.gpls` is not a change either — the session
   * resets its baseline right after `applyPlaylist` returns (ADR 0012). */
  function syncPlaylistDocument(): void {
    const cells = playback.view().cells;
    const document = playlistSession.state();
    // An idle shell writes nothing: no cells, no open file and no recorded
    // videos is nothing to change. (Closing the last cell of an untitled
    // document does clear it, so Save never writes a video that is gone.)
    if (cells.length === 0 && document.currentPath === null && document.videos.length === 0) {
      return;
    }
    playlistSession.setVideos(cells.map((cell) => ({ uri: cell.uri, title: cell.title })));
    const gridState = playback.gridStateJson();
    if (gridState === null) return;
    try {
      const parsed = JSON.parse(gridState) as unknown;
      if (typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)) {
        playlistSession.setGridState(parsed as Record<string, unknown>);
      }
    } catch {
      // A layout whose JSON cannot be read leaves the document's grid alone.
    }
  }

  function setSchemeDirect(next: "light" | "dark"): void {
    deps.applyColorScheme(next);
  }

  function languageValueFromSettings(): string {
    const value = settings.value("player/language");
    return typeof value === "string" ? value : "system";
  }

  function updateOfferVersion(): string {
    const offer = updateController.state().dialogUpdate;
    return offer ? offer.version : "none";
  }

  function decodeOptionsLine(): string {
    try {
      decodeController.hwdec();
      return decodeController.sessionOpenOptions();
    } catch {
      return "unavailable";
    }
  }

  function openDialogSummary(): string {
    const openList = [
      settingsOpen() ? "settings" : "",
      checkupOpen() ? "checkup" : "",
      shortcutsOpen() ? "shortcuts" : "",
      bookmarksOpen() ? "bookmarks" : "",
      libraryOpen() ? "library" : "",
      templatesOpen() ? "templates" : "",
      creditsOpen() ? "credits" : "",
    ].filter((s) => s !== "");
    return openList.length > 0 ? openList.join(",") : "none";
  }
}

/**
 * Route every engine command: a canvas cell is played by the canvas, anything
 * else reaches the injected `deps.engine` adapter unchanged (so an embedding
 * host keeps its own engine, and the memory host keeps its recording spies).
 */
function routeEngine(
  playback: PlaybackController,
  fallback: Partial<ActionEngine> | undefined,
): Partial<ActionEngine> {
  const canvas = playback.actionEngine;
  const pick = (id: string): Partial<ActionEngine> | undefined =>
    playback.hasCell(id) ? canvas : fallback;
  return {
    play: (id) => pick(id)?.play?.(id),
    pause: (id) => pick(id)?.pause?.(id),
    togglePause: (id) => pick(id)?.togglePause?.(id),
    stop: (id) => pick(id)?.stop?.(id),
    seekRelative: (id, deltaMs) => pick(id)?.seekRelative?.(id, deltaMs),
    setVolumePercent: (id, percent) => pick(id)?.setVolumePercent?.(id, percent),
    setVolumeMax: (id, percent) => pick(id)?.setVolumeMax?.(id, percent),
    setMuted: (id, muted) => pick(id)?.setMuted?.(id, muted),
    toggleMute: (id) => pick(id)?.toggleMute?.(id),
    setRate: (id, rate) => pick(id)?.setRate?.(id, rate),
    setLoopRange: (id, startMs, endMs) => pick(id)?.setLoopRange?.(id, startMs, endMs),
    clearLoop: (id) => pick(id)?.clearLoop?.(id),
    setEndAction: (id, action) => pick(id)?.setEndAction?.(id, action),
    selectTrack: (id, kind, trackId) => pick(id)?.selectTrack?.(id, kind, trackId),
  };
}

/**
 * The decode policy a canvas source opens with: exactly the values the
 * decoding dialog's policy gives a `PlayerEngine` session (`hwdec` and its
 * extra-frames pool), read from the one controller that owns that setting.
 */
function readDecodePolicy(controller: {
  sessionOpenOptions(mode?: string): string;
}): { hwdec?: string; hwdecExtraFrames?: string } {
  // The software render context draws frames from system memory, so only the
  // policies that end in one are usable here: a decode mode that keeps frames
  // on the GPU (`videotoolbox` without `-copy`) would black-screen a cell, and
  // falls back to the software decoder instead of showing nothing.
  const canvasSafe = new Set(["no", "auto-safe", "auto-copy", "videotoolbox-copy"]);
  try {
    const parsed = JSON.parse(controller.sessionOpenOptions()) as unknown;
    if (typeof parsed !== "object" || parsed === null) return {};
    const record = parsed as Record<string, unknown>;
    const hwdec = record["hwdec"];
    const extra = record["hwdec-extra-frames"];
    return {
      hwdec: typeof hwdec === "string" && canvasSafe.has(hwdec) ? hwdec : "no",
      ...(typeof extra === "string" && extra !== "" ? { hwdecExtraFrames: extra } : {}),
    };
  } catch {
    // No policy answer: the Rust default option set (`hwdec=no`) stays in force.
    return {};
  }
}
