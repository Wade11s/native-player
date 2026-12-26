// The Updates settings section (P3.8, issue #32).
//
// Presentation only: the controller owns the settings, the check state and the
// offer. Three controls and two lines:
//
// - **Check for updates automatically** (`Switch`): off by default (upstream's
//   default is `False`), persisted as `player/update_check`. Turning it off
//   stops the scheduled check.
// - **Check interval** (`Select`): `Daily` / `Weekly` / `Monthly`, the
//   upstream interval values (there is no "never" value: the switch is that
//   setting).
// - **Check for Updates…** (`Button`): the manual check, disabled while one is
//   running ("Checking...").
//
// Strings go through the optional `translate` prop (identity by default), so
// the i18n phase can wrap the section without editing it.

import { Text, View } from "nsh";
import { Button, Select, Switch } from "../../ui";
import type { UpdateController } from "./updateController";
import {
  UPDATE_INTERVALS,
  UPDATE_INTERVAL_LABELS,
  type UpdateInterval,
} from "./types";

/** A translator: the section's own strings, wrapped by the shell. */
export type UpdateTranslate = (text: string) => string;

/** The section's props. */
export interface UpdateSettingsSectionProps {
  controller: UpdateController;
  /** The running app's version, shown as "Current version: X.Y.Z". */
  currentVersion: string;
  translate?: UpdateTranslate;
}

/** The settings controls: automatic checks, interval, current version and the
 * manual check. */
export function UpdateSettingsSection(props: UpdateSettingsSectionProps) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  const state = () => props.controller.state();
  const items = () =>
    UPDATE_INTERVALS.map((interval) => ({
      value: interval,
      title: t(UPDATE_INTERVAL_LABELS[interval]),
    }));

  const chooseInterval = (value: string | null): void => {
    if (value === "daily" || value === "weekly" || value === "monthly") {
      props.controller.setInterval(value satisfies UpdateInterval);
    }
  };

  return (
    <View class="gap-3 p-4">
      <Text role="header" class="text-sm font-semibold text-foreground">
        {t("Updates")}
      </Text>

      <Switch
        testID="update-auto"
        checked={state().settings.check}
        accessibilityLabel={t("Check for updates automatically")}
        onChange={({ checked }) => props.controller.setAutoCheck(checked)}
      >
        <Text class="text-sm text-foreground">{t("Check for updates automatically")}</Text>
      </Switch>

      <View class="flex-row items-center gap-3">
        <Text class="w-28 text-sm text-foreground">{t("Check interval")}</Text>
        <Select
          testID="update-interval"
          items={items()}
          value={state().settings.interval}
          accessibilityLabel={t("Check interval")}
          onChange={({ value }) => chooseInterval(value)}
        />
      </View>

      <View class="flex-row items-center justify-between gap-3">
        <Text testID="update-current-version" class="text-xs text-muted-foreground">
          {`${t("Current version")}: ${props.currentVersion}`}
        </Text>
        <Button
          testID="update-check-now"
          variant="outline"
          disabled={state().checking}
          onPress={() => {
            void props.controller.checkNowManual();
          }}
        >
          {state().checking ? t("Checking...") : t("Check for Updates…")}
        </Button>
      </View>
    </View>
  );
}
