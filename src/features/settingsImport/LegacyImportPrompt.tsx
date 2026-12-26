// The first-launch "Import settings from GridPlayer?" prompt (issue #24).
//
// Shown once, in a non-blocking `Dialog`: only when NativePlayer has no
// `settings.json` yet, a legacy GridPlayer file exists, and the offer was never
// answered (the controller checks all three). "Import Settings" copies the
// settings and keyboard shortcuts; "Start Fresh" (or dismissing the dialog)
// remembers the decision so the prompt never returns. The user's GridPlayer
// files are read only.
//
// Strings are English source text: the locale bundles are issue #28's, and this
// dialog's four labels are not in them yet (ADR `0017`).

import { Text, View } from "nsh";

import { Button, Dialog } from "../../ui";
import type { LegacyImportController } from "./controller";

/** What the prompt reads. */
export interface LegacyImportPromptProps {
  /** The import controller. */
  controller: LegacyImportController;
  /** Whether the shell wired a file picker (the "Choose…" fallback). */
  canChooseFile?: boolean;
}

/** The first-launch offer. */
export function LegacyImportPrompt(props: LegacyImportPromptProps) {
  const phase = () => props.controller.state().phase;
  const candidate = () => props.controller.state().candidate;

  return (
    <Dialog
      open={phase() === "prompt"}
      onOpenChange={(open) => {
        if (!open) props.controller.dismissPrompt();
      }}
      title="Import settings from GridPlayer?"
      description="GridPlayer settings were found on this Mac. Import them once into NativePlayer?"
      testID="legacy-import-prompt"
      footer={
        <>
          <Button variant="secondary" onPress={() => props.controller.startFresh()} testID="legacy-import-start-fresh">
            <Text>Start Fresh</Text>
          </Button>
          <Button variant="primary" onPress={() => props.controller.promptImport()} testID="legacy-import-run">
            <Text>Import Settings</Text>
          </Button>
        </>
      }
    >
      <View class="gap-2">
        <If when={candidate() !== null}>
          <Text class="text-xs text-muted-foreground" testID="legacy-import-source">
            {candidate()?.path ?? ""}
          </Text>
        </If>
        <Text class="text-sm text-foreground">
          Your settings and keyboard shortcuts are copied. GridPlayer's files are never changed, and a backup is
          written before any existing NativePlayer settings are replaced.
        </Text>
        <If when={props.canChooseFile === true}>
          <Button variant="ghost" size="sm" onPress={() => props.controller.chooseFile()} testID="legacy-import-choose-file">
            <Text>Choose GridPlayer settings file…</Text>
          </Button>
        </If>
      </View>
    </Dialog>
  );
}
