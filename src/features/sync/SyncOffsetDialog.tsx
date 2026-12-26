// The Sync Offset dialog (P2.4, issue #19): upstream
// `dialogs/sync_offset.py`, plus the quick steps its actions menu offers and a
// frame comparison readout.
//
// What it does, and where each piece comes from:
//
// - the **offset readout** is the Rust bridge's `offsetText` (upstream
//   `offset_txt`: `+0:03`, `-0:00.100`), so the bar and the dialog cannot
//   disagree;
// - the **typed value** is whole milliseconds and is clamped by the coordinator
//   (`MAX_OFFSET_MS`); the sign says how much later the same moment is in this
//   file (upstream's hint: "+ = things happen later in this video");
// - the **quick steps** are upstream's Sync Offset actions, verbatim
//   (`params/actions.py:1492-1552`): ±1 frame, ±0.1 s, ±1 s, and Reset;
// - **Clear sync offsets** is upstream's `clear_offsets`, which takes them away
//   without moving any cell;
// - the **frame comparison** shows the shared moment and this cell's, so a user
//   can check alignment numerically while the source is paused: setting an
//   offset in timecode mode moves this cell to the same shared moment at once
//   (`set_offset`'s immediate `go_to`), and the readout shows the target the
//   adapter was given.
// - the **seek-sync selector and switches** are `SyncModeControls`, so the
//   whole sync setting set is reachable from one surface.
//
// It is a controlled `src/ui` `Dialog`: Escape and the backdrop close it,
// `open` follows the controller's `dialogCell`, and no `.focus()` is called on
// mount. Every control has a visible label, an `accessibilityLabel` and a
// `testID`; all styling is semantic tokens.

import type { JSX } from "nsh";
import { signal, Text, View } from "nsh";

import { Button, Dialog, Field } from "../../ui";

import { SYNC_DIALOG } from "./labels";
import { SyncModeControls } from "./SyncModeControls";
import type { SyncController } from "./syncController";
import { sharedTimeOf, timeTextPrecise, type SyncCellState } from "./types";

/** What the dialog needs. */
export interface SyncOffsetDialogProps {
  /** The grid's controller (it owns which cell is open). */
  controller: SyncController;
  /** A prefix for the dialog's ids (default `"sync-offset"`). */
  testID?: string;
}

/** What the last seek for a cell was, if the last action moved it. */
function lastSeekFor(controller: SyncController, cell: string): number | null {
  const outcome = controller.lastOutcome();
  if (outcome === null) return null;
  for (const command of outcome.commands) {
    if (command.kind === "seek" && command.cell === cell) return command.positionMs;
  }
  return null;
}

/**
 * The Sync Offset dialog.
 *
 * Mount it once in the grid; it renders nothing until a cell's dialog is opened
 * (`controller.openOffsetDialog(cell)`), and it owns only its typed input's
 * signal.
 */
export function SyncOffsetDialog(props: SyncOffsetDialogProps) {
  const id = props.testID ?? "sync-offset";
  const typed = signal("");
  const error = signal<string | null>(null);

  const openCell = (): SyncCellState | null => {
    const cell = props.controller.dialogCell();
    return cell === null ? null : props.controller.cell(cell);
  };
  const inputValue = () => typed();
  const close = () => {
    props.controller.closeOffsetDialog();
    typed.set("");
    error.set(null);
  };
  const apply = () => {
    const cell = openCell();
    if (cell === null) return;
    const raw = typed().trim() === "" ? String(cell.syncOffsetMs) : typed().trim();
    if (!/^[+-]?\d+$/.test(raw)) {
      error.set(SYNC_DIALOG.offsetInvalid);
      return;
    }
    error.set(null);
    props.controller.setOffset(cell.cell, Number(raw));
    typed.set("");
  };

  return (
    <Dialog
      open={props.controller.isDialogOpen()}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      title={SYNC_DIALOG.title}
      description={SYNC_DIALOG.description}
      testID={id}
      footer={
        <>
          <Button testID={`${id}-close`} onPress={close}>
            <Text>{SYNC_DIALOG.close}</Text>
          </Button>
          <Button variant="primary" testID={`${id}-apply`} onPress={apply}>
            <Text>Apply</Text>
          </Button>
        </>
      }
    >
      <If when={openCell() !== null}>
        <View class="flex-col gap-3">
          <View class="flex-row items-center justify-between">
            <Text class="text-sm text-muted-foreground">{openCell()?.cell ?? ""}</Text>
            <Text class="text-sm font-semibold text-foreground" testID={`${id}-value`}>
              {openCell()?.offsetTxt ?? ""}
            </Text>
          </View>

          <Field
            label={SYNC_DIALOG.offsetLabel}
            value={inputValue()}
            onChange={(event) => {
              typed.set(event.value);
              error.set(null);
            }}
            onSubmit={apply}
            error={error()}
            help={SYNC_DIALOG.offsetHelp}
            returnKeyType="done"
          />
          <Text class="text-xs text-muted-foreground" testID={`${id}-milliseconds`}>
            {`${openCell()?.syncOffsetMs ?? 0} ms`}
          </Text>

          <View class="flex-row flex-wrap gap-2">
            <Button
              size="sm"
              variant="outline"
              testID={`${id}-frame-back`}
              onPress={() => {
                const cell = openCell();
                if (cell !== null) props.controller.shiftOffsetFrames(cell.cell, -1);
              }}
            >
              <Text>{SYNC_DIALOG.frameBack}</Text>
            </Button>
            <Button
              size="sm"
              variant="outline"
              testID={`${id}-frame-forward`}
              onPress={() => {
                const cell = openCell();
                if (cell !== null) props.controller.shiftOffsetFrames(cell.cell, 1);
              }}
            >
              <Text>{SYNC_DIALOG.frameForward}</Text>
            </Button>
            {(
              [
                [SYNC_DIALOG.tenthBack, -100],
                [SYNC_DIALOG.tenthForward, 100],
                [SYNC_DIALOG.secondBack, -1000],
                [SYNC_DIALOG.secondForward, 1000],
              ] as [string, number][]
            ).map(([label, step]) => (
              <Button
                size="sm"
                variant="outline"
                testID={`${id}-step-${step}`}
                onPress={() => {
                  const cell = openCell();
                  if (cell !== null) props.controller.shiftOffset(cell.cell, step);
                }}
              >
                <Text>{label}</Text>
              </Button>
            ))}
            <Button
              size="sm"
              variant="outline"
              testID={`${id}-reset`}
              onPress={() => {
                const cell = openCell();
                if (cell !== null) props.controller.resetOffset(cell.cell);
              }}
            >
              <Text>{SYNC_DIALOG.resetThis}</Text>
            </Button>
            <Button
              size="sm"
              variant="outline"
              testID={`${id}-reset-all`}
              onPress={() => props.controller.resetAllOffsets()}
            >
              <Text>{SYNC_DIALOG.resetAll}</Text>
            </Button>
          </View>

          <View class="flex-col gap-1 rounded-(--radius) border border-border bg-muted p-2">
            <Text class="text-xs text-muted-foreground">
              {`${SYNC_DIALOG.sharedReadout}: ${timeTextPrecise(openCell() === null ? 0 : sharedTimeOf(openCell() as SyncCellState))}`}
            </Text>
            <Text class="text-xs text-foreground" testID={`${id}-comparison`}>
              {openCell() === null
                ? ""
                : `${SYNC_DIALOG.cellReadout}: ${timeTextPrecise(openCell()?.positionMs ?? 0)}`}
            </Text>
            <If when={lastSeekFor(props.controller, openCell()?.cell ?? "") !== null}>
              <Text class="text-xs text-muted-foreground" testID={`${id}-moved-to`}>
                {`Moved to ${timeTextPrecise(lastSeekFor(props.controller, openCell()?.cell ?? "") ?? 0)}`}
              </Text>
            </If>
          </View>

          <SyncModeControls controller={props.controller} testID={`${id}-modes`} />
        </View>
      </If>
    </Dialog>
  );
}
