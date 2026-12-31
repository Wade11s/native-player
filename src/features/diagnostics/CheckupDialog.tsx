// The Checkup dialog (P3.6, issue #30): what the run found, and the three things
// a person does with it — copy the report, open a folder, export a bundle.
//
// Shape and NSH rules (the same ones the other dialogs keep):
//
// - **controlled** `open` with `onOpenChange({ open })`, so Escape and a
//   backdrop press close it and the caller's signal never disagrees;
// - every control has a visible label and the same string as its
//   `accessibilityLabel`, so a test (or a screen reader) names it once;
// - the rows are read through the controller's signals inside JSX, so a check
//   that answers later repaints its own row and nothing else;
// - status is **text**, never a colour alone: each row starts with the
//   upstream tag (`[ ok ]`, `[warn]`, `[fail]`, `[skip]`, `[ -- ]`), which is
//   also what the copied report prints, and the tone class follows the theme's
//   tokens (readable in light and dark alike);
// - the playlist checkbox is **off** until the user ticks it, and the note
//   above it says what the archive always contains: logs and settings can carry
//   local file paths;
// - the **debug logging** switch is the Issue's "debug toggle persisted in
//   settings": its value is read from `player/debug_logging` (a boolean) and a
//   write goes through the settings port *before* the logger, so a failed save
//   never leaves the screen claiming a level the file does not hold.
//
// Nothing in this file touches the system: the clipboard, the save panel,
// Finder and the file manager arrive through the controller's ports. Strings go
// through an optional `translate` (identity by default), so the i18n phase can
// wrap the dialog without editing it.

import { cleanup, Scroll, Text, View } from "nsh";

import { Button, Dialog, Switch } from "../../ui";
import {
  type CheckupController,
  elapsedText,
  rowSummaryText,
  rowToneClass,
  statusTag,
} from "./checkupController";
import type { CheckupRow } from "./types";

/** A translator: the dialog's own strings, wrapped by the shell. */
export type CheckupTranslate = (text: string) => string;

export interface CheckupDialogProps {
  /** Open (controlled): the app owns it and keeps it in sync. */
  open: boolean;
  /** The dialog asked to open or close; the app sets its signal to it. */
  onOpenChange: (event: { open: boolean }) => void;
  /** The Checkup controller (one per dialog). */
  controller: CheckupController;
  /** Optional translation of the dialog's own strings. */
  translate?: CheckupTranslate;
  /** Whether unmounting the dialog disposes `controller` (default `true`).
   * Pass `false` when a parent shell already owns `controller.dispose()`. */
  disposeOnUnmount?: boolean;
  /** A stable id for tests. */
  testID?: string;
}

/** The export section: the checkbox, the privacy note and the button. */
export function ExportSupportBundleSection(props: {
  controller: CheckupController;
  translate?: CheckupTranslate;
}) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  const controller = props.controller;
  const state = () => controller.bundle();
  const constants = () => controller.constants();
  /** The path the bundle was saved to ("" while it is not saved). */
  const bundlePath = (): string => {
    const current = state();
    return current.kind === "done" ? current.path : "";
  };
  /** Why the bundle could not be written ("" while it is not failing). */
  const bundleFailure = (): string => {
    const current = state();
    return current.kind === "failed" ? current.reason : "";
  };

  return (
    <View class="gap-2 rounded-(--radius) border border-border p-3">
      <Text role="header" class="text-sm font-semibold text-foreground">
        {t("Support bundle")}
      </Text>

      <Text testID="checkup-privacy-notice" class="text-xs text-muted-foreground">
        {t(constants()?.privacyNotice ?? "Logs and settings may contain local file paths.")}
      </Text>

      <Switch
        testID="checkup-include-playlist"
        checked={controller.includePlaylist()}
        accessibilityLabel={t(
          constants()?.includePlaylistLabel ??
            "Include current playlist (contains local file paths)",
        )}
        onChange={({ checked }) => controller.setIncludePlaylist(checked)}
      >
        <Text class="text-xs text-foreground">
          {t(
            constants()?.includePlaylistLabel ??
              "Include current playlist (contains local file paths)",
          )}
        </Text>
      </Switch>

      <View class="flex-row items-center gap-2">
        <Button
          testID="checkup-export-bundle"
          variant="outline"
          disabled={state().kind === "saving" || state().kind === "exporting"}
          onPress={() => {
            void controller.exportBundle();
          }}
        >
          <Text>{t("Export Support Bundle…")}</Text>
        </Button>

        <If when={state().kind === "done"}>
          <Button
            testID="checkup-reveal-bundle"
            variant="ghost"
            onPress={() => {
              void controller.revealBundle();
            }}
          >
            <Text>{t("Reveal in Finder")}</Text>
          </Button>
        </If>
      </View>

      <If when={state().kind === "cancelled"}>
        <Text testID="checkup-bundle-cancelled" class="text-xs text-muted-foreground">
          {t("Export cancelled.")}
        </Text>
      </If>

      <If when={state().kind === "exporting"}>
        <Text testID="checkup-bundle-exporting" class="text-xs text-muted-foreground">
          {t("Writing the bundle…")}
        </Text>
      </If>

      <If when={state().kind === "done"}>
        <Text testID="checkup-bundle-status" class="text-xs text-foreground">
          {`${t("Saved")} ${bundlePath()}`}
        </Text>
      </If>

      <If when={state().kind === "failed"}>
        <Text testID="checkup-bundle-error" class="text-xs text-destructive">
          {`${t("The bundle could not be written")}: ${bundleFailure()}`}
        </Text>
      </If>
    </View>
  );
}

/** The Checkup dialog. */
export function CheckupDialog(props: CheckupDialogProps) {
  const t = (text: string): string => (props.translate ? props.translate(text) : text);
  const controller = props.controller;
  // The elapsed timer belongs to this mount when the dialog owns disposal.
  if (props.disposeOnUnmount !== false) {
    cleanup(() => controller.dispose());
  }

  const rows = () => controller.rows();
  const constants = () => controller.constants();
  const rowsInGroup = (group: string): CheckupRow[] =>
    rows().filter((row) => controller.groupOf(row.title) === group);
  const anythingRan = (): boolean => rows().some((row) => row.result !== null);
  const hasRun = (): boolean => anythingRan() || controller.running();

  const close = (): void => props.onOpenChange({ open: false });

  return (
    <Dialog
      open={props.open}
      onOpenChange={(open) => props.onOpenChange({ open })}
      title={controller.title()}
      description={controller.intro()}
      testID={props.testID ?? "checkup-dialog"}
      footer={
        <>
          <Button
            testID="checkup-close"
            variant="ghost"
            onPress={close}
          >
            <Text>{t("Close")}</Text>
          </Button>
          <Button
            testID="checkup-run"
            variant="primary"
            disabled={controller.running()}
            onPress={() => {
              void controller.run();
            }}
          >
            <Text>{hasRun() ? t("Run Again") : t("Run Checks")}</Text>
          </Button>
        </>
      }
    >
      <View class="gap-2">
        <View class="flex-row items-center justify-between gap-2">
          <Text testID="checkup-progress" class="text-xs text-muted-foreground">
            {controller.elapsedText()}
          </Text>
          <Text testID="checkup-summary" class="text-xs text-foreground">
            {controller.summary()}
          </Text>
        </View>

        <Scroll class="max-h-64" testID="checkup-rows">
          <View class="gap-2">
            <Each of={controller.groupTitles()} key={(group) => group}>
              {(group) => (
                <View class="gap-0.5">
                  <Text class="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                    {group()}
                  </Text>
                  <Each of={rowsInGroup(group())} key={(row) => row.title}>
                    {(row) => (
                      <View class="gap-0.5 py-1">
                        <View class="flex-row items-baseline gap-2">
                          <Text
                            testID={`checkup-tag-${row().title}`}
                            class={`w-14 font-mono text-xs ${rowToneClass(row())}`}
                          >
                            {statusTag(row(), constants())}
                          </Text>
                          <Text class="flex-1 text-sm font-medium text-foreground">
                            {row().title}
                          </Text>
                        </View>
                        <Text
                          testID={`checkup-summary-${row().title}`}
                          class={`pl-16 text-xs ${rowToneClass(row())}`}
                        >
                          {t(rowSummaryText(row(), constants()))}
                        </Text>
                        <If when={row().result !== null && (row().result?.hint ?? "") !== ""}>
                          <Each of={(row().result?.hint ?? "").split("\n")} key="index">
                            {(line) => (
                              <Text class="pl-16 text-xs text-muted-foreground">{line()}</Text>
                            )}
                          </Each>
                        </If>
                      </View>
                    )}
                  </Each>
                </View>
              )}
            </Each>
          </View>
        </Scroll>

        {/* One row, so the dialog stays inside the window: the switch and the
            level it just saved, side by side. */}
        <View class="flex-row items-center gap-2">
          <Switch
            testID="checkup-debug-logging"
            checked={controller.debugLogging()}
            accessibilityLabel={t("Debug logging")}
            onChange={({ checked }) => {
              void controller.setDebugLogging(checked);
            }}
          >
            <Text class="text-xs text-foreground">{t("Debug logging")}</Text>
          </Switch>
          <Text testID="checkup-debug-state" class="flex-1 text-xs text-muted-foreground">
            {controller.debugLogging()
              ? t("Debug details are on (saved in settings)")
              : t("Info is recorded; debug details are off (saved in settings)")}
          </Text>
        </View>
        <If when={controller.logToggleError() !== ""}>
          <Text testID="checkup-debug-error" class="text-xs text-destructive">
            {controller.logToggleError()}
          </Text>
        </If>

        <View class="flex-row flex-wrap items-center gap-2">
          <Button
            testID="checkup-copy-report"
            variant="outline"
            onPress={() => {
              void controller.copyReport();
            }}
          >
            <Text>{t("Copy Report to Clipboard")}</Text>
          </Button>
          <Button
            testID="checkup-open-logs"
            variant="ghost"
            onPress={() => {
              void controller.openLogsFolder();
            }}
          >
            <Text>{t("Open Logs Folder")}</Text>
          </Button>
          <Button
            testID="checkup-open-data"
            variant="ghost"
            onPress={() => {
              void controller.openDataFolder();
            }}
          >
            <Text>{t("Open Data Folder")}</Text>
          </Button>
        </View>

        <ExportSupportBundleSection controller={controller} translate={props.translate} />
      </View>
    </Dialog>
  );
}

/** The progress line, for a caller that shows it outside the dialog. */
export function progressText(controller: CheckupController): string {
  const finished = controller.rows().filter((row) => row.result !== null).length;
  return elapsedText(finished, controller.rows().length, controller.elapsedSeconds());
}
