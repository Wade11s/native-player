// The Free Tiles surface's headless test screen (P3.1, issue #25).
//
// The screen itself; `FreeTilesPreview.tsx` and `FreeTilesReducedPreview.tsx`
// are the two entries that mount it, one per preference, because `nsh test`
// opens a file and each entry must mount exactly one window.
//
// The shell mounts `<FreeTilesLayer>` in the grid area; this screen is the
// harness the pure-headless `nsh test` run drives (`FreeTilesLayer.test.tsx`),
// as `src/ui/gallery.tsx` is the harness for the controls:
//
// - an in-memory `FreeTilesPort` (`./memoryFreeTilesPort.ts`), so no native
//   module runs and no file is written;
// - the real controller and the real `<FreeTilesLayer>`, in a fixed 800 × 450
//   area, so the rects are the same on every run;
// - diagnostic lines a test reads: the snapshot's mode/tiles/locks/undo and
//   the clicks the tiles received.
//
// `reduceMotion` is injected (`?reduce` is not needed: a second screen prop),
// so a test never depends on the machine's accessibility settings.

import { signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { FreeTilesLayer } from "./FreeTilesLayer";
import {
  createFreeTilesController,
  type FreeTilesController,
} from "./freeTilesController";
import { createMemoryFreeTilesPort } from "./memoryFreeTilesPort";
import type { GridMode } from "./gridModes";

/** The area the surface is drawn in, in points. */
export const PREVIEW_WIDTH = 800;
export const PREVIEW_HEIGHT = 450;

/** What `FreeTilesPreview` takes. */
export interface FreeTilesPreviewProps {
  /** The mode the layout starts in (default `free`). */
  mode?: GridMode;
  /** The videos, with their picture shapes. */
  videos?: { id: string; shape?: number }[];
  /** Whether tiles animate into place (the `tile_animate` setting). */
  tileAnimate?: boolean;
  /** The system's reduced-motion preference, injected for the test. */
  reduceMotion?: boolean;
  /** The window's id (each screen needs its own in one process). */
  windowId?: string;
}

/** The clicks the tiles received, as the test reads them. */
const clicks = signal<string[]>([]);

/** The screen, mounted in a window of its own. */
export function FreeTilesPreview(props: FreeTilesPreviewProps) {
  const controller: FreeTilesController = createFreeTilesController({
    port: createMemoryFreeTilesPort(),
    mode: props.mode ?? "free",
    videos: props.videos ?? [
      { id: "a", shape: 16 / 9 },
      { id: "b", shape: 4 / 3 },
      { id: "c", shape: 16 / 9 },
      { id: "d", shape: 1 },
    ],
    width: PREVIEW_WIDTH,
    height: PREVIEW_HEIGHT,
    tileAnimate: props.tileAnimate ?? true,
    reduceMotion: () => props.reduceMotion ?? false,
  });

  return (
    <Window id={props.windowId ?? "free-tiles-preview"}>
    <View class="flex-1 flex-col bg-background">
      <View class="flex-row items-center gap-2 px-2 py-1">
        <Text testID="free-tiles-animates" class="text-[10px] text-muted-foreground">
          {`animates=${controller.animates() ? "yes" : "no"}`}
        </Text>
        <Text testID="free-tiles-clicks" class="text-[10px] text-muted-foreground">
          {`clicks=${clicks().join(",") || "none"}`}
        </Text>
        <Text testID="free-tiles-state" class="text-[10px] text-muted-foreground">
          {`state=${JSON.stringify(controller.view() === null ? {} : controller.gridState())}`}
        </Text>
      </View>
      <View class="p-2">
        <View
          testID="free-tiles-canvas"
          class="overflow-hidden border border-border"
          style={{ width: PREVIEW_WIDTH, height: PREVIEW_HEIGHT }}
        >
          <FreeTilesLayer
            controller={controller}
            onCellClick={(id) => clicks.set([...clicks(), id])}
          />
        </View>
      </View>
    </View>
    </Window>
  );
}
