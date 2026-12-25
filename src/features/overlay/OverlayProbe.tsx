// A test-only host for the overlay's per-cell controller and buffering rule
// (P1.6, issue #12). It is not a screen of the app (the grid arrives with the
// shell, #13/#14) and it is never photographed: `OverlayPreview.tsx` stays the
// screenshot stage, so this file can grow buttons and diagnostics freely
// without making the committed evidence stale.
//
// It mounts one **real** `CellOverlay` over one **real**
// `CellOverlayController`, so the buffering chip is asserted on screen exactly
// as a cell draws it, and it drives the controller from the app's own context,
// where `open(..., { clock: {} })` makes its timers and `Date.now()` move with
// `app.wait` (a controller created in a test file's context keeps the system's
// real clock, so its 1 s rule cannot be moved by the test).
//
// The two "probe" buttons arm a throwaway controller with every timer a cell
// can have pending and then either leave it alone (it must call back) or
// dispose it (nothing may ever call back).
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { CellOverlay } from "./CellOverlay";
import {
  type CellOverlayActions,
  type CellOverlayController,
  type CellOverlayState,
  createCellOverlayController,
} from "./cellOverlayController";
import { DEFAULT_SETTINGS } from "./overlayBridge";

/** What the host last did, how many times, and with which number. */
const lastAction = signal("idle");
const lastDetail = signal<number | null>(null);
const actionCounts = signal<Record<string, number>>({});

function record(action: string, detail?: number): void {
  const counts = actionCounts();
  const next: Record<string, number> = { ...counts };
  next[action] = (next[action] ?? 0) + 1;
  actionCounts.set(next);
  lastAction.set(action);
  lastDetail.set(detail === undefined ? null : detail);
}

/** The diagnostic line: name, count, and the number the action carried. */
function actionLine(): string {
  const detail = lastDetail();
  const count = actionCounts()[lastAction()] ?? 0;
  return `Last action: ${lastAction()} x${count}${detail === null ? "" : ` (${detail})`}`;
}

/** Every action's count, so one can be asserted without being the last. */
function countsLine(): string {
  const counts = actionCounts();
  const names = Object.keys(counts).sort();
  if (names.length === 0) return "Actions: none";
  return `Actions: ${names.map((name) => `${name}=${counts[name]}`).join(" ")}`;
}

/** The callbacks of the mounted cell: they are recorded, never routed. */
const actions: CellOverlayActions = {
  onPlayPause: () => record("play_pause"),
  onClose: () => record("close"),
  onPrevious: () => record("previous"),
  onNext: () => record("next"),
  onSeek: (positionMs) => record("seek", Math.round(positionMs)),
  onSeekRelative: (deltaMs) => record("seek_relative", Math.round(deltaMs)),
  onVolume: (percent) => record("volume", Math.round(percent)),
  onMuteToggle: () => record("mute"),
  onSingleMode: () => record("single_mode"),
  onPreviewSeek: (positionMs) => record("preview_seek", Math.round(positionMs)),
};

/** The cell's state: simulated, and the only thing the overlay reads. */
const probeState = signal<CellOverlayState>({
  mode: "video",
  title: "Probe.mkv",
  isPlaying: true,
  isPausable: true,
  positionMs: 1_000,
  lengthMs: 60_000,
  msPerFrame: 40,
});

const probe = createCellOverlayController({
  settings: {
    ...DEFAULT_SETTINGS,
    overlay_marks_shown: [...DEFAULT_SETTINGS.overlay_marks_shown],
    overlay_delayed: false,
  },
  actions,
  input: { volumeMax: 150 },
});
probe.setSize(600, 320);
probe.setCell(probeState());

/** Change the probe cell's state and tell its controller, as a shell does. */
function setProbe(patch: Partial<CellOverlayState>): void {
  const next = { ...probeState(), ...patch };
  probeState.set(next);
  probe.setCell(next);
}

/** A probe controller kept alive for as long as the host is. */
const probes: CellOverlayController[] = [];

/**
 * A fresh controller whose `setCell` is deliberately NOT called at mount:
 * the test button's `startZeroController` makes the very first `setCell` be
 * position `0`, reproducing a video starting at 0:00 and freezing there.
 */
const zeroState = signal<CellOverlayState>({
  mode: "video",
  title: "Zero.mkv",
  isPlaying: true,
  isPausable: true,
  positionMs: 0,
  lengthMs: 60_000,
  msPerFrame: 40,
});
const zeroController = createCellOverlayController({
  settings: DEFAULT_SETTINGS,
  actions: probeActions("zero"),
  input: { volumeMax: 150 },
});
probes.push(zeroController);
zeroController.setSize(600, 320);
let zeroStarted = false;

function setZeroCell(next: CellOverlayState): void {
  zeroState.set(next);
  zeroController.setCell(next);
}

function startZeroController(): void {
  if (zeroStarted) return;
  zeroStarted = true;
  setZeroCell({ ...zeroState(), positionMs: 0, isPlaying: true });
}

function repeatZeroPosition(): void {
  if (!zeroStarted) return;
  setZeroCell({ ...zeroState(), positionMs: 0, isPlaying: true });
}

function moveZeroPosition(): void {
  if (!zeroStarted) return;
  setZeroCell({
    ...zeroState(),
    positionMs: (zeroState().positionMs ?? 0) + 250,
    isPlaying: true,
  });
}

/** A probe's callbacks: any of them running shows up in the diagnostics. */
function probeActions(label: string): CellOverlayActions {
  const note = (name: string) => record(`probe_${label}_${name}`);
  return {
    onPlayPause: () => note("play_pause"),
    onClose: () => note("close"),
    onPrevious: () => note("previous"),
    onNext: () => note("next"),
    onSeek: () => note("seek"),
    onSeekRelative: () => note("seek_relative"),
    onVolume: () => note("volume"),
    onMuteToggle: () => note("mute"),
    onSingleMode: () => note("single_mode"),
    onZoom: () => note("zoom"),
    onPan: () => note("pan"),
    onPreviewSeek: () => note("preview_seek"),
  };
}

/**
 * Arm a controller with every timer a cell can have pending — the show delay,
 * the click splitter's window, the buffering deadline and the hide timeout —
 * then `dispose` it (and call it again, and call into it afterwards) or leave
 * it running. The running one's click timer fires its play/pause 500 ms later,
 * which is what proves the disposed one's silence is not vacuous.
 */
function armProbe(label: string, dispose: boolean): void {
  const controller = createCellOverlayController({
    settings: {
      ...DEFAULT_SETTINGS,
      overlay_marks_shown: [...DEFAULT_SETTINGS.overlay_marks_shown],
      overlay_delayed: true,
      overlay_delay: 0.3,
      overlay_timeout: 3,
    },
    actions: probeActions(label),
    input: { volumeMax: 150, isPanEnabled: true },
  });
  probes.push(controller);

  controller.setSize(600, 320);
  controller.setCell({
    mode: "video",
    title: "Probe.mkv",
    isPlaying: true,
    positionMs: 1_000,
    lengthMs: 60_000,
    msPerFrame: 40,
  });
  controller.pointerEnter({ x: 10, y: 10 });
  controller.press(1);

  if (!dispose) return;

  controller.dispose();
  controller.dispose();
  controller.setCell({
    mode: "video",
    title: "Probe.mkv",
    isPlaying: true,
    positionMs: 2_000,
    lengthMs: 60_000,
    msPerFrame: 40,
  });
  controller.pointerEnter({ x: 12, y: 12 });
  controller.settle();
  controller.press(1);
  controller.seekPreview(1_000);
  controller.seekCommit(1_200);
  controller.setVolumePercent(50);
  controller.panStart({ origin: { x: 0, y: 0 }, modifiers: { control: false } });
  controller.panEnd({ cancelled: false, translation: { x: 20, y: 0 } });
  controller.wheel({
    delta: { x: 0, y: 50 },
    deltaMode: "points",
    modifiers: {},
    position: { x: 10, y: 10 },
  });
}

function Probe() {
  return (
    <View class="flex-1 gap-3 bg-background p-4">
      <View class="flex-row flex-wrap items-center gap-2">
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Report a frozen position"
          testID="probe-arm"
          onPress={() => setProbe({ positionMs: 1_000, isPlaying: true })}
        >
          <Text>Frozen</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Report a moved position"
          testID="probe-move"
          onPress={() =>
            setProbe({
              positionMs: (probeState().positionMs ?? 0) + 40,
              isPlaying: true,
            })
          }
        >
          <Text>Move</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Pause the probe cell"
          testID="probe-pause"
          onPress={() =>
            setProbe({
              positionMs: (probeState().positionMs ?? 0) + 40,
              isPlaying: false,
            })
          }
        >
          <Text>Pause</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Arm a controller's timers without disposing it"
          testID="probe-live"
          onPress={() => armProbe("live", false)}
        >
          <Text>Arm probe</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Arm a controller's timers and dispose it"
          testID="probe-dispose"
          onPress={() => armProbe("disposed", true)}
        >
          <Text>Dispose probe</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Start a fresh controller at position zero"
          testID="probe-zero-start"
          onPress={() => startZeroController()}
        >
          <Text>Zero start</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Repeat position zero report"
          testID="probe-zero-repeat"
          onPress={() => repeatZeroPosition()}
        >
          <Text>Repeat zero</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Move position from zero"
          testID="probe-zero-move"
          onPress={() => moveZeroPosition()}
        >
          <Text>Move from zero</Text>
        </Button>
        <Text testID="probe-waiting" class="text-xs text-muted-foreground">
          {probe.isWaiting() ? "Waiting" : "Idle"}
        </Text>
        <Text testID="probe-last-action" class="text-xs text-muted-foreground">
          {actionLine()}
        </Text>
        <Text testID="probe-action-counts" class="text-xs text-muted-foreground">
          {countsLine()}
        </Text>
      </View>

      <View
        testID="probe-cell"
        class="relative overflow-hidden rounded-(--radius) bg-video-bg"
        style={{ width: 600, height: 320 }}
      >
        <CellOverlay controller={probe} cell={() => probeState()} testID="probe" />
      </View>

      <View
        testID="probe-zero-cell"
        class="relative overflow-hidden rounded-(--radius) bg-video-bg"
        style={{ width: 600, height: 320 }}
      >
        <CellOverlay
          controller={zeroController}
          cell={() => zeroState()}
          testID="zero"
        />
      </View>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Probe />
    </View>
  </Window>
));
