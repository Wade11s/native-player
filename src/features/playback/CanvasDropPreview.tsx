// Pure-headless `nsh test` host for the canvas's drag-over overlay (issue #85).
//
// Test support only: production code never imports this file. Three buttons
// force each overlay state (add, replace, playlist) and one button sits
// **under** the overlay so a test can prove the overlay is
// `pointerEvents: "none"` — it covers the whole canvas, yet a press reaches
// what is beneath it.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";

import { CanvasDropOverlay } from "./CanvasDropOverlay";
import { IDLE_DROP_VISUAL, type CanvasDropVisual } from "./canvasDrop";

function PreviewRoot() {
  const visual = signal<CanvasDropVisual>(IDLE_DROP_VISUAL);
  const presses = signal(0);

  return (
    <View testID="canvas-drop-preview" class="relative flex-1 bg-video-bg">
      <View class="absolute inset-0 items-center justify-center gap-3">
        <Button
          variant="outline"
          testID="drop-preview-under"
          accessibilityLabel="Under the overlay"
          onPress={() => presses.update((count) => count + 1)}
        >
          <Text>Under the overlay</Text>
        </Button>
        <Text testID="drop-preview-presses" class="text-xs text-overlay-text">
          {`presses=${presses()}`}
        </Text>
      </View>

      <CanvasDropOverlay view={visual} />

      <View class="absolute bottom-3 left-3 flex-row gap-2" style={{ zIndex: 90 }}>
        <Button
          variant="secondary"
          size="sm"
          testID="drop-preview-add"
          onPress={() => visual.set({ active: true, count: 2, dropAction: "insert", kind: "add" })}
        >
          <Text>Add</Text>
        </Button>
        <Button
          variant="secondary"
          size="sm"
          testID="drop-preview-replace"
          onPress={() => visual.set({ active: true, count: 1, dropAction: "replace", kind: "add" })}
        >
          <Text>Replace</Text>
        </Button>
        <Button
          variant="secondary"
          size="sm"
          testID="drop-preview-playlist"
          onPress={() => visual.set({ active: true, count: 1, dropAction: "insert", kind: "playlist" })}
        >
          <Text>Playlist</Text>
        </Button>
        <Button
          variant="ghost"
          size="sm"
          testID="drop-preview-clear"
          onPress={() => visual.set(IDLE_DROP_VISUAL)}
        >
          <Text>Clear</Text>
        </Button>
      </View>
    </View>
  );
}

mount(() => (
  <Window
    id="canvas-drop-preview"
    title="Canvas drop preview"
    defaultSize={{ width: 900, height: 600 }}
  >
    <PreviewRoot />
  </Window>
));
