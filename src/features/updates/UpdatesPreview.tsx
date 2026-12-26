// The update UI's pure-headless test host (P3.8, issue #32).
//
// It mounts the **real** `<UpdateCenter>` (settings section, banner, themed
// dialog) over a controller that decides with the **real** `player-core`
// `Updates` module (`createRustUpdateBridge`). Only the I/O is fake: the
// settings port is in memory (never the user's `settings.json`), the manifest
// fetcher answers controlled fixtures, the browser hand-off records URLs
// instead of opening one, the clock is fixed and the scheduler is manual.
//
// The probe buttons exist for what a press cannot express: choosing the next
// fetch's answer (newer/equal/older/error/timeout/a deferred race), firing the
// scheduled check deterministically, moving the clock a week, resolving the
// two race responses in reverse order, and disposing the controller.
//
// The diagnostics lines record the state, the fetch count, the settings
// writes, the opened URLs and the structured log events, so a test can prove
// the silent-failure and skip rules without a network, a browser or a window.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { createRustUpdateBridge } from "./bridge";
import { MemoryOpenUrlPort } from "./openUrlPort";
import { MemoryUpdateSettingsPort } from "./settingsPort";
import { createUpdateController, type UpdateScheduler } from "./updateController";
import { UpdateCenter } from "./UpdateCenter";
import { UPDATE_SETTINGS_DEFAULTS, type ManifestData, type UpdateEvent } from "./types";

type Scenario = "newer" | "equal" | "older" | "error" | "timeout" | "race";

function manifest(version: string, notes: string): ManifestData {
  const tag = `v${version}`;
  const sha = "a".repeat(64);
  return {
    version,
    tag,
    notes_url: `https://github.com/Wade11s/native-player/releases/tag/${tag}`,
    notes,
    macos_arm64: {
      url: `https://github.com/Wade11s/native-player/releases/download/${tag}/NativePlayer-${version}-arm64.dmg`,
      sha256: sha,
    },
  };
}

const NEWER = manifest("0.2.0", "## Added\n\n- Grid templates.\n- Bookmarks library.");
const EQUAL = manifest("0.1.0", "");
const OLDER = manifest("0.0.9", "");

const scenario = signal<Scenario>("newer");
// Bumped by the probes that change only fake/controller-owned data (a dispose
// changes no controller state), so a diagnostic binding still re-runs.
const revision = signal(0);
const bridge = createRustUpdateBridge();
const settings = new MemoryUpdateSettingsPort();
const open = new MemoryOpenUrlPort();
const events: UpdateEvent[] = [];

let fetches = 0;
let clock = 1_700_000_000;
const race: { resolve: (value: unknown) => void; reject: (error: unknown) => void }[] = [];

const fetcher = {
  fetchManifest(): Promise<unknown> {
    fetches += 1;
    switch (scenario()) {
      case "equal":
        return Promise.resolve(EQUAL);
      case "older":
        return Promise.resolve(OLDER);
      case "error":
        return Promise.reject(new Error("the update server answered HTTP 500"));
      case "timeout":
        return Promise.reject(new Error("the update check timed out after 15s"));
      case "race":
        return new Promise<unknown>((resolve, reject) => {
          race.push({ resolve, reject });
        });
      default:
        return Promise.resolve(NEWER);
    }
  },
};

/** A scheduler a test drives: `runAll()` fires whatever is due. */
class ManualScheduler implements UpdateScheduler {
  readonly pending = new Map<number, () => void>();
  readonly delays: number[] = [];
  private nextId = 1;

  setTimeout(handler: () => void, timeoutMs: number): number {
    const id = this.nextId++;
    this.pending.set(id, handler);
    this.delays.push(timeoutMs);
    return id;
  }

  clearTimeout(id: number): void {
    this.pending.delete(id);
  }

  runAll(): void {
    const handlers = [...this.pending.values()];
    this.pending.clear();
    for (const handler of handlers) {
      handler();
    }
  }
}

const scheduler = new ManualScheduler();
const controller = createUpdateController({
  bridge,
  settings,
  fetcher,
  openUrl: open,
  currentVersion: "0.1.0",
  appName: "NativePlayer",
  brandName: "NativePlayer",
  now: () => clock,
  logger: (event) => events.push(event),
});
controller.startAutoChecks(scheduler);

/** Read the controller's state so a diagnostic binding re-runs on a press. */
function stateLine(): string {
  return JSON.stringify(controller.state());
}

function writesLine(): string {
  void controller.state();
  return settings.writes.join(" ");
}

function eventsLine(): string {
  void controller.state();
  return events
    .map((event) => {
      if (event.kind === "log_failure") {
        return `${event.kind}:${event.label}:${event.error}`;
      }
      return `${event.kind}:${event.message}`;
    })
    .join(" | ");
}

function openedLine(): string {
  void controller.state();
  return open.opened.join(" | ");
}

function fetchesLine(): string {
  // Read the state and the revision so the binding re-runs after a press; the
  // counter itself is a plain number (it belongs to the fake fetcher).
  void controller.state();
  void revision();
  return `fetches: ${fetches}`;
}

function schedulerText(): string {
  void controller.state();
  void revision();
  return `scheduler: pending=${scheduler.pending.size} delays=${scheduler.delays.join(",")}`;
}

function resolveRace(index: number, version: string): void {
  const pending = race[index];
  if (pending === undefined) {
    return;
  }
  pending.resolve(manifest(version, "## Added\n\n- Race.\n"));
}

mount(() => (
  <Window id="main">
    <View class="flex-1 gap-2 bg-background">
      <UpdateCenter controller={controller} currentVersion="0.1.0" appName="NativePlayer" />

      <View class="flex-row flex-wrap gap-2 p-2">
        <Button testID="probe-newer" variant="ghost" size="sm" onPress={() => scenario.set("newer")}>
          newer
        </Button>
        <Button testID="probe-equal" variant="ghost" size="sm" onPress={() => scenario.set("equal")}>
          equal
        </Button>
        <Button testID="probe-older" variant="ghost" size="sm" onPress={() => scenario.set("older")}>
          older
        </Button>
        <Button testID="probe-error" variant="ghost" size="sm" onPress={() => scenario.set("error")}>
          error
        </Button>
        <Button testID="probe-timeout" variant="ghost" size="sm" onPress={() => scenario.set("timeout")}>
          timeout
        </Button>
        <Button testID="probe-race" variant="ghost" size="sm" onPress={() => scenario.set("race")}>
          race
        </Button>
        <Button
          testID="probe-auto-on"
          variant="ghost"
          size="sm"
          onPress={() => controller.setAutoCheck(true)}
        >
          auto on
        </Button>
        <Button
          testID="probe-tick"
          variant="ghost"
          size="sm"
          onPress={() => scheduler.runAll()}
        >
          tick
        </Button>
        <Button
          testID="probe-run-auto"
          variant="ghost"
          size="sm"
          onPress={() => {
            void controller.autoCheckIfDue();
          }}
        >
          run auto
        </Button>
        <Button
          testID="probe-advance-week"
          variant="ghost"
          size="sm"
          onPress={() => {
            clock += 604_800;
          }}
        >
          +1 week
        </Button>
        <Button
          testID="probe-clock-back"
          variant="ghost"
          size="sm"
          onPress={() => {
            clock -= 100_000;
          }}
        >
          clock back
        </Button>
        <Button
          testID="probe-resolve-b"
          variant="ghost"
          size="sm"
          onPress={() => resolveRace(1, "0.2.0")}
        >
          resolve B
        </Button>
        <Button
          testID="probe-resolve-a"
          variant="ghost"
          size="sm"
          onPress={() => resolveRace(0, "0.3.0")}
        >
          resolve A
        </Button>
        <Button
          testID="probe-check-now"
          variant="ghost"
          size="sm"
          onPress={() => {
            void controller.checkNowManual();
          }}
        >
          check now
        </Button>
        <Button
          testID="probe-check-twice"
          variant="ghost"
          size="sm"
          onPress={() => {
            void controller.checkNowManual();
            void controller.checkNowManual();
          }}
        >
          check twice
        </Button>
        <Button
          testID="probe-dispose"
          variant="ghost"
          size="sm"
          onPress={() => {
            controller.dispose();
            revision.set(revision() + 1);
          }}
        >
          dispose
        </Button>
        <Button
          testID="probe-reset-settings"
          variant="ghost"
          size="sm"
          onPress={() => {
            settings.stored.clear();
            settings.writes.length = 0;
            controller.setInterval(UPDATE_SETTINGS_DEFAULTS.interval);
          }}
        >
          reset settings
        </Button>
      </View>

      <View class="gap-1 p-2">
        <Text testID="update-state" class="text-xs text-foreground">
          {`state: ${stateLine()}`}
        </Text>
        <Text testID="update-fetches" class="text-xs text-foreground">
          {fetchesLine()}
        </Text>
        <Text testID="update-writes" class="text-xs text-foreground">
          {`writes: ${writesLine()}`}
        </Text>
        <Text testID="update-opened" class="text-xs text-foreground">
          {`opened: ${openedLine()}`}
        </Text>
        <Text testID="update-events" class="text-xs text-foreground">
          {`events: ${eventsLine()}`}
        </Text>
        <Text testID="update-scheduler" class="text-xs text-foreground">
          {schedulerText()}
        </Text>
      </View>
    </View>
  </Window>
));
