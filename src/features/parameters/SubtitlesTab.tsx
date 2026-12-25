// The Parameters window's Subtitles tab (P2.2, issue #17).
//
// Presentation only. The style controls map to upstream's
// `models/subtitle_style.py` fields; the Rust side turns them into mpv's
// `sub-*` options with the scale/position formulas (`mpv_player/subtitles.py`),
// on both a current libmpv and the 0.37 option names. The layout line shows the
// computed `sub-pos` / `sub-margin-x` / `sub-scale` so the retina-consistency
// rule is visible without a video.

import { signal, Text, View, type Accessor } from "nsh";
import { Button, Field, Select, Slider, Switch } from "../../ui";
import { PARAMETERS_LABELS as L } from "./labels";
import {
  subtitleSelectValue,
  type ParametersController,
} from "./parametersController";
import type { AvSnapshot, ParametersCatalog, ParametersViewState, SubtitleStyle } from "./types";

/** The card heading. */
function Heading(props: { children: string }) {
  return (
    <Text role="header" class="text-sm font-semibold text-foreground">
      {props.children}
    </Text>
  );
}

/** One text field committed on submit (a colour or the font family).
 *
 * The draft is only what the user has typed: until they do, the field shows
 * the style's current value, so a preset or Reset Styles moves it. */
function StyleField(props: {
  controller: ParametersController;
  field: keyof SubtitleStyle;
  label: string;
  current: string;
  testID: string;
}) {
  const draft = signal<string | null>(null);
  const value = () => draft() ?? props.current;
  const commit = () => {
    props.controller.setStyleField(props.field, value());
    draft.set(null);
  };
  return (
    <View class="gap-1">
      <Field
        label={props.label}
        value={value()}
        onChange={({ value: typed }) => draft.set(typed)}
        onSubmit={commit}
        returnKeyType="done"
      />
      <View class="flex-row justify-end">
        <Button testID={props.testID} accessibilityLabel={`Apply ${props.label}`} onPress={commit}>
          <Text>Apply</Text>
        </Button>
      </View>
    </View>
  );
}

/** The Subtitles tab. */
export function SubtitlesTab(props: {
  controller: ParametersController;
  view: Accessor<ParametersViewState>;
}) {
  const primary = (): AvSnapshot | null => props.view().primary;
  const catalog = (): ParametersCatalog | null => props.view().catalog;
  const style = (): SubtitleStyle | null => primary()?.subtitleStyle ?? null;
  const external = (): string[] => primary()?.externalSubtitles ?? [];

  const trackItems = () => {
    const tracks = props.view().tracks.subtitles;
    return [
      { value: "off", title: L.subtitles.trackOff },
      { value: "default", title: L.subtitles.trackDefault },
      { value: "preferred", title: L.subtitles.trackPreferred },
      ...tracks.map((track) => ({ value: track.id, title: track.label })),
    ];
  };

  const encodingItems = () =>
    (catalog()?.encodings ?? []).map((choice) => ({
      value: choice.value,
      title: choice.label,
    }));

  const outlineItems = () =>
    (catalog()?.outlines ?? []).map((outline) => ({
      value: outline,
      title: outline.charAt(0).toUpperCase() + outline.slice(1),
    }));

  return (
    <View class="flex-1 gap-5 p-4">
      <View class="gap-2">
        <Heading>{L.subtitles.track}</Heading>
        <Text testID="subtitle-track-current" class="text-sm text-muted-foreground">
          {`${L.subtitles.track}: ${currentSubtitleLabel(props.view())}`}
        </Text>
        <View class="flex-row flex-wrap items-center gap-2">
          <Select
            items={trackItems()}
            value={primary() === null ? null : subtitleSelectValue(primary()!.subtitleSelection)}
            placeholder={L.subtitles.track}
            accessibilityLabel={L.subtitles.track}
            testID="subtitle-track-select"
            onChange={({ value }) => {
              if (value !== null) props.controller.chooseSubtitleTrack(value);
            }}
          />
          <Button
            testID="subtitle-track-off"
            accessibilityLabel={L.subtitles.trackOff}
            onPress={() => props.controller.chooseSubtitleTrack("off")}
          >
            <Text>{L.subtitles.trackOff}</Text>
          </Button>
          <Button
            testID="subtitle-track-cycle"
            accessibilityLabel={L.subtitles.cycle}
            onPress={() => props.controller.cycleSubtitles()}
          >
            <Text>{L.subtitles.cycle}</Text>
          </Button>
          <Button
            testID="subtitle-load-external"
            accessibilityLabel={L.subtitles.loadExternal}
            onPress={() => {
              void props.controller.addExternalSubtitle();
            }}
          >
            <Text>{L.subtitles.loadExternal}</Text>
          </Button>
        </View>
        <If when={external().length === 0}>
          <Text class="text-xs text-muted-foreground">{L.subtitles.noExternal}</Text>
        </If>
        <Each of={external()} key={(file) => file}>
          {(file) => (
            <View class="flex-row items-center justify-between gap-2">
              <Text class="text-xs text-muted-foreground">{file()}</Text>
              <Button
                testID="subtitle-remove-file"
                accessibilityLabel={`${L.subtitles.removeFile} ${file()}`}
                onPress={() => {
                  void props.controller.removeExternalSubtitle(file());
                }}
              >
                <Text>{L.subtitles.removeFile}</Text>
              </Button>
            </View>
          )}
        </Each>
        <View class="flex-row items-center gap-2">
          <Select
            items={encodingItems()}
            value={primary()?.subtitleEncoding ?? ""}
            accessibilityLabel={L.subtitles.encoding}
            testID="subtitle-encoding"
            onChange={({ value }) => {
              if (value !== null) props.controller.setEncoding(value);
            }}
          />
        </View>
      </View>

      <View class="gap-2">
        <Heading>{L.subtitles.delay}</Heading>
        <Text testID="subtitle-delay" class="text-sm text-foreground">
          {`${L.subtitles.delay}: ${formatDelay(primary()?.subtitleDelayMs ?? 0)}`}
        </Text>
        <View class="flex-row flex-wrap items-center gap-2">
          <Button testID="subtitle-delay-minus-500" accessibilityLabel="-500 ms" onPress={() => props.controller.stepSubtitleDelay(-500)}>
            <Text>-500 ms</Text>
          </Button>
          <Button testID="subtitle-delay-minus-50" accessibilityLabel="-50 ms" onPress={() => props.controller.stepSubtitleDelay(-50)}>
            <Text>-50 ms</Text>
          </Button>
          <Button testID="subtitle-delay-plus-50" accessibilityLabel="+50 ms" onPress={() => props.controller.stepSubtitleDelay(50)}>
            <Text>+50 ms</Text>
          </Button>
          <Button testID="subtitle-delay-plus-500" accessibilityLabel="+500 ms" onPress={() => props.controller.stepSubtitleDelay(500)}>
            <Text>+500 ms</Text>
          </Button>
          <Button testID="subtitle-delay-reset" accessibilityLabel="Reset subtitle delay" onPress={() => props.controller.resetSubtitleDelay()}>
            <Text>{L.subtitles.reset}</Text>
          </Button>
        </View>
      </View>

      <View class="gap-2">
        <Heading>{L.subtitles.style}</Heading>
        <Text testID="subtitle-style-summary" class="text-xs text-muted-foreground">
          {styleSummary(style())}
        </Text>
        <Text class="text-xs text-muted-foreground">
          {`${L.subtitles.size}: ${style()?.size ?? 100}%`}
        </Text>
        <Slider
          value={style()?.size ?? 100}
          min={catalog()?.sizeMin ?? 10}
          max={catalog()?.sizeMax ?? 500}
          step={5}
          accessibilityLabel={L.subtitles.size}
          testID="subtitle-size"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setStyleField("size", value);
          }}
        />
        <Text class="text-xs text-muted-foreground">
          {`${L.subtitles.raise}: ${style()?.margin ?? 0} px`}
        </Text>
        <Slider
          value={style()?.margin ?? 0}
          min={0}
          max={500}
          step={5}
          accessibilityLabel={L.subtitles.raise}
          testID="subtitle-margin"
          onChange={({ value }) => {
            if (typeof value === "number") props.controller.setStyleField("margin", value);
          }}
        />
        <StyleField
          controller={props.controller}
          field="color"
          label={L.subtitles.color}
          current={style()?.color ?? "#ffffff"}
          testID="subtitle-apply-color"
        />
        <StyleField
          controller={props.controller}
          field="font"
          label={L.subtitles.font}
          current={style()?.font ?? ""}
          testID="subtitle-apply-font"
        />
        <View class="flex-row items-center gap-3">
          <Switch
            checked={style()?.bold ?? false}
            accessibilityLabel={L.subtitles.bold}
            testID="subtitle-bold"
            onChange={({ checked }) => props.controller.setStyleField("bold", checked)}
          >
            <Text class="text-sm text-foreground">{L.subtitles.bold}</Text>
          </Switch>
          <Select
            items={outlineItems()}
            value={style()?.outline ?? null}
            accessibilityLabel={L.subtitles.outline}
            testID="subtitle-outline"
            onChange={({ value }) => {
              if (value !== null) props.controller.setStyleField("outline", value);
            }}
          />
        </View>
        <StyleField
          controller={props.controller}
          field="outline_color"
          label={L.subtitles.outlineColor}
          current={style()?.outline_color ?? "#000000"}
          testID="subtitle-apply-outline-color"
        />
        <View class="flex-row items-center gap-3">
          <Switch
            checked={style()?.shadow ?? true}
            accessibilityLabel={L.subtitles.shadow}
            testID="subtitle-shadow"
            onChange={({ checked }) => props.controller.setStyleField("shadow", checked)}
          >
            <Text class="text-sm text-foreground">{L.subtitles.shadow}</Text>
          </Switch>
          <Switch
            checked={style()?.background ?? false}
            accessibilityLabel={L.subtitles.background}
            testID="subtitle-background"
            onChange={({ checked }) => props.controller.setStyleField("background", checked)}
          >
            <Text class="text-sm text-foreground">{L.subtitles.background}</Text>
          </Switch>
        </View>
        <StyleField
          controller={props.controller}
          field="shadow_color"
          label={L.subtitles.shadowColor}
          current={style()?.shadow_color ?? "#000000"}
          testID="subtitle-apply-shadow-color"
        />
        <StyleField
          controller={props.controller}
          field="background_color"
          label={L.subtitles.backgroundColor}
          current={style()?.background_color ?? "#000000"}
          testID="subtitle-apply-background-color"
        />
        <Button
          testID="subtitle-reset-style"
          accessibilityLabel={L.subtitles.resetStyle}
          onPress={() => props.controller.resetStyle()}
        >
          <Text>{L.subtitles.resetStyle}</Text>
        </Button>
      </View>

      <View class="gap-1">
        <Heading>{L.subtitles.layout}</Heading>
        <Text testID="subtitle-layout" class="text-xs text-muted-foreground">
          {props.view().layout === null
            ? ""
            : `pos ${props.view().layout!.subPos} · margin ${props.view().layout!.subMarginX} · scale ${props.view().layout!.subScale}`}
        </Text>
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

function currentSubtitleLabel(view: ParametersViewState): string {
  const primary = view.primary;
  if (primary === null) return L.subtitles.trackOff;
  const value = subtitleSelectValue(primary.subtitleSelection);
  if (value === "off") return L.subtitles.trackOff;
  if (value === "default") return L.subtitles.trackDefault;
  if (value === "preferred") return L.subtitles.trackPreferred;
  return view.tracks.subtitles.find((track) => track.id === value)?.label ?? value;
}

function outlineLabel(outline: string): string {
  const label = (L.subtitles.outlines as Record<string, string | undefined>)[outline];
  return label ?? outline.charAt(0).toUpperCase() + outline.slice(1);
}

function styleSummary(style: SubtitleStyle | null): string {
  if (style === null) return "";
  return `size ${style.size} · raise ${style.margin} · ${style.color} · ${style.font || "default font"} · bold ${
    style.bold ? "on" : "off"
  } · outline ${style.outline} · shadow ${style.shadow ? "on" : "off"} · box ${
    style.background ? "on" : "off"
  }`;
}

function formatDelay(delayMs: number): string {
  if (delayMs === 0) return "0 ms";
  return `${delayMs > 0 ? "+" : ""}${delayMs} ms`;
}
