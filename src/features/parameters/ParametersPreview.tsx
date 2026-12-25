
// The Parameters panel's pure-headless test host (P2.2, issue #17).
//
// It mounts the real `ParametersPanelContent` inside the app's one root
// `Window`, over a real `ParametersController` and the real `player-core`
// `AudioSubParams` planner — only `execute` is wrapped, because a pure headless
// test has no libmpv session. A diagnostics line records every command with the
// session it went to, which is how the tests prove both the Rust plan and the
// scope routing without a player, a panel or a second window.
//
// Every slider is reachable and draggable here: the tests drag the volume, the
// preamp, an equalizer band, and the subtitle size/raise sliders with
// `app.drag` and read the value the drag landed on plus the command it sent.
// The probe buttons are for what a drag cannot express — an exact value, a
// clamp at a bound, a capability answer arriving late, or a `track-list` that
// mpv reports after an external file was added.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { Button } from "../../ui";
import { rustParametersBridge } from "./audioSubBridge";
import { ParametersPanelContent } from "./ParametersPanelContent";
import { createParametersController, defaultParams, describeCommand } from "./parametersController";
import type { AvCommand } from "./types";

/** A file's tracks as mpv lists them, with one external file of each kind. */
const TRACKS_JSON = JSON.stringify([
  { id: 1, type: "video", codec: "h264", default: true },
  { id: 2, type: "audio", lang: "eng", title: "Main", codec: "aac", channels: 2 },
  { id: 3, type: "audio", lang: "jpn", codec: "ac3", channels: 6 },
  { id: 7, type: "audio", external: true, "external-filename": "/tmp/parameters/Movie.en.ac3", codec: "ac3", channels: 2 },
  { id: 5, type: "sub", lang: "eng", codec: "subrip" },
  { id: 6, type: "sub", lang: "fre", codec: "ass" },
  { id: 9, type: "sub", external: true, "external-filename": "/tmp/parameters/Movie.en.srt", codec: "subrip" },
]);

/** The same file **before** a sidecar is added: mpv has not attached the file
 * yet, so nothing in this list carries its id (issue #17 review F1). */
const TRACKS_BEFORE_ADD = JSON.stringify([
  { id: 1, type: "video", codec: "h264", default: true },
  { id: 2, type: "audio", lang: "eng", title: "Main", codec: "aac", channels: 2 },
  { id: 3, type: "audio", lang: "jpn", codec: "ac3", channels: 6 },
  { id: 5, type: "sub", lang: "eng", codec: "subrip" },
  { id: 6, type: "sub", lang: "fre", codec: "ass" },
]);

/** Homebrew's libmpv: every effect filter, but no sofalizer. */
const CAPABILITIES_PRESENT = {
  dynaudnorm: true,
  acompressor: true,
  firequalizer: true,
  volume: true,
  sofalizer: false,
  room_file: null,
};

/** A libmpv with none of the optional filters: the rows the tab greys out. */
const CAPABILITIES_NONE = {
  dynaudnorm: false,
  acompressor: false,
  firequalizer: false,
  volume: false,
  sofalizer: false,
  room_file: null,
};

/** What the tests read back: every command, with its session. */
const recorded = signal("none");

const base = rustParametersBridge();
let log: string[] = [];
/** What the host's `trackList` answers for the cell's session, `null` until a
 * probe sets it (a pure headless run has no libmpv to ask). */
let harnessTracks: string | null = null;
/** A pointer's 5 ms cadence: a slider burst stays inside the planner's 33 ms
 * coalescing window, so only the release flush sends the last value. */
let pointerMs = 0;

const controller = createParametersController({
  bridge: {
    ...base,
    execute(sessionId: string, commands: AvCommand[]) {
      const lines = commands.map((command) => `${sessionId}: ${describeCommand(command)}`);
      log = [...log, ...lines];
      recorded.set(log.join(" | "));
      return { ok: true, executed: lines };
    },
    trackList(sessionId: string) {
      return sessionId === "s1" ? harnessTracks : null;
    },
  },
  targets: {
    primary: (cellId) => (cellId === null ? null : "s1"),
    open: () => ["s1", "s2"],
  },
  paramsForSession: () => defaultParams(),
  pickExternalAudio: () => "/tmp/parameters/Movie.en.ac3",
  pickExternalSubtitle: () => "/tmp/parameters/Movie.en.srt",
  now: () => (pointerMs += 5),
});

/** The view the whole app draws against: a 1080-high picture, mpv's 720
 * reference, and a current libmpv's outline options. */
const VIEW = { bottom: 1, height: 1, cut_off_each_side: 0, pixels_high: 1080 };
const LIMITS = { has_outline_options: true, has_border_style: true, largest_side_margin: null };

/** Give one session a capability answer, as the shell's filter probe does. */
function configureCaps(sessionId: string, capabilities: unknown): void {
  controller.configureSession(sessionId, {
    capabilities,
    trackChannels: 6,
    view: VIEW,
    limits: LIMITS,
  });
}

for (const sessionId of ["s1", "s2"]) {
  controller.setTracks(sessionId, base.parseTracks(TRACKS_JSON), TRACKS_JSON);
  configureCaps(sessionId, CAPABILITIES_PRESENT);
}

controller.openParameters("cell-a", "audio");

/** Probes for what a drag cannot express (an exact value, a clamp at a bound,
 * a capability answer arriving late, a `track-list` mpv reports after an add).
 * Every slider category is also dragged for real by the tests, so nothing here
 * stands in for a slider's own `onChange`/`onChangeEnd` wiring. */
function Probes() {
  return (
    <View class="flex-row flex-wrap items-center gap-1 border-t border-border p-2">
      <Text class="text-xs text-muted-foreground">Probes:</Text>
      <Button testID="probe-size" accessibilityLabel="Probe size 150" onPress={() => controller.setStyleField("size", 150)}>
        <Text>Size 150</Text>
      </Button>
      <Button testID="probe-raise" accessibilityLabel="Probe raise 100" onPress={() => controller.setStyleField("margin", 100)}>
        <Text>Raise 100</Text>
      </Button>
      <Button testID="probe-color" accessibilityLabel="Probe color" onPress={() => controller.setStyleField("color", "#00FF88")}>
        <Text>Color</Text>
      </Button>
      <Button testID="probe-font" accessibilityLabel="Probe font" onPress={() => controller.setStyleField("font", "JetBrains Mono")}>
        <Text>Font</Text>
      </Button>
      <Button testID="probe-preamp-clamp" accessibilityLabel="Probe preamp clamp" onPress={() => controller.setPreamp(-99)}>
        <Text>Preamp clamp</Text>
      </Button>
      <Button testID="probe-band" accessibilityLabel="Probe band" onPress={() => controller.setEqBand(4, 3)}>
        <Text>Band 4 = 3</Text>
      </Button>
      <Button testID="probe-volume" accessibilityLabel="Probe volume" onPress={() => controller.setVolume(120)}>
        <Text>Volume 120</Text>
      </Button>
      <Button testID="probe-outline" accessibilityLabel="Probe outline" onPress={() => controller.setStyleField("outline", "thick")}>
        <Text>Outline thick</Text>
      </Button>
      <Button testID="probe-encoding" accessibilityLabel="Probe encoding" onPress={() => controller.setEncoding("GB18030")}>
        <Text>Encoding GB18030</Text>
      </Button>
      <Button testID="probe-headphones" accessibilityLabel="Probe headphones" onPress={() => controller.setAudioChannelMode("headphones")}>
        <Text>Headphones</Text>
      </Button>
      <Button testID="probe-volume-max" accessibilityLabel="Probe volume max" onPress={() => controller.setVolumeMax(200)}>
        <Text>Max 200</Text>
      </Button>
      <Button testID="probe-audio-delay-min" accessibilityLabel="Probe audio delay clamp" onPress={() => controller.stepAudioDelay(-60_000)}>
        <Text>Delay -60000</Text>
      </Button>
      <Button testID="probe-subtitle-delay-max" accessibilityLabel="Probe subtitle delay clamp" onPress={() => controller.stepSubtitleDelay(300_000)}>
        <Text>Sub delay 300000</Text>
      </Button>
      <Button testID="probe-add-audio" accessibilityLabel="Probe add audio" onPress={() => void controller.addExternalAudio()}>
        <Text>Add audio</Text>
      </Button>
      <Button testID="probe-add-subtitle" accessibilityLabel="Probe add subtitle" onPress={() => void controller.addExternalSubtitle()}>
        <Text>Add subtitle</Text>
      </Button>
      <Button
        testID="probe-tracks-before-add"
        accessibilityLabel="Probe tracks before add"
        onPress={() => {
          harnessTracks = TRACKS_BEFORE_ADD;
          controller.setTracks("s1", base.parseTracks(TRACKS_BEFORE_ADD), TRACKS_BEFORE_ADD);
        }}
      >
        <Text>Tracks before add</Text>
      </Button>
      <Button
        testID="probe-refresh-tracks"
        accessibilityLabel="Probe refresh tracks"
        onPress={() => {
          harnessTracks = TRACKS_JSON;
          controller.refreshTracks("s1");
        }}
      >
        <Text>Refresh tracks</Text>
      </Button>
      <Button testID="probe-caps-missing" accessibilityLabel="Probe caps missing" onPress={() => configureCaps("s1", CAPABILITIES_NONE)}>
        <Text>Caps missing</Text>
      </Button>
      <Button testID="probe-caps-present" accessibilityLabel="Probe caps present" onPress={() => configureCaps("s1", CAPABILITIES_PRESENT)}>
        <Text>Caps present</Text>
      </Button>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <ParametersPanelContent controller={controller} />
      <Probes />
      <View class="gap-1 p-2">
        <Text testID="recorded" class="text-xs text-foreground">
          {`recorded: ${recorded()}`}
        </Text>
        <Text testID="scope-value" class="text-xs text-foreground">
          {`scope: ${controller.view().scope}`}
        </Text>
        <Text testID="cell-value" class="text-xs text-foreground">
          {`cell: ${controller.view().cellId ?? "none"}`}
        </Text>
      </View>
    </View>
  </Window>
));
