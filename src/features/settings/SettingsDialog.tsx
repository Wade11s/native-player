// The Settings dialog (P1.9, issue #15): the P1 settings surface, built from
// the app's `src/ui` controls.
//
// Shape and NSH rules:
//
// - **Controlled** `open` with `onOpenChange({ open })`: the app owns the
//   signal and sets it back, so Escape and a backdrop press close it and the
//   signal never disagrees with the dialog. No manual `.focus()` on mount (NSH
//   focuses the first control).
// - Every control has a **visible label** and the same string as its
//   `accessibilityLabel`, so a test (or a screen reader) names it once.
// - Handler payloads are destructured per NSH's TSX convention
//   (`({ checked })`, `({ value })`), never a positional argument.
// - Sliders and text write through `setSoon` (one write 300 ms later);
//   Switches and Selects write at once. Closing the dialog flushes whatever is
//   pending before it closes.
// - `scope: "playlist"` binds the playlist-scoped rows to the open document's
//   overrides and shows a **Reset** button beside every overridden value
//   (`is_overridden` / `reset_override` from the issue). The general
//   app-scoped section is not shown there: those settings are not stored in a
//   playlist.
//
// Since ADR 0032 the five section bodies live in `SettingsSectionFields`, one
// exported component that BOTH this dialog and the shell's Settings Hub render,
// so the GridPlayer-style hub reuses these rows instead of duplicating them.
// This dialog's own tree, labels, testIDs and behaviour are unchanged.
//
// All strings go through `nsh/i18n`'s `t` (the keys live in `locales/`).

import type { JSX } from "nsh";
import { Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";

import { Button, Dialog, Field, Select, Slider, Switch } from "../../ui";
import { languageOptions, unsavedChangesOptions } from "./i18n";
import type { SettingsController } from "./settingsController";

/** The playlist-scoped half of the dialog: the open document's overrides. */
export interface PlaylistScopedSettings {
  /** Whether the open document sets `key` itself. */
  isOverridden(key: string): boolean;
  /** The document's own value for `key`. */
  overrideValue(key: string): unknown;
  /** Record the document's own value. */
  setOverride(key: string, value: unknown): void;
  /** Drop the document's own value. */
  resetOverride(key: string): void;
}

export interface SettingsDialogProps {
  /** Open (controlled): the app owns it and keeps it in sync. */
  open: boolean;
  /** The dialog asked to open/close; the app sets its signal to it. */
  onOpenChange: (event: { open: boolean }) => void;
  /** The settings controller (the persisted store). */
  controller: SettingsController;
  /** `global` edits the store; `playlist` edits the open document. */
  scope?: "global" | "playlist";
  /** The open playlist, for the overridden-value markers and Reset. */
  playlist?: PlaylistScopedSettings | null;
  /** A stable id for tests. */
  testID?: string;
}

type SectionId = "general" | "playback" | "overlay" | "mouse" | "grid";

/** The open section (one dialog at a time; the shell mounts one). */
const activeSection = signal<SectionId>("general");

/** The section buttons, as `(id, label)` pairs. */
function sections(scope: "global" | "playlist"): { id: SectionId; title: string }[] {
  const all: { id: SectionId; title: string }[] = [
    { id: "general", title: t("settings.sectionGeneral") },
    { id: "playback", title: t("settings.sectionPlayback") },
    { id: "overlay", title: t("settings.sectionOverlay") },
    { id: "mouse", title: t("settings.sectionMouse") },
    { id: "grid", title: t("settings.sectionGrid") },
  ];

  return scope === "playlist" ? all.filter((section) => section.id !== "general") : all;
}

/** A value as a setting string (`""` for none). */
function asText(value: unknown): string {
  return typeof value === "string" ? value : "";
}

/** A value as a number (`fallback` otherwise). */
function asNumber(value: unknown, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value) ? value : fallback;
}

/** A value as a boolean. */
function asBool(value: unknown): boolean {
  return value === true;
}

/** A slider value as the row shows it (`1.5`, `70`, `200`). */
function formatValue(value: number): string {
  return Number.isInteger(value) ? String(value) : value.toFixed(1);
}

/** The one row card every settings row uses (issue #87's modern pass). */
const ROW_CARD_CLASS =
  "flex-row items-center justify-between gap-4 rounded-(--radius) border border-border bg-card px-4 py-3";

/** The same card when the control needs the full width (a slider, a field). */
const ROW_CARD_CLASS_STACKED =
  "gap-2 rounded-(--radius) border border-border bg-card px-4 py-3";

export interface SettingsSectionFieldsProps {
  /** The section whose rows to render. */
  section: SectionId;
  /** The settings controller (the persisted store). */
  controller: SettingsController;
  /** `global` edits the store; `playlist` edits the open document. */
  scope?: "global" | "playlist";
  /** The open playlist, for the overridden-value markers and Reset. */
  playlist?: PlaylistScopedSettings | null;
}

/**
 * One settings section's rows, shared by `SettingsDialog` and the shell's
 * Settings Hub (ADR 0032).
 *
 * The controller is read through `read(...)` **inside JSX bindings**, so a
 * change re-runs only the rows that read it. `props.section` is read inside the
 * JSX expression that picks the body, so a changed section re-renders exactly
 * that one binding.
 */
export function SettingsSectionFields(props: SettingsSectionFieldsProps) {
  // Never snapshot a prop in the body (NSH: components run once). Every reader
  // below asks `scopeOf()` inside the JSX binding that shows the answer, so a
  // changed `scope` prop re-renders exactly the rows that depend on it.
  const scopeOf = (): "global" | "playlist" => props.scope ?? "global";

  /** Read a setting: the playlist's own value in playlist scope, else the store's. */
  const read = (key: string): unknown => {
    if (scopeOf() === "playlist" && props.playlist?.isOverridden(key) === true) {
      return props.playlist.overrideValue(key);
    }
    return props.controller.value(key);
  };

  /** Write a discrete value (Switch, Select) at once. */
  const write = (key: string, value: unknown): void => {
    if (scopeOf() === "playlist") {
      props.playlist?.setOverride(key, value);
      return;
    }
    props.controller.set(key, value);
  };

  /** Write a rapid value (Slider, text) through the debounce. */
  const writeSoon = (key: string, value: unknown): void => {
    if (scopeOf() === "playlist") {
      props.playlist?.setOverride(key, value);
      return;
    }
    props.controller.setSoon(key, value);
  };

  /** Reset one row: the playlist's override, or the store's value. */
  const reset = (key: string): void => {
    if (scopeOf() === "playlist") {
      props.playlist?.resetOverride(key);
      return;
    }
    props.controller.resetKey(key);
  };

  /** One labelled row, with the playlist's override marker and Reset.
   *
   * Two layouts (issue #87's modern pass): `inline` puts the control on the
   * right of the label inside one card (switches, selects), `stacked` gives the
   * control the full card width under the label (sliders, a text field), so a
   * slider is long enough to aim at. */
  const row = (props2: {
    label: string;
    value?: string;
    settingKey: string;
    control: JSX.Element;
    stacked?: boolean;
  }): JSX.Element => {
    const isOverridden = () =>
      scopeOf() === "playlist" && props.playlist?.isOverridden(props2.settingKey) === true;

    const labelText = (): string =>
      props2.value === undefined ? props2.label : `${props2.label} — ${props2.value}`;

    const resetButton = () => (
      <Button
        size="sm"
        variant="ghost"
        accessibilityLabel={`${t("settings.reset")} ${props2.label}`}
        onPress={() => reset(props2.settingKey)}
      >
        <Text>{t("settings.reset")}</Text>
      </Button>
    );

    return (
      <If
        when={props2.stacked === true}
        else={
          <View class={ROW_CARD_CLASS}>
            <View class="min-w-0 flex-1 gap-0.5">
              <Text class="text-sm font-medium text-foreground">{labelText()}</Text>
              <If when={isOverridden()}>
                <Text class="text-xs text-muted-foreground">{t("settings.overridden")}</Text>
              </If>
            </View>
            <View class="flex-row items-center gap-2">
              <If when={isOverridden()}>{resetButton()}</If>
              {props2.control}
            </View>
          </View>
        }
      >
        <View class={ROW_CARD_CLASS_STACKED}>
          <View class="flex-row items-center justify-between gap-3">
            <Text class="text-sm font-medium text-foreground">{labelText()}</Text>
            <If when={isOverridden()}>{resetButton()}</If>
          </View>
          {props2.control}
          <If when={isOverridden()}>
            <Text class="text-xs text-muted-foreground">{t("settings.overridden")}</Text>
          </If>
        </View>
      </If>
    );
  };

  /** A switch row. */
  const toggle = (
    label: string,
    key: string,
    checked: boolean,
  ): JSX.Element =>
    row({
      label,
      settingKey: key,
      control: (
        <Switch
          checked={checked}
          accessibilityLabel={label}
          onChange={({ checked: next }) => write(key, next)}
        />
      ),
    });

  /**
   * A select row.
   *
   * Playlist scope stacks the row (issue #87 review L2): the standalone
   * `SettingsDialog` is only 384 pt wide and an overridden row also carries a
   * `Reset` button, so an inline 192 pt select would squeeze a long label to a
   * few characters. The Hub edits the global scope, where the inline card is
   * the modern shape and there is no `Reset` to share the row with.
   */
  const select = (
    label: string,
    key: string,
    value: string,
    items: { value: string; title: string }[],
    convert?: (value: string) => unknown,
  ): JSX.Element =>
    row({
      label,
      settingKey: key,
      stacked: scopeOf() === "playlist",
      control: (
        <View class={scopeOf() === "playlist" ? "w-full" : "w-48"}>
          <Select
            items={items}
            value={value}
            accessibilityLabel={label}
            onChange={({ value: next }) => {
              if (next !== null) write(key, convert === undefined ? next : convert(next));
            }}
          />
        </View>
      ),
    });

  /** A slider row whose setting is `value / scale` (a full-width card). */
  const slider = (options: {
    label: string;
    settingKey: string;
    value: number;
    min: number;
    max: number;
    step: number;
    scale?: number;
  }): JSX.Element =>
    row({
      label: options.label,
      value:
        options.scale === undefined
          ? formatValue(options.value)
          : (options.value / options.scale).toFixed(1),
      settingKey: options.settingKey,
      stacked: true,
      control: (
        <Slider
          value={options.value}
          min={options.min}
          max={options.max}
          step={options.step}
          accessibilityLabel={options.label}
          onChange={({ value }) => {
            const next = typeof value === "number" ? value : value[1];
            writeSoon(options.settingKey, options.scale === undefined ? next : next / options.scale);
          }}
        />
      ),
    });

  /** The general (app-scoped) section. */
  const generalSection = (): JSX.Element => {
    const language = asText(read("player/language"));
    const keymap = props.controller.keymapOverrides();

    return (
      <View class="gap-2.5">
        {select(
          t("settings.language"),
          "player/language",
          language === "" ? "system" : language,
          languageOptions(),
        )}
        {select(t("settings.appearance"), "player/color_scheme", asText(read("player/color_scheme")), [
          { value: "system", title: t("settings.appearanceSystem") },
          { value: "dark", title: t("settings.appearanceDark") },
          { value: "light", title: t("settings.appearanceLight") },
        ])}
        {toggle(
          t("settings.keepAwake"),
          "player/inhibit_screensaver",
          asBool(read("player/inhibit_screensaver")),
        )}
        {toggle(
          t("settings.pauseMinimized"),
          "playlist/pause_minimized",
          asBool(read("playlist/pause_minimized")),
        )}
        {toggle(t("settings.mouseHide"), "misc/mouse_hide", asBool(read("misc/mouse_hide")))}
        {slider({
          label: t("settings.mouseHideTimeout"),
          settingKey: "misc/mouse_hide_timeout",
          value: asNumber(read("misc/mouse_hide_timeout"), 5),
          min: 0,
          max: 60,
          step: 1,
        })}
        {select(t("settings.screenshotFormat"), "screenshots/format", asText(read("screenshots/format")), [
          { value: "png", title: "PNG" },
          { value: "jpg", title: "JPEG" },
        ])}
        <View class={ROW_CARD_CLASS_STACKED}>
          <Field
            label={t("settings.screenshotDir")}
            value={asText(read("screenshots/dir"))}
            onChange={({ value }) => writeSoon("screenshots/dir", value)}
          />
        </View>
        <View class={ROW_CARD_CLASS_STACKED}>
          <Text class="text-sm font-medium text-foreground">{t("settings.keymapTitle")}</Text>
          <Text class="text-xs text-muted-foreground">
            {`${Object.keys(keymap).length} · ${t("settings.keymapHelp")}`}
          </Text>
        </View>
      </View>
    );
  };

  /** The playback defaults section. */
  const playbackSection = (): JSX.Element => (
    <View class="gap-2.5">
      {slider({
        label: t("settings.rate"),
        settingKey: "video_defaults/rate",
        value: Math.round(asNumber(read("video_defaults/rate"), 1) * 100),
        min: 20,
        max: 1200,
        step: 5,
        scale: 100,
      })}
      {slider({
        label: t("settings.volume"),
        settingKey: "video_defaults/volume",
        value: Math.round(asNumber(read("video_defaults/volume"), 1) * 100),
        min: 0,
        max: 200,
        step: 5,
        scale: 100,
      })}
      {select(
        t("settings.volumeMax"),
        "video_defaults/volume_max",
        String(asNumber(read("video_defaults/volume_max"), 100)),
        [
          { value: "100", title: "100%" },
          { value: "150", title: "150%" },
          { value: "200", title: "200%" },
        ],
        (value) => Number(value),
      )}
      {select(t("settings.fit"), "video_defaults/cell_view_mode", asText(read("video_defaults/cell_view_mode")), [
        { value: "fill", title: t("settings.fitFill") },
        { value: "fit", title: t("settings.fitFit") },
        { value: "stretch", title: t("settings.fitStretch") },
      ])}
      {select(t("settings.endAction"), "video_defaults/end_action", asText(read("video_defaults/end_action")), [
        { value: "loop_file", title: t("settings.endActionLoopFile") },
        { value: "next_file", title: t("settings.endActionNextFile") },
        { value: "previous_file", title: t("settings.endActionPreviousFile") },
        { value: "shuffle_file", title: t("settings.endActionShuffleFile") },
        { value: "pause", title: t("settings.endActionPause") },
        { value: "stop", title: t("settings.endActionStop") },
        { value: "close", title: t("settings.endActionClose") },
      ])}
      {toggle(
        t("settings.initialMuted"),
        "video_defaults/muted",
        asBool(read("video_defaults/muted")),
      )}
    </View>
  );

  /** The overlay section. */
  const overlaySection = (): JSX.Element => (
    <View class="gap-2.5">
      {select(t("settings.overlayShow"), "playlist/overlay_show", asText(read("playlist/overlay_show")), [
        { value: "pointer", title: t("settings.overlayShowPointer") },
        { value: "always", title: t("settings.overlayShowAlways") },
        { value: "never", title: t("settings.overlayShowNever") },
      ])}
      {slider({
        label: t("settings.overlayDelay"),
        settingKey: "playlist/overlay_delay",
        value: Math.round(asNumber(read("playlist/overlay_delay"), 0.3) * 10),
        min: 0,
        max: 50,
        step: 1,
        scale: 10,
      })}
      {slider({
        label: t("settings.overlayTimeout"),
        settingKey: "playlist/overlay_timeout",
        value: asNumber(read("playlist/overlay_timeout"), 3),
        min: 0,
        max: 60,
        step: 1,
      })}
      {slider({
        label: t("settings.overlayOpacity"),
        settingKey: "playlist/overlay_opacity",
        value: asNumber(read("playlist/overlay_opacity"), 70),
        min: 10,
        max: 100,
        step: 5,
      })}
      {toggle(
        t("settings.overlayOnLoad"),
        "playlist/overlay_on_load",
        asBool(read("playlist/overlay_on_load")),
      )}
    </View>
  );

  /** The mouse and gestures section. */
  const mouseSection = (): JSX.Element => (
    <View class="gap-2.5">
      {toggle(
        t("settings.mouseClicks"),
        "playlist/disable_mouse_click_events",
        asBool(read("playlist/disable_mouse_click_events")),
      )}
      {select(t("settings.dropInternal"), "playlist/drop_action_internal", asText(read("playlist/drop_action_internal")), [
        { value: "insert", title: t("settings.dropInsert") },
        { value: "replace", title: t("settings.dropReplace") },
      ])}
      {select(t("settings.dropExternal"), "playlist/drop_action_external", asText(read("playlist/drop_action_external")), [
        { value: "insert", title: t("settings.dropInsert") },
        { value: "replace", title: t("settings.dropReplace") },
      ])}
      {toggle(
        t("settings.skipHidden"),
        "playlist/folder_skip_hidden",
        asBool(read("playlist/folder_skip_hidden")),
      )}
      {slider({
        label: t("settings.seekShort"),
        settingKey: "playlist/seek_step_short",
        value: asNumber(read("playlist/seek_step_short"), 5),
        min: 0,
        max: 120,
        step: 1,
      })}
      {slider({
        label: t("settings.seekMedium"),
        settingKey: "playlist/seek_step_medium",
        value: asNumber(read("playlist/seek_step_medium"), 15),
        min: 0,
        max: 300,
        step: 5,
      })}
      {slider({
        label: t("settings.seekLong"),
        settingKey: "playlist/seek_step_long",
        value: asNumber(read("playlist/seek_step_long"), 30),
        min: 0,
        max: 600,
        step: 10,
      })}
    </View>
  );

  /** The grid and playlist-saving section. */
  const gridSection = (): JSX.Element => (
    <View class="gap-2.5">
      {select(t("settings.gridMode"), "playlist/grid_mode", asText(read("playlist/grid_mode")), [
        { value: "auto_rows", title: t("settings.gridModeAutoRows") },
        { value: "auto_cols", title: t("settings.gridModeAutoCols") },
        { value: "auto_shapes", title: t("settings.gridModeAutoShapes") },
        { value: "fixed", title: t("settings.gridModeFixed") },
      ])}
      {toggle(t("settings.gridFit"), "playlist/grid_fit", asBool(read("playlist/grid_fit")))}
      {select(
        t("settings.singleModeStrip"),
        "playlist/single_mode_strip",
        asText(read("playlist/single_mode_strip")),
        [
          { value: "off", title: t("settings.stripOff") },
          { value: "swap", title: t("settings.stripSwap") },
          { value: "fixed", title: t("settings.stripFixed") },
        ],
      )}
      {toggle(
        t("settings.savePosition"),
        "playlist/save_position",
        asBool(read("playlist/save_position")),
      )}
      {toggle(t("settings.saveState"), "playlist/save_state", asBool(read("playlist/save_state")))}
      {toggle(
        t("settings.saveWindow"),
        "playlist/save_window",
        asBool(read("playlist/save_window")),
      )}
      {toggle(
        t("settings.savePathsRelative"),
        "playlist/save_paths_relative",
        asBool(read("playlist/save_paths_relative")),
      )}
      {toggle(
        t("settings.saveAllSettings"),
        "playlist/save_all_settings",
        asBool(read("playlist/save_all_settings")),
      )}
      {select(
        t("settings.unsavedChanges"),
        "playlist/unsaved_changes",
        asText(read("playlist/unsaved_changes")),
        unsavedChangesOptions(),
      )}
    </View>
  );

  /** The section's rows (read inside the JSX binding, never a body snapshot). */
  const sectionBody = (): JSX.Element => {
    switch (props.section) {
      case "playback":
        return playbackSection();
      case "overlay":
        return overlaySection();
      case "mouse":
        return mouseSection();
      case "grid":
        return gridSection();
      default:
        return scopeOf() === "playlist" ? playbackSection() : generalSection();
    }
  };

  // The `pr-2` gutter keeps a long label off the scroll indicator; it is the
  // same wrapper this dialog rendered before the extraction (ADR 0032).
  return <View class="gap-2.5 pr-2">{sectionBody()}</View>;
}

/**
 * The Settings dialog.
 *
 * The controller is read through `read(...)` **inside JSX bindings**, so a
 * change re-runs only the rows that read it.
 */
export function SettingsDialog(props: SettingsDialogProps) {
  // Never snapshot a prop in the body (NSH: components run once). Every reader
  // below asks `scopeOf()` inside the JSX binding that shows the answer, so a
  // changed `scope` prop re-renders exactly the rows that depend on it.
  const scopeOf = (): "global" | "playlist" => props.scope ?? "global";

  /** Close, flushing any pending write first. */
  const close = (): void => {
    if (scopeOf() === "global") props.controller.flush();
    props.onOpenChange({ open: false });
  };

  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => {
        if (!open) close();
        else props.onOpenChange({ open: true });
      }}
      title={t("settings.title")}
      description={t("settings.description")}
      testID={props.testID ?? "settings-dialog"}
      footer={
        <Button variant="primary" onPress={close}>
          <Text>{t("settings.done")}</Text>
        </Button>
      }
    >
      <View class="gap-3">
        <View class="flex-row flex-wrap gap-1">
          {sections(scopeOf()).map((section) => (
            <Button
              size="sm"
              variant={activeSection() === section.id ? "secondary" : "ghost"}
              onPress={() => activeSection.set(section.id)}
            >
              <Text>{section.title}</Text>
            </Button>
          ))}
        </View>
        <Scroll class="max-h-96">
          <SettingsSectionFields
            section={activeSection()}
            controller={props.controller}
            scope={scopeOf()}
            playlist={props.playlist ?? null}
          />
        </Scroll>
      </View>
    </Dialog>
  );
}

export type { SectionId };
