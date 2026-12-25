// The P0.4 spike screen: overlay compositing, native context menus and the
// desktop input event matrix over `gpuView` video surfaces (issue #5).
//
// This is a verification screen, not the production player (P1.1/P1.6 build
// that): it opens at most four local clips with `VideoGrid.openSource(path,
// true)` — `ao=null`, so no automated run can be audible — and it is driven
// only by `nsh test` (headless, and off-screen `nsh test --target macos
// --headless`). The findings it produced are in
// `docs/spike/p0.4-input-and-overlay.md`.
//
// Cell layering (the question the issue asks: does `gpuView` swallow pointer
// events?):
//
//   Cell container (rounded, overflow-hidden)      ← probe handler in `ProbeCell`
//   ├── gpuView("nativeplayer/video")              ← video surface
//   ├── hit layer (absolute inset-0)               ← presses, wheel, pinch,
//   │                                                 context menu, drag, file drop
//   └── controls (absolute, above the hit layer)   ← buttons/slider/switch
//
// The controls are siblings *after* the hit layer, so a press on a control
// never reaches the hit layer's press handler. `ProbeCell` has no hit layer:
// its handlers sit on the container, directly under the `gpuView`, which is
// exactly the arrangement whose event delivery this spike measures.
//
// Everything expensive or process-wide is behind an explicit action:
// libmpv/clip probing (`./videoSession`), source open/close, the native
// `AlertDialog` (a `src/ui` wrapper, review L1), and the app-owned light theme
// (`./lightTheme`, review M9). Importing this module must never load libmpv —
// 20-odd idle UI tests open it.

import { computed, effect, gpuView, keymap, Scroll, setTheme, signal, Text, View } from "nsh";
import { Menu, type MenuItem } from "nsh/desktop";
import { Button, Dialog, showAlert, Slider, Switch } from "../../ui";
import { type ClickDisambiguator, createClickDisambiguator } from "./clickDisambiguator";
import { describeDroppedPaths, extractDroppedLocalPaths } from "./dropPaths";
import { DARK_THEME, LIGHT_THEME } from "./themes";
import {
  closeAllSpikeVideos,
  openSpikeSources,
  planLine,
  registryCount,
  sampleVideos,
  samplingActive,
  spikeClips,
  startSampling,
  stopSampling,
  videoStatus,
} from "./videoSession";
import { applyPinchZoom } from "./zoom";

/** The four cells, fixed ids: a cell's component never remounts while its
 * slot stays mounted, so a mounted `gpuView` (and the source it shows) keeps
 * its identity. */
const CELL_IDS = ["1", "2", "3", "4"] as const;
const PROBE_ID = "probe";
/** The grid background outside the cells: the empty-space file-drop target. */
const GRID_ID = "grid";

/** A cell of the grid: the state the overlay controls read. */
interface CellState {
  id: string;
  title: string;
  playing: boolean;
  muted: boolean;
  /** The seek slider's value, 0..100 (a percentage: the spike has no clip
   * duration in TSX yet — P1.1's media model brings it). */
  position: number;
  speed: number;
  closed: boolean;
  /** A pinned cell's context-menu Remove item is disabled (menu `disabled`). */
  pinned: boolean;
}

const initialCells: CellState[] = [
  { id: "1", title: "One", playing: true, muted: false, position: 35, speed: 1, closed: false, pinned: false },
  { id: "2", title: "Two", playing: true, muted: false, position: 50, speed: 1, closed: false, pinned: true },
  { id: "3", title: "Three", playing: true, muted: false, position: 20, speed: 1, closed: false, pinned: false },
  { id: "4", title: "Four", playing: true, muted: false, position: 80, speed: 1, closed: false, pinned: false },
];

const cells = signal<CellState[]>(initialCells);
/** The source id each cell's `gpuView` binds (`""`: no video mounted). */
const sources = signal<Record<string, string | undefined>>({});
/** The cells' order (internal drag-and-drop swaps entries). */
const order = signal<string[]>([...CELL_IDS]);

/** Per-cell input counters: what the verification matrix in
 * `docs/spike/p0.4-input-and-overlay.md` records. Short keys keep the
 * diagnostics text readable. */
interface CellStats {
  /** Presses the cell container heard (the hit layer bubbles into it, if
   * NSH bubbles; `ProbeCell` reads this directly under a `gpuView`). */
  press: number;
  /** Presses the hit layer heard. */
  hit: number;
  /** Single clicks the disambiguator ran. */
  single: number;
  /** Double clicks the disambiguator ran. */
  double: number;
  /** `onContextMenu` payloads, and where the last one asked for its menu. */
  ctx: number;
  ctxAt: string;
  /** `onAuxClick` payloads, and the last button seen. */
  aux: number;
  auxButton: string;
  /** `onWheel` payloads: count, `deltaMode`, `delta.y`, Ctrl held. */
  wheel: number;
  wheelMode: string;
  wheelDelta: number;
  wheelCtrl: boolean;
  /** `onPinch` payloads (native trackpad only). */
  pinch: number;
  /** Enter/leave/move payloads; `movePressed` counts moves with a button down. */
  enter: number;
  leave: number;
  move: number;
  movePressed: number;
  /** `onMouseUp` payloads and the pan gesture's start/end (drag-to-pan). */
  up: number;
  panStart: number;
  panEnd: number;
  /** Internal drag (`dragValue`/`onDrop`) and `data-drag-over` events. */
  dragEnter: number;
  dragLeave: number;
  drop: number;
  /** External file drop: count, decoded local paths, link count, how many
   * `files` entries the payload carried (0 off the web), where it landed. */
  fileDrop: number;
  filePaths: string;
  fileLinks: number;
  fileFiles: number;
  dropAt: string;
}

function emptyStats(): CellStats {
  return {
    press: 0,
    hit: 0,
    single: 0,
    double: 0,
    ctx: 0,
    ctxAt: "-",
    aux: 0,
    auxButton: "-",
    wheel: 0,
    wheelMode: "-",
    wheelDelta: 0,
    wheelCtrl: false,
    pinch: 0,
    enter: 0,
    leave: 0,
    move: 0,
    movePressed: 0,
    up: 0,
    panStart: 0,
    panEnd: 0,
    dragEnter: 0,
    dragLeave: 0,
    drop: 0,
    fileDrop: 0,
    filePaths: "-",
    fileLinks: 0,
    fileFiles: 0,
    dropAt: "-",
  };
}

const initialStats: Record<string, CellStats> = {
  "1": emptyStats(),
  "2": emptyStats(),
  "3": emptyStats(),
  "4": emptyStats(),
  [PROBE_ID]: emptyStats(),
  [GRID_ID]: emptyStats(),
  pan: emptyStats(),
};

const stats = signal<Record<string, CellStats | undefined>>(initialStats);

/** Replaces one cell's counters (a signal write, so the diagnostics text and
 * anything else reading them re-renders). */
function bump(id: string, change: (previous: CellStats) => CellStats) {
  const all = stats();
  stats.set({ ...all, [id]: change(all[id] ?? emptyStats()) });
}

/** The `gpuView` renderer `player-core` registers (P0.3). */
const VideoCell = gpuView<
  { sourceId: string; cells: { id: string; x: number; y: number; w: number; h: number }[]; visible: boolean },
  {}
>("nativeplayer/video", { props: ["sourceId", "cells", "visible"] });

const status = signal("idle");
const popupClosed = signal(0);
const menuPicked = signal("-");
const keySpace = signal(0);
const menuSpace = signal(0);
const menuToggle = signal(0);
const alertResult = signal("none");
const dialogOpen = signal(false);
const showDiagnostics = signal(true);
/** The cell shown large (`Double Click` / Single Mode), `null` for the grid. */
const expanded = signal<string | null>(null);
const zoom = signal(1);
/** The app-owned theme in use: `"built"` (the build's own, whatever
 * appearance the machine is in), `"light"` or `"dark"` (the explicit token
 * maps). It says what the app set, never the system's appearance (M9). */
const themeMode = signal<"built" | "light" | "dark">("built");

/** The cell with `id`, or the first cell for an unknown id (never happens:
 * ids are the fixed `CELL_IDS`). */
function cellById(id: string): CellState {
  return cells().find((cell) => cell.id === id) ?? initialCells[0];
}

function replaceCell(id: string, change: (cell: CellState) => CellState) {
  cells.set(cells().map((cell) => (cell.id === id ? change(cell) : cell)));
}

function togglePlaying(id: string) {
  replaceCell(id, (cell) => ({ ...cell, playing: !cell.playing }));
}

function toggleMuted(id: string) {
  replaceCell(id, (cell) => ({ ...cell, muted: !cell.muted }));
}

/** The disambiguators, one per cell (module scope: they live as long as the
 * app, like the cells do). */
const disambiguators = new Map<string, ClickDisambiguator>(
  CELL_IDS.map((id) => [
    id,
    createClickDisambiguator({
      // A single click is the upstream `Click` binding: Play/Pause.
      onSingleClick: () => {
        togglePlaying(id);
        bump(id, (s) => ({ ...s, single: s.single + 1 }));
      },
      // A double click is upstream's `Double Click`: Single Mode (here, the
      // cell shown large), and it must not leave playback toggled.
      onDoubleClick: () => {
        expanded.set(expanded() === id ? null : id);
        bump(id, (s) => ({ ...s, double: s.double + 1 }));
      },
    }),
  ]),
);

/** Drops a pending single click for one cell (review M2): every transition
 * that takes a cell's hit layer away — Close, the Remove menu item, a source
 * reset — calls it, so a click that arrived before the cell went away can
 * never toggle playback afterwards. */
export function cancelCellDisambiguator(id: string): void {
  disambiguators.get(id)?.cancel();
}

/** Drops every pending single click (Close videos, and any app-level reset).
 * NSH's TSX has no `useEffect`/unmount hook (`.nsh/types/nsh/index.d.ts`
 * declares signals, `effect` and `computed`, no React hooks), so the spike
 * calls this explicitly on the paths that unmount cells instead of relying on
 * a cleanup callback that does not exist. */
export function cancelAllDisambiguators(): void {
  for (const disambiguator of disambiguators.values()) disambiguator.cancel();
}

/** Closes a cell: the pending click goes first, then the state (review M2). */
function closeCell(id: string) {
  cancelCellDisambiguator(id);
  if (expanded() === id) expanded.set(null);
  replaceCell(id, (c) => ({ ...c, closed: true }));
}

/** The cell's context menu, built at open time from **that cell's** state
 * (the closure captures the id, never a shared "current cell" lookup). */
function cellMenuItems(id: string): MenuItem[] {
  const cell = cellById(id);
  return [
    { label: "Play/Pause", shortcut: "space", checked: cell.playing, onSelect: () => togglePlaying(id) },
    { label: "Mute", checked: cell.muted, onSelect: () => toggleMuted(id) },
    { type: "separator" },
    {
      label: "Speed",
      submenu: [
        { label: "0.5×", checked: cell.speed === 0.5, onSelect: () => replaceCell(id, (c) => ({ ...c, speed: 0.5 })) },
        { label: "1×", checked: cell.speed === 1, onSelect: () => replaceCell(id, (c) => ({ ...c, speed: 1 })) },
        { label: "2×", checked: cell.speed === 2, onSelect: () => replaceCell(id, (c) => ({ ...c, speed: 2 })) },
      ],
    },
    {
      label: "Remove",
      disabled: cell.pinned,
      onSelect: () => closeCell(id),
    },
  ];
}

/** Shows a menu of `items` at `at` and counts its resolution (`Menu.popup`
 * resolves on choose and on dismiss). */
function popupAt(items: MenuItem[], at: { x: number; y: number }) {
  menuPicked.set("-");
  void Menu.popup(items, at).then(
    () => {
      popupClosed.set(popupClosed() + 1);
    },
    (error) => {
      menuPicked.set(`popup-error:${String(error)}`);
    },
  );
}

/** Opens a cell's context menu where the pointer asked for it and records
 * that position (the tests compare it with the cell's frame). */
function openCellMenu(id: string, at: { x: number; y: number }) {
  bump(id, (s) => ({
    ...s,
    ctx: s.ctx + 1,
    ctxAt: `${Math.round(at.x)},${Math.round(at.y)}`,
  }));
  popupAt(cellMenuItems(id), at);
}

/** Internal drag: a cell token is dropped on another cell, which swaps their
 * order and titles (no `gpuView` remount: ids and keys stay). */
function dropCellToken(targetId: string, value: unknown, at: { x: number; y: number; width: number; height: number }) {
  const sourceId = (value as { cell?: unknown } | null)?.cell;
  if (typeof sourceId !== "string" || sourceId === targetId) {
    bump(targetId, (s) => ({ ...s, drop: s.drop + 1 }));
    return;
  }
  const nextOrder = [...order()];
  const from = nextOrder.indexOf(sourceId);
  const to = nextOrder.indexOf(targetId);
  if (from >= 0 && to >= 0) {
    nextOrder[from] = targetId;
    nextOrder[to] = sourceId;
    order.set(nextOrder);
  }
  const fromTitle = cellById(sourceId).title;
  const toTitle = cellById(targetId).title;
  replaceCell(sourceId, (c) => ({ ...c, title: toTitle }));
  replaceCell(targetId, (c) => ({ ...c, title: fromTitle }));
  // A drag that ends as a drop is not a click: the source's pending click (if
  // the drag started from a press) must not run afterwards (review M2).
  cancelCellDisambiguator(sourceId);
  cancelCellDisambiguator(targetId);
  bump(targetId, (s) => ({
    ...s,
    drop: s.drop + 1,
    dropAt: `${Math.round(at.x)},${Math.round(at.y)},${Math.round(at.width)}x${Math.round(at.height)}`,
  }));
}

/** The wheel over a cell: recorded raw (count, `deltaMode`, `delta.y`,
 * modifiers). The hit layer is the nearest `onWheel` listener, so the outer
 * `Scroll` must not scroll. */
function wheelOn(id: string, delta: { x: number; y: number }, deltaMode: "lines" | "points", control: boolean) {
  bump(id, (s) => ({
    ...s,
    wheel: s.wheel + 1,
    wheelMode: deltaMode,
    wheelDelta: Math.round(delta.y),
    wheelCtrl: control,
  }));
}

/** External file drop on a cell (or the grid's empty space): decode `file:`
 * URLs to paths (spaces, `#`, non-ASCII) and classify web links apart
 * (SPEC §10.5). */
function fileDropOn(
  id: string,
  event: Parameters<typeof extractDroppedLocalPaths>[0] & {
    pagePosition?: { x: number; y: number };
    files?: readonly unknown[] | null;
  },
) {
  const dropped = extractDroppedLocalPaths(event);
  const at = event.pagePosition;
  bump(id, (s) => ({
    ...s,
    fileDrop: s.fileDrop + 1,
    filePaths: describeDroppedPaths(dropped),
    fileLinks: dropped.links.length,
    fileFiles: event.files?.length ?? 0,
    dropAt: at ? `${Math.round(at.x)},${Math.round(at.y)}` : "none",
  }));
}

/** Opens the four test clips (silent: `ao=null`). This is the first place a
 * run touches libmpv or `testdata/` (`ensureVideoPlan`), and the only place
 * that opens sources; a machine without either reports exactly why and opens
 * nothing (review M1). */
function openVideos() {
  const result = openSpikeSources(CELL_IDS);
  if (result.error !== "") {
    sources.set({});
    status.set(`videos unavailable (${result.error})`);
    return;
  }
  sources.set(result.ids);
  status.set(`opened ${CELL_IDS.length} silent sources in ${result.openMs} ms`);
  startSampling();
  sampleVideos();
}

/** Closes every source through the native module (no UI button, so nothing a
 * menu or dialog covers can block it) and drops pending clicks (review H2/M2). */
function closeVideos() {
  cancelAllDisambiguators();
  const result = closeAllSpikeVideos();
  sources.set({});
  status.set(
    result.error === ""
      ? `closed all sources in ${result.closeMs} ms (remaining ${result.remaining})`
      : `close error: ${result.error}`,
  );
}

/** The diagnostics line for a cell (parsed by the tests). */
function statsLine(id: string): string {
  return `${id}|${JSON.stringify(stats()[id] ?? emptyStats())}`;
}

/** A cell's playback state as one JSON line (`state-<id>`): the context-menu
 * tests assert that only the clicked cell changed. */
function stateLine(id: string): string {
  const cell = cellById(id);
  return `state-${id}|${JSON.stringify({
    playing: cell.playing,
    muted: cell.muted,
    speed: cell.speed,
    position: cell.position,
    closed: cell.closed,
  })}`;
}

function titleOf(id: string): string {
  return cellById(id).title;
}

/** The overlay controls above the hit layer (buttons, slider, switch). They
 * are siblings after the hit layer, so pressing one never reaches it. */
function CellControls(props: { id: string }) {
  const id = props.id;
  return (
    <>
      <View class="absolute top-2 left-2 flex-row items-center gap-2">
        <Text testID={`title-${id}`} class="rounded-(--radius) bg-overlay-surface px-2 py-0.5 text-xs text-overlay-text">
          {titleOf(id)}
        </Text>
        <Text testID={`badge-${id}`} class="rounded-(--radius) bg-overlay-surface px-2 py-0.5 text-[10px] text-overlay-text">
          {`${cellById(id).playing ? "PLAYING" : "PAUSED"}${cellById(id).muted ? " · MUTED" : ""}`}
        </Text>
      </View>
      <View class="absolute top-2 right-2 flex-row items-center gap-1.5">
        <Switch
          checked={cellById(id).muted}
          accessibilityLabel={`Mute cell ${id}`}
          testID={`mute-${id}`}
          onChange={({ checked }) => replaceCell(id, (c) => ({ ...c, muted: checked }))}
        />
        <Button
          variant="secondary"
          size="sm"
          testID={`close-${id}`}
          accessibilityLabel={`Close cell ${id}`}
          onPress={() => closeCell(id)}
        >
          <Text>Close</Text>
        </Button>
      </View>
      <View class="absolute right-2 bottom-2 left-2 flex-row items-center gap-2 rounded-(--radius) bg-overlay-surface px-2 py-1">
        <Button
          variant="secondary"
          size="sm"
          testID={`play-${id}`}
          accessibilityLabel={`${cellById(id).playing ? "Pause" : "Play"} cell ${id}`}
          onPress={() => togglePlaying(id)}
        >
          <Text>{cellById(id).playing ? "Pause" : "Play"}</Text>
        </Button>
        <Text testID={`time-${id}`} class="text-[10px] text-overlay-text">
          {`${Math.round(cellById(id).position)}% · ${cellById(id).speed}×`}
        </Text>
        <Slider
          value={cellById(id).position}
          min={0}
          max={100}
          accessibilityLabel={`Seek cell ${id}`}
          testID={`seek-${id}`}
          class="w-32"
          onChange={({ value }) => {
            const position = typeof value === "number" ? value : value[0];
            replaceCell(id, (c) => ({ ...c, position }));
          }}
        />
        <Text testID={`zoom-${id}`} class="text-[10px] text-overlay-text">
          {`zoom ${zoom().toFixed(2)}`}
        </Text>
      </View>
    </>
  );
}

/** One grid cell: the video surface, the transparent hit layer and the
 * overlay controls. `large` is Single Mode: the cell fills the grid's width
 * and grows (the other cells unmount, so this is a real layout change). */
function GridCell(props: { id: string; large: boolean }) {
  const id = props.id;
  return (
    <View
      class={`relative ${props.large ? "h-96" : "h-52"} min-w-0 flex-1 overflow-hidden rounded-(--radius) border border-border bg-video-bg`}
      testID={`cell-${id}`}
      onPress={() => bump(id, (s) => ({ ...s, press: s.press + 1 }))}
    >
      <If
        when={sources()[id] !== undefined && sources()[id] !== ""}
        else={<View class="absolute inset-0 bg-video-bg" />}
      >
        {() => <VideoCell sourceId={sources()[id] ?? ""} cells={[]} visible class="absolute inset-0" />}
      </If>
      <If when={expanded() === id}>
        <View class="pointer-events-none absolute inset-0 rounded-(--radius) border-2 border-overlay-accent" />
      </If>
      <If when={!cellById(id).closed} else={<View class="absolute inset-0 bg-video-bg" />}>
        <View
          class="absolute inset-0 data-drag-over:bg-overlay-surface"
          testID={`hit-${id}`}
          dragValue={{ cell: id }}
          canDrop={(value) => typeof (value as { cell?: unknown } | null)?.cell === "string"}
          onPress={(e) => {
            bump(id, (s) => ({ ...s, hit: s.hit + 1 }));
            disambiguators.get(id)?.click(e.clickCount);
          }}
          onContextMenu={(e) => openCellMenu(id, e.pagePosition)}
          onAuxClick={(e) => {
            const button = e.button;
            bump(id, (s) => ({ ...s, aux: s.aux + 1, auxButton: button }));
          }}
          onWheel={(e) => wheelOn(id, e.delta, e.deltaMode, e.modifiers.control)}
          onPinch={(e) => {
            zoom.set(applyPinchZoom(zoom(), e.delta));
            bump(id, (s) => ({ ...s, pinch: s.pinch + 1 }));
          }}
          onMouseEnter={() => bump(id, (s) => ({ ...s, enter: s.enter + 1 }))}
          onMouseLeave={() => bump(id, (s) => ({ ...s, leave: s.leave + 1 }))}
          onMouseMove={(e) =>
            bump(id, (s) => ({
              ...s,
              move: s.move + 1,
              movePressed: e.pressedButton === null ? s.movePressed : s.movePressed + 1,
            }))
          }
          onDragEnter={() => bump(id, (s) => ({ ...s, dragEnter: s.dragEnter + 1 }))}
          onDragLeave={() => bump(id, (s) => ({ ...s, dragLeave: s.dragLeave + 1 }))}
          onDrop={(e) => dropCellToken(id, e.value, e)}
          onFileDragEnter={() => bump(id, (s) => ({ ...s, dragEnter: s.dragEnter + 1 }))}
          onFileDragLeave={() => bump(id, (s) => ({ ...s, dragLeave: s.dragLeave + 1 }))}
          onFileDrop={(e) => fileDropOn(id, e)}
        />
        <CellControls id={id} />
      </If>
      <If when={cellById(id).closed}>
        <View class="absolute inset-0 items-center justify-center gap-2">
          <Text class="text-sm text-muted-foreground">Closed</Text>
          <Button
            variant="outline"
            size="sm"
            testID={`reopen-${id}`}
            accessibilityLabel={`Reopen cell ${id}`}
            onPress={() => replaceCell(id, (c) => ({ ...c, closed: false }))}
          >
            <Text>Reopen</Text>
          </Button>
        </View>
      </If>
    </View>
  );
}

/** One cell's slot in the grid: mounted while the grid shows or this cell is
 * the large one. The expanded cell keeps its own slot, so its `gpuView` is
 * never remounted by entering or leaving Single Mode; the other cells unmount
 * (that is the real layout change the tests measure). */
function CellSlot(props: { id: string }) {
  const id = props.id;
  return (
    <If when={expanded() === null || expanded() === id}>
      <GridCell id={id} large={expanded() === id} />
    </If>
  );
}

/** The control experiment: every handler sits on the container **under** the
 * `gpuView`, with no hit layer above it. If `gpuView` swallowed pointer
 * events, this cell would hear none of them. */
function ProbeCell() {
  return (
    <View
      class="relative h-40 overflow-hidden rounded-(--radius) border border-border bg-video-bg"
      testID="probe"
      onPress={() => bump(PROBE_ID, (s) => ({ ...s, press: s.press + 1, hit: s.hit + 1 }))}
      onContextMenu={(e) => {
        bump(PROBE_ID, (s) => ({
          ...s,
          ctx: s.ctx + 1,
          ctxAt: `${Math.round(e.pagePosition.x)},${Math.round(e.pagePosition.y)}`,
        }));
        popupAt(cellMenuItems("1"), e.pagePosition);
      }}
      onWheel={(e) => wheelOn(PROBE_ID, e.delta, e.deltaMode, e.modifiers.control)}
      onMouseEnter={() => bump(PROBE_ID, (s) => ({ ...s, enter: s.enter + 1 }))}
      onFileDrop={(e) => fileDropOn(PROBE_ID, e)}
    >
      <If
        when={sources()["4"] !== undefined && sources()["4"] !== ""}
        else={<View class="absolute inset-0 bg-video-bg" />}
      >
        {() => <VideoCell sourceId={sources()["4"] ?? ""} cells={[]} visible class="absolute inset-0" />}
      </If>
      <View class="absolute top-1 left-1 rounded-(--radius) bg-overlay-surface px-2 py-0.5">
        <Text class="text-[10px] text-overlay-text">probe: handlers under gpuView (no hit layer)</Text>
      </View>
    </View>
  );
}

/** The diagnostics pane: every counter the tests read (hidden for
 * screenshots with the "Stats" toggle). */
function Diagnostics() {
  return (
    <View class="gap-1 p-2" testID="diagnostics">
      <Text class="text-[10px] text-muted-foreground">
        stats keys: press hit single double ctx ctxAt aux auxButton wheel wheelMode wheelDelta wheelCtrl pinch enter leave move movePressed up panStart panEnd dragEnter dragLeave drop fileDrop filePaths fileLinks fileFiles dropAt
      </Text>
      <View class="flex-row flex-wrap gap-x-4">
        <Each of={[...CELL_IDS, PROBE_ID, GRID_ID, "pan"]} key={(id) => id}>
          {(id) => (
            <Text testID={`stats-${id()}`} class="text-[10px] text-foreground">
              {statsLine(id())}
            </Text>
          )}
        </Each>
      </View>
      <View class="flex-row flex-wrap gap-x-4">
        <Each of={[...CELL_IDS]} key={(id) => id}>
          {(id) => (
            <Text testID={`state-${id()}`} class="text-[10px] text-foreground">
              {stateLine(id())}
            </Text>
          )}
        </Each>
      </View>
      <View class="flex-row flex-wrap gap-x-4">
        <Text testID="video-plan" class="text-[10px] text-foreground">{planLine()}</Text>
        <Text testID="clip-path" class="text-[10px] text-foreground">{`clip=${spikeClips()[0] ?? "none"}`}</Text>
        <Text testID="menu-events" class="text-[10px] text-foreground">{`popupClosed=${popupClosed()} picked=${menuPicked()}`}</Text>
        <Text testID="shortcut-counts" class="text-[10px] text-foreground">{`key=${keySpace()} menu=${menuSpace()} toggle=${menuToggle()}`}</Text>
        <Text testID="alert-result" class="text-[10px] text-foreground">{`alert=${alertResult()}`}</Text>
        <Text testID="dialog-state" class="text-[10px] text-foreground">{`dialog=${dialogOpen() ? "open" : "closed"}`}</Text>
        <Text testID="expanded" class="text-[10px] text-foreground">{`expanded=${expanded() ?? "none"}`}</Text>
        <Text testID="theme-mode" class="text-[10px] text-foreground">{`theme=${themeMode()}`}</Text>
        <Text testID="zoom-value" class="text-[10px] text-foreground">{`zoom=${zoom().toFixed(3)}`}</Text>
      </View>
    </View>
  );
}

/** The app-owned light appearance (review M9): `setTheme` replaces the app's
 * theme tokens inside its window. Nothing here touches the system's
 * appearance — `open`'s `colorScheme`/`app.setColorScheme()` are never used. */
function applyLightTheme() {
  setTheme(LIGHT_THEME);
  themeMode.set("light");
}

/** The app-owned dark appearance: the explicit `theme.json` dark tokens (not
 * `setTheme(null)`, so the result is the same on a light-mode machine). */
function applyDarkTheme() {
  setTheme(DARK_THEME);
  themeMode.set("dark");
}

/**
 * The spike screen. Everything here is verification drive: the header opens
 * clips/dialogs, the grid carries the overlay + hit-layer arrangement, the
 * probe cell carries the under-`gpuView` control experiment, and the
 * diagnostics pane exposes the counters the tests assert on.
 */
export function SpikeScreen() {
  // The application menu: standard AppKit menu plus a Playback menu whose
  // `checked` state follows the cells and whose shortcut collides on purpose
  // with `keymap.bind("space")` — the P1.7 double-dispatch test.
  const anyPlaying = computed(() => cells().some((cell) => cell.playing));
  const anyMuted = computed(() => cells().some((cell) => cell.muted));
  effect(() => {
    Menu.setApplicationMenu([
      {
        label: "NativePlayer",
        submenu: [
          { role: "about" },
          { type: "separator" },
          { label: "Settings…", shortcut: "mod+,", onSelect: () => status.set("settings menu item") },
          { type: "separator" },
          { role: "hide" },
          { role: "hideOthers" },
          { role: "showAll" },
          { type: "separator" },
          { role: "quit" },
        ],
      },
      {
        label: "Playback",
        submenu: [
          {
            label: "Play/Pause",
            shortcut: "space",
            checked: anyPlaying(),
            onSelect: () => {
              menuSpace.set(menuSpace() + 1);
              cells().forEach((cell) => togglePlaying(cell.id));
            },
          },
          {
            label: "Mute All",
            shortcut: "mod+shift+t",
            checked: anyMuted(),
            onSelect: () => {
              menuToggle.set(menuToggle() + 1);
              const mute = !anyMuted();
              cells().forEach((cell) => replaceCell(cell.id, (c) => ({ ...c, muted: mute })));
            },
          },
          { label: "Open Cell Menu…", disabled: true, onSelect: () => {} },
        ],
      },
      {
        label: "Window",
        submenu: [{ role: "minimize" }, { role: "zoom" }],
      },
    ]);
  });

  // The same keystroke the application menu item claims: NSH's documented
  // order is keymap binding first, menu item only if no binding fires.
  keymap.bind(
    "space",
    () => {
      keySpace.set(keySpace() + 1);
      cells().forEach((cell) => togglePlaying(cell.id));
    },
    { when: "notEditing", overFocused: "pointer" },
  );

  // Escape leaves Single Mode (the app's own handler; `passThrough` keeps it
  // from taking the key away from a dialog that closes on Escape).
  keymap.bind(
    "escape",
    () => {
      if (expanded() !== null) expanded.set(null);
    },
    { when: "notEditing", passThrough: true },
  );

  return (
    <View testID="spike-root" class="flex-1 flex-col bg-background">
      <View class="gap-2 border-b border-border p-2">
        <View class="flex-row flex-wrap items-center gap-1.5">
          <Text role="header" class="mr-2 text-sm font-semibold text-foreground">
            P0.4 overlay & input spike
          </Text>
          <Button variant="secondary" size="sm" testID="open-videos" accessibilityLabel="Open test videos" onPress={openVideos}>
            <Text>Open videos</Text>
          </Button>
          <Button variant="secondary" size="sm" testID="close-videos" accessibilityLabel="Close test videos" onPress={closeVideos}>
            <Text>Close videos</Text>
          </Button>
          <Button variant="secondary" size="sm" testID="sample-videos" accessibilityLabel="Sample video metrics" onPress={sampleVideos}>
            <Text>Sample</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            testID="toggle-sampling"
            accessibilityLabel="Toggle the render sampler"
            onPress={() => {
              if (samplingActive()) stopSampling();
              else startSampling();
            }}
          >
            <Text>Sampler</Text>
          </Button>
          <Button variant="outline" size="sm" testID="open-dialog" accessibilityLabel="Open cell dialog" onPress={() => dialogOpen.set(true)}>
            <Text>Dialog</Text>
          </Button>
          <Button
            variant="outline"
            size="sm"
            testID="show-alert"
            accessibilityLabel="Show alert dialog"
            onPress={() => {
              // The `src/ui` wrapper (review L1): a semantic request, the
              // platform's alert. `showAlert` never rejects for a user action.
              void showAlert({
                title: "Remove cell Two?",
                description: "The spike asks over playing video.",
                confirm: "Remove",
                confirmId: "remove",
                destructive: true,
                cancel: "Cancel",
                cancelId: "cancel",
                closeOnEscape: true,
              }).then(
                (outcome) => alertResult.set(outcome.action ?? "none"),
                (error) => alertResult.set(`error:${String(error)}`),
              );
            }}
          >
            <Text>Alert</Text>
          </Button>
          <If when={expanded() !== null}>
            <Button
              variant="secondary"
              size="sm"
              testID="close-large"
              accessibilityLabel="Leave the large cell"
              onPress={() => expanded.set(null)}
            >
              <Text>Grid</Text>
            </Button>
          </If>
          <Button
            variant="secondary"
            size="sm"
            testID="theme-light"
            accessibilityLabel="Use the app's light theme"
            onPress={applyLightTheme}
          >
            <Text>Light</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            testID="theme-dark"
            accessibilityLabel="Use the app's dark theme"
            onPress={applyDarkTheme}
          >
            <Text>Dark</Text>
          </Button>
          <Button
            variant="secondary"
            size="sm"
            testID="toggle-stats"
            accessibilityLabel="Toggle diagnostics"
            onPress={() => showDiagnostics.set(!showDiagnostics())}
          >
            <Text>Stats</Text>
          </Button>
          <Text testID="spike-status" class="text-[10px] text-muted-foreground">
            {status()}
          </Text>
        </View>
        {/* Always visible (also in the screenshot evidence): what the render
            path published and how many sources are registered. */}
        <View class="flex-row flex-wrap gap-x-4">
          <Text testID="video-status" class="text-[10px] text-muted-foreground">{videoStatus()}</Text>
          <Text testID="videos" class="text-[10px] text-muted-foreground">
            {`videos=${Object.keys(sources()).length} order=${order().join(",")} registry=${registryCount()} sampling=${samplingActive() ? "on" : "off"}`}
          </Text>
        </View>
        <If when={showDiagnostics()}>
          <Diagnostics />
        </If>
      </View>

      <Scroll testID="outer-scroll" class="flex-1">
        {/* The grid background: a drop here (outside any cell) is the
            "empty space" case of issue #5. `grid-empty` carries no handler of
            its own, so NSH gives the drop to this nearest listening
            ancestor, which reports it as target `grid`. */}
        <View testID="grid" class="gap-2 p-2" onFileDrop={(e) => fileDropOn(GRID_ID, e)}>
          <View class="flex-row gap-2">
            <CellSlot id="1" />
            <CellSlot id="2" />
          </View>
          <View testID="scroll-gap" class="h-1" />
          <View class="flex-row gap-2">
            <CellSlot id="3" />
            <CellSlot id="4" />
          </View>
          <View
            testID="grid-empty"
            class="h-20 items-center justify-center rounded-(--radius) border border-dashed border-border"
          >
            <Text class="text-xs text-muted-foreground">grid empty space (drop files, folders or links here)</Text>
          </View>
          <ProbeCell />
          {/* Drag-to-pan: no `dragValue`, so a drag is pointer input and the
              view sees moves with the button down and pan start/end. */}
          <View
            testID="pan-probe"
            class="h-24 items-center justify-center rounded-(--radius) border border-border bg-card"
            onPress={() => bump("pan", (s) => ({ ...s, press: s.press + 1 }))}
            onMouseUp={() => bump("pan", (s) => ({ ...s, up: s.up + 1 }))}
            onMouseMove={(e) =>
              bump("pan", (s) => ({
                ...s,
                move: s.move + 1,
                movePressed: e.pressedButton === null ? s.movePressed : s.movePressed + 1,
              }))
            }
            onPanStart={() => bump("pan", (s) => ({ ...s, panStart: s.panStart + 1 }))}
            onPanEnd={() => bump("pan", (s) => ({ ...s, panEnd: s.panEnd + 1 }))}
          >
            <Text class="text-xs text-muted-foreground">pan probe (no dragValue)</Text>
          </View>
          {/* Tall content so the outer Scroll really can scroll: the wheel
              test proves a cell's onWheel keeps it from scrolling. */}
          <View testID="scroll-spacer" class="h-96 items-center justify-center border border-dashed border-border">
            <Text class="text-xs text-muted-foreground">scroll spacer (the outer Scroll's content)</Text>
          </View>
        </View>
      </Scroll>

      <Dialog
        open={dialogOpen()}
        onOpenChange={(open) => dialogOpen.set(open)}
        title="Cell parameters"
        description="A src/ui Dialog over the grid."
        testID="spike-dialog"
        footer={
          <>
            <Button variant="outline" size="sm" testID="dialog-cancel" accessibilityLabel="Close dialog" onPress={() => dialogOpen.set(false)}>
              <Text>Close</Text>
            </Button>
          </>
        }
      >
        <View class="gap-2">
          <Text class="text-xs text-muted-foreground">Cell Two volume</Text>
          <Slider
            value={cellById("2").position}
            min={0}
            max={100}
            accessibilityLabel="Dialog volume"
            testID="dialog-volume"
            onChange={({ value }) => {
              const position = typeof value === "number" ? value : value[0];
              replaceCell("2", (c) => ({ ...c, position }));
            }}
          />
          <Switch
            checked={cellById("2").muted}
            accessibilityLabel="Dialog mute"
            testID="dialog-mute"
            onChange={({ checked }) => replaceCell("2", (c) => ({ ...c, muted: checked }))}
          />
        </View>
      </Dialog>
    </View>
  );
}
