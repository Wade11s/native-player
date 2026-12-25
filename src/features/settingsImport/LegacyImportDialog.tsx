// The manual "Import from GridPlayer…" dialog (issue #24), opened from
// Settings → General in the shell.
//
// Two steps in one dialog:
//
// - **review** — the found file, the warning that importing replaces the current
//   settings, the automatic backup notice, and what the plan holds: settings,
//   shortcuts, ignored keys by category, keys with no place here, warnings.
//   "Import Settings" backs up first and applies in one atomic write.
// - **done** — the import summary: settings and shortcuts imported, skipped
//   counts by category, the unmapped keys, dropped action bindings, keystroke
//   collisions, and where the backup went (or that this was a first launch, with
//   nothing to back up).
//
// A failed parse shows the error with **no** summary of bogus counts, and
// nothing was written (Rust computes the whole plan before the write).
//
// The file picker is injected (`canChooseFile` plus the controller's
// `chooseFile`): the shell passes a read-only `NSOpenPanel` wrapper, a test a
// stub, so no automated run can show a native panel.

import { Scroll, Text, View } from "nsh";

import { Button, Dialog } from "../../ui";
import type { LegacyImportController } from "./controller";
import type { LegacyImportSummary, LegacyKeymapConversion, LegacyImportPlan } from "./types";

/** What the dialog reads. */
export interface LegacyImportDialogProps {
  /** The import controller. */
  controller: LegacyImportController;
  /** Whether the shell wired a file picker. */
  canChooseFile?: boolean;
}

/** One `Label: value` statistic line. */
function Stat(props: { label: string; value: string; testID: string }) {
  return (
    <View class="flex-row items-baseline justify-between gap-3">
      <Text class="text-sm text-foreground">{props.label}</Text>
      <Text class="text-sm font-medium text-foreground" testID={props.testID}>
        {props.value}
      </Text>
    </View>
  );
}

/** A small heading inside the summary. */
function Heading(props: { children: string }) {
  return <Text class="text-xs font-semibold text-muted-foreground">{props.children}</Text>;
}

/** The review body: what the plan would import. */
function ReviewBody(props: { plan: LegacyImportPlan; conversion: LegacyKeymapConversion }) {
  return (
    <>
      <Stat label="Settings" value={String(props.plan.settingsImported)} testID="legacy-import-review-settings" />
      <Stat label="Shortcuts" value={String(props.conversion.imported)} testID="legacy-import-review-keymap" />
      <Stat label="Skipped" value={String(props.plan.ignoredCount)} testID="legacy-import-review-skipped" />

      <If when={props.plan.ignored.length > 0}>
        <Heading>Skipped by category</Heading>
        <Scroll class="max-h-32">
          <View class="gap-1">
            {props.plan.ignored.map((group) => (
              <Text class="text-xs text-muted-foreground">
                {`${group.category} (${group.count})`}
              </Text>
            ))}
          </View>
        </Scroll>
      </If>

      <If when={props.plan.unmapped.length > 0}>
        <Heading>Not imported</Heading>
        <Scroll class="max-h-32">
          <View class="gap-1" testID="legacy-import-unmapped">
            {props.plan.unmapped.map((entry) => (
              <Text class="text-xs text-muted-foreground">{`${entry.key}: ${entry.reason}`}</Text>
            ))}
          </View>
        </Scroll>
      </If>

      <If when={props.plan.skippedValues.length > 0}>
        <Heading>Values that could not be read</Heading>
        <View class="gap-1">
          {props.plan.skippedValues.map((entry) => (
            <Text class="text-xs text-muted-foreground">{entry}</Text>
          ))}
        </View>
      </If>

      <If when={props.plan.warnings.length > 0}>
        <Heading>Warnings</Heading>
        <View class="gap-1">
          {props.plan.warnings.map((warning) => (
            <Text class="text-xs text-muted-foreground">{warning}</Text>
          ))}
        </View>
      </If>
    </>
  );
}

/** The done body: the import summary. */
function SummaryBody(props: { summary: LegacyImportSummary }) {
  const summary = props.summary;

  return (
    <>
      <Stat label="Settings imported" value={String(summary.settingsImported)} testID="legacy-import-summary-settings" />
      <Stat label="Shortcuts imported" value={String(summary.keymapImported)} testID="legacy-import-summary-keymap" />
      <Stat label="Skipped" value={String(summary.ignoredCount)} testID="legacy-import-summary-skipped" />
      <Text class="text-xs text-muted-foreground" testID="legacy-import-backup">
        {summary.backupPath === null
          ? "No existing settings to back up: this was a first launch."
          : `Backup written to ${summary.backupPath}`}
      </Text>

      <If when={summary.ignored.length > 0}>
        <Heading>Skipped by category</Heading>
        <View class="gap-1">
          {summary.ignored.map((group) => (
            <Text class="text-xs text-muted-foreground">{`${group.category} (${group.count})`}</Text>
          ))}
        </View>
      </If>

      <If when={summary.unmapped.length > 0}>
        <Heading>Keys with no NativePlayer equivalent</Heading>
        <Scroll class="max-h-28">
          <View class="gap-1" testID="legacy-import-summary-unmapped">
            {summary.unmapped.map((entry) => (
              <Text class="text-xs text-muted-foreground">{`${entry.key}: ${entry.reason}`}</Text>
            ))}
          </View>
        </Scroll>
      </If>

      <If when={summary.dropped.length > 0}>
        <Heading>Shortcut groups not imported</Heading>
        <View class="gap-1" testID="legacy-import-summary-dropped">
          {summary.dropped.map((entry) => (
            <Text class="text-xs text-muted-foreground">{`${entry.action} (${entry.count})`}</Text>
          ))}
        </View>
      </If>

      <If when={summary.storedUnbound.length > 0}>
        <Heading>Shortcuts stored but not active in this build yet</Heading>
        <View class="gap-1" testID="legacy-import-summary-unbound">
          {summary.storedUnbound.map((entry) => (
            <Text class="text-xs text-muted-foreground">{`${entry.action} (${entry.count})`}</Text>
          ))}
        </View>
      </If>

      <If when={summary.unparseable.length > 0}>
        <Heading>Shortcuts that could not be converted</Heading>
        <View class="gap-1">
          {summary.unparseable.map((entry) => (
            <Text class="text-xs text-muted-foreground">{`${entry.action}: ${entry.shortcut} — ${entry.error}`}</Text>
          ))}
        </View>
      </If>

      <If when={summary.collisions.length > 0}>
        <Heading>Keys shared by more than one action</Heading>
        <View class="gap-1" testID="legacy-import-summary-collisions">
          {summary.collisions.map((collision) => (
            <Text class="text-xs text-muted-foreground">
              {`${collision.keystroke}: ${collision.actionIds.join(", ")}`}
            </Text>
          ))}
        </View>
      </If>

      <If when={summary.warnings.length > 0}>
        <Heading>Warnings</Heading>
        <View class="gap-1">
          {summary.warnings.map((warning) => (
            <Text class="text-xs text-muted-foreground">{warning}</Text>
          ))}
        </View>
      </If>
    </>
  );
}

/** The manual import dialog. */
export function LegacyImportDialog(props: LegacyImportDialogProps) {
  const state = () => props.controller.state();
  const isOpen = () =>
    state().phase === "review" ||
    state().phase === "applying" ||
    state().phase === "done" ||
    state().phase === "error";

  return (
    <Dialog
      open={isOpen()}
      onOpenChange={(open) => {
        if (!open) props.controller.close();
      }}
      title="Import from GridPlayer"
      description="Copy settings and keyboard shortcuts from GridPlayer. GridPlayer's own files are only read."
      testID="legacy-import-dialog"
      footer={
        <>
          <If when={props.canChooseFile === true && state().phase !== "done"}>
            <Button
              variant="ghost"
              onPress={() => props.controller.chooseFile()}
              testID="legacy-import-choose-file"
            >
              <Text>Choose GridPlayer settings file…</Text>
            </Button>
          </If>
          <If when={state().phase === "done"}>
            <Button variant="primary" onPress={() => props.controller.close()} testID="legacy-import-done">
              <Text>Done</Text>
            </Button>
          </If>
          <If when={state().phase === "error"}>
            <Button variant="secondary" onPress={() => props.controller.close()} testID="legacy-import-close">
              <Text>Close</Text>
            </Button>
          </If>
          <If when={state().phase === "review"}>
            <Button variant="secondary" onPress={() => props.controller.close()} testID="legacy-import-cancel">
              <Text>Cancel</Text>
            </Button>
            <Button variant="primary" onPress={() => props.controller.confirm()} testID="legacy-import-run">
              <Text>Import Settings</Text>
            </Button>
          </If>
          <If when={state().phase === "applying"}>
            <Button variant="primary" disabled={true} testID="legacy-import-applying">
              <Text>Importing…</Text>
            </Button>
          </If>
        </>
      }
    >
      <View class="gap-3">
        <Text class="text-xs text-muted-foreground" testID="legacy-import-source">
          {state().candidate === null ? "No GridPlayer settings file chosen." : state().candidate?.path ?? ""}
        </Text>

        <If when={state().phase !== "error"}>
          <Text class="text-sm text-foreground">
            Importing replaces your current NativePlayer settings and shortcuts. A copy of the current settings is
            written to settings.json.pre-import-backup first.
          </Text>
        </If>

        <Scroll class="max-h-96">
          <View class="gap-2 pr-1">
            <If when={state().phase === "review" && state().plan !== null && state().conversion !== null}>
              <ReviewBody plan={state().plan!} conversion={state().conversion!} />
            </If>
            <If when={state().phase === "applying"}>
              <Text class="text-sm text-muted-foreground">Importing settings…</Text>
            </If>
            <If when={state().phase === "done" && state().summary !== null}>
              <SummaryBody summary={state().summary!} />
            </If>
            <If when={state().phase === "error"}>
              <Text class="text-sm text-destructive" testID="legacy-import-error">
                {state().error ?? "The legacy settings could not be imported."}
              </Text>
              {/*
                Only the one-time record can fail after the settings write. The
                two cases must read differently: claiming nothing changed when
                the settings were replaced would be false (review L1).
              */}
              <If when={state().errorApplied}>
                <Text class="text-sm text-foreground" testID="legacy-import-error-applied">
                  Your settings were imported, and the previous ones are in settings.json.pre-import-backup. Only the
                  one-time import record could not be saved, so this dialog can appear again.
                </Text>
              </If>
              <If when={!state().errorApplied}>
                <Text class="text-sm text-foreground" testID="legacy-import-error-unchanged">
                  Nothing was changed. Choose another GridPlayer settings file, or close this dialog.
                </Text>
              </If>
            </If>
          </View>
        </Scroll>
      </View>
    </Dialog>
  );
}
