// The sync settings row (P2.4, issue #19): the seek-sync choice and the three
// switches, in one compact, testable block.
//
// Upstream's menu (`params/actions.py:2995-3045`) is the source of the set:
// Seek Sync (Disabled / By Percent / By Timecode), Sync Play / Pause, Sync
// Speed, Sync Zoom and Position. Every control is semantic (`src/ui`'s `Select`
// and `Switch`), has a visible label and an `accessibilityLabel`, and a stable
// `testID` the shell and the tests press by: nothing here reads a colour token
// outside the theme's semantic roles.
//
// The component reads the controller's signals inside its JSX, so a state
// change re-runs only the bindings that read it (the repo's reactivity rule).

import type { JSX } from "nsh";
import { Text, View } from "nsh";

import { Select, Switch, type SelectItem } from "../../ui";

import { SYNC_CONTROLS } from "./labels";
import type { SyncController } from "./syncController";
import type { SeekSyncModeName } from "./types";
import { SEEK_SYNC_MODES } from "./types";

/** What the row needs. */
export interface SyncModeControlsProps {
  /** The grid's controller. */
  controller: SyncController;
  /** A prefix for the row's ids (default `"sync-modes"`). */
  testID?: string;
  /** The caller's layout classes. */
  class?: string;
}

/** The mode labels, in upstream's declaration order. */
const MODE_TITLES: Record<SeekSyncModeName, string> = {
  disabled: SYNC_CONTROLS.modeDisabled,
  percent: SYNC_CONTROLS.modePercent,
  timecode: SYNC_CONTROLS.modeTimecode,
};

/** The three choices, as `nsh/base` items. */
const MODE_ITEMS: SelectItem[] = SEEK_SYNC_MODES.map((mode) => ({
  value: mode,
  title: MODE_TITLES[mode],
}));

/** Whether a wire value is one of the three modes. */
function asMode(value: string | null): SeekSyncModeName | null {
  return value !== null && (SEEK_SYNC_MODES as string[]).includes(value)
    ? (value as SeekSyncModeName)
    : null;
}

/**
 * The seek-sync selector and the three switches.
 *
 * Mount it in the playlist's Sync section (the dialog or the grid's toolbar);
 * it creates nothing and owns no state: the Rust coordinator is the writer.
 */
export function SyncModeControls(props: SyncModeControlsProps) {
  const id = props.testID ?? "sync-modes";
  const config = () => props.controller.state().config;

  return (
    <View class={`flex-col gap-3 ${props.class ?? ""}`} testID={id}>
      <View class="flex-row items-center justify-between gap-3">
        <Text class="text-sm font-medium text-foreground">{SYNC_CONTROLS.seekSyncLabel}</Text>
        <Select
          items={MODE_ITEMS}
          value={config().seekSyncMode}
          accessibilityLabel={SYNC_CONTROLS.seekSyncLabel}
          testID={`${id}-seek-mode`}
          onChange={(event) => {
            const mode = asMode(event.value);
            if (mode !== null) props.controller.setMode(mode);
          }}
        />
      </View>

      <Switch
        checked={config().pauseSync}
        accessibilityLabel={SYNC_CONTROLS.pauseSyncLabel}
        testID={`${id}-pause`}
        onChange={(event) => props.controller.setPauseSync(event.checked)}
      >
        <Text class="text-sm text-foreground">{SYNC_CONTROLS.pauseSyncLabel}</Text>
      </Switch>

      <Switch
        checked={config().rateSync}
        accessibilityLabel={SYNC_CONTROLS.rateSyncLabel}
        testID={`${id}-rate`}
        onChange={(event) => props.controller.setRateSync(event.checked)}
      >
        <Text class="text-sm text-foreground">{SYNC_CONTROLS.rateSyncLabel}</Text>
      </Switch>

      <Switch
        checked={config().viewSync}
        accessibilityLabel={SYNC_CONTROLS.viewSyncLabel}
        testID={`${id}-view`}
        onChange={(event) => props.controller.setViewSync(event.checked)}
      >
        <Text class="text-sm text-foreground">{SYNC_CONTROLS.viewSyncLabel}</Text>
      </Switch>

      <Text class="text-xs text-muted-foreground">{SYNC_CONTROLS.hint}</Text>
    </View>
  );
}
