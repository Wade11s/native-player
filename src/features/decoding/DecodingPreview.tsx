// The Decoding section's pure-headless test host (P2.8, issue #23).
//
// It mounts the **real** `<DecodeSettingsSection>` over a controller that plans
// with the **real** `player-core` `Decoding` module (`createRustDecodingBridge`)
// and executes its plans against a simulated player (`MemorySessionDriver`) —
// only the player is a fake, exactly as `ParametersPreview` fakes the sessions
// and keeps the planner real. The settings store is in memory, so no test ever
// reads or writes the user's `settings.json`.
//
// The probes exist for what a press cannot express: mpv reporting a decoder
// after the fact (`hwdec-current`), a file that finished loading (the reload's
// second phase), and a translated copy of the section (to prove `translate` is
// applied live).
//
// The diagnostics lines record the settings writes, the simulated cells' own
// call logs and their state after a reload, which is how the tests prove the
// Reload All contract without a player, a window or libmpv.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { DecodeSettingsSection } from "./DecodeSettingsSection";
import { createRustDecodingBridge } from "./bridge";
import { createDecodeController } from "./controller";
import { MemoryDecodeSettings, MemorySessionDriver } from "./memoryPort";
import type { SessionSnapshotWire } from "./types";

/** Three cells in the three states Reload All must preserve. */
const CELLS: SessionSnapshotWire[] = [
  {
    id: "cell-1",
    position_ms: 12_345,
    duration_ms: 60_000,
    playback: "playing",
    volume_percent: 150,
    volume_max_percent: 200,
    muted: false,
    rate: 1.25,
    loop_start_ms: 1_000,
    loop_end_ms: 9_000,
    aspect_override: null,
  },
  {
    id: "cell-2",
    position_ms: 30_000,
    duration_ms: 60_000,
    playback: "paused",
    volume_percent: 100,
    volume_max_percent: 100,
    muted: true,
    rate: 1,
    loop_start_ms: null,
    loop_end_ms: null,
    aspect_override: null,
  },
  {
    id: "cell-3",
    position_ms: 50_000,
    duration_ms: 60_000,
    playback: "playing",
    volume_percent: 80,
    volume_max_percent: 100,
    muted: false,
    rate: 0.5,
    loop_start_ms: null,
    loop_end_ms: 30_000,
    aspect_override: "16:9",
  },
];

const settings = new MemoryDecodeSettings();
const sessions = new MemorySessionDriver(CELLS);
const controller = createDecodeController({
  // The real planner: a pure nshm, safe to call from a headless run.
  bridge: createRustDecodingBridge(),
  settings,
  sessions,
  extraRestore: [["sync-offset", "120"]],
});

const lastSettingsWrite = signal<string>("none");

/** Every settings write, in order. Reading the controller's state keeps this
 * line in step with a press (the store itself is a plain class: reading it
 * alone would leave the binding with nothing to re-run on). */
function settingsLog(): string {
  void controller.state();
  return settings.writes.join(" ");
}

/** The simulated cells, as JSON: their state after the last plan. */
function cellState(): string {
  void controller.state();
  return JSON.stringify(
    sessions.cells.map((cell) => ({
      id: cell.id,
      position_ms: cell.position_ms,
      playback: cell.playback,
      volume_percent: cell.volume_percent,
      volume_max_percent: cell.volume_max_percent,
      muted: cell.muted,
      rate: cell.rate,
      loop_start_ms: cell.loop_start_ms,
      loop_end_ms: cell.loop_end_ms,
      hwdec: cell.hwdec,
    })),
  );
}

/** Every step the cells were put through, joined for one assertion. */
function cellLog(): string {
  void controller.state();
  return sessions.cells.map((cell) => `${cell.id}: ${cell.log.join("|")}`).join(" ; ");
}

const translate = (text: string): string => `[fr] ${text}`;

mount(() => (
  <Window id="main">
    <View class="flex-1 gap-2 bg-background">
      <DecodeSettingsSection controller={controller} />
      <DecodeSettingsSection controller={controller} translate={translate} />

      <View class="flex-row gap-2">
        <Button
          testID="probe-decoder-copy"
          variant="ghost"
          size="sm"
          onPress={() => controller.reportDecoder("videotoolbox-copy")}
        >
          copy
        </Button>
        <Button
          testID="probe-decoder-software"
          variant="ghost"
          size="sm"
          onPress={() => controller.reportDecoder("no")}
        >
          software
        </Button>
        <Button
          testID="probe-decoder-ffv1"
          variant="ghost"
          size="sm"
          onPress={() => controller.reportDecoder("no")}
        >
          ffv1
        </Button>
        <Button
          testID="probe-finish-loading"
          variant="ghost"
          size="sm"
          onPress={() => sessions.finishLoading()}
        >
          finish loading
        </Button>
        <Button
          testID="probe-resume"
          variant="ghost"
          size="sm"
          onPress={() => controller.resumeReloads()}
        >
          resume
        </Button>
        <Button
          testID="probe-save-mode"
          variant="ghost"
          size="sm"
          onPress={() => {
            controller.setMode("software");
            lastSettingsWrite.set(settings.writes.at(-1) ?? "none");
          }}
        >
          save software
        </Button>
      </View>

      <View class="gap-1 p-2">
        <Text testID="settings-log" class="text-xs text-foreground">
          {`settings: ${settingsLog()}`}
        </Text>
        <Text testID="last-write" class="text-xs text-foreground">
          {`last write: ${lastSettingsWrite()}`}
        </Text>
        <Text testID="cell-state" class="text-xs text-foreground">
          {`cells: ${cellState()}`}
        </Text>
        <Text testID="cell-log" class="text-xs text-foreground">
          {`cell log: ${cellLog()}`}
        </Text>
        <Text testID="decode-state" class="text-xs text-foreground">
          {`state: ${JSON.stringify(controller.state())}`}
        </Text>
        <Text testID="hwdec-value" class="text-xs text-foreground">
          {`hwdec: ${controller.hwdec()}`}
        </Text>
        <Text testID="open-options" class="text-xs text-foreground">
          {`open options: ${controller.sessionOpenOptions("auto")} | ${controller.sessionOpenOptions("software")}`}
        </Text>
      </View>
    </View>
  </Window>
));
