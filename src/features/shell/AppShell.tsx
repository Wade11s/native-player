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

import { cleanup, colorScheme, createMotion, effect, host, Scroll, signal, Text, View } from "nsh";
import { Menu } from "nsh/desktop";
import { PlayerCore } from "player-core";

import { Button, Dialog, Icon, Slider, Switch, motion } from "../../ui";

import { dispatchAction } from "../../runtime/actions";
import { actionStateSnapshot } from "../../runtime/activeCellStore";
import { keystrokeLabel } from "../../runtime/actionKeymap";
import { showCellContextMenu } from "../../runtime/actionMenus";
import type { ActionContext, ActionEngine } from "../../runtime/actionTypes";

import {
  BookmarksDialog,
  createBookmarkController,
  type BookmarkController,
} from "../bookmarks";
import { DecodeSettingsSection, createDecodeController } from "../decoding";
import { CheckupDialog, createCheckupController } from "../diagnostics";
import {
  I18nSettingsSection,
  TranslationsCredits,
  createLocalizedActionContext,
  initializeI18n,
  tSource,
} from "../i18n";
import { IntakePanel } from "../intake/IntakePanel";
import { InMemoryPlaybackBridge } from "../playback/InMemoryPlaybackBridge";
import { PlaybackCanvasStage } from "../playback/PlaybackCanvas";
import { createPlaybackController, type PlaybackController } from "../playback/PlaybackController";
import { BookmarkLibraryDialog, deleteActionEnabled } from "../libraryTools";
import { MediaSessionToggle, createMediaSessionController } from "../mediaSession";
import { GridTemplateManagerDialog, createGridTemplatesController } from "../gridTemplates";
import type { GridSession } from "../gridTemplates";
import {
  KeymapEditor,
  createKeymapBindingPort,
  createKeymapStore,
  qtChordLabel,
} from "../shortcuts";
import {
  SettingsDialog,
  createSettingsActionIntents,
  createSettingsController,
  createPlaylistSession,
  sessionTexts,
  unsavedPromptText,
} from "../settings";
import type { PlaylistSession } from "../settings/playlistSession";
import { createLegacyImportController, LegacyImportDialog, LegacyImportPrompt } from "../settingsImport";
import {
  UpdateCenter,
  buildCheckForUpdatesItem,
  createUpdateController,
  type UpdateController,
} from "../updates";

import { APP_VERSION, NSH_VERSION } from "./appInfo";
import { createProductionShellDeps, shellExtraIntents, type ShellDeps } from "./shellDeps";
import { jsonSettingsPort } from "./shellPorts";
import { readShellLaunchConfig } from "./shellLaunch";
import { buildShellApplicationMenuItems, type ShellMenuActions } from "./shellMenus";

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

  const enter = createMotion({
    initial: { opacity: 0, translateY: motion.enterRise, scale: motion.enterScale },
    enter: {
      keyframes: {
        opacity: [0, 1],
        translateY: [motion.enterRise, 0],
        scale: [motion.enterScale, 1],
      },
      duration: motion.slow,
      easing: "easeOut",
    },
  });

  const settingsOpen = signal(false);
  const checkupOpen = signal(false);
  const shortcutsOpen = signal(false);
  const bookmarksOpen = signal(false);
  const libraryOpen = signal(false);
  const templatesOpen = signal(false);
  const creditsOpen = signal(false);
  const languageUpdatesOpen = signal(false);
  const playbackDecodingOpen = signal(false);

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
  const playback: PlaybackController = createPlaybackController({
    // A `ShellDeps` without a bridge gets the simulation, never the real one:
    // a test host must never spawn an mpv core through a missing field.
    bridge: deps.playback ?? new InMemoryPlaybackBridge(),
    config: {
      silent: playbackConfig.silent,
      volumePercent: Math.round(settings.number("video_defaults/volume", 1) * 100),
      volumeMaxPercent: settings.number("video_defaults/volume_max", 100),
      muted: false,
      ...decodePolicy,
    },
    onContextMenu: (cellId, at) => {
      const context = actionContextRef;
      if (context !== null) showCellContextMenu(cellId, at, context);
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
    intents: {
      ...createSettingsActionIntents({ session: playlistSession, openSettings: () => settingsOpen.set(true) }),
      ...shellExtraIntents(deps, () => {
        lastIntent.set("checkForUpdates");
        void updateController.checkNowManual();
      }),
      openAbout: () => creditsOpen.set(true),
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
    },
  });
  actionContextRef = localizedActionContext;

  // 5. Keymap store: the ONLY live keymap binding owner.
  const keymapStore = createKeymapStore({
    port: deps.settingsPort,
    handle: settings.state().handle,
    binding: deps.keymapBinding ?? createKeymapBindingPort({ reopenClosedVideo: () => deps.reopenClosedVideo() }),
    dispatchContext: () => localizedActionContext,
    autoApplyBindings: true,
    labelOf: (chord) => qtChordLabel(chord, keystrokeLabel),
  });
  keymapStore.load();
  keymapStore.applyLive();

  // 7. Media session controller (the decoding controller was created with the
  //    playback stage, which reads its policy).
  const media = createMediaSessionController({
    port: deps.mediaSessionPort,
    native: deps.mediaSessionNative,
    config: { dataDir: deps.dataDir, targetPolicy: "active" },
    applyEffect: deps.mediaSessionApplyEffect ?? ((effectItem) => {
      if (effectItem.kind === "triggerAction") {
        dispatchAction(effectItem.actionId, localizedActionContext);
      }
    }),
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
  const bookmarks: BookmarkController = createBookmarkController({
    port: deps.bookmarksPort,
    format: deps.bookmarkFormat,
    dataDir: deps.dataDir,
    cells: deps.bookmarkCells,
    playback: (cellId) => ({
      positionMs: deps.bookmarkPositionMs(cellId),
      durationMs: 120_000,
      loopStartMs: 0,
      loopEndMs: 0,
    }),
    seek: { seekAbsolute: (cellId, ms, exact) => deps.seekAbsolute(cellId, ms, exact) },
    settings: { bookmarksShared: true, overlayLine: true, overlayMarks: true },
    persistShared: () => note("Playlist bookmark sharing updated in playlist settings"),
    activeCell: () => actionStateSnapshot().activeCellId ?? deps.bookmarkCells()[0]?.cell ?? null,
    onSetLoopRange: (startMs, endMs) => {
      const activeId = actionStateSnapshot().activeCellId;
      if (activeId !== null) deps.engine.setLoopRange?.(activeId, startMs, endMs);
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
    onCloseVideos: (ids) => note(`Grid template closed ${ids.length} cell(s)`),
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
      playbackDecodingOpen.set(true);
    },
    openLanguageUpdates: () => {
      lastIntent.set("menu:languageUpdates");
      languageUpdatesOpen.set(true);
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

  const openBookmarks = () => {
    lastIntent.set("toolbar:bookmarks");
    bookmarksOpen.set(true);
  };

  const scopeContext = () => ({
    currentUri: null,
    openCells: deps.bookmarkCells(),
    playlistUris: playlistSession.state().videos.map((v) => v.uri),
  });

  const settingsLabels = () => settings.text("player/language");

  return (
    <View class="relative h-full flex-1 bg-background">
      <View
        testID="shell-main-column"
        class="h-full gap-4 bg-background p-5 transition-colors duration-[180ms] ease-out motion-reduce:transition-none"
        style={{ height: "100%", flexShrink: 0 }}
      >
      <View
        testID="shell-card"
        style={enter.style}
        class="gap-4 rounded-(--radius) border border-border bg-card p-5 shadow-lg transition-colors duration-[180ms] ease-out motion-reduce:transition-none"
      >
        <View class="flex-row flex-wrap items-center justify-between gap-4">
          <View class="gap-1">
            <Text role="header" class="text-base font-semibold text-foreground">
              NativePlayer
            </Text>
            <Text testID="core-version" class="text-xs text-muted-foreground">
              {`player-core ${CORE_VERSION}`}
            </Text>
            <Text testID="shell-version-line" class="text-xs text-muted-foreground">
              {`App ${APP_VERSION} · NSH ${NSH_VERSION}`}
            </Text>
          </View>

          <View class="flex-row items-center gap-3">
            <Text testID="scheme-label" class="text-sm text-muted-foreground">
              {`Appearance: ${dark() ? "Dark" : "Light"}`}
            </Text>
            <Button
              variant="outline"
              size="sm"
              accessibilityLabel="Toggle color scheme"
              testID="theme-toggle"
              onPress={() => setSchemeDirect(dark() ? "light" : "dark")}
            >
              <View class="relative size-4">
                <View
                  class={`absolute inset-0 items-center justify-center transition-opacity duration-[240ms] ease-in-out motion-reduce:transition-none`}
                  style={{ opacity: dark() ? 0 : 1 }}
                >
                  <Icon name="sun" size={14} />
                </View>
                <View
                  class={`absolute inset-0 items-center justify-center transition-opacity duration-[240ms] ease-in-out motion-reduce:transition-none`}
                  style={{ opacity: dark() ? 1 : 0 }}
                >
                  <Icon name="moon" size={14} />
                </View>
              </View>
              <Text>{dark() ? "Light" : "Dark"}</Text>
            </Button>
          </View>
        </View>

        <View class="flex-row flex-wrap gap-2">
          <Button size="sm" variant="primary" testID="shell-add-files" accessibilityLabel="Add Files…" onPress={() => void openFiles()}>
            <Text>Add Files…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-add-folder" accessibilityLabel="Add Folder…" onPress={() => void openFolder()}>
            <Text>Add Folder…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-playlist" accessibilityLabel="Open Playlist" onPress={() => { lastIntent.set("toolbar:openPlaylist"); void playlistSession.open(); }}>
            <Text>Open Playlist…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-settings" accessibilityLabel="Open Settings" onPress={() => { lastIntent.set("toolbar:settings"); settingsOpen.set(true); }}>
            <Text>Settings…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-checkup" accessibilityLabel="Open Checkup" onPress={() => { lastIntent.set("toolbar:checkup"); checkupOpen.set(true); }}>
            <Text>Checkup…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-add-bookmark" accessibilityLabel="Add Bookmark" onPress={() => { lastIntent.set("toolbar:addBookmark"); bookmarks.addBookmark(); }}>
            <Text>Add Bookmark</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-bookmarks" accessibilityLabel="Open Bookmarks" onPress={openBookmarks}>
            <Text>Bookmarks…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-bookmark-library" accessibilityLabel="Open Bookmark Library" onPress={() => { lastIntent.set("toolbar:library"); libraryOpen.set(true); }}>
            <Text>Bookmark Library…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-templates" accessibilityLabel="Open Grid Templates" onPress={() => { lastIntent.set("toolbar:templates"); syncTemplates(); templatesOpen.set(true); }}>
            <Text>Grid Templates…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-shortcuts" accessibilityLabel="Open Keyboard Shortcuts" onPress={() => { lastIntent.set("toolbar:shortcuts"); shortcutsOpen.set(true); }}>
            <Text>Keyboard Shortcuts…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-legacy-import" accessibilityLabel="Import Legacy Settings" onPress={() => { lastIntent.set("toolbar:legacy"); legacyImport.openManual(); }}>
            <Text>Import from GridPlayer…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-language-updates" accessibilityLabel="Open Language and Updates" onPress={() => { lastIntent.set("toolbar:languageUpdates"); languageUpdatesOpen.set(true); }}>
            <Text>Language &amp; Updates…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-playback-decoding" accessibilityLabel="Open Decoding and Playback" onPress={() => { lastIntent.set("toolbar:playbackDecoding"); playbackDecodingOpen.set(true); }}>
            <Text>Decoding &amp; Playback…</Text>
          </Button>
          <Button size="sm" variant="outline" testID="shell-open-credits" accessibilityLabel="Open Translation Credits" onPress={() => { lastIntent.set("toolbar:credits"); creditsOpen.set(true); }}>
            <Text>Translation Credits…</Text>
          </Button>
          <Button
            size="sm"
            variant="outline"
            testID="shell-move-to-trash"
            accessibilityLabel="Move Active File to Trash"
            disabled={!deleteActionEnabled(deps.trashActionState())}
            onPress={() => {
              if (!deleteActionEnabled(deps.trashActionState())) return;
              lastIntent.set("toolbar:moveToTrash");
              deps.moveToTrash();
            }}
          >
            <Text>Move to Trash</Text>
          </Button>
        </View>
      </View>

      {/* The video stage: as tall as the window leaves it. */}
      <View
        testID="playback-canvas"
        class="relative flex-1 overflow-hidden rounded-(--radius) border border-border bg-video-bg transition-colors duration-[180ms] ease-out motion-reduce:transition-none"
        onLayout={(event) =>
          playback.setContainerSize(event.bounds.size.width, event.bounds.size.height)
        }
      >
        <PlaybackCanvasStage
          controller={playback}
          nativeViews={playback.nativeViews}
          onOpenFiles={() => void openFiles()}
          onOpenFolder={() => void openFolder()}
          onOpenPlaylist={() => void playlistSession.open()}
        />
      </View>

      {/* The workspace cards below the stage, bounded so the grid never
          shrinks under the cards as dialogs come and go (ADR 0030 §8). */}
      <Scroll testID="shell-workspace-scroll" class="max-h-44" contentClass="gap-3">
        <View class="flex-row flex-wrap items-start gap-3">
          <IntakePanel />
          <View class="min-w-72 flex-1 gap-2 rounded-(--radius) border border-border bg-card p-3 transition-colors duration-[180ms] ease-out motion-reduce:transition-none">
            <View class="flex-row flex-wrap items-center justify-between gap-3">
              <Text role="header" class="text-sm font-semibold text-foreground">
                Audio and session
              </Text>
              <View class="flex-row items-center gap-2">
                <Text class="text-sm text-foreground">Mute audio</Text>
                <Switch
                  checked={muted()}
                  onChange={({ checked }) => {
                    muted.set(checked);
                    deps.audio.setMuted(checked);
                    playback.setActiveMuted(checked);
                  }}
                  accessibilityLabel="Mute audio"
                  testID="switch-mute"
                />
                <Text testID="mute-value" class="text-xs text-muted-foreground">
                  {muted() ? "On" : "Off"}
                </Text>
              </View>
            </View>

            <View class="flex-row flex-wrap items-center gap-3">
              <Text class="text-sm text-foreground">Volume</Text>
              <View class="w-40">
                <Slider
                  value={volume()}
                  min={0}
                  max={100}
                  accessibilityLabel="Volume"
                  testID="slider-volume"
                  onChange={({ value }) => {
                    const next = typeof value === "number" ? value : value[1];
                    volume.set(next);
                    deps.audio.setVolumePercent(next);
                    playback.setActiveVolume(next);
                  }}
                />
              </View>
              <Text testID="volume-value" class="text-xs text-muted-foreground">
                {`${volume()}%`}
              </Text>
              <Text testID="shell-active-cell" class="text-xs text-muted-foreground">
                {`active=${actionStateSnapshot().activeCellId ?? "none"} · cells=${actionStateSnapshot().order.length}`}
              </Text>
              <Text testID="playback-summary" class="text-xs text-muted-foreground">
                {playback.view().summaryText}
              </Text>
              <If when={playback.view().cells.length > 0}>
                <Text testID="playback-engine-status" class="text-xs text-muted-foreground">
                  {playback.view().engineStatus}
                </Text>
              </If>
            </View>
          </View>
        </View>
      </Scroll>

      {showDiagnostics ? (
        <View
          testID="shell-diagnostics"
          class="gap-1 rounded-(--radius) border border-border bg-card px-4 py-3 text-muted-foreground"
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
        </View>
      ) : (
        <View class="rounded-(--radius) border border-border bg-card px-4 py-2.5">
          <Text testID="shell-footer-status" class="text-xs text-muted-foreground">
            {statusNotice()}
          </Text>
        </View>
      )}

      </View>

      <SettingsDialog
        open={settingsOpen()}
        onOpenChange={({ open }) => settingsOpen.set(open)}
        controller={settings}
        scope="global"
      />
      <CheckupDialog
        open={checkupOpen()}
        onOpenChange={({ open }) => checkupOpen.set(open)}
        controller={checkup}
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
              syncTemplates();
            })
            .catch((e: unknown) => templateApplyResult.set(`threw:${String(e)}`));
        }}
        onApplyOwn={(index) => {
          void templatesController.applyOwn(index).then(syncTemplates);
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
      <TranslationsCredits
        open={creditsOpen()}
        onOpenChange={({ open }) => creditsOpen.set(open)}
        onOpenUrl={(url) => trackedOpenUrl(url)}
      />

      <Dialog
        open={languageUpdatesOpen()}
        onOpenChange={(open) => languageUpdatesOpen.set(open)}
        title="Language and Updates"
        description="Choose the interface language and automatic update policy."
        testID="shell-language-updates-dialog"
        footer={
          <Button variant="outline" testID="close-language-updates" accessibilityLabel="Close language and updates" onPress={() => languageUpdatesOpen.set(false)}>
            <Text>Close</Text>
          </Button>
        }
      >
        <View class="gap-3">
          <I18nSettingsSection
            value={languageValueFromSettings()}
            onChange={({ value }) => {
              appliedLanguage.set(value);
              deps.applyLanguageSetting(value);
              settings.set("player/language", value);
              note(`Language set to ${value}`);
            }}
            onOpenUrl={(url) => trackedOpenUrl(url)}
            testID="shell-i18n-section"
          />
          <UpdateCenter controller={updateController} currentVersion={APP_VERSION} translate={tSource} />
        </View>
      </Dialog>

      <Dialog
        open={playbackDecodingOpen()}
        onOpenChange={(open) => playbackDecodingOpen.set(open)}
        title="Decoding and Playback"
        description="Hardware decoding policy and Now Playing media keys."
        testID="shell-playback-decoding-dialog"
        footer={
          <Button variant="outline" testID="close-playback-decoding" accessibilityLabel="Close decoding and playback" onPress={() => playbackDecodingOpen.set(false)}>
            <Text>Close</Text>
          </Button>
        }
      >
        <View class="gap-3">
          <DecodeSettingsSection controller={decodeController} translate={tSource} />
          <MediaSessionToggle
            enabled={media.isEnabled()}
            onChange={({ checked }) => media.setEnabled(checked)}
          />
        </View>
      </Dialog>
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
      languageUpdatesOpen() ? "languageUpdates" : "",
      playbackDecodingOpen() ? "playbackDecoding" : "",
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
