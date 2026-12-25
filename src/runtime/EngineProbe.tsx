// The engine store's probe page: the smallest UI that exercises
// `engineStore.ts` end to end.
//
// It is not part of the app's screens (the grid arrives with the geometry and
// overlay work); `Engine.test.tsx` opens it with `modules` stand-ins for the
// command functions and checks the arguments the store dispatches, plus that
// the two accessors were acquired once. Nothing here starts the pump: the pump
// task waits for the engine, which a headless run must not do.
import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../ui";
import { engineAccessors, engineCommands } from "./engineStore";

const accessorStable = signal(false);
const rosterCount = signal(-1);
const sessionId = signal<string | null>(null);
const lastCall = signal("idle");

// The store's contract: two calls share one accessor pair. Acquired here, at
// module scope, exactly as an app's store module would.
void (async () => {
  const first = engineAccessors();
  const second = engineAccessors();
  const accessors = await first;
  accessorStable.set(first === second);
  rosterCount.set(accessors.roster().sessions.length);
})();

function record(call: string): void {
  lastCall.set(call);
}

function requireId(): string {
  const id = sessionId();
  if (id === null) {
    lastCall.set("no session yet");
    // The probe's buttons are only pressed after one is added; a press before
    // that is a test bug, not a user path.
    throw new Error("the probe has no session yet");
  }
  return id;
}

function EngineProbe() {
  return (
    <View class="flex-1 items-center justify-center gap-4 bg-background p-6">
      <View class="w-96 max-w-full gap-3 rounded-(--radius) border border-border bg-card p-5">
        <Text role="header" class="text-base font-semibold text-foreground">
          engine probe
        </Text>
        <Text testID="probe-accessors" class="text-xs text-muted-foreground">
          {accessorStable() ? "accessor stable: true" : "accessor stable: false"}
        </Text>
        <Text testID="probe-roster" class="text-xs text-muted-foreground">
          {`sessions: ${rosterCount()}`}
        </Text>
        <Text testID="probe-last" class="text-xs text-foreground">
          {lastCall()}
        </Text>

        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            testID="add-session"
            variant="primary"
            // `await` is a no-op for the store's synchronous return and lets
            // the headless test's stand-in answer asynchronously.
            onPress={async () => {
              const id = await engineCommands.createSession(
                "/tmp/probe-a.mp4",
                '{"hwdec":"auto"}',
              );
              sessionId.set(id);
              record(`created ${id}`);
            }}
          >
            <Text>Add session</Text>
          </Button>
          <Button
            testID="add-paused"
            variant="secondary"
            onPress={async () => {
              const id = await engineCommands.createSessionPaused("/tmp/probe-b.mkv");
              sessionId.set(id);
              record(`created paused ${id}`);
            }}
          >
            <Text>Add paused</Text>
          </Button>
          <Button
            testID="play"
            variant="ghost"
            onPress={() => {
              engineCommands.play(requireId());
              record("play");
            }}
          >
            <Text>Play</Text>
          </Button>
          <Button
            testID="pause"
            variant="ghost"
            onPress={() => {
              engineCommands.pause(requireId());
              record("pause");
            }}
          >
            <Text>Pause</Text>
          </Button>
          <Button
            testID="seek-relative"
            variant="ghost"
            onPress={() => {
              engineCommands.seekRelative(requireId(), 5_000);
              record("seek +5s");
            }}
          >
            <Text>Seek +5s</Text>
          </Button>
          <Button
            testID="seek-absolute"
            variant="ghost"
            onPress={() => {
              engineCommands.seekAbsolute(requireId(), 1_500);
              record("seek 1.5s");
            }}
          >
            <Text>Seek 1.5s</Text>
          </Button>
          <Button
            testID="mute"
            variant="ghost"
            onPress={() => {
              engineCommands.setMuted(requireId(), true);
              record("mute");
            }}
          >
            <Text>Mute</Text>
          </Button>
          <Button
            testID="rate"
            variant="ghost"
            onPress={() => {
              engineCommands.setRate(requireId(), 1.5);
              record("rate 1.5");
            }}
          >
            <Text>Rate 1.5x</Text>
          </Button>
          <Button
            testID="end-action"
            variant="ghost"
            onPress={() => {
              engineCommands.setEndAction(requireId(), "pause");
              record("end action pause");
            }}
          >
            <Text>End: pause</Text>
          </Button>
          <Button
            testID="close-session"
            variant="destructive"
            onPress={() => {
              engineCommands.closeSession(requireId());
              record("closed");
            }}
          >
            <Text>Close</Text>
          </Button>
        </View>
      </View>
    </View>
  );
}

mount(() => (
  <Window id="probe">
    <EngineProbe />
  </Window>
));
