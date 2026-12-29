// The canvas's drag-over overlay (issue #85, ADR 0033).
//
// Presentational only: it reads the drop controller's visual signal and draws
// the GridPlayer-style full-canvas highlight plus one centred pill. It is
// mounted **above** the stage (`zIndex` 80, over the per-cell bars' 50) and
// every part is `pointerEvents: "none"`, so it can never take a press, a
// context menu or the file drop itself away from the canvas underneath — the
// next `FileDragEnter` still reaches `onFileDrop`'s owner.

import { Text, View } from "nsh";

import { Icon } from "../../ui";

import type { CanvasDropVisual } from "./canvasDrop";

/**
 * What the pill says: a playlist opens, a `replace` drop replaces the cell
 * under the pointer, everything else adds videos.
 */
export function canvasDropLabel(visual: CanvasDropVisual): string {
  if (visual.kind === "playlist") return "Open dropped playlist";
  return visual.dropAction === "replace" ? "Drop to replace" : "Drop to add videos";
}

/** The count next to the label (`2 items`, `1 item`). */
export function canvasDropCount(visual: CanvasDropVisual): string {
  return `${visual.count} item${visual.count === 1 ? "" : "s"}`;
}

export interface CanvasDropOverlayProps {
  /** The drop controller's visual state (`drop.view`). */
  view: () => CanvasDropVisual;
}

export function CanvasDropOverlay(props: CanvasDropOverlayProps) {
  return (
    <If when={props.view().active}>
      <View
        testID="canvas-drop-overlay"
        class="absolute inset-0 items-center justify-center"
        style={{ pointerEvents: "none", zIndex: 80 }}
      >
        <View
          testID="canvas-drop-frame"
          class="absolute inset-2 rounded-(--radius) border-2 border-dashed border-primary"
          style={{ pointerEvents: "none" }}
        />
        <View
          class="flex-row items-center gap-2.5 rounded-(--radius) bg-overlay-surface px-4 py-2.5"
          style={{ pointerEvents: "none" }}
        >
          <Icon
            name={props.view().kind === "playlist" ? "list-video" : "plus"}
            size={18}
            tone="overlay-text"
            testID="icon-canvas-drop"
          />
          <Text testID="canvas-drop-label" class="text-sm font-medium text-overlay-text">
            {canvasDropLabel(props.view())}
          </Text>
          <Text testID="canvas-drop-count" class="text-xs text-overlay-text">
            {canvasDropCount(props.view())}
          </Text>
        </View>
      </View>
    </If>
  );
}
