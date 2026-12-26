// The Parameters window's Playback tab (P2.3, issue #18).
//
// Presentation only: every control calls the View & Playback controller, which
// asks the Rust planner for the value and the typed calls. The speed, the
// transport, the end action and the loop go through `PlayerSession`'s own
// methods; the list and folder rules are `.gpls` state #9 and #16 read; the
// seek precision is a global setting the shell persists from `onSettings`.
// Mirrors upstream `dialogs/video_parameters_playback.py`'s cards — speed,
// loop, source — with `src/ui` controls and semantic theme tokens only.

import { signal, Text, View, type Accessor } from "nsh";
import { Button, Field, Select, Slider, Switch } from "../../ui";
import { PARAMETERS_LABELS as L } from "./labels";
import type {
  PlaybackWire,
  ViewPlaybackCatalog,
  ViewPlaybackSnapshot,
  ViewPlaybackViewState,
} from "./types";
import type { ViewPlaybackController } from "./viewPlaybackController";

/** The card heading. */
function Heading(props: { children: string }) {
  return (
    <Text role="header" class="text-sm font-semibold text-foreground">
      {props.children}
    </Text>
  );
}

/** The Playback tab. */
export function PlaybackTab(props: {
  controller: ViewPlaybackController;
  view: Accessor<ViewPlaybackViewState>;
}) {
  const snapshot = (): ViewPlaybackSnapshot | null => props.view().snapshot;
  const catalog = (): ViewPlaybackCatalog | null => props.view().catalog;
  const playback = (): PlaybackWire | null => snapshot()?.playback ?? null;

  const loopError = signal<string | null>(null);
  const loopStartDraft = signal("");
  const loopEndDraft = signal("");

  const optionsOf = (choices: { value: string; label: string }[] | undefined) =>
    (choices ?? []).map((choice) => ({ value: choice.value, title: choice.label }));

  const endActionDescription = (): string => {
    const value = playback()?.end_action ?? "";
    return END_ACTION_DESCRIPTIONS[value] ?? "";
  };

  const rateShown = (): string => {
    const rate = playback()?.rate ?? 1;
    const rounded = Math.round(rate * 100) / 100;
    return `${rounded}x`;
  };

  const commitLoop = (which: "start" | "end", text: string) => {
    const parsed = props.controller.parseTimeText(text);
    if (parsed === null) {
      loopError.set("A time, as 1:05 or 1:05.5");
      return;
    }
    loopError.set(null);
    props.controller.setLoopPoint(which, parsed);
  };

  return (
    <View class="flex-1 gap-5 p-4">
      <If when={!props.view().available}>
        <Text testID="playback-unavailable" class="text-sm text-muted-foreground">
          {L.viewPlaybackUnavailable}
        </Text>
      </If>

      <Text testID="playback-summary" class="text-sm text-foreground">
        {`${rateShown()} · ${playback()?.playback_state ?? "playing"} · ${playback()?.end_action ?? "loop_file"} · loop ${snapshot()?.is_loop_enabled === true ? "on" : "off"} · ${playback()?.folder_kinds ?? "same"} · list ${playback()?.list_end_action ?? "start_over"}/${playback()?.list_fail_action ?? "play_next"} · ${catalog()?.seek_precisions.find((choice) => choice.value === snapshot()?.settings.seek_precision)?.label ?? "Exact"}`}
      </Text>

      <View class="gap-2">
        <Heading>{L.playback.speed}</Heading>
        <Text testID="playback-rate" class="text-sm text-foreground">
          {`${L.playback.speed}: ${rateShown()}`}
        </Text>
        <Slider
          value={playback()?.rate ?? 1}
          min={catalog()?.constants.min_rate ?? 0.2}
          max={catalog()?.constants.max_rate ?? 12}
          step={0.05}
          accessibilityLabel={L.playback.speedSlider}
          testID="playback-rate-slider"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setRate(value);
          }}
        />
        <View class="flex-row flex-wrap items-center gap-1.5">
          <Each of={catalog()?.rate_presets ?? []} key={(rate) => String(rate)}>
            {(rate) => (
              <Button
                testID={`playback-rate-${rate()}`}
                accessibilityLabel={`Speed ${rate()}x`}
                size="sm"
                variant={(playback()?.rate ?? 1) === rate() ? "primary" : "outline"}
                onPress={() => props.controller.setRate(rate())}
              >
                <Text>{`${rate()}x`}</Text>
              </Button>
            )}
          </Each>
          <Button
            testID="playback-rate-reset"
            accessibilityLabel={L.playback.speedReset}
            onPress={() => props.controller.setRate(1)}
          >
            <Text>{L.playback.speedReset}</Text>
          </Button>
        </View>
      </View>

      <View class="gap-2">
        <Heading>{L.playback.start}</Heading>
        <View class="flex-row flex-wrap items-center gap-2">
          <Select
            items={optionsOf(catalog()?.initial_states)}
            value={playback()?.playback_state ?? null}
            accessibilityLabel={L.playback.start}
            testID="playback-state"
            onChange={({ value }) => {
              if (value !== null) props.controller.setPlaybackState(value);
            }}
          />
          <Select
            items={optionsOf(catalog()?.end_actions)}
            value={playback()?.end_action ?? null}
            accessibilityLabel={L.playback.endAction}
            testID="playback-end-action"
            onChange={({ value }) => {
              if (value !== null) props.controller.setEndAction(value);
            }}
          />
        </View>
        <Text testID="playback-end-action-description" class="text-xs text-muted-foreground">
          {endActionDescription()}
        </Text>
      </View>

      <View class="gap-2">
        <Heading>{L.playback.loop}</Heading>
        <Switch
          checked={snapshot()?.is_loop_enabled ?? false}
          accessibilityLabel={L.playback.loopEnabled}
          testID="playback-loop-enabled"
          onChange={({ checked }) => props.controller.setLoopEnabled(checked)}
        >
          <Text class="text-sm text-foreground">{L.playback.loopEnabled}</Text>
        </Switch>
        <Text class="text-xs text-muted-foreground">
          {`${L.playback.loopStart}: ${props.controller.loopLabel(playback()?.loop_start ?? null)}`}
        </Text>
        <View class="flex-row items-end gap-2">
          <View class="w-32">
            <Field
              label={`${L.playback.loopStart} (typed)`}
              value={loopStartDraft()}
              error={loopError()}
              onChange={({ value }) => loopStartDraft.set(value)}
              onSubmit={({ text }) => commitLoop("start", text)}
              returnKeyType="done"
            />
          </View>
          <View class="w-32">
            <Field
              label={`${L.playback.loopEnd} (typed)`}
              value={loopEndDraft()}
              error={loopError()}
              onChange={({ value }) => loopEndDraft.set(value)}
              onSubmit={({ text }) => commitLoop("end", text)}
              returnKeyType="done"
            />
          </View>
        </View>
        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            testID="playback-loop-start-now"
            accessibilityLabel={`${L.playback.loopStart}: ${L.playback.loopNow}`}
            onPress={() => props.controller.setLoopNow("start", props.controller.currentPosition())}
          >
            <Text>{`${L.playback.loopStart} ${L.playback.loopNow}`}</Text>
          </Button>
          <Button
            testID="playback-loop-end-now"
            accessibilityLabel={`${L.playback.loopEnd}: ${L.playback.loopNow}`}
            onPress={() => props.controller.setLoopNow("end", props.controller.currentPosition())}
          >
            <Text>{`${L.playback.loopEnd} ${L.playback.loopNow}`}</Text>
          </Button>
        </View>
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-xs text-muted-foreground">
            {`${L.playback.loopEnd}: ${props.controller.loopLabel(playback()?.loop_end ?? null)}`}
          </Text>
          <Button
            testID="playback-loop-clear"
            accessibilityLabel={L.playback.loopClear}
            onPress={() => props.controller.clearLoop()}
          >
            <Text>{L.playback.loopClear}</Text>
          </Button>
        </View>
        <Switch
          checked={playback()?.is_start_random ?? false}
          accessibilityLabel={L.playback.randomStart}
          testID="playback-random-start"
          onChange={({ checked }) => props.controller.setStartRandom(checked)}
        >
          <Text class="text-sm text-foreground">{L.playback.randomStart}</Text>
        </Switch>
      </View>

      <View class="gap-2">
        <Heading>{L.playback.source}</Heading>
        <Switch
          checked={playback()?.is_dir_recursive ?? false}
          accessibilityLabel={L.playback.recursive}
          testID="playback-recursive"
          onChange={({ checked }) => props.controller.setDirRecursive(checked)}
        >
          <Text class="text-sm text-foreground">{L.playback.recursive}</Text>
        </Switch>
        <View class="flex-row flex-wrap items-center gap-2">
          <Select
            items={(catalog()?.folder_kinds ?? []).map((kind) => ({
              value: kind.value,
              title: kind.label,
            }))}
            value={playback()?.folder_kinds ?? null}
            accessibilityLabel={L.playback.folderKinds}
            testID="playback-folder-kinds"
            onChange={({ value }) => {
              if (value !== null) props.controller.setFolderKinds(value);
            }}
          />
          <Select
            items={optionsOf(catalog()?.list_end_actions)}
            value={playback()?.list_end_action ?? null}
            accessibilityLabel={L.playback.listEnd}
            testID="playback-list-end"
            onChange={({ value }) => {
              if (value !== null) props.controller.setListEndAction(value);
            }}
          />
          <Select
            items={optionsOf(catalog()?.list_fail_actions)}
            value={playback()?.list_fail_action ?? null}
            accessibilityLabel={L.playback.listFail}
            testID="playback-list-fail"
            onChange={({ value }) => {
              if (value !== null) props.controller.setListFailAction(value);
            }}
          />
        </View>
        <Text class="text-xs text-muted-foreground">
          {`${L.playback.failWait}: ${playback()?.list_fail_wait_sec ?? 2}${L.playback.failWaitUnit}`}
        </Text>
        <Slider
          value={playback()?.list_fail_wait_sec ?? 2}
          min={0}
          max={catalog()?.constants.max_list_fail_wait_sec ?? 300}
          step={1}
          accessibilityLabel={L.playback.failWait}
          testID="playback-fail-wait"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setListFailWait(value);
          }}
        />
      </View>

      <View class="gap-2">
        <Heading>{L.playback.seekPrecision}</Heading>
        <Select
          items={optionsOf(catalog()?.seek_precisions)}
          value={snapshot()?.settings.seek_precision ?? null}
          accessibilityLabel={L.playback.seekPrecision}
          testID="playback-seek-precision"
          onChange={({ value }) => {
            if (value !== null) props.controller.setSeekPrecision(value);
          }}
        />
        <Text class="text-xs text-muted-foreground">{L.playback.seekPrecisionNote}</Text>
      </View>

      <View class="gap-1">
        <Text class="text-xs text-muted-foreground">
          {`${L.diagnostics.lastCommand}: ${
            props.view().lastCommands.length === 0
              ? "none"
              : props.view().lastCommands.join(" · ")
          }`}
        </Text>
        <If when={props.view().notice !== null}>
          <Text testID="playback-notice" class="text-xs text-muted-foreground">
            {props.view().notice ?? ""}
          </Text>
        </If>
        <If when={props.view().note !== null}>
          <Text testID="playback-note" class="text-xs text-muted-foreground">
            {props.view().note ?? ""}
          </Text>
        </If>
      </View>
    </View>
  );
}

/** The end actions' descriptions, as visible help (`When Finished`). */
const END_ACTION_DESCRIPTIONS: Record<string, string> = {
  loop_file: "Repeat this file from the beginning (or its loop start).",
  next_file: "Play the next file in the cell's folder or list.",
  previous_file: "Play the previous file in the folder or list.",
  shuffle_file: "Play a random file from the folder or list.",
  pause: "Hold the last frame, paused.",
  stop: "Stop the file; it stays loaded.",
  close: "Close the cell.",
};
