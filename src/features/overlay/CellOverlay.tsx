// The adaptive per-cell overlay (P1.6, issue #12): upstream's four size tiers
// over a `gpuView`, with the playlist's parts, its opacity and its fade.
//
// # Layering (from the P0.4 spike's measurements)
//
// `docs/spike/p0.4-input-and-overlay.md` §6 answered the question this
// component depends on: **`gpuView` does not swallow pointer events**, and
// controls that are siblings *after* the hit layer take their presses without
// the hit layer hearing them. So the overlay is the last layer of a cell:
//
// ```text
// cell (relative, overflow-hidden, rounded)
// ├── gpuView("nativeplayer/video")        absolute inset-0
// ├── hit layer                             absolute inset-0  (P1.6's controller)
// └── <CellOverlay>                         absolute inset-0, box-none
//     ├── chrome rows                        auto   — the controls
//     ├── marks / line                       box-none
//     ├── loading chip                       none
//     └── error panel                        box-none
// ```
//
// The overlay's own container is `box-none`: it takes no press itself, so a
// click between the controls falls through to the hit layer and still
// plays/pauses (upstream propagates presses on the overlay's background for
// the same reason, `video_overlay.py:173-181`). A row with a background is
// `auto`, so a press on its padding does *not* reach the video — the one place
// this departs from upstream, noted in ADR 0010.
//
// # What it draws, and from where
//
// Which tier, which parts, which marks and whether anything stays are all
// Rust's answers (`OverlayEngine`); this file is presentation. `src/ui`
// controls only (`Button`, `Slider`), semantic theme tokens only
// (`bg-overlay-surface`, `text-overlay-text`, `border-overlay-accent`,
// `bg-video-bg`), no raw colour anywhere.
//
// # The volume bar
//
// `OVERLAY.md` keeps the volume as a vertical bar on the right of the cell.
// `src/ui`'s `Slider` is horizontal, so the bar is that slider inside a
// rotated box (a plain `rotate: -90` on a `View`), sized so the track's length
// is the box's height. It is a *sibling* control, never the hit layer, so
// dragging it can never seek or pan the picture.

import { type Accessor, reduceMotion, Text, View } from "nsh";
import { Button, Slider, type SliderValue } from "../../ui";
import type {
  CellOverlayController,
  CellOverlayState,
  TierView,
} from "./cellOverlayController";
import type { OverlayPartKind } from "./overlayBridge";
import { OverlayMarks, OverlayLine } from "./OverlayMarks";
import { OverlayError, OverlayLoading, OverlayNotice } from "./OverlayStatus";
import { cellTestId } from "./testIds";

/** The cell's title bar height and the bottom bar's, in points. */
const TOP_BAR = 26;
const BOTTOM_BAR = 30;
/** How long the volume bar is, in points: the right edge's own room. */
const VOLUME_BAR = 96;

/** What `Slider` reports, as one number (the overlay never uses a range). */
export function asNumber(value: SliderValue): number {
  return typeof value === "number" ? value : value[0];
}

export interface CellOverlayProps {
  controller: CellOverlayController;
  /** The cell's state; read inside the JSX, so a signal passed here follows. */
  cell: Accessor<CellOverlayState>;
  /** The cell's id, for the chrome's test id (`overlay-chrome-<id>`), so a grid
   * of cells can be read apart in a test. */
  testID?: string;
}

/** The chrome's test id: one per cell, so a grid can be read cell by cell. */
export function chromeTestId(props: CellOverlayProps): string {
  return cellTestId("overlay-chrome", props.testID);
}

/** A control's test id, one per cell (`overlay-close-a`), so a grid of cells
 * can be read and pressed apart. */
function tid(props: CellOverlayProps, name: string): string {
  return cellTestId(name, props.testID);
}

/**
 * The seek bar's drag: a preview while the thumb moves, the landing when it
 * stops. Exported (and used by the JSX below) so the handler the `Slider`
 * calls is itself testable — the bar nested in the control rows is driven by
 * a real drag in `Overlay.native.test.tsx`, the volume bar's handler is tested
 * where the test harness' selector cannot reach it.
 */
export function seekPreviewChanged(
  controller: CellOverlayController,
  value: SliderValue,
): void {
  controller.seekPreview(asNumber(value));
}

/** The seek bar's drag ended: land on this position. */
export function seekCommitChanged(
  controller: CellOverlayController,
  value: SliderValue,
): void {
  controller.seekCommit(asNumber(value));
}

/** The volume bar moved: 0..`volumeMax`, which never seeks or pans. */
export function volumeChanged(
  controller: CellOverlayController,
  value: SliderValue,
): void {
  controller.setVolumePercent(asNumber(value));
}

/** Whether the playlist lets this part show in this tier. */
function hasPart(props: CellOverlayProps, part: OverlayPartKind): boolean {
  return props.controller.parts().includes(part);
}

/** The tier, as the small set of questions the layout asks. */
function tierView(props: CellOverlayProps): TierView {
  return {
    tier: props.controller.tier(),
    parts: props.controller.parts(),
    hasSeekLine: props.controller.hasSeekLine(),
  };
}

/**
 * The overlay layer of one cell. Mount it as the last child of the cell
 * container, after the hit layer.
 */
export function CellOverlay(props: CellOverlayProps) {
  return (
    <View class="absolute inset-0" style={{ pointerEvents: "box-none" }}>
      {/* The chrome: the controls, faded in and out together. It stays mounted
          so `overlay_fade` is a real opacity transition both ways; while it is
          away it is `opacity: 0` and takes no press (`pointerEvents: none`),
          which is what keeps a hidden overlay from swallowing a double click
          meant for the video. */}
      <View testID={chromeTestId(props)} class="absolute inset-0" style={chromeStyle(props)}>
      {/* The top bar: what the cell is, and the ways out of it. */}
      <If when={props.controller.tier() !== "mini"}>
        <View
          class="absolute right-1 left-1 flex-row items-center gap-1 rounded-(--radius) bg-overlay-surface px-2"
          style={{ top: 4, height: TOP_BAR }}
          onMouseEnter={(event) => props.controller.controlsEnter(event.pagePosition)}
          onMouseLeave={() => props.controller.controlsLeave()}
        >
          <If when={hasPart(props, "title")}>
            <Text testID={tid(props, "overlay-title")} class="line-clamp-1 flex-1 text-xs text-overlay-text">
              {props.controller.title()}
            </Text>
          </If>
          <If when={hasPart(props, "list_place") && (props.cell().listPlace ?? "").length > 0}>
            <Text testID={tid(props, "overlay-place")} class="text-[10px] text-overlay-text">
              {props.cell().listPlace ?? ""}
            </Text>
          </If>
          <If when={hasPart(props, "size") && props.controller.canSizeStep()}>
            <Button
              size="sm"
              class="h-5 px-1.5"
              accessibilityLabel="Cell size"
              testID={tid(props, "overlay-size")}
              onPress={() => props.controller.sizeStep()}
            >
              <Text>Size</Text>
            </Button>
          </If>
          <If when={hasPart(props, "parameters") && props.controller.canParameters()}>
            <Button
              size="sm"
              class="h-5 px-1.5"
              accessibilityLabel="Parameters"
              testID={tid(props, "overlay-parameters")}
              onPress={() => props.controller.parameters()}
            >
              <Text>Params</Text>
            </Button>
          </If>
          <If when={hasPart(props, "close")}>
            <Button
              size="sm"
              class="h-5 px-1.5"
              accessibilityLabel="Close"
              testID={tid(props, "overlay-close")}
              onPress={() => props.controller.close()}
            >
              <Text>Close</Text>
            </Button>
          </If>
        </View>
      </If>

      {/* The bottom bar: the transport, and in the bigger tiers the bar, the
          time and the volume. */}
        <View
          class="absolute right-1 left-1 flex-row items-center gap-2 rounded-(--radius) bg-overlay-surface px-2"
          style={{ bottom: 4, height: BOTTOM_BAR }}
          onMouseEnter={(event) => props.controller.controlsEnter(event.pagePosition)}
          onMouseLeave={() => props.controller.controlsLeave()}
        >
          <If when={props.controller.tier() !== "mini" && hasPart(props, "play_pause")}>
            <Button
              size="sm"
              class="h-6 px-2"
              accessibilityLabel={props.cell().isPlaying ? "Pause" : "Play"}
              testID={tid(props, "overlay-play-pause")}
              onPress={() => props.controller.playPause()}
            >
              <Text>{props.cell().isPlaying ? "Pause" : "Play"}</Text>
            </Button>
          </If>

          <If when={hasPart(props, "previous_next")}>
            <Button
              size="sm"
              class="h-6 px-1.5"
              disabled={!props.controller.canGoPrevious()}
              accessibilityLabel="Previous"
              testID={tid(props, "overlay-previous")}
              onPress={() => props.controller.previous()}
            >
              <Text>Prev</Text>
            </Button>
            <Button
              size="sm"
              class="h-6 px-1.5"
              disabled={!props.controller.canGoNext()}
              accessibilityLabel="Next"
              testID={tid(props, "overlay-next")}
              onPress={() => props.controller.next()}
            >
              <Text>Next</Text>
            </Button>
          </If>

          {/* Mini: Play/Pause and Close sit in this one row, and the bar is a
              line along the bottom edge (`tier_parts("mini")`). */}
          <If when={props.controller.tier() === "mini" && hasPart(props, "play_pause")}>
            <Button
              size="sm"
              class="h-6 px-2"
              accessibilityLabel={props.cell().isPlaying ? "Pause" : "Play"}
              testID={tid(props, "overlay-play-pause")}
              onPress={() => props.controller.playPause()}
            >
              <Text>{props.cell().isPlaying ? "Pause" : "Play"}</Text>
            </Button>
          </If>
          <If when={props.controller.tier() === "mini" && hasPart(props, "close")}>
            <Button
              size="sm"
              class="h-6 px-1.5"
              accessibilityLabel="Close"
              testID={tid(props, "overlay-close")}
              onPress={() => props.controller.close()}
            >
              <Text>Close</Text>
            </Button>
          </If>

          <If
            when={
              (props.controller.tier() === "full" || props.controller.tier() === "compact") &&
              hasPart(props, "time")
            }
          >
            <Text testID={tid(props, "overlay-time")} class="text-[10px] text-overlay-text">
              {props.controller.progressText()}
            </Text>
          </If>

          <If when={props.controller.tier() !== "mini" && hasPart(props, "seek_bar")}>
            <Slider
              value={props.cell().positionMs}
              min={0}
              max={Math.max(1, props.cell().lengthMs)}
              step={1}
              accessibilityLabel="Seek"
              testID={tid(props, "overlay-seek")}
              class="flex-1"
              onChange={(event) => seekPreviewChanged(props.controller, event.value)}
              onChangeEnd={(event) => seekCommitChanged(props.controller, event.value)}
            />
          </If>

          <If
            when={
              (props.controller.tier() === "full" || props.controller.tier() === "compact") &&
              hasPart(props, "volume")
            }
          >
            <Button
              size="sm"
              class="h-6 px-1.5"
              accessibilityLabel={props.cell().isMuted ? "Unmute" : "Mute"}
              testID={tid(props, "overlay-mute")}
              onPress={() => props.controller.toggleMute()}
            >
              <Text>{props.cell().isMuted ? "Unmute" : "Mute"}</Text>
            </Button>
          </If>
        </View>

      {/* The volume: a vertical bar on the right of the cell, as
          `OVERLAY.md` keeps it ("The volume stays as it was, a vertical bar on
          the right"). `src/ui`'s `Slider` is horizontal, so the bar is that
          slider in a box turned on its side; the box is a sibling of the bars,
          not a child of one, so its 96 points are its own. It is never the hit
          layer, so dragging it can neither seek nor pan. */}
      <If
        when={
          (props.controller.tier() === "full" || props.controller.tier() === "compact") &&
          hasPart(props, "volume")
        }
      >
        <View
          testID={tid(props, "overlay-volume-box")}
          class="absolute items-center justify-center"
          style={{ right: 6, bottom: BOTTOM_BAR + 12, width: 20, height: VOLUME_BAR }}
        >
          <View testID={tid(props, "overlay-volume-track")} style={{ width: VOLUME_BAR, height: 18, rotate: -90 }}>
            <Slider
              value={Math.round((props.cell().volume ?? 1) * 100)}
              min={0}
              max={props.controller.volumeMax}
              step={1}
              accessibilityLabel="Volume"
              testID={tid(props, "overlay-volume")}
              onChange={(event) => volumeChanged(props.controller, event.value)}
            />
          </View>
        </View>
      </If>

      {/* Mini's seek line: the bar's place, along the bottom edge. */}
      <If when={props.controller.hasSeekLine()}>
        <View class="absolute right-1 bottom-0.5 left-1">
          <Slider
            value={props.cell().positionMs}
            min={0}
            max={Math.max(1, props.cell().lengthMs)}
            step={1}
            accessibilityLabel="Seek"
            testID={tid(props, "overlay-seek-line")}
            onChange={(event) => seekPreviewChanged(props.controller, event.value)}
            onChangeEnd={(event) => seekCommitChanged(props.controller, event.value)}
          />
        </View>
      </If>
      </View>

      <OverlayMarks controller={props.controller} cell={props.cell} testID={props.testID} />
      <OverlayLine controller={props.controller} cell={props.cell} testID={props.testID} />
      <OverlayLoading controller={props.controller} cell={props.cell} testID={props.testID} />
      <OverlayError controller={props.controller} cell={props.cell} testID={props.testID} />
      <OverlayNotice controller={props.controller} cell={props.cell} testID={props.testID} />
    </View>
  );
}

/**
 * The chrome's opacity and hit behavior.
 *
 * `overlay_opacity` (0–100) is applied as the container's own opacity, as
 * Issue #12 asks (upstream applies it to each box's fill and keeps the text
 * solid, `video_overlay.py:1177-1196`; one container value is what the issue
 * specifies and what the screenshots show). `overlay_fade` off shows and hides
 * at once; on, a `motion.fast` (180 ms) opacity change, the same duration
 * `src/ui`'s controls use, collapsed to nothing under `reduceMotion()` — read
 * here so the binding follows the accessibility setting the way
 * `motion-reduce:` does for class-driven motion.
 *
 * `box-none` when up: the chrome itself takes no press, so a click between the
 * controls falls through to the hit layer and plays/pauses (upstream
 * propagates presses on the overlay's background for the same reason,
 * `video_overlay.py:173-181`). `none` when away: nothing hidden can be pressed.
 */
function chromeStyle(props: CellOverlayProps): {
  opacity: number;
  transitionProperty: string;
  transitionDuration: number;
  pointerEvents: "box-none" | "none";
} {
  const isUp = props.controller.isUp();
  return {
    opacity: isUp ? props.controller.opacity : 0,
    transitionProperty: "opacity",
    transitionDuration: reduceMotion() ? 0 : props.controller.fadeMs,
    pointerEvents: isUp ? "box-none" : "none",
  };
}
