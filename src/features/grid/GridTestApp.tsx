// The grid's test entry (P1.4, issue #10): the real `GridSurface` and the real
// `GridEngine` (no `modules` stand-ins), driven by buttons, with the snapshot's
// facts printed as text so a test can read them.
//
// It is an entry, not a `*.test.tsx`: `GridLayout.test.tsx` opens it. It works
// under BOTH pure headless `nsh test` and `nsh test --target macos
// --headless`, because the app itself (not the test file) is what calls the
// native module.

import { colorScheme, mount, setColorScheme, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { GridSurface, gridDragView } from "./GridSurface";
import {
  applyGridAction,
  ensureGrid,
  gridActions,
  gridStateJson,
  gridView,
  loadGridState,
  setGridVideos,
} from "./gridStore";

/** The videos of the test grid (no real media: this app draws labels). */
const VIDEOS = ["a", "b", "c", "d", "e", "f"];

// One layout for the app's life, holding six videos: a playlist would call
// `loadGridState` and `setGridVideos` instead.
ensureGrid();
setGridVideos(VIDEOS.slice(0, 4));

function syncVideos(count: number): void {
  setGridVideos(VIDEOS.slice(0, count));
}

/** A Fixed 2x2 grid with a merged cell, as a `.gpls` file can carry one: "a"
 * spans both rows of the first column. */
function loadMerged(): void {
  loadGridState(
    JSON.stringify({
      mode: "fixed",
      rows: 2,
      cols: 2,
      preallocate: false,
      cells: [
        { video_id: "a", row: 0, col: 0, rowspan: 2, colspan: 1 },
        { video_id: "b", row: 0, col: 1, rowspan: 1, colspan: 1 },
      ],
      video_order: ["a", "b"],
    }),
  );
  setGridVideos(["a", "b"]);
}

function dark(): boolean {
  return colorScheme() === "dark";
}

/** The snapshot's facts, as one readable line. */
function statusLine(): string {
  const snapshot = gridView();
  if (snapshot === null) return "no snapshot";
  const placeholders = snapshot.cells.filter((cell) => cell.isPlaceholder).length;
  const strip = snapshot.cells.filter((cell) => cell.isInStrip).length;
  return [
    `mode=${snapshot.mode}`,
    `resolved=${snapshot.resolvedMode}`,
    `lineSize=${snapshot.lineSize}`,
    `isColumns=${snapshot.isColumns}`,
    `cells=${snapshot.cells.length}`,
    `placeholders=${placeholders}`,
    `strip=${strip}`,
    `single=${snapshot.singleMode.active}`,
    `singleVideo=${snapshot.singleMode.videoId ?? "-"}`,
    `divider0=${snapshot.dividers[0]?.positionPx ?? -1}`,
    `colRight=${snapshot.cells[0]?.box[2].toFixed(4) ?? "-"}`,
    `order=${snapshot.order.join("")}`,
  ].join(" ");
}

/** The cells' stable order and rectangles, for identity assertions. */
function cellsLine(): string {
  const snapshot = gridView();
  if (snapshot === null) return "no snapshot";
  return snapshot.cells
    .map(
      (cell) =>
        `${cell.slotKey}@${cell.rect.x},${cell.rect.y},${cell.rect.w},${cell.rect.h}`,
    )
    .join(" ");
}

function Controls() {
  return (
    <View class="flex-row flex-wrap items-center gap-1 border-b border-border bg-background p-2">
      <Button size="sm" variant="outline" testID="mode-rows" accessibilityLabel="Auto rows" onPress={() => gridActions.setGridMode("auto_rows")}>
        <Text>Rows</Text>
      </Button>
      <Button size="sm" variant="outline" testID="mode-cols" accessibilityLabel="Auto columns" onPress={() => gridActions.setGridMode("auto_cols")}>
        <Text>Columns</Text>
      </Button>
      <Button size="sm" variant="outline" testID="mode-fixed" accessibilityLabel="Fixed grid" onPress={() => gridActions.setGridMode("fixed")}>
        <Text>Fixed</Text>
      </Button>
      <Button size="sm" variant="outline" testID="mode-mosaic" accessibilityLabel="Mosaic fallback" onPress={() => gridActions.setGridMode("mosaic")}>
        <Text>Mosaic</Text>
      </Button>
      <Button size="sm" variant="outline" testID="size-up" accessibilityLabel="One more per line" onPress={() => gridActions.increaseGridSize()}>
        <Text>Size +</Text>
      </Button>
      <Button size="sm" variant="outline" testID="size-down" accessibilityLabel="One fewer per line" onPress={() => gridActions.decreaseGridSize()}>
        <Text>Size -</Text>
      </Button>
      <Button size="sm" variant="outline" testID="preallocate" accessibilityLabel="Show all cells" onPress={() => gridActions.togglePreallocate()}>
        <Text>Show all</Text>
      </Button>
      <Button size="sm" variant="outline" testID="fixed-2x2" accessibilityLabel="Two by two fixed grid" onPress={() => gridActions.setFixedRowsCols(2, 2)}>
        <Text>2×2</Text>
      </Button>
      <Button size="sm" variant="outline" testID="strip-swap" accessibilityLabel="Strip mode swap" onPress={() => gridActions.setStripMode("swap")}>
        <Text>Strip</Text>
      </Button>
      <Button size="sm" variant="outline" testID="strip-off" accessibilityLabel="Strip mode off" onPress={() => gridActions.setStripMode("off")}>
        <Text>No strip</Text>
      </Button>
      <Button size="sm" variant="outline" testID="single-first" accessibilityLabel="Single mode on the first video" onPress={() => gridActions.toggleSingleMode("a")}>
        <Text>Single</Text>
      </Button>
      <Button size="sm" variant="outline" testID="four" accessibilityLabel="Four videos" onPress={() => syncVideos(4)}>
        <Text>4</Text>
      </Button>
      <Button size="sm" variant="outline" testID="six" accessibilityLabel="Six videos" onPress={() => syncVideos(6)}>
        <Text>6</Text>
      </Button>
      <Button size="sm" variant="outline" testID="reset-weights" accessibilityLabel="Even lines" onPress={() => gridActions.resetWeights()}>
        <Text>Even</Text>
      </Button>
      <Button size="sm" variant="outline" testID="row-weights" accessibilityLabel="Rows one to three" onPress={() => applyGridAction({ type: "setRowWeights", weights: [1, 3] })}>
        <Text>Rows 1:3</Text>
      </Button>
      <Button size="sm" variant="outline" testID="merged" accessibilityLabel="Fixed grid with a merged cell" onPress={() => loadMerged()}>
        <Text>Merged</Text>
      </Button>
      <Button size="sm" variant="outline" testID="drop-insert" accessibilityLabel="Drops insert" onPress={() => gridActions.setDropAction("insert")}>
        <Text>Insert</Text>
      </Button>
      <Button size="sm" variant="outline" testID="drop-replace" accessibilityLabel="Drops replace" onPress={() => gridActions.setDropAction("replace")}>
        <Text>Replace</Text>
      </Button>
      <Button size="sm" variant="outline" testID="grid-theme" accessibilityLabel="Toggle color scheme" onPress={() => setColorScheme(dark() ? "light" : "dark")}>
        <Text>{dark() ? "Light" : "Dark"}</Text>
      </Button>
    </View>
  );
}

function GridTestApp() {
  return (
    <Window id="main">
      <View class="flex-1 bg-background">
        <Controls />
        <View class="p-2">
          <Text testID="grid-status" class="text-xs text-foreground">
            {statusLine()}
          </Text>
          <Text testID="grid-cells" class="text-xs text-muted-foreground">
            {cellsLine()}
          </Text>
          <Text testID="grid-state" class="text-xs text-muted-foreground">
            {`state:${gridStateJson()}`}
          </Text>
          <Text testID="grid-drag" class="text-xs text-muted-foreground">
            {`drag:${gridDragView().phase}:${gridDragView().hover?.slotKey ?? "-"}`}
          </Text>
        </View>
        <View class="flex-1 p-2">
          <GridSurface testID="grid-surface" />
        </View>
      </View>
    </Window>
  );
}

mount(GridTestApp);
