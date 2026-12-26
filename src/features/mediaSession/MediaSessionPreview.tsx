// The media session stage (P2.7, issue #22): the real toggle and the real
// controller, over the in-memory port.
//
// It is not part of the app's screens — the shell mounts the controller at app
// scope and puts the toggle in Settings — but it is the *real* component:
// `MediaSessionToggle` over a `MediaSessionController` whose port is a fake, so
// `MediaSessionToggle.test.tsx` can press the switch by label, read what the
// snapshot says and see the effect the session asked for, with no native
// module, no session, no media key and no Control Center.
//
// The diagnostic lines a test reads are `enabled=<bool>`, `elapsed=<seconds>`,
// `effect=<json>` and `notice=<text>`. Each reads its signal inside its own JSX
// expression, so only that binding re-runs — the reactivity rule this repo
// holds to.
//
// The two buttons simulate what the shell feeds the controller: `Advance` moves
// the fake position one second and pushes a refresh (the 1 Hz pump's work), and
// `Scrub` sends Control Center's scrubber command through the handle.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { Button } from "../../ui";

import { MediaSessionToggle } from "./MediaSessionToggle";
import { createMediaSessionController } from "./mediaSessionController";
import {
  activeSnapshot,
  createMemoryMediaSessionPort,
} from "./memoryMediaSessionPort";
import type { MediaSessionEffect } from "./types";

/** The fake session: one 60-second clip called `Stage Clip`, playing. */
const port = createMemoryMediaSessionPort(activeSnapshot("Stage Clip"));

/** Where the fake playhead is, in milliseconds. */
const positionMs = signal(1_000);

/** The last effect the session asked the shell to run. */
const effect = signal<string>("none");

/** The last command's handler status. */
const status = signal<string>("none");

/** The controller the stage runs. */
const controller = createMediaSessionController({
  port,
  config: { mediaKeysBackground: true },
  applyEffect: (applied: MediaSessionEffect) => {
    effect.set(JSON.stringify(applied));
  },
});

/** Why the last push did nothing, when one refused. */
function noticeLine(): string {
  return `notice=${controller.notice() ?? "none"}`;
}

/** The switch's value. */
function enabledLine(): string {
  return `enabled=${controller.isEnabled()}`;
}

/** The elapsed time the dictionary carries. */
function elapsedLine(): string {
  const nowPlaying = controller.snapshot()?.nowPlayingInfo;
  return `elapsed=${nowPlaying?.elapsedSeconds ?? "null"}`;
}

/** The effect queue's last entry. */
function effectLine(): string {
  return `effect=${effect()}`;
}

/** The last command's status. */
function statusLine(): string {
  return `status=${status()}`;
}

/** Move the fake playhead one second and push, as the 1 Hz pump does. */
function advance(): void {
  positionMs.set(positionMs() + 1_000);
  const elapsedSeconds = positionMs() / 1_000;
  const current = port.state;
  port.setSnapshot({
    ...current,
    nowPlayingInfo:
      current.nowPlayingInfo === null
        ? null
        : { ...current.nowPlayingInfo, elapsedSeconds },
  });
  controller.refresh();
}

/** Send Control Center's scrubber command to 12.345 s. */
function scrub(): void {
  port.nextEffects = [
    { kind: "seekAbsolute", cellId: "stage-cell", positionMs: 12_345 },
  ];
  const answered = controller.handleCommand("changePlaybackPositionCommand", 12.345);
  status.set(String(answered));
}

/** The stage: the real toggle over the real controller and a fake port. */
export function MediaSessionPreview() {
  return (
    <Window id="media-session-preview" title="Media session" defaultSize={{ width: 760, height: 520 }}>
      <View class="w-full flex-col gap-4 p-6">
        <Text class="text-lg font-semibold text-foreground">Now Playing and media keys</Text>

        <MediaSessionToggle
          enabled={controller.isEnabled()}
          onChange={({ checked }) => controller.setEnabled(checked)}
        />

        <View class="flex-row items-center gap-2">
          <Button testID="advance" onPress={advance}>
            Advance
          </Button>
          <Button testID="scrub" onPress={scrub}>
            Scrub
          </Button>
          <Button
            testID="poll"
            onPress={() => {
              port.nextStatuses = [0];
              controller.tick();
            }}
          >
            Poll
          </Button>
        </View>

        <Text class="text-xs text-muted-foreground">{enabledLine()}</Text>
        <Text class="text-xs text-muted-foreground">{elapsedLine()}</Text>
        <Text class="text-xs text-muted-foreground">{effectLine()}</Text>
        <Text class="text-xs text-muted-foreground">{statusLine()}</Text>
        <Text class="text-xs text-muted-foreground">{noticeLine()}</Text>
      </View>
    </Window>
  );
}

mount(MediaSessionPreview);
