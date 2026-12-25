// The overlay's off-screen test host and screenshot stage (P1.6, issue #12).
//
// It is not part of the app's screens — the grid arrives with the shell
// (#13/#14) — but it is the *real* thing: `CellOverlay` is the component the
// shell mounts, driven by a real `CellOverlayController` over the real
// `player-core` `OverlayEngine`, with simulated cell state instead of a video.
// That is what lets `Overlay.native.test.tsx` prove the whole overlay on the
// off-screen macOS host and capture light and dark screenshots without a clip,
// a decoder or a sound.
//
// Four cells at the four tiers' sizes, so every layout is on one screen:
//
// | Cell | Size | Tier |
// |---|---|---|
// | `a` | 600 × 320 | Full |
// | `b` | 300 × 180 | Compact |
// | `c` | 200 × 100 | Strip |
// | `d` | 140 × 80 | Mini |
//
// The buttons beside them drive the states the tests and the screenshots need:
// error, loading, paused, a marked cell with its controls gone.
import { mount, colorScheme, setColorScheme, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { CellOverlay } from "./CellOverlay";
import {
  type CellOverlayActions,
  type CellOverlayState,
  createCellOverlayController,
} from "./cellOverlayController";
import { DEFAULT_SETTINGS } from "./overlayBridge";

/** One cell of the stage: its id, its size in points, and what it plays. */
interface PreviewCell {
  id: string;
  width: number;
  height: number;
  title: string;
  listPlace: string;
}

const CELLS: PreviewCell[] = [
  { id: "a", width: 600, height: 320, title: "Aurora over the fjord.mkv", listPlace: "1/4" },
  { id: "b", width: 300, height: 180, title: "Harbour lights.mp4", listPlace: "2/4" },
  { id: "c", width: 200, height: 100, title: "Rain on glass.mov", listPlace: "3/4" },
  { id: "d", width: 140, height: 80, title: "Short.webm", listPlace: "4/4" },
];

/** What the stage last did, and how many times, for the tests to read. */
const lastAction = signal("idle");
const actionCounts = signal<Record<string, number>>({});

function record(action: string): void {
  const counts = actionCounts();
  const next: Record<string, number> = { ...counts };
  next[action] = (next[action] ?? 0) + 1;
  actionCounts.set(next);
  lastAction.set(action);
}

/** The callbacks a shell wires to `PlayerEngine`; the stage counts them. */
const actions: CellOverlayActions = {
  onPlayPause: () => record("play_pause"),
  onClose: () => record("close"),
  onPrevious: () => record("previous"),
  onNext: () => record("next"),
  onSeek: () => record("seek"),
  onSeekRelative: () => record("seek_relative"),
  onVolume: () => record("volume"),
  onMuteToggle: () => record("mute"),
  onSingleMode: () => record("single_mode"),
  onParameters: () => record("parameters"),
  onSizeStep: () => record("size_step"),
  onZoom: () => record("zoom"),
  onPan: () => record("pan"),
  onRetry: () => record("retry"),
  onPreviewSeek: () => record("preview_seek"),
  onContextMenu: () => record("context_menu"),
};

/** The cells' state: simulated, and the only thing the overlay reads. */
const cellStates = signal<Record<string, CellOverlayState>>({
  a: {
    mode: "video",
    title: CELLS[0].title,
    isPlaying: true,
    isPausable: true,
    hasAudio: true,
    volume: 1.2,
    rate: 1,
    loopStart: 0,
    loopEnd: 100,
    listPlace: "1/4",
    positionMs: 83_000,
    lengthMs: 240_000,
    msPerFrame: 40,
    zoom: 2,
    isActive: true,
    canGoPrevious: true,
    canGoNext: true,
  },
  b: {
    mode: "video",
    title: CELLS[1].title,
    isPlaying: false,
    isPausable: true,
    hasAudio: true,
    volume: 1,
    listPlace: "2/4",
    positionMs: 12_000,
    lengthMs: 95_000,
    msPerFrame: 40,
    canGoPrevious: true,
    canGoNext: true,
  },
  c: {
    mode: "video",
    title: CELLS[2].title,
    isPlaying: true,
    isPausable: true,
    hasAudio: false,
    volume: 1,
    listPlace: "3/4",
    positionMs: 4_000,
    lengthMs: 30_000,
    msPerFrame: 40,
    canGoPrevious: true,
    canGoNext: true,
  },
  d: {
    mode: "video",
    title: CELLS[3].title,
    isPlaying: true,
    isPausable: true,
    hasAudio: false,
    volume: 1,
    listPlace: "4/4",
    positionMs: 1_000,
    lengthMs: 8_000,
    msPerFrame: 40,
    canGoPrevious: true,
    canGoNext: false,
  },
});

/** The overlay settings the stage runs on: upstream's defaults, with the line
 * and the marks on so both are visible. */
const settings = {
  ...DEFAULT_SETTINGS,
  overlay_delayed: false,
  overlay_line: true,
  overlay_marks: true,
  overlay_marks_shown: [
    "paused",
    "loud",
    "zoomed",
    "loop",
    "speed",
    "list_place",
  ] as const,
};

/** One controller per cell, made once, sized once, and given its state. */
const controllers = CELLS.map((cell) => {
  const controller = createCellOverlayController({
    settings: { ...settings, overlay_marks_shown: [...settings.overlay_marks_shown] },
    actions,
    input: { volumeMax: 150, zoomToCursor: false },
    onBridgeError: (message) => record(`bridge_error: ${message}`),
  });

  controller.setSize(cell.width, cell.height);
  controller.setCell(cellStates()[cell.id]);
  return controller;
});

/** The controller of a cell, by id. */
function controllerOf(id: string): (typeof controllers)[number] {
  const index = CELLS.findIndex((cell) => cell.id === id);
  return controllers[index < 0 ? 0 : index];
}

/**
 * Change one cell's state without replacing the rest, and tell that cell's
 * controller — the way a shell calls `setCell` from its engine listener, never
 * from an effect (writing a signal inside one is what NSH warns about).
 */
function updateCell(id: string, patch: Partial<CellOverlayState>): void {
  const all = cellStates();
  const next = { ...all, [id]: { ...all[id], ...patch } };
  cellStates.set(next);
  controllerOf(id).setCell(next[id]);
}

/** A cell's frame: the video surface, the hit layer, and the overlay. */
function PreviewCellView(props: { cell: PreviewCell; controller: (typeof controllers)[number] }) {
  return (
    <View class="flex-col gap-1">
      <Text testID={`tier-${props.cell.id}`} class="text-[10px] text-muted-foreground">
        {`${props.cell.id}: ${props.cell.width}×${props.cell.height}`}
      </Text>
      <View
        testID={`cell-${props.cell.id}`}
        class="relative overflow-hidden rounded-(--radius) bg-video-bg"
        style={{ width: props.cell.width, height: props.cell.height }}
      >
        {/* The hit layer: one interactive surface, exactly as P0.4 measured
            it over a `gpuView`. */}
        <View
          testID={`hit-${props.cell.id}`}
          class="absolute inset-0"
          onMouseEnter={(event) => props.controller.pointerEnter(event.pagePosition)}
          onMouseMove={(event) => props.controller.pointerMove(event.pagePosition)}
          onMouseLeave={() => props.controller.pointerLeave()}
          onPress={(event) => props.controller.press(event.clickCount)}
          onWheel={(event) =>
            props.controller.wheel({
              delta: event.delta,
              deltaMode: event.deltaMode,
              modifiers: event.modifiers,
              position: event.position,
            })
          }
          onContextMenu={(event) =>
            props.controller.contextMenu({ position: event.position })
          }
          onAuxClick={(event) =>
            props.controller.aux({
              button: event.button,
              position: event.position,
            })
          }
        />
        <CellOverlay
          controller={props.controller}
          cell={() => cellStates()[props.cell.id]}
          testID={props.cell.id}
        />
      </View>
    </View>
  );
}

function Preview() {
  return (
    <View class="flex-1 gap-3 bg-background p-4">
      <View class="flex-row items-center gap-2">
        <Text testID="preview-appearance" class="text-xs text-muted-foreground">
          {`Appearance: ${colorScheme() === "dark" ? "Dark" : "Light"}`}
        </Text>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Toggle appearance"
          testID="preview-appearance-toggle"
          onPress={() => setColorScheme(colorScheme() === "dark" ? "light" : "dark")}
        >
          <Text>Appearance</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Cell one error"
          testID="preview-error"
          onPress={() => {
            updateCell("a", {
              mode: "error",
              isPlaying: false,
              errorMessage: "Failed to open /media/aurora.mkv: Unknown error",
            });
          }}
        >
          <Text>Error</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Cell one loading"
          testID="preview-loading"
          onPress={() => updateCell("a", { mode: "loading", isPlaying: false })}
        >
          <Text>Loading</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Cell one paused"
          testID="preview-paused"
          onPress={() => updateCell("a", { mode: "video", isPlaying: false, positionMs: 83_000 })}
        >
          <Text>Paused</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Raise overlay"
          testID="preview-overlay-up"
          onPress={() => {
            // The pointer arriving on cell `a`, without a mouse: what a
            // screenshot needs, and what `app.hover` cannot do after a press.
            controllerOf("a").pointerEnter();
          }}
        >
          <Text>Overlay up</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Cell one playing"
          testID="preview-playing"
          onPress={() => updateCell("a", { mode: "video", isPlaying: true, errorMessage: null })}
        >
          <Text>Playing</Text>
        </Button>
        <Text testID="preview-last-action" class="text-xs text-muted-foreground">
          {`Last action: ${lastAction()} x${actionCounts()[lastAction()] ?? 0}`}
        </Text>
      </View>

      <View class="flex-row flex-wrap gap-3">
        <PreviewCellView cell={CELLS[0]} controller={controllers[0]} />
        <PreviewCellView cell={CELLS[1]} controller={controllers[1]} />
      </View>
      <View class="flex-row flex-wrap items-start gap-3">
        <PreviewCellView cell={CELLS[2]} controller={controllers[2]} />
        <PreviewCellView cell={CELLS[3]} controller={controllers[3]} />
      </View>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Preview />
    </View>
  </Window>
));
