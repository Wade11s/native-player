// The Decoding settings section (P2.8, issue #23).
//
// Presentation only: the mode is the controller's, which persists it through
// `SettingsStore` and asks `player-core`'s `Decoding` for the decoder that mode
// means. Two controls, one status line:
//
// - **Decode Mode** (`Select`, the app's own control): `Auto` (hardware
//   VideoToolbox decoding with CPU copy-back for the software renderer, the
//   default) and `Software` (decode on the CPU).
// - **Reload All**: applies the mode to the cells already playing, preserving
//   each one's file, position, playing state, volume, rate, aspect and loop
//   (the planner is `player-core`'s; the caller passes the sessions).
//
// The decoder row shows what libmpv *reported* (`hwdec-current`), never what
// was asked for, and the notice beside it is the one non-blocking string for a
// request that could not be honored. There is no alert, no modal and no
// spinner: a reload's outcome is a line of text (DESIGN.md's status rule).
//
// Strings go through the optional `translate` prop (identity by default), so
// the i18n phase can wrap the section without editing it.

import { Text, View } from "nsh";
import { Button, Select } from "../../ui";
import type { DecodeController } from "./controller";
import {
  DECODE_MODES,
  DECODE_MODE_DESCRIPTIONS,
  DECODE_MODE_LABELS,
  type DecodeModeName,
} from "./types";

/** A translator: the panel's own strings, wrapped by the shell. */
export type DecodeTranslate = (text: string) => string;

/** The one status line under the button, from the controller's state. */
export function reloadStatusText(controller: DecodeController): string {
  const state = controller.state();
  switch (state.reloadState) {
    case "reloading":
      return state.summary === "" ? "Reloading every cell…" : state.summary;
    case "done":
    case "error":
      return state.summary;
    default:
      return "";
  }
}

/** The Reload All button: one press, no confirmation, no modal. */
export function ReloadAllButton(props: {
  controller: DecodeController;
  translate?: DecodeTranslate;
}) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  return (
    <Button
      testID="decode-reload-all"
      variant="outline"
      disabled={props.controller.state().reloadState === "reloading"}
      onPress={() => props.controller.reloadAll()}
    >
      {t("Reload All")}
    </Button>
  );
}

/** The Decoding section: the mode, its description, the live decoder and the
 * reload controls. */
export function DecodeSettingsSection(props: {
  controller: DecodeController;
  translate?: DecodeTranslate;
}) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  const state = () => props.controller.state();
  const items = () =>
    DECODE_MODES.map((mode) => ({ value: mode, title: t(DECODE_MODE_LABELS[mode]) }));

  const choose = (value: string | null): void => {
    if (value === "auto" || value === "software") {
      props.controller.setMode(value satisfies DecodeModeName);
    }
  };

  return (
    <View class="gap-3 p-4">
      <Text role="header" class="text-sm font-semibold text-foreground">
        {t("Decoding")}
      </Text>

      <View class="flex-row items-center gap-3">
        <Text class="w-28 text-sm text-foreground">{t("Decode Mode")}</Text>
        <Select
          testID="decode-mode"
          items={items()}
          value={state().mode}
          accessibilityLabel={t("Decode Mode")}
          onChange={({ value }) => choose(value)}
        />
      </View>

      <Text testID="decode-mode-description" class="text-xs text-muted-foreground">
        {t(DECODE_MODE_DESCRIPTIONS[state().mode])}
      </Text>

      <If when={state().decoder !== ""}>
        <Text testID="decode-decoder" class="text-xs text-foreground">
          {`${t("Decoder")}: ${state().decoder}`}
        </Text>
      </If>

      <If when={state().notice !== ""}>
        <Text testID="decode-notice" class="text-xs text-muted-foreground">
          {t(state().notice)}
        </Text>
      </If>

      <View class="flex-row items-center gap-3">
        <ReloadAllButton controller={props.controller} translate={props.translate} />
        <Text testID="decode-status" class="text-xs text-muted-foreground">
          {t(reloadStatusText(props.controller))}
        </Text>
      </View>

      <Text testID="decode-hardware" class="text-xs text-muted-foreground">
        {state().hardwareDecode ? t("Hardware decoding active") : t("Software decoding")}
      </Text>
    </View>
  );
}
