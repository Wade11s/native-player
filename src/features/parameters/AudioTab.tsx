// The Parameters window's Audio tab (P2.2, issue #17).
//
// Presentation only: every control calls the controller, which asks the Rust
// planner for the commands and sends them through `PlayerSession`'s own typed
// methods and `set_av_property`/`run_av_command`. The tab mirrors upstream's
// `dialogs/video_parameters_audio.py` cards — track, file, delay, volume,
// effects — with the app's `src/ui` controls and semantic theme tokens only.

import { Text, View, type Accessor } from "nsh";
import { Button, Select, Slider, Switch } from "../../ui";
import { PARAMETERS_LABELS as L } from "./labels";
import {
  audioSelectValue,
  type ParametersController,
} from "./parametersController";
import type { AvSnapshot, ParametersCatalog, ParametersViewState } from "./types";

/** The card heading: every section of the tab starts with one. */
function Heading(props: { children: string }) {
  return (
    <Text role="header" class="text-sm font-semibold text-foreground">
      {props.children}
    </Text>
  );
}

/** The Audio tab. */
export function AudioTab(props: {
  controller: ParametersController;
  view: Accessor<ParametersViewState>;
}) {
  const primary = (): AvSnapshot | null => props.view().primary;
  const catalog = (): ParametersCatalog | null => props.view().catalog;
  const effects = () => primary()?.audioEffects ?? null;

  const trackItems = () => {
    const tracks = props.view().tracks.audio;
    return [
      { value: "default", title: L.audio.trackDefault },
      { value: "preferred", title: L.audio.trackPreferred },
      { value: "off", title: L.audio.trackOff },
      ...tracks.map((track) => ({ value: track.id, title: track.label })),
    ];
  };

  const presetItems = () =>
    (catalog()?.presetLabels ?? []).map(([value, title]) => ({ value, title }));

  const levellingItems = () =>
    (catalog()?.levelling ?? []).map((choice) => ({ value: choice.value, title: choice.label }));

  const channelItems = () => {
    const all = catalog()?.channelModes ?? [];
    return all.map((mode) => ({
      value: mode,
      title: channelLabel(mode),
    }));
  };

  /** The effects this libmpv lacks, by their `AudioEffects` field names: the
   * rows the tab greys out with a note (`unavailable_effects`,
   * `audio_effects.py:49-60`; the planner already omits their filters). */
  const unavailable = (): string[] => props.view().unavailable;
  const isUnavailable = (key: string): boolean => unavailable().includes(key);

  const external = (): string[] => primary()?.externalAudio ?? [];

  return (
    <View class="flex-1 gap-5 p-4">
      <View class="gap-2">
        <Heading>{L.audio.track}</Heading>
        <Text testID="audio-track-current" class="text-sm text-muted-foreground">
          {`${L.audio.track}: ${currentAudioLabel(props.view())}`}
        </Text>
        <View class="flex-row items-center gap-2">
          <Select
            items={trackItems()}
            value={primary() === null ? null : audioSelectValue(primary()!.audioSelection)}
            placeholder={L.audio.track}
            accessibilityLabel={L.audio.track}
            testID="audio-track-select"
            onChange={({ value }) => {
              if (value !== null) props.controller.chooseAudioTrack(value);
            }}
          />
          <Button
            testID="audio-track-off"
            accessibilityLabel={L.audio.trackOff}
            onPress={() => props.controller.chooseAudioTrack("off")}
          >
            <Text>{L.audio.trackOff}</Text>
          </Button>
          <Button
            testID="audio-track-cycle"
            accessibilityLabel={L.audio.cycle}
            onPress={() => props.controller.cycleAudio()}
          >
            <Text>{L.audio.cycle}</Text>
          </Button>
          <Button
            testID="audio-add-file"
            accessibilityLabel={L.audio.addFile}
            onPress={() => {
              void props.controller.addExternalAudio();
            }}
          >
            <Text>{L.audio.addFile}</Text>
          </Button>
        </View>
        <If when={external().length === 0}>
          <Text class="text-xs text-muted-foreground">{L.audio.noExternal}</Text>
        </If>
        <Each of={external()} key={(file) => file}>
          {(file) => (
            <View class="flex-row items-center justify-between gap-2">
              <Text class="text-xs text-muted-foreground">{file()}</Text>
              <Button
                testID="audio-remove-file"
                accessibilityLabel={`${L.audio.removeFile} ${file()}`}
                onPress={() => {
                  void props.controller.removeExternalAudio(file());
                }}
              >
                <Text>{L.audio.removeFile}</Text>
              </Button>
            </View>
          )}
        </Each>
      </View>

      <View class="gap-2">
        <Heading>{L.audio.delay}</Heading>
        <Text testID="audio-delay" class="text-sm text-foreground">
          {`${L.audio.delay}: ${formatDelay(primary()?.audioDelayMs ?? 0)}`}
        </Text>
        <View class="flex-row flex-wrap items-center gap-2">
          <Button testID="audio-delay-minus-500" accessibilityLabel="-500 ms" onPress={() => props.controller.stepAudioDelay(-500)}>
            <Text>-500 ms</Text>
          </Button>
          <Button testID="audio-delay-minus-50" accessibilityLabel="-50 ms" onPress={() => props.controller.stepAudioDelay(-50)}>
            <Text>-50 ms</Text>
          </Button>
          <Button testID="audio-delay-plus-50" accessibilityLabel="+50 ms" onPress={() => props.controller.stepAudioDelay(50)}>
            <Text>+50 ms</Text>
          </Button>
          <Button testID="audio-delay-plus-500" accessibilityLabel="+500 ms" onPress={() => props.controller.stepAudioDelay(500)}>
            <Text>+500 ms</Text>
          </Button>
          <Button testID="audio-delay-reset" accessibilityLabel="Reset audio delay" onPress={() => props.controller.resetAudioDelay()}>
            <Text>{L.audio.reset}</Text>
          </Button>
        </View>
      </View>

      <View class="gap-2">
        <Heading>{L.audio.volume}</Heading>
        <Text testID="audio-volume" class="text-sm text-foreground">
          {`${L.audio.volume}: ${Math.round((primary()?.volume ?? 1) * 100)}%`}
        </Text>
        <Slider
          value={Math.round((primary()?.volume ?? 1) * 100)}
          min={0}
          max={primary()?.volumeMax ?? 100}
          step={1}
          accessibilityLabel={L.audio.volume}
          testID="audio-volume-slider"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setVolume(value);
          }}
        />
        <View class="flex-row items-center gap-3">
          <Select
            items={[100, 150, 200].map((percent) => ({ value: String(percent), title: `${percent}%` }))}
            value={String(primary()?.volumeMax ?? 100)}
            accessibilityLabel={L.audio.volumeMax}
            testID="audio-volume-max"
            onChange={({ value }) => {
              if (value !== null) props.controller.setVolumeMax(Number(value));
            }}
          />
          <Switch
            checked={primary()?.isMuted ?? false}
            accessibilityLabel={L.audio.mute}
            testID="audio-mute"
            onChange={({ checked }) => props.controller.setMuted(checked)}
          >
            <Text class="text-sm text-foreground">{L.audio.mute}</Text>
          </Switch>
        </View>
      </View>

      <View class="gap-2">
        <Heading>{L.audio.effects}</Heading>
        <If when={isUnavailable("eq_preset")}>
          <Text testID="audio-unavailable-eq" class="text-xs text-muted-foreground">
            {`${L.audio.equalizer}: ${L.audio.unavailable}`}
          </Text>
        </If>
        <View class="flex-row items-center gap-2">
          <Select
            items={presetItems()}
            value={effects()?.eq_preset ?? null}
            accessibilityLabel={L.audio.equalizer}
            testID="audio-eq-preset"
            onChange={({ value }) => {
              if (value !== null) props.controller.setEqPreset(value);
            }}
          />
          <Button
            testID="audio-eq-off"
            accessibilityLabel={L.audio.equalizerOff}
            onPress={() => props.controller.setEqPreset("off")}
          >
            <Text>{L.audio.equalizerOff}</Text>
          </Button>
        </View>
        <Text testID="audio-preamp" class="text-xs text-muted-foreground">
          {`${L.audio.preamp}: ${(effects()?.eq_preamp ?? 0).toFixed(1)} dB`}
        </Text>
        <Slider
          value={effects()?.eq_preamp ?? 0}
          min={catalog()?.eqPreampMin ?? -20}
          max={catalog()?.eqPreampMax ?? 8}
          step={0.1}
          accessibilityLabel={L.audio.preamp}
          testID="audio-preamp-slider"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setPreamp(value, false);
          }}
          onChangeEnd={({ value }) => {
            if (typeof value === "number") props.controller.setPreamp(value, true);
          }}
        />
        <Each
          of={(catalog()?.bandLabels ?? []).map((label, index) => ({ label, index }))}
          key={(band) => String(band.index)}
        >
          {(band) => (
            <View class="gap-1">
              <Text class="text-xs text-muted-foreground">
                {`${L.audio.band} ${band().label}: ${(effects()?.eq_bands[band().index] ?? 0).toFixed(1)} dB`}
              </Text>
              <Slider
                value={effects()?.eq_bands[band().index] ?? 0}
                min={catalog()?.eqBandMin ?? -20}
                max={catalog()?.eqBandMax ?? 20}
                step={0.1}
                accessibilityLabel={`${L.audio.band} ${band().label}`}
                testID={`audio-band-${band().index}`}
                onChange={({ value }) => {
                  if (typeof value === "number") props.controller.setEqBand(band().index, value, false);
                }}
                onChangeEnd={({ value }) => {
                  if (typeof value === "number") props.controller.setEqBand(band().index, value, true);
                }}
              />
            </View>
          )}
        </Each>
        <If when={isUnavailable("levelling")}>
          <Text testID="audio-unavailable-levelling" class="text-xs text-muted-foreground">
            {`${L.audio.levelling}: ${L.audio.unavailable}`}
          </Text>
        </If>
        <View class="flex-row items-center gap-3">
          <Select
            items={levellingItems()}
            value={effects()?.levelling ?? null}
            accessibilityLabel={L.audio.levelling}
            testID="audio-levelling"
            onChange={({ value }) => {
              if (value !== null) props.controller.setLevelling(value);
            }}
          />
          <Switch
            checked={effects()?.is_night_mode ?? false}
            accessibilityLabel={L.audio.nightMode}
            testID="audio-night-mode"
            onChange={({ checked }) => props.controller.setNightMode(checked)}
          >
            <Text class="text-sm text-foreground">{L.audio.nightMode}</Text>
          </Switch>
        </View>
        <If when={isUnavailable("is_night_mode")}>
          <Text testID="audio-unavailable-night-mode" class="text-xs text-muted-foreground">
            {`${L.audio.nightMode}: ${L.audio.unavailable}`}
          </Text>
        </If>
        <View class="flex-row items-center gap-2">
          <Select
            items={channelItems()}
            value={primary()?.audioChannelMode ?? null}
            accessibilityLabel={L.audio.channelMode}
            testID="audio-channel-mode"
            onChange={({ value }) => {
              if (value !== null) props.controller.setAudioChannelMode(value);
            }}
          />
          <Button
            testID="audio-reset-effects"
            accessibilityLabel={L.audio.resetEffects}
            onPress={() => props.controller.resetEffects()}
          >
            <Text>{L.audio.resetEffects}</Text>
          </Button>
        </View>
        <If when={props.view().note !== null}>
          <Text testID="audio-degraded-note" class="text-xs text-muted-foreground">
            {props.view().note ?? ""}
          </Text>
        </If>
      </View>

      <View class="gap-1">
        <Text class="text-xs text-muted-foreground">
          {`${L.diagnostics.lastCommand}: ${
            props.view().lastCommands.length === 0
              ? "none"
              : props.view().lastCommands.join(" · ")
          }`}
        </Text>
      </View>
    </View>
  );
}

/** A channel mode as the menu shows it: VLC's name, never the raw value. */
function channelLabel(mode: string): string {
  const label = (L.audio.channelModes as Record<string, string | undefined>)[mode];
  return label ?? mode.charAt(0).toUpperCase() + mode.slice(1);
}

/** The track label the Select's value names, for the line above it. */
function currentAudioLabel(view: ParametersViewState): string {
  const primary = view.primary;
  if (primary === null) return L.audio.trackOff;
  const value = audioSelectValue(primary.audioSelection);
  if (value === "off") return L.audio.trackOff;
  if (value === "default") return L.audio.trackDefault;
  if (value === "preferred") return L.audio.trackPreferred;
  return view.tracks.audio.find((track) => track.id === value)?.label ?? value;
}

/** "+50 ms", "0 ms", "-1.25 s" as the delay reads (signed). */
function formatDelay(delayMs: number): string {
  if (delayMs === 0) return "0 ms";
  return `${delayMs > 0 ? "+" : ""}${delayMs} ms`;
}
