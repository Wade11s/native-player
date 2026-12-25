// The loop and seek bar's headless test screen (P2.1, issue #16).
//
// It is not part of the app's screens — the grid and its transport arrive with
// the shell — but it is the *real* component: `LoopSeekBar` over a real
// `LoopController`, fed by an in-memory port (`./memoryLoopPort`). That is what
// lets `LoopSeekBar.test.tsx` press Set A / Set B / Clear loop, drag the slider
// and read the highlight's layout without a video, a decoder, a sound or a
// native window.
//
// The diagnostic lines a test reads are `loop=<json>`, `pos=<ms>`,
// `seek=<json>`, `step=<json>` and `notice=<json>`. Each reads its signals in
// its own JSX expression, so it re-runs when that value changes — the
// reactivity rule this repo holds to.
//
// The two buttons beside the bar simulate what the shell feeds the bar: `Tick`
// adds one engine position report (the controller decides whether to show it),
// and `Burst` adds twenty at once, which is the "the engine keeps reporting
// while the user holds the bar" case.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";

import { LoopSeekBar } from "./LoopSeekBar";
import { createLoopController } from "./loopController";
import { createMemoryLoopPort } from "./memoryLoopPort";
import { formatLoopTime } from "./types";

/** The fake port the stage runs on: 10 s of media, no loop yet. */
const port = createMemoryLoopPort(10_000);

/** The simulated cell's controller (fps 25, so the half-frame offset is 20 ms). */
const controller = createLoopController({
  port,
  sessionId: "stage-cell",
  fps: 25,
});

// The shell attaches the runtime when the cell mounts; the stage does the same
// once, so the bar knows the file's duration from the start.
controller.attach();

// The thumb starts in the middle of the file: a headless drag presses the
// middle of a control, and a slider at `0` has its thumb at the far left, so a
// press in the middle would land on the track rather than on the thumb.
controller.reportPosition(5_000);

/** Bumped by the stage's own buttons, so the diagnostic re-runs. */
const revision = signal(0);

/** The loop state, read in JSX so it follows the signal. */
function loopLine(): string {
  return `loop=${JSON.stringify(controller.loop())}`;
}

/** The displayed position (`pos=`), read in JSX. */
function positionLine(): string {
  return `pos=${controller.displayPositionMs()}`;
}

/** Every seek the port recorded (`seek=`); it reads the position too, so a
 * drag or a release re-renders it (the port itself has no signal). */
function seekLine(): string {
  revision();
  controller.displayPositionMs();
  // The drag's end is what a release does: reading it here makes the line
  // re-render when the seek is issued (a signal set to the same value notifies
  // nothing, and the position does not change on release).
  controller.isScrubbing();
  return `seek=${JSON.stringify(port.seekCalls)}`;
}

/** Every frame-step press (`step=`). */
function stepLine(): string {
  revision();
  return `step=${JSON.stringify(port.stepCalls)}`;
}

/** The last refusal (`notice=`). */
function noticeLine(): string {
  revision();
  return `notice=${JSON.stringify(controller.notice())}`;
}

/** One engine position report. */
function tick(): void {
  controller.reportPosition(Math.min(10_000, controller.positionMs() + 200));
  revision.set(revision() + 1);
}

/** Twenty reports at once, as the engine publishes them during a drag. */
function burst(): void {
  for (let index = 0; index < 20; index += 1) {
    controller.reportPosition(Math.min(10_000, controller.positionMs() + 100));
  }
  revision.set(revision() + 1);
}

/** The stage: one cell's transport and its diagnostics. */
export function LoopPreview() {
  return (
    <Window id="main" defaultSize={{ width: 560, height: 360 }}>
      <View class="flex-col gap-3 p-4">
        <Text class="text-sm text-foreground">Loop &amp; seek bar</Text>

        <Text class="text-xs text-muted-foreground" testID="loop-a">
          {`A ${formatLoopTime(controller.loop().loopStartMs)}`}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="loop-b">
          {`B ${formatLoopTime(controller.loop().loopEndMs)}`}
        </Text>

        <LoopSeekBar controller={controller} testID="cell-a" />

        <View class="flex-row items-center gap-2">
          <Button size="sm" testID="tick" onPress={tick}>
            <Text>Tick</Text>
          </Button>
          <Button size="sm" testID="burst" onPress={burst}>
            <Text>Burst</Text>
          </Button>
        </View>

        <Text class="text-xs text-muted-foreground" testID="loop-state">
          {loopLine()}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="loop-pos">
          {positionLine()}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="loop-seek">
          {seekLine()}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="loop-step">
          {stepLine()}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="loop-notice">
          {noticeLine()}
        </Text>
      </View>
    </Window>
  );
}

mount(LoopPreview);
