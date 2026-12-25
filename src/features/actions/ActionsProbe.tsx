// The P1.7 verification screen (issue #13): two video cells, one empty slot,
// the Active Cell frame, the application menu, the context menu, the keymap
// and a diagnostics pane.
//
// This is a host for `nsh test`, not the production grid: the shell mounts
// `ActionRoot` (see `ActionRoot.tsx`) around the real grid and supplies its
// own `ActionContext`. Here the engine commands are recording stand-ins and
// every shell intent writes a diagnostics line, so no test opens a file
// panel, a dialog, a browser or an mpv session.
//
// What the tests read:
//
// - `active=…`, `order=…`, the per-cell `state-<id>|{json}` lines;
// - `dispatch|<n>|<actionId>|<targets>|<reason>` (the single-dispatch proof);
// - `engine|<last command>` and `intent|<last intent>` (the handlers ran);
// - the cell frames' border colors, which follow the Active Cell and the
//   `showOverlayBorder` setting.

import { signal, Text, View } from "nsh";
import { Button, Field } from "../../ui";
import { dispatchAction } from "../../runtime/actions";
import type {
  ActionContext,
  ActionEngine,
  CellActionState,
  CellPicturePatch,
} from "../../runtime/actionTypes";
import { showCellContextMenu } from "../../runtime/actionMenus";
import { actionKeymapSize } from "../../runtime/actionKeymap";
import {
  actionStateSnapshot,
  actionUiState,
  activeCellId,
  cellActionState,
  onCellClosed,
  onCellLoaded,
  setActiveCell,
  setActionUiState,
  setCellActionState,
  setCells,
  setViewSetting,
  resetActionStore,
} from "../../runtime/activeCellStore";
import { ActiveCellFrame } from "./ActiveCellFrame";

/** The cells the preview mounts (A and B hold videos, C is empty). */
const CELL_IDS = ["a", "b", "c"] as const;

const dispatchCount = signal(0);
const lastDispatch = signal("-");
const lastEngine = signal("-");
const lastIntent = signal("-");
const filter = signal("");
const seekCount = signal(0);

/** The recording engine: every command updates the store the menus read. */
interface PreviewEngine extends ActionEngine {
  /** Set a cell's transport state directly (the fixture's own control). */
  setPlayback(id: string, play: boolean): void;
}

const previewEngine: PreviewEngine = {
  play(id) {
    setCellActionState(id, { playback: "playing" });
    lastEngine.set(`play ${id}`);
  },
  pause(id) {
    setCellActionState(id, { playback: "paused" });
    lastEngine.set(`pause ${id}`);
  },
  togglePause(id) {
    previewEngine.setPlayback(id, cellActionState(id).playback !== "playing");
  },
  stop(id) {
    setCellActionState(id, { playback: "stopped" });
    lastEngine.set(`stop ${id}`);
  },
  seekRelative(id, deltaMs) {
    seekCount.set(seekCount() + 1);
    lastEngine.set(`seek ${id} ${deltaMs}`);
  },
  setVolumePercent(id, percent) {
    setCellActionState(id, { volumePercent: percent });
    lastEngine.set(`volume ${id} ${percent}`);
  },
  setVolumeMax(id, percent) {
    setCellActionState(id, { volumeMaxPercent: percent });
    lastEngine.set(`volumeMax ${id} ${percent}`);
  },
  setMuted(id, muted) {
    setCellActionState(id, { muted });
    lastEngine.set(`muted ${id} ${muted}`);
  },
  toggleMute(id) {
    previewEngine.setMuted(id, !cellActionState(id).muted);
  },
  setRate(id, rate) {
    setCellActionState(id, { rate });
    lastEngine.set(`rate ${id} ${rate}`);
  },
  setLoopRange(id, startMs, endMs) {
    setCellActionState(id, { loopStartMs: startMs, loopEndMs: endMs });
    lastEngine.set(`loop ${id} ${startMs ?? "null"} ${endMs ?? "null"}`);
  },
  clearLoop(id) {
    setCellActionState(id, { loopStartMs: null, loopEndMs: null });
    lastEngine.set(`loopReset ${id}`);
  },
  setEndAction(id, action) {
    setCellActionState(id, { endAction: action });
    lastEngine.set(`endAction ${id} ${action}`);
  },
  selectTrack(id, kind, trackId) {
    setCellActionState(id, kind === "audio" ? { audioTrack: trackId } : { subtitleTrack: trackId });
    lastEngine.set(`track ${id} ${kind} ${trackId ?? "off"}`);
  },
  setPlayback(id, play: boolean) {
    setCellActionState(id, { playback: play ? "playing" : "paused" });
    lastEngine.set(`${play ? "play" : "pause"} ${id}`);
  },
};

/** The recording shell intents. */
const previewIntents = {
  openFiles() {
    lastIntent.set("openFiles");
  },
  openFolder() {
    lastIntent.set("openFolder");
  },
  openPlaylist() {
    lastIntent.set("openPlaylist");
  },
  savePlaylist() {
    lastIntent.set("savePlaylist");
  },
  savePlaylistAs() {
    lastIntent.set("savePlaylistAs");
  },
  closeCell(id: string) {
    onCellClosed(id);
    lastIntent.set(`closeCell ${id}`);
  },
  closeAllCells() {
    for (const id of CELL_IDS) onCellClosed(id);
    lastIntent.set("closeAllCells");
  },
  openSettings() {
    lastIntent.set("openSettings");
  },
  openAbout() {
    lastIntent.set("openAbout");
  },
  checkForUpdates() {
    lastIntent.set("checkForUpdates");
  },
  reportIssue() {
    lastIntent.set("reportIssue");
  },
  setFullscreen(fullscreen: boolean) {
    setActionUiState({ fullscreen });
    lastIntent.set(`fullscreen ${fullscreen}`);
  },
  minimizeWindow() {
    lastIntent.set("minimizeWindow");
  },
  zoomWindow() {
    lastIntent.set("zoomWindow");
  },
  setAlwaysOnTop(alwaysOnTop: boolean) {
    setActionUiState({ alwaysOnTop });
    lastIntent.set(`alwaysOnTop ${alwaysOnTop}`);
  },
  requestQuit() {
    lastIntent.set("requestQuit");
  },
  nextFile(id: string) {
    lastIntent.set(`nextFile ${id}`);
  },
  previousFile(id: string) {
    lastIntent.set(`previousFile ${id}`);
  },
  setCellPicture(id: string, patch: CellPicturePatch) {
    setCellActionState(id, patch);
    lastIntent.set(`picture ${id} ${JSON.stringify(patch)}`);
  },
  loadExternalSubtitle(id: string) {
    lastIntent.set(`loadExternalSubtitle ${id}`);
  },
  applyLayout(actionJson: string) {
    lastIntent.set(`layout ${actionJson}`);
    const action = JSON.parse(actionJson) as { type?: string; mode?: string };
    if (action.type === "setMode" && action.mode !== undefined) {
      const grid = actionUiState().grid;
      setActionUiState({ grid: { ...grid, mode: action.mode, resolvedMode: action.mode } });
    } else if (action.type === "toggleFit") {
      const grid = actionUiState().grid;
      setActionUiState({ grid: { ...grid, isFit: !grid.isFit } });
    } else if (action.type === "toggleLinked") {
      const grid = actionUiState().grid;
      setActionUiState({ grid: { ...grid, isLinked: !grid.isLinked } });
    }
  },
  setSingleMode(id: string | null) {
    setActionUiState({ singleMode: { active: id !== null, videoId: id } });
    lastIntent.set(`singleMode ${id ?? "off"}`);
  },
  setViewSetting(setting: string, value: boolean | string) {
    setViewSetting(setting, value);
    lastIntent.set(`setting ${setting} ${String(value)}`);
  },
  openParameters(id: string | null) {
    lastIntent.set(`parameters ${id ?? "-"}`);
  },
};

/** The injected context both the menu and the keymap dispatch through. */
export const previewActionContext: ActionContext = {
  state: actionStateSnapshot,
  engine: previewEngine,
  intents: previewIntents,
  observe: (actionId, targetCellIds, result) => {
    dispatchCount.set(dispatchCount() + 1);
    lastDispatch.set(
      `${dispatchCount()}|${actionId}|${targetCellIds.join(",")}|${result.reason}`,
    );
  },
};

/** The per-cell fixture state (A is muted and playing; B is not). */
function cellFixture(id: string, patch: Partial<CellActionState>): CellActionState {
  const base = cellActionState(id);
  return { ...base, ...patch, id };
}

/** Resets the store and mounts the two video cells and the empty one. */
function initializePreview(): void {
  resetActionStore();
  dispatchCount.set(0);
  lastDispatch.set("-");
  lastEngine.set("-");
  lastIntent.set("-");
  filter.set("");
  seekCount.set(0);

  setCells(CELL_IDS);

  setCellActionState(
    "a",
    cellFixture("a", {
      hasVideo: true,
      playback: "playing",
      pausable: true,
      seekable: true,
      durationMs: 120_000,
      positionMs: 30_000,
      rate: 1,
      volumePercent: 50,
      volumeMaxPercent: 100,
      muted: true,
      viewMode: "fit",
      aspectRatio: null,
      transform: "none",
      anchor: null,
      scale: 1,
      endAction: "pause",
      audioTracks: [
        { id: 1, label: "English" },
        { id: 2, label: "Commentary" },
      ],
      audioTrack: 1,
      subtitleTracks: [{ id: 3, label: "English" }],
      subtitleTrack: null,
    }),
  );

  setCellActionState(
    "b",
    cellFixture("b", {
      hasVideo: true,
      playback: "paused",
      pausable: true,
      seekable: true,
      durationMs: 60_000,
      positionMs: 0,
      rate: 1,
      volumePercent: 100,
      volumeMaxPercent: 100,
      muted: false,
      viewMode: "fill",
      aspectRatio: "16:9",
      transform: "none",
      anchor: null,
      scale: 1,
      endAction: "pause",
      audioTracks: [{ id: 4, label: "English" }],
      audioTrack: 4,
      subtitleTracks: [],
      subtitleTrack: null,
    }),
  );

  // The empty slot C: registered, no video, so every active-target item
  // disables and a click on it is still a pointer press.
  setCellActionState("c", cellFixture("c", { hasVideo: false }));

  // The loads (A and B were empty): the reducer's count-change rule makes the
  // last loaded cell active, then A is pressed so both fixture cells exist
  // and the Active Cell is deterministic.
  onCellLoaded("a", false);
  onCellLoaded("b", false);
  setActiveCell("a");
}

/** One cell's state as a diagnostics line. */
function stateLine(id: string): string {
  const cell = cellActionState(id);
  return `state-${id}|${JSON.stringify({
    hasVideo: cell.hasVideo,
    playback: cell.playback,
    muted: cell.muted,
    rate: cell.rate,
    volumePercent: cell.volumePercent,
    volumeMaxPercent: cell.volumeMaxPercent,
    viewMode: cell.viewMode,
    aspectRatio: cell.aspectRatio,
    transform: cell.transform,
    scale: cell.scale,
    loopStartMs: cell.loopStartMs,
    loopEndMs: cell.loopEndMs,
    endAction: cell.endAction,
    audioTrack: cell.audioTrack,
    subtitleTrack: cell.subtitleTrack,
    positionMs: cell.positionMs,
  })}`;
}

/** One cell's frame and its content. */
function PreviewCell(props: { id: string }) {
  const id = props.id;
  const cell = () => cellActionState(id);

  return (
    <ActiveCellFrame cellId={id} testID={`cell-${id}`} class="h-40">
      <View
        testID={`hit-${id}`}
        class="h-full items-start justify-between gap-1 bg-video-bg p-2"
        onContextMenu={(event) => showCellContextMenu(id, event.pagePosition, previewActionContext)}
      >
        <Text testID={`title-${id}`} class="text-sm font-semibold text-foreground">
          {`Cell ${id.toUpperCase()}`}
        </Text>
        <Text testID={`line-${id}`} class="text-[10px] text-muted-foreground">
          {stateLine(id)}
        </Text>
        <Button
          variant="secondary"
          size="sm"
          testID={`mute-${id}`}
          accessibilityLabel={`Toggle mute of cell ${id}`}
          onPress={() => {
            previewEngine.setMuted(id, !cell().muted);
          }}
        >
          <Text>{cell().muted ? "Unmute" : "Mute"}</Text>
        </Button>
      </View>
    </ActiveCellFrame>
  );
}

/**
 * The verification screen. It initializes its fixture store on mount (each
 * `open` starts clean) and renders the two cells, the empty slot, the
 * editing field and the diagnostics.
 */
export function ActionsProbe() {
  initializePreview();

  return (
    <View testID="actions-root" class="flex-1 flex-col gap-2 bg-background p-2">
      <View class="flex-row flex-wrap items-center gap-2">
        <Text role="header" class="mr-2 text-sm font-semibold text-foreground">
          P1.7 action registry
        </Text>
        <Button
          variant="secondary"
          size="sm"
          testID="close-active"
          accessibilityLabel="Close the active cell"
          onPress={() => {
            dispatchAction("file.closeVideo", previewActionContext);
          }}
        >
          <Text>Close active</Text>
        </Button>
        <Button
          variant="secondary"
          size="sm"
          testID="close-all"
          accessibilityLabel="Close all cells"
          onPress={() => {
            dispatchAction("file.closeAllCells", previewActionContext);
          }}
        >
          <Text>Close all</Text>
        </Button>
        <Button
          variant="secondary"
          size="sm"
          testID="toggle-border"
          accessibilityLabel="Toggle the active cell border"
          onPress={() => {
            dispatchAction("view.toggleOverlayBorder", previewActionContext);
          }}
        >
          <Text>Border</Text>
        </Button>
        <Button
          variant="secondary"
          size="sm"
          testID="select-b"
          accessibilityLabel="Press cell B"
          onPress={() => setActiveCell("b")}
        >
          <Text>Press B</Text>
        </Button>
      </View>

      <View class="flex-row gap-2">
        <Each of={[...CELL_IDS]} key={(id) => id}>
          {(id) => <PreviewCell id={id()} />}
        </Each>
      </View>

      <View class="w-64">
        <Field
          label="Filter"
          value={filter()}
          onChange={({ value }) => filter.set(value)}
        />
        <Text testID="filter-value" class="text-[10px] text-muted-foreground">{`filter=${filter()}`}</Text>
      </View>

      <View testID="diagnostics" class="gap-0.5">
        <Text testID="active-cell" class="text-[10px] text-foreground">
          {`active=${activeCellId() ?? "none"}`}
        </Text>
        <Text testID="cell-order" class="text-[10px] text-foreground">
          {`order=${actionStateSnapshot().order.join(",")}`}
        </Text>
        <Text testID="dispatch-count" class="text-[10px] text-foreground">
          {`dispatch=${dispatchCount()}`}
        </Text>
        <Text testID="last-dispatch" class="text-[10px] text-foreground">
          {`last=${lastDispatch()}`}
        </Text>
        <Text testID="last-engine" class="text-[10px] text-foreground">
          {`engine=${lastEngine()}`}
        </Text>
        <Text testID="last-intent" class="text-[10px] text-foreground">
          {`intent=${lastIntent()}`}
        </Text>
        <Text testID="seek-line" class="text-[10px] text-foreground">
          {`seeks=${seekCount()}`}
        </Text>
        <Text testID="keymap-line" class="text-[10px] text-foreground">
          {`keymap=${actionKeymapSize()}`}
        </Text>
        <Text testID="settings-line" class="text-[10px] text-foreground">
          {`settings=${JSON.stringify({
            border: actionUiState().showOverlayBorder,
            gridLines: actionUiState().showGridLines,
            pauseSync: actionUiState().pauseSync,
            rateSync: actionUiState().rateSync,
            viewSync: actionUiState().viewSync,
            seekSync: actionUiState().seekSyncMode,
            fullscreen: actionUiState().fullscreen,
            alwaysOnTop: actionUiState().alwaysOnTop,
            gridMode: actionUiState().grid.resolvedMode,
            gridFit: actionUiState().grid.isFit,
            gridLock: actionUiState().grid.isLinked,
          })}`}
        </Text>
        <Text testID="mute-line" class="text-[10px] text-foreground">
          {`mutes=a:${cellActionState("a").muted},b:${cellActionState("b").muted}`}
        </Text>
      </View>
    </View>
  );
}
