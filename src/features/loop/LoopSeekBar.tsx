// The cell's seek bar with its A-B loop range (P2.1, issue #16).
//
// What it draws, and why each part is where it is:
//
// - the **track** and the loop's segment beneath the thumb, so the range is
//   visible without opening anything. The segment is three flex-weighted
//   views (`start`, the loop, the rest), which is the one layout that needs no
//   measuring while it changes: a fraction is a weight, and the platform lays
//   the row out at whatever width the cell has;
// - the **thumb**, bound to `displayPositionMs()` — the controller's drag-aware
//   value, never the engine's raw position, so a 5 Hz report cannot pull the
//   thumb out from under the pointer;
// - **Set A**, **Set B** and **Clear loop**, each reachable by keyboard with a
//   visible focus ring (`src/ui`'s `Button`), labelled for tests and for screen
//   readers;
// - the two loop bounds as text (`A: 1:02.500`), which is what makes a set
//   point checkable without reading a colour.
//
// Everything is a semantic token (`bg-muted`, `bg-primary`, `text-muted-foreground`);
// there is no raw colour here, and no motion of its own: the slider's thumb
// follows the pointer 1:1 by design (`src/ui/Slider.tsx`). `DESIGN.md`'s
// "Loop & seek bar" section holds the motion inventory.
//
// The same component is used for every cell, so `testID` (default
// `"loop-seek-bar"`) prefixes every id inside it: two cells cannot collide.

import type { JSX } from "nsh";
import { Text, View } from "nsh";

import { Button, Slider } from "../../ui";

import type { LoopController } from "./loopController";
import { durationFor, formatLoopTime } from "./types";

/** What the bar needs. */
export interface LoopSeekBarProps {
  /** The cell's controller (one per session). */
  controller: LoopController;
  /** A prefix for the bar's ids (default `"loop-seek-bar"`). */
  testID?: string;
  /** The caller's layout classes. */
  class?: string;
  /** No presses, no drags. */
  disabled?: boolean;
}

/** The share of the row a weight stands for, as a number `flexGrow` takes. */
function weight(fraction: number): number {
  if (!Number.isFinite(fraction) || fraction <= 0) return 0;
  // Whole thousandths: enough for a millisecond of a long file, and stable in
  // layout.
  return Math.round(fraction * 1000);
}

/**
 * The seek bar with the loop's range and its set points.
 *
 * Mount it inside the cell's transport area; it creates nothing it does not
 * dispose (`LoopController.dispose()` is the shell's job, as it is for the
 * session itself).
 */
export function LoopSeekBar(props: LoopSeekBarProps) {
  const id = props.testID ?? "loop-seek-bar";
  const loop = () => props.controller.loop();
  const startWeight = () => weight(loop().startFraction);
  const loopWeight = () => weight(loop().widthFraction);
  // The rest of the row: whatever the loop does not cover, never negative.
  const restWeight = () => Math.max(0, 1000 - startWeight() - loopWeight());

  return (
    <View class={`flex-col gap-2 ${props.class ?? ""}`} testID={id}>
      <View class="flex-row items-center justify-between">
        <Text class="text-xs text-muted-foreground">{`A: ${formatLoopTime(loop().loopStartMs)}`}</Text>
        <Text class="text-xs text-muted-foreground">{`B: ${formatLoopTime(loop().loopEndMs)}`}</Text>
      </View>

      <View
        class="flex-row h-2 overflow-hidden rounded-full bg-muted"
        testID={`${id}-track`}
        accessibilityLabel="Loop range"
      >
        <View style={{ flexGrow: startWeight() }} class="h-2 bg-muted" />
        <View
          style={{ flexGrow: loopWeight() }}
          class="h-2 bg-primary"
          testID={`${id}-highlight`}
          accessibilityLabel="Loop range highlight"
        />
        <View style={{ flexGrow: restWeight() }} class="h-2 bg-muted" />
      </View>

      <Slider
        value={props.controller.displayPositionMs()}
        min={0}
        max={Math.max(1, durationFor(loop()))}
        step={1}
        disabled={props.disabled}
        accessibilityLabel="Seek"
        testID={`${id}-slider`}
        onChange={(event) => {
          if (typeof event.value === "number") props.controller.dragTo(event.value);
        }}
        onChangeEnd={(event) => {
          if (typeof event.value === "number") {
            props.controller.dragTo(event.value);
            props.controller.endScrub();
          }
        }}
      />

      <View class="flex-row items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          disabled={props.disabled}
          testID={`${id}-set-a`}
          onPress={() => props.controller.setLoopStart()}
        >
          <Text>Set A</Text>
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={props.disabled}
          testID={`${id}-set-b`}
          onPress={() => props.controller.setLoopEnd()}
        >
          <Text>Set B</Text>
        </Button>
        <Button
          size="sm"
          variant="ghost"
          disabled={props.disabled}
          testID={`${id}-clear`}
          onPress={() => props.controller.clearLoop()}
        >
          <Text>Clear loop</Text>
        </Button>
        <Text class="text-xs text-muted-foreground" testID={`${id}-state`}>
          {`${props.controller.isScrubbing() ? "scrubbing" : "ready"} · ${loop().precision} · ${loop().isStartRandom ? "random" : "in order"}`}
        </Text>
      </View>
    </View>
  );
}
