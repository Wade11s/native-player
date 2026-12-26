// The sync surfaces' headless test screen (P2.4, issue #19).
//
// It is not part of the app's screens — the grid's toolbar and the cell's
// overlay arrive with the shell — but it is the *real* dialog and the real
// controls over a real `SyncController` fed by the in-memory port. That is what
// lets `SyncOffsetDialog.test.tsx` open the dialog for a cell, type an offset,
// press every quick step, choose a seek mode and flip the switches without a
// video, a decoder, a sound or a native window.
//
// The diagnostic lines a test reads are `sync=<json state>`,
// `outcome=<json last outcome>`, `notice=<json refusal>` and `typed=<text>`.
// Each reads its signals in its own JSX expression, so it re-runs when that
// value changes (the repo's reactivity rule).

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";

import { createMemorySyncPort } from "./memorySyncPort";
import { createSyncController } from "./syncController";
import { SyncOffsetDialog } from "./SyncOffsetDialog";
import type { CellDescriptor } from "./types";

/** The fake port: two films, the second's 0:00 three seconds into the first. */
const port = createMemorySyncPort();

/** 50 fps, so one frame is exactly 20 ms (easy to read in a test). */
function film(cell: string, durationMs: number, positionMs: number, offsetMs: number): CellDescriptor {
  return {
    cell,
    sessionId: cell,
    durationMs,
    positionMs,
    isPaused: true,
    rate: 1,
    syncOffsetMs: offsetMs,
    isInitialized: true,
    isSeekable: true,
    isLive: false,
    isHidden: false,
    msPerFrame: 20,
    uri: `/videos/${cell}.mp4`,
  };
}

/** The simulated grid's controller. */
const controller = createSyncController({
  port,
  cells: [film("a", 60_000, 10_000, 0), film("b", 30_000, 7_000, -3_000)],
});
controller.attach();

/** Bumped by the stage's own buttons, so a diagnostic re-runs. */
const revision = signal(0);

function syncLine(): string {
  revision();
  return `sync=${JSON.stringify(controller.state())}`;
}

function outcomeLine(): string {
  revision();
  return `outcome=${JSON.stringify(controller.lastOutcome())}`;
}

function noticeLine(): string {
  revision();
  return `notice=${JSON.stringify(controller.notice())}`;
}

/** The stage: the dialog and the two cells' open buttons. */
export function SyncPreview() {
  return (
    <Window id="main" defaultSize={{ width: 760, height: 720 }}>
      <View class="flex-col gap-3 p-4">
        <Text class="text-sm text-foreground">Sync offset &amp; controls</Text>

        <View class="flex-row items-center gap-2">
          <Button
            size="sm"
            testID="open-a"
            onPress={() => {
              controller.openOffsetDialog("a");
              revision.set(revision() + 1);
            }}
          >
            <Text>Offset A</Text>
          </Button>
          <Button
            size="sm"
            testID="open-b"
            onPress={() => {
              controller.openOffsetDialog("b");
              revision.set(revision() + 1);
            }}
          >
            <Text>Offset B</Text>
          </Button>
          <Button
            size="sm"
            variant="outline"
            testID="line-up"
            onPress={() => {
              controller.lineUpHere();
              revision.set(revision() + 1);
            }}
          >
            <Text>Line up here</Text>
          </Button>
        </View>

        <SyncOffsetDialog controller={controller} />

        <Text class="text-xs text-muted-foreground" testID="sync-state">
          {syncLine()}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="sync-outcome">
          {outcomeLine()}
        </Text>
        <Text class="text-xs text-muted-foreground" testID="sync-notice">
          {noticeLine()}
        </Text>
      </View>
    </Window>
  );
}

mount(SyncPreview);
