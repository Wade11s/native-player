// The Grid Mode selector (P3.1, issue #25): all six modes, in upstream's
// order and with upstream's labels, over the app's own `Select`.
//
// The same six items the Grid Mode menu carries (`buildGridModeMenuItems`), so
// the two can never disagree about what the modes are called. Choosing one
// calls `onSelect`; the app owns the value and passes it back.

import { Text, View } from "nsh";

import { Select } from "../../ui/Select";
import { gridModeItems, isGridMode, type GridMode } from "./gridModes";

/** What `GridModeSelect` takes. */
export interface GridModeSelectProps {
  /** The mode the grid is in. */
  value: GridMode;
  /** The user chose another mode. */
  onSelect: (mode: GridMode) => void;
  /** No presses. */
  disabled?: boolean;
  /** A stable id for tests (default `grid-mode-select`). */
  testID?: string;
  /** The caller's layout classes. */
  class?: string;
}

/** The six grid modes, as a labelled select. */
export function GridModeSelect(props: GridModeSelectProps) {
  return (
    <View class={`flex-row items-center gap-2 ${props.class ?? ""}`}>
      <Text class="text-xs text-muted-foreground">Grid Mode</Text>
      <Select
        testID={props.testID ?? "grid-mode-select"}
        accessibilityLabel="Grid Mode"
        items={gridModeItems()}
        value={props.value}
        disabled={props.disabled}
        onChange={(event) => {
          // A guard, not a cast: an unknown value leaves the mode as it is.
          if (!isGridMode(event.value)) return;
          props.onSelect(event.value);
        }}
      />
    </View>
  );
}
