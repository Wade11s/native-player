// The grid's editing bar (P3.2, issue #26): the size, the cells, and the
// grid's own look.
//
// Upstream does this from menus — the Fixed Grid menu for the size and the
// templates, Cell Size for a cell's step, Show All Cells and Edit Grid for the
// grid — and this bar is the same commands with the state they act on visible:
//
// - **the size**, with a row or a column more or fewer. A removal that would
//   close a video asks first (the controller asks; `Close 4 videos?`), which is
//   upstream's `_resize_fixed`; upstream's *menu item* is disabled in that case
//   instead, and `canRemoveRow` here answers that same enablement so a menu can
//   use it. ADR `0025` records both.
// - **the cell**, the active one: Merge Right, Merge Down, Split, and the six
//   steps. A merge is a span over the two cells (upstream has no separate merge
//   command), and the grid decides whether it fits; the buttons here are only
//   as enabled as that answer.
// - **the grid's look**: Show All Cells (`playlist/grid_preallocate`), Snap
//   Lines (`playlist/grid_line_snap`), Show grid lines on hover
//   (`playlist/show_grid_lines`), and the two cropping settings, with
//   upstream's own meaning: Fit Shapes' `Allow Cropping` percent
//   (`playlist/grid_crop`) and Mosaic's tile crop percent
//   (`playlist/tile_crop`, default 20).

import { signal, Text, View } from "nsh";

import { Button, Slider, Switch } from "../../ui";
import type { GridTemplatesController } from "./gridTemplateController";
import type { CellStep, GridStateView } from "./types";

/** The settings the bar toggles: what the shell persists. */
export interface GridLookSettings {
  /** `playlist/grid_preallocate`: Show All Cells. */
  preallocate: boolean;
  /** `playlist/grid_line_snap`: Snap Lines. */
  gridLineSnap: boolean;
  /** `playlist/show_grid_lines`: Show grid lines on hover. */
  showGridLines: boolean;
  /** `playlist/grid_crop`: Fit Shapes' Allow Cropping, in percent. */
  gridCrop: number;
  /** `playlist/tile_crop`: Mosaic's tile crop, in percent. */
  tileCrop: number;
}

export interface GridEditBarProps {
  /** The rules and the session. */
  controller: GridTemplatesController;
  /** What the grid is (`controller.view()`; passed so the bar re-renders from
   * a signal the caller owns). */
  view: GridStateView;
  /** The active cell's video, `null` when nothing is active. */
  activeId: string | null;
  /** The look settings, from the settings store. */
  look: GridLookSettings;
  /** One of the look settings changed (the shell saves it). */
  onLookChange: (change: Partial<GridLookSettings>) => void;
  /** The size dialog was asked for (`Choose Size…`). */
  onChooseSize?: () => void;
  /** A command finished: the shell re-reads the view (the controller keeps the
   * session; this is the window's cue to draw it again). */
  onChanged?: () => void;
  /** A stable id for tests. */
  testID?: string;
}

/** The six steps, as buttons: bigger/smaller and the four one-way ones. */
const STEP_BUTTONS: { step: CellStep; label: string }[] = [
  { step: "bigger", label: "Bigger" },
  { step: "smaller", label: "Smaller" },
  { step: "wider", label: "Wider" },
  { step: "narrower", label: "Narrower" },
  { step: "taller", label: "Taller" },
  { step: "shorter", label: "Shorter" },
];

/** The grid's editing bar. */
export function GridEditBar(props: GridEditBarProps) {
  const busy = signal(false);

  /** Run one controller command, then say what it did. */
  const run = (command: () => Promise<boolean>): void => {
    if (busy()) return;
    busy.set(true);
    void command().finally(() => {
      busy.set(false);
      props.onChanged?.();
    });
  };

  const rows = (): number => Math.max(1, props.view.rows);
  const cols = (): number => Math.max(1, props.view.cols);
  const steppable = (step: CellStep): boolean =>
    props.view.isGridCellSizable && props.controller.canStep(props.activeId, step);

  return (
    <View class="gap-3 rounded-(--radius) border border-border bg-popover p-3" testID={props.testID ?? "grid-edit-bar"}>
      <View class="flex-row items-center justify-between gap-2">
        <Text class="text-sm font-medium text-foreground">
          {`${rows()}×${cols()} grid`}
        </Text>
        <View class="flex-row items-center gap-1.5">
          <Button
            size="sm"
            testID="grid-remove-column"
            disabled={cols() <= 1 || busy()}
            onPress={() => run(() => props.controller.removeColumn())}
          >
            − Column
          </Button>
          <Button
            size="sm"
            testID="grid-add-column"
            disabled={busy()}
            onPress={() => run(() => props.controller.addColumn())}
          >
            + Column
          </Button>
          <Button
            size="sm"
            testID="grid-remove-row"
            disabled={rows() <= 1 || busy()}
            onPress={() => run(() => props.controller.removeRow())}
          >
            − Row
          </Button>
          <Button
            size="sm"
            testID="grid-add-row"
            disabled={busy()}
            onPress={() => run(() => props.controller.addRow())}
          >
            + Row
          </Button>
          <If when={props.onChooseSize}>
            <Button size="sm" testID="grid-choose-size" onPress={() => props.onChooseSize?.()}>
              Choose Size…
            </Button>
          </If>
        </View>
      </View>

      <View class="h-px w-full bg-border" />

      <Text class="text-sm font-medium text-foreground">Cell</Text>
      <View class="flex-row flex-wrap items-center gap-1.5">
        <Button
          size="sm"
          testID="grid-merge-right"
          disabled={props.activeId === null || !props.controller.canMerge(props.activeId, "right") || busy()}
          onPress={() => {
            const id = props.activeId;
            if (id !== null) run(() => props.controller.mergeWith(id, "right"));
          }}
        >
          Merge Right
        </Button>
        <Button
          size="sm"
          testID="grid-merge-down"
          disabled={props.activeId === null || !props.controller.canMerge(props.activeId, "down") || busy()}
          onPress={() => {
            const id = props.activeId;
            if (id !== null) run(() => props.controller.mergeWith(id, "down"));
          }}
        >
          Merge Down
        </Button>
        <Button
          size="sm"
          testID="grid-split-cell"
          disabled={props.activeId === null || !props.controller.canSplit(props.activeId) || busy()}
          onPress={() => {
            const id = props.activeId;
            if (id !== null) run(() => props.controller.splitCell(id));
          }}
        >
          Split
        </Button>
        <Button
          size="sm"
          testID="grid-reset-sizes"
          disabled={!props.view.isGridSized || busy()}
          onPress={() => run(() => props.controller.resetSizes())}
        >
          Reset Sizes
        </Button>
      </View>

      <View class="flex-row flex-wrap items-center gap-1.5">
        {STEP_BUTTONS.map((button) => (
          <Button
            size="sm"
            testID={`grid-step-${button.step}`}
            disabled={!steppable(button.step) || busy()}
            onPress={() => run(() => props.controller.stepCell(props.activeId, button.step))}
          >
            {button.label}
          </Button>
        ))}
      </View>

      <View class="h-px w-full bg-border" />

      <View class="gap-2">
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-sm text-foreground">Show All Cells</Text>
          <Switch
            checked={props.look.preallocate}
            testID="grid-show-all-cells"
            accessibilityLabel="Show all cells"
            onChange={({ checked }) => props.onLookChange({ preallocate: checked })}
          />
        </View>
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-sm text-foreground">Snap Lines</Text>
          <Switch
            checked={props.look.gridLineSnap}
            testID="grid-snap-lines"
            accessibilityLabel="Snap lines"
            onChange={({ checked }) => props.onLookChange({ gridLineSnap: checked })}
          />
        </View>
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-sm text-foreground">Show grid lines on hover</Text>
          <Switch
            checked={props.look.showGridLines}
            testID="grid-show-lines"
            accessibilityLabel="Show grid lines on hover"
            onChange={({ checked }) => props.onLookChange({ showGridLines: checked })}
          />
        </View>

        <View class="gap-1">
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-sm text-foreground">Allow Cropping</Text>
            <Text class="text-xs text-muted-foreground">{`${props.look.gridCrop}%`}</Text>
          </View>
          <Slider
            value={props.look.gridCrop}
            min={0}
            max={100}
            step={5}
            testID="grid-crop"
            accessibilityLabel="Allow cropping, percent"
            onChange={({ value }) => {
              const percent = Array.isArray(value) ? value[0] : value;
              props.onLookChange({ gridCrop: Math.min(100, Math.max(0, Math.round(percent))) });
            }}
          />
          <Text class="text-xs text-muted-foreground">
            Fit Shapes: how much of each video its tile may cut off, in percent.
          </Text>
        </View>

        <View class="gap-1">
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-sm text-foreground">Tile Crop</Text>
            <Text class="text-xs text-muted-foreground">{`${props.look.tileCrop}%`}</Text>
          </View>
          <Slider
            value={props.look.tileCrop}
            min={0}
            max={100}
            step={5}
            testID="grid-tile-crop"
            accessibilityLabel="Tile crop, percent"
            onChange={({ value }) => {
              const percent = Array.isArray(value) ? value[0] : value;
              props.onLookChange({ tileCrop: Math.min(100, Math.max(0, Math.round(percent))) });
            }}
          />
          <Text class="text-xs text-muted-foreground">
            Mosaic and Arrange Tiles: how much of each picture may be cut to fill the room, in
            percent.
          </Text>
        </View>
      </View>

      <If when={props.controller.notice() !== null}>
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-xs text-muted-foreground">{props.controller.notice() ?? ""}</Text>
          <Button size="sm" variant="ghost" testID="grid-notice-dismiss" onPress={() => props.controller.dismissNotice()}>
            Dismiss
          </Button>
        </View>
      </If>

      <If when={props.controller.error() !== null}>
        <Text class="text-xs text-destructive">{props.controller.error() ?? ""}</Text>
      </If>
    </View>
  );
}

/** The cropping settings' bounds, as the schema has them (`0..=100`). */
export function clampCrop(percent: number): number {
  if (!Number.isFinite(percent)) return 0;
  return Math.min(100, Math.max(0, Math.round(percent)));
}
