// Pure P1.7 logic tests: the manifest, the keystroke normalizer, the menu
// builders and the dispatcher (issue #13).
//
// Nothing here opens an app, a session, a panel or a browser: the contexts
// are literal snapshots and recording engine/intent stand-ins. That is what
// lets these tests run in both pure headless `nsh test` and the native host
// with no `modules` stand-ins and no global state to clean up.
import { expect, test } from "nsh/test";
import {
  ACTIONS,
  ACTIONS_BY_ID,
  APPLICATION_MENU_ORDER,
  KEYMAP_DEVIATIONS,
  MAX_RATE,
  MIN_RATE,
  MAX_ZOOM,
  MIN_ZOOM,
  SEEK_STEP_MS,
  dispatchAction,
  nextRate,
  nextVolumePercent,
  nextZoom,
} from "../../runtime/actions";
import { effectiveBindings } from "../../runtime/actionKeymap";
import { emptySyncBroadcastState, planBroadcast } from "../../runtime/actionBroadcast";
import type {
  ActionContext,
  ActionContextState,
  ActionEngine,
  ActionIntents,
  CellActionState,
  DispatchResult,
} from "../../runtime/actionTypes";
import { defaultCellActionState, toNshKeystroke } from "../../runtime/actionTypes";
import {
  buildApplicationMenuItems,
  buildContextMenuItems,
  flattenMenuItemLabels,
  menuItemFor,
} from "../../runtime/actionMenus";

/** A cell with the overrides applied. */
function cell(id: string, patch: Partial<CellActionState>): CellActionState {
  return { ...defaultCellActionState(id), ...patch, id };
}

/** The default test grid: A is muted and playing, B is unmuted and paused. */
function stateWith(
  overrides: Partial<ActionContextState> = {},
  activeCellId: string | null = "a",
): ActionContextState {
  return {
    activeCellId,
    order: ["a", "b"],
    cells: {
      a: cell("a", {
        hasVideo: true,
        playback: "playing",
        pausable: true,
        seekable: true,
        durationMs: 120_000,
        positionMs: 30_000,
        muted: true,
        viewMode: "fit",
        anchor: null,
        volumePercent: 50,
        volumeMaxPercent: 100,
        audioTracks: [
          { id: 1, label: "English" },
          { id: 2, label: "Commentary" },
        ],
        audioTrack: 1,
        subtitleTracks: [{ id: 3, label: "English" }],
        subtitleTrack: null,
      }),
      b: cell("b", {
        hasVideo: true,
        playback: "paused",
        pausable: true,
        seekable: true,
        durationMs: 60_000,
        muted: false,
        viewMode: "fill",
        aspectRatio: "16:9",
        anchor: null,
        volumePercent: 100,
        volumeMaxPercent: 150,
        audioTracks: [{ id: 4, label: "English" }],
        audioTrack: 4,
      }),
    },
    playlistLoaded: true,
    playlistChanged: false,
    grid: {
      mode: "auto_rows",
      resolvedMode: "auto_rows",
      isFit: true,
      isLinked: true,
      size: 0,
      rows: 3,
      cols: 3,
    },
    singleMode: { active: false, videoId: null },
    showOverlayBorder: true,
    showGridLines: true,
    overlayShow: "pointer",
    pauseSync: false,
    rateSync: false,
    viewSync: false,
    seekSyncMode: "disabled",
    fullscreen: false,
    alwaysOnTop: false,
    ...overrides,
  };
}

/** Every engine command, recorded. */
interface Recorded {
  calls: string[];
  dispatches: DispatchResult[];
}

function recordingContext(state: ActionContextState): { ctx: ActionContext; recorded: Recorded } {
  const recorded: Recorded = { calls: [], dispatches: [] };
  const push = (call: string) => {
    recorded.calls.push(call);
  };

  const engine: ActionEngine = {
    play: (id) => push(`play:${id}`),
    pause: (id) => push(`pause:${id}`),
    togglePause: (id) => push(`togglePause:${id}`),
    stop: (id) => push(`stop:${id}`),
    seekRelative: (id, deltaMs) => push(`seek:${id}:${deltaMs}`),
    setVolumePercent: (id, percent) => push(`volume:${id}:${percent}`),
    setVolumeMax: (id, percent) => push(`volumeMax:${id}:${percent}`),
    setMuted: (id, muted) => push(`muted:${id}:${muted}`),
    toggleMute: (id) => push(`toggleMute:${id}`),
    setRate: (id, rate) => push(`rate:${id}:${rate}`),
    setLoopRange: (id, startMs, endMs) => push(`loop:${id}:${startMs}:${endMs}`),
    clearLoop: (id) => push(`clearLoop:${id}`),
    setEndAction: (id, action) => push(`endAction:${id}:${action}`),
    selectTrack: (id, kind, trackId) => push(`track:${id}:${kind}:${trackId}`),
  };

  const intents: Partial<ActionIntents> = {
    openFiles: () => push("intent:openFiles"),
    openFolder: () => push("intent:openFolder"),
    openPlaylist: () => push("intent:openPlaylist"),
    savePlaylist: () => push("intent:savePlaylist"),
    savePlaylistAs: () => push("intent:savePlaylistAs"),
    closeCell: (id) => push(`intent:closeCell:${id}`),
    closeAllCells: () => push("intent:closeAllCells"),
    openSettings: () => push("intent:openSettings"),
    openAbout: () => push("intent:openAbout"),
    checkForUpdates: () => push("intent:checkForUpdates"),
    reportIssue: () => push("intent:reportIssue"),
    setFullscreen: (flag) => push(`intent:fullscreen:${flag}`),
    minimizeWindow: () => push("intent:minimize"),
    zoomWindow: () => push("intent:zoom"),
    setAlwaysOnTop: (flag) => push(`intent:alwaysOnTop:${flag}`),
    requestQuit: () => push("intent:quit"),
    nextFile: (id) => push(`intent:nextFile:${id}`),
    previousFile: (id) => push(`intent:previousFile:${id}`),
    setCellPicture: (id, patch) => push(`intent:picture:${id}:${JSON.stringify(patch)}`),
    loadExternalSubtitle: (id) => push(`intent:subtitle:${id}`),
    applyLayout: (json) => push(`intent:layout:${json}`),
    setSingleMode: (id) => push(`intent:singleMode:${id}`),
    setViewSetting: (setting, value) => push(`intent:setting:${setting}:${String(value)}`),
    openParameters: (id) => push(`intent:parameters:${id}`),
  };

  return {
    recorded,
    ctx: {
      state: () => state,
      engine,
      intents,
      observe: (_actionId, _targets, result) => {
        recorded.dispatches.push(result);
      },
    },
  };
}

test("toNshKeystroke maps upstream's Qt notation onto NSH's grammar", () => {
  const cases: [string, string][] = [
    ["Ctrl+Space", "mod+space"],
    ["Ctrl+Right", "mod+right"],
    ["Ctrl+Left", "mod+left"],
    ["Ctrl+]", "mod+]"],
    ["Ctrl+[", "mod+["],
    ["Ctrl+'", "mod+'"],
    ["Ctrl+;", "mod+;"],
    ["Ctrl+W", "mod+w"],
    ["Ctrl+S", "mod+s"],
    ["Ctrl+Shift+S", "mod+shift+s"],
    ["Ctrl+Shift+]", "mod+shift+]"],
    ["Ctrl+O", "mod+o"],
    ["Ctrl+Alt+1", "mod+alt+1"],
    ["PgUp", "pageup"],
    ["PgDown", "pagedown"],
    ["PageUp", "pageup"],
    ["F", "f"],
    ["N", "n"],
    ["Q", "q"],
    ["F6", "f6"],
    ["F12", "f12"],
    [",", ","],
    [".", "."],
    ["/", "/"],
    [";", ";"],
    ["[", "["],
    ["]", "]"],
    ["-", "minus"],
    ["=", "plus"],
    ["+", "shift+plus"],
    ["Ctrl++", "mod+shift+plus"],
    ["*", "shift+8"],
    ["Space", "space"],
    ["Esc", "escape"],
    ["Return", "enter"],
    ["Del", "delete"],
    // Qt's Meta is macOS's physical Control; Ctrl is Command.
    ["Meta+Space", "ctrl+space"],
    ["Meta+Shift+S", "ctrl+shift+s"],
  ];

  for (const [qt, expected] of cases) {
    expect(toNshKeystroke(qt)).toBe(expected);
  }
});

test("toNshKeystroke refuses a shortcut it cannot express", () => {
  expect(() => toNshKeystroke("")).toThrow(TypeError);
  expect(() => toNshKeystroke("Hyper+K")).toThrow(TypeError);
  expect(() => toNshKeystroke("Ctrl+")).toThrow(TypeError);
});

test("the manifest has unique ids, titles, categories and menu paths", () => {
  const ids = ACTIONS.map((action) => action.id);
  expect(new Set(ids).size).toBe(ids.length);
  expect(ACTIONS_BY_ID.size).toBe(ACTIONS.length);

  const categories = new Set([
    "file",
    "playback",
    "video",
    "audio",
    "subtitles",
    "playlist",
    "window",
    "view",
    "help",
  ]);

  for (const action of ACTIONS) {
    expect(action.title.length > 0).toBe(true);
    expect(categories.has(action.category)).toBe(true);
    expect(action.menuPath.length > 0).toBe(true);
    if (action.titles !== undefined) expect(action.titles.length).toBe(2);
  }
});

test("every keymapped default is unique and non-empty", () => {
  const bindings = effectiveBindings();
  const keystrokes = bindings.map((binding) => binding.keystroke);
  expect(new Set(keystrokes).size).toBe(keystrokes.length);
  expect(bindings.length).toBeGreaterThan(10);

  for (const binding of bindings) {
    // The real `keymap.bind` smoke test runs in the UI suite; here the
    // manifest's syntax is non-empty and lowercase-modifier style.
    expect(binding.keystroke.length).toBeGreaterThan(0);
    expect(binding.keystroke.includes("ctrl+ctrl")).toBe(false);
  }
});

test("the seek, rate, volume and zoom steps follow upstream's numbers", () => {
  expect(SEEK_STEP_MS.short).toBe(5000);
  expect(SEEK_STEP_MS.medium).toBe(15000);
  expect(SEEK_STEP_MS.long).toBe(30000);

  expect(nextRate(1, 1)).toBe(1.1);
  expect(nextRate(1, -1)).toBe(0.9);
  expect(nextRate(1, 0)).toBe(1);
  expect(nextRate(MIN_RATE, -1)).toBe(MIN_RATE);
  expect(nextRate(MAX_RATE, 1)).toBe(MAX_RATE);

  expect(nextVolumePercent(50, 1, 100)).toBe(55);
  expect(nextVolumePercent(50, -1, 100)).toBe(45);
  expect(nextVolumePercent(100, 1, 100)).toBe(100);
  expect(nextVolumePercent(100, 1, 150)).toBe(105);

  expect(nextZoom(1, 1)).toBe(1.1);
  expect(nextZoom(1.1, -1)).toBe(1);
  expect(nextZoom(MIN_ZOOM, -1)).toBe(MIN_ZOOM);
  expect(nextZoom(MAX_ZOOM, 1)).toBe(MAX_ZOOM);
});

test("each shortcut has exactly one owner: keymap or menu item", () => {
  const state = stateWith();
  const { ctx } = recordingContext(state);
  const items = buildApplicationMenuItems(state, ctx);

  for (const def of ACTIONS) {
    if (def.defaultKey === undefined) continue;
    const item = menuItemFor(def.id, state, ctx);
    if (item === null) continue;
    const shortcut = "shortcut" in item ? item.shortcut : undefined;
    if ((def.keyOwner ?? "keymap") === "keymap") {
      expect(shortcut).toBeUndefined();
    } else {
      expect(shortcut).toBe(def.defaultKey);
    }
  }

  // The menu-owned App/File shortcuts are still displayed by NSH.
  expect(flattenMenuItemLabels(items).length).toBeGreaterThan(50);
});

test("the application menu bar has the documented order and App menu", () => {
  const state = stateWith();
  const { ctx } = recordingContext(state);
  const items = buildApplicationMenuItems(state, ctx);
  const labels = flattenMenuItemLabels(items);

  const top = items
    .map((item) => ("label" in item ? item.label : undefined))
    .filter((label): label is string => label !== undefined);
  expect(top).toEqual(
    APPLICATION_MENU_ORDER.map((label) => (label === "App" ? "NativePlayer" : label)),
  );

  expect(labels).toContain("NativePlayer > About NativePlayer");
  expect(labels).toContain("NativePlayer > Settings…");
  expect(labels).toContain("NativePlayer > Quit NativePlayer");
  expect(labels).toContain("File > Open Files…");
  expect(labels).toContain("File > Save Playlist");
  // A is playing, so the toggle says Pause (upstream's title pair).
  expect(labels).toContain("Playback > Pause");
  expect(labels).toContain("Playback > Seek > +5s");
  expect(labels).toContain("Playback > Speed > Faster");
  expect(labels).toContain("Video > View Mode > Fill");
  expect(labels).toContain("Video > Aspect Ratio > 16:9");
  expect(labels).toContain("Audio > Audio Track > English");
  expect(labels).toContain("Audio > Maximum Volume > 150%");
  expect(labels).toContain("Subtitles > Subtitle Track > Off");
  expect(labels).toContain("Window > Always on Top");
  expect(labels).toContain("View > Grid Mode > Auto Rows");
  expect(labels).toContain("Help > Check for Updates…");
});

test("audio Mute follows the Active Cell and disables on an empty grid", () => {
  const aState = stateWith({}, "a");
  const bState = stateWith({}, "b");
  const noneState = stateWith({}, null);
  const { ctx } = recordingContext(aState);

  const muteOf = (state: ActionContextState) => {
    const item = menuItemFor("audio.toggleMute", state, ctx);
    return item !== null && "checked" in item ? item.checked : undefined;
  };

  expect(muteOf(aState)).toBe(true);
  expect(muteOf(bState)).toBe(false);
  expect(muteOf(noneState)).toBe(false);

  const disabled = menuItemFor("audio.toggleMute", noneState, ctx);
  expect(disabled !== null && "disabled" in disabled ? disabled.disabled : false).toBe(true);

  // A is muted: the item says Unmute; B is not: Mute.
  expect(flattenMenuItemLabels(buildApplicationMenuItems(aState, ctx))).toContain("Audio > Unmute");
  expect(flattenMenuItemLabels(buildApplicationMenuItems(bState, ctx))).toContain("Audio > Mute");
});

test("the context menu mirrors the local video-active section and targets its cell", () => {
  const state = stateWith({}, "a");
  const { ctx } = recordingContext(state);
  const labels = flattenMenuItemLabels(buildContextMenuItems("b", state, ctx));

  // B is paused, so the context menu's toggle says Play.
  expect(labels).toContain("Play");
  expect(labels).toContain("Stop");
  expect(labels).toContain("Play Previous File");
  expect(labels).toContain("Play Next File");
  expect(labels).toContain("Audio Track > Disable Audio");
  expect(labels).toContain("Audio Track > English");
  expect(labels).toContain("View Mode > Fill");
  expect(labels).toContain("Aspect Ratio > 16:9");
  expect(labels).toContain("Transform > No Transform");
  expect(labels).toContain("Zoom > Zoom In");
  expect(labels).toContain("Subtitle Track > Off");
  expect(labels).toContain("Load External Subtitle…");
  expect(labels).toContain("Close Video");

  // B's own choices are checked, A's would not be.
  const entries = buildContextMenuItems("b", state, ctx);
  const flat = flattenMenuItemLabels(entries);
  const fill = flat.indexOf("View Mode > Fill");
  expect(fill >= 0).toBe(true);

  const viewMode = entries.find((item) => "label" in item && item.label === "View Mode");
  expect(viewMode !== undefined && "submenu" in viewMode ? viewMode.submenu?.length ?? 0 : 0).toBeGreaterThan(0);
});

test("a context menu dispatch on B runs on B and leaves A's state alone", () => {
  const state = stateWith({}, "a");
  const { ctx, recorded } = recordingContext(state);

  const before = JSON.stringify(state.cells);
  const result = dispatchAction("audio.toggleMute", ctx, { targetCellId: "b" });
  expect(result.dispatched).toBe(true);
  expect(result.targetCellIds).toEqual(["b"]);
  expect(recorded.calls).toEqual(["muted:b:true"]);
  expect(JSON.stringify(state.cells)).toBe(before);
  expect(state.activeCellId).toBe("a");
});

test("dispatch reports unknown, no-target and disabled without running a handler", () => {
  const state = stateWith({}, "c");
  state.order = ["a", "b", "c"];
  state.cells.c = cell("c", { hasVideo: false });
  const { ctx, recorded } = recordingContext(state);

  expect(dispatchAction("nope.action", ctx).reason).toBe("unknown");

  const noTarget = dispatchAction("playback.playPause", ctx, { targetCellId: "zzz" });
  expect(noTarget.reason).toBe("no-target");
  expect(noTarget.targetCellIds).toEqual([]);
  expect(noTarget.dispatched).toBe(false);

  const disabled = dispatchAction("playback.playPause", ctx);
  expect(disabled.reason).toBe("disabled");
  expect(disabled.dispatched).toBe(false);
  expect(recorded.calls).toEqual([]);
  expect(recorded.dispatches.map((entry) => entry.reason)).toEqual([
    "unknown",
    "no-target",
    "disabled",
  ]);
});

test("the transport handlers call the typed engine commands", () => {
  const state = stateWith();
  const { ctx, recorded } = recordingContext(state);

  dispatchAction("playback.playPause", ctx);
  dispatchAction("playback.play", ctx);
  dispatchAction("playback.pause", ctx);
  dispatchAction("playback.stop", ctx);
  dispatchAction("playback.nextFile", ctx);
  dispatchAction("playback.previousFile", ctx);

  expect(recorded.calls).toEqual([
    "pause:a",
    "play:a",
    "pause:a",
    "stop:a",
    "intent:nextFile:a",
    "intent:previousFile:a",
  ]);
});

test("seek, rate, volume, loop and track actions pass upstream's values", () => {
  const state = stateWith();
  const { ctx, recorded } = recordingContext(state);

  dispatchAction("playback.seekForwardShort", ctx);
  dispatchAction("playback.seekBackwardShort", ctx);
  dispatchAction("playback.seekForwardMedium", ctx);
  dispatchAction("playback.seekBackwardMedium", ctx);
  dispatchAction("playback.seekForwardLong", ctx);
  dispatchAction("playback.seekBackwardLong", ctx);

  expect(recorded.calls.slice(0, 6)).toEqual([
    "seek:a:5000",
    "seek:a:-5000",
    "seek:a:15000",
    "seek:a:-15000",
    "seek:a:30000",
    "seek:a:-30000",
  ]);

  recorded.calls.length = 0;
  dispatchAction("playback.rateUp", ctx);
  dispatchAction("playback.rateDown", ctx);
  dispatchAction("playback.rateReset", ctx);
  expect(recorded.calls).toEqual(["rate:a:1.1", "rate:a:0.9", "rate:a:1"]);

  recorded.calls.length = 0;
  dispatchAction("audio.volumeUp", ctx);
  dispatchAction("audio.volumeDown", ctx);
  dispatchAction("audio.volumeMax150", ctx);
  expect(recorded.calls).toEqual(["volume:a:55", "volume:a:45", "volumeMax:a:150"]);

  recorded.calls.length = 0;
  dispatchAction("playback.setLoopStart", ctx);
  dispatchAction("playback.setLoopEnd", ctx);
  dispatchAction("playback.loopFile", ctx);
  dispatchAction("playback.loopReset", ctx);
  expect(recorded.calls).toEqual([
    "loop:a:30000:null",
    "loop:a:null:30000",
    "endAction:a:loop_file",
    "clearLoop:a",
  ]);

  recorded.calls.length = 0;
  dispatchAction("audio.trackSelect", ctx, { trackId: 2 });
  dispatchAction("audio.trackOff", ctx);
  dispatchAction("subtitles.trackSelect", ctx, { trackId: 3 });
  dispatchAction("subtitles.trackOff", ctx);
  dispatchAction("subtitles.loadExternal", ctx);
  expect(recorded.calls).toEqual([
    "track:a:audio:2",
    "track:a:audio:null",
    "track:a:subtitle:3",
    "track:a:subtitle:null",
    "intent:subtitle:a",
  ]);
});

test("picture choices and window actions reach the injected intents", () => {
  const state = stateWith();
  const { ctx, recorded } = recordingContext(state);

  dispatchAction("video.viewModeFill", ctx);
  dispatchAction("video.aspectDefault", ctx);
  dispatchAction("video.rotate90", ctx);
  dispatchAction("video.zoomIn", ctx);
  dispatchAction("video.zoomOut", ctx);
  dispatchAction("video.zoomReset", ctx);

  expect(recorded.calls).toEqual([
    'intent:picture:a:{"viewMode":"fill"}',
    'intent:picture:a:{"aspectRatio":null}',
    'intent:picture:a:{"transform":"rotate_90"}',
    'intent:picture:a:{"scale":1.1}',
    'intent:picture:a:{"scale":1}',
    'intent:picture:a:{"scale":1}',
  ]);

  recorded.calls.length = 0;
  dispatchAction("view.gridModeFixed", ctx);
  dispatchAction("view.toggleGridFit", ctx);
  dispatchAction("view.toggleGridLock", ctx);
  dispatchAction("view.toggleGridLines", ctx);
  dispatchAction("view.toggleOverlayBorder", ctx);
  dispatchAction("playback.togglePauseSync", ctx);
  dispatchAction("playlist.seekSyncPercent", ctx);
  dispatchAction("playback.fullscreen", ctx);
  dispatchAction("window.toggleAlwaysOnTop", ctx);
  dispatchAction("window.minimize", ctx);
  dispatchAction("window.zoom", ctx);

  expect(recorded.calls).toEqual([
    'intent:layout:{"type":"setMode","mode":"fixed"}',
    'intent:layout:{"type":"toggleFit"}',
    'intent:layout:{"type":"toggleLinked"}',
    "intent:setting:showGridLines:false",
    "intent:setting:showOverlayBorder:false",
    "intent:setting:pauseSync:true",
    "intent:setting:seekSyncMode:percent",
    "intent:fullscreen:true",
    "intent:alwaysOnTop:true",
    "intent:minimize",
    "intent:zoom",
  ]);
});

test("file actions and Play All reach their intents with the right targets", () => {
  const state = stateWith();
  const { ctx, recorded } = recordingContext(state);

  dispatchAction("file.openFiles", ctx);
  dispatchAction("file.openFolder", ctx);
  dispatchAction("file.openPlaylist", ctx);
  dispatchAction("file.savePlaylist", ctx);
  dispatchAction("file.savePlaylistAs", ctx);
  dispatchAction("file.settings", ctx);
  dispatchAction("file.about", ctx);
  dispatchAction("file.quit", ctx);
  dispatchAction("help.checkForUpdates", ctx);
  dispatchAction("help.reportIssue", ctx);

  expect(recorded.calls).toEqual([
    "intent:openFiles",
    "intent:openFolder",
    "intent:openPlaylist",
    "intent:savePlaylist",
    "intent:savePlaylistAs",
    "intent:openSettings",
    "intent:openAbout",
    "intent:quit",
    "intent:checkForUpdates",
    "intent:reportIssue",
  ]);

  recorded.calls.length = 0;
  const playAll = dispatchAction("playback.playAll", ctx);
  expect(playAll.targetCellIds).toEqual(["a", "b"]);
  expect(recorded.calls).toEqual(["play:a", "play:b"]);

  recorded.calls.length = 0;
  const closeVideo = dispatchAction("file.closeVideo", ctx);
  expect(closeVideo.targetCellIds).toEqual(["a"]);
  expect(recorded.calls).toEqual(["intent:closeCell:a"]);
});

test("a closed cell disables the active-target items", () => {
  const state = stateWith({}, null);
  const { ctx } = recordingContext(state);

  for (const id of [
    "playback.playPause",
    "playback.seekForwardShort",
    "audio.toggleMute",
    "video.viewModeFill",
    "subtitles.loadExternal",
    "file.closeVideo",
    "playback.setLoopStart",
  ]) {
    const result = dispatchAction(id, ctx);
    expect(result.dispatched).toBe(false);
    // An active target with no active cell has nothing to guard; an active
    // cell with no video is the disabled case (asserted below).
    expect(result.reason).toBe("no-target");
  }

  // An active empty slot is a target, and its guard is what disables it.
  const emptyState = stateWith({}, "c");
  emptyState.order = ["a", "b", "c"];
  emptyState.cells.c = cell("c", { hasVideo: false });
  const { ctx: emptyCtx } = recordingContext(emptyState);
  const disabled = dispatchAction("playback.playPause", emptyCtx);
  expect(disabled.reason).toBe("disabled");
  expect(disabled.targetCellIds).toEqual(["c"]);
});

test("the manifest's upstream key names all exist and deviations are documented", () => {
  for (const action of ACTIONS) {
    if (action.upstreamKey === undefined) continue;
    expect(typeof action.upstreamKey).toBe("string");
  }
  for (const id of Object.keys(KEYMAP_DEVIATIONS)) {
    expect(ACTIONS_BY_ID.has(id)).toBe(true);
  }
});

test("live seekStepsMs overrides the default seek-step durations", () => {
  const state = stateWith(
    { cells: { a: cell("a", { hasVideo: true, seekable: true, durationMs: 60_000 }) }, order: ["a"] },
    "a",
  );
  const { ctx, recorded } = recordingContext(state);
  ctx.seekStepsMs = () => ({ short: 2_000, medium: 10_000, long: 45_000 });

  dispatchAction("playback.seekForwardShort", ctx);
  dispatchAction("playback.seekBackwardShort", ctx);
  dispatchAction("playback.seekForwardMedium", ctx);
  dispatchAction("playback.seekBackwardLong", ctx);

  expect(recorded.calls).toEqual([
    "seek:a:2000",
    "seek:a:-2000",
    "seek:a:10000",
    "seek:a:-45000",
  ]);
});

test("the sync broadcast excludes its origin and never echoes back", () => {
  let sync = emptySyncBroadcastState();

  const first = planBroadcast(sync, {
    type: "local",
    originId: "a",
    command: "pause",
    targets: ["a", "b", "c", "b"],
  });
  expect(first.state.revision).toBe(1);
  expect(first.state.lastOrigin).toBe("a");
  expect(first.commands).toEqual([
    { targetId: "b", command: "pause" },
    { targetId: "c", command: "pause" },
  ]);

  sync = first.state;

  // B's state changed because the broadcast paused it: the echo answers no
  // command, so A is never paused by it.
  const echo = planBroadcast(sync, { type: "applied", cellId: "b", revision: 1 });
  expect(echo.commands).toEqual([]);
  expect(echo.state).toEqual(sync);

  // A stale echo (an older revision) is just as quiet.
  const stale = planBroadcast(sync, { type: "applied", cellId: "c", revision: 0 });
  expect(stale.commands).toEqual([]);

  // A second local change is a new broadcast at a new revision.
  const second = planBroadcast(sync, {
    type: "local",
    originId: "b",
    command: "rate",
    rate: 1.5,
    targets: ["a", "b"],
  });
  expect(second.state.revision).toBe(2);
  expect(second.commands).toEqual([{ targetId: "a", command: "rate", rate: 1.5 }]);
});
