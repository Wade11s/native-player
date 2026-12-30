// The intake panel (P1.3, issue #9): what the shell shows while media is
// added — how many cells are ready, what was refused and why — plus the two
// native-panel actions.
//
// It is a **presentation component only**: every decision is Rust's
// (`Library`) through `./intakeStore.ts`. No hex colours, no raw `nsh/base`
// controls, semantic theme tokens only (`DESIGN.md`).
//
// Mounting: this issue does not touch `App.tsx`; the phase that wires the
// grid mounts this (or calls the store's actions from its menus). The
// off-screen host for the tests is `./IntakePreview.tsx`.
import { Text, View } from "nsh";
import { Button } from "../../ui";
import {
  addFiles,
  addFolder,
  clearIntake,
  dismissNotices,
  intakeNoticesDismissed,
  intakeState,
  type IntakeNotice,
  type IntakePlan,
  type ScanSummary,
} from "./intakeStore";

/** The one-line state of the store. */
function statusLine(): string {
  const state = intakeState();

  switch (state.status) {
    case "scanning":
      return "Looking through the folder…";
    case "planning":
      return "Reading what was added…";
    case "failed":
      return "The intake could not finish";
    case "ready":
      return state.plan === null ? scanLine(state.scan) : planLine(state.plan);
    case "idle":
      return "Nothing to add yet";
  }
}

function scanLine(scan: ScanSummary | null): string {
  if (scan === null) {
    return "Nothing to add yet";
  }

  const files = scan.count === 1 ? "1 file" : `${scan.count} files`;
  return scan.isTruncated ? `${files} (the folder's limit was reached)` : files;
}

function planLine(plan: IntakePlan): string {
  const cells = plan.placements.length;
  const cellText = cells === 1 ? "1 cell ready" : `${cells} cells ready`;
  return plan.intent === "ask" ? `${cellText} — choose how to add` : cellText;
}

/** The first notice the shell would show, if any. */
function primaryNotice(plan: IntakePlan | null): IntakeNotice | null {
  if (plan === null || intakeNoticesDismissed()) {
    return null;
  }
  return plan.notices[0] ?? null;
}

function noticeLine(): string {
  const notice = primaryNotice(intakeState().plan);
  if (notice === null) {
    return "";
  }
  const severity = notice.severity === "error" ? "Error" : "Warning";
  return `${severity}: ${notice.message}`;
}

/**
 * The one detail line under the notice: what was refused, what was skipped
 * or why the folder's limit stopped it — the refusal's own inputs, never a
 * second list of them.
 */
function detailLine(): string {
  const state = intakeState();
  const plan = state.plan;

  if (plan === null) {
    return state.scan?.notice ?? "";
  }

  const rejected = primaryNotice(plan)?.rejected ?? [];
  if (rejected.length > 0) {
    return rejected.length === 1
      ? `Not added: ${rejected[0]}`
      : `Not added: ${rejected.length} links`;
  }

  if (plan.skipped.length > 0) {
    return plan.skipped.length === 1
      ? `Skipped: ${plan.skipped[0].reason}`
      : `Skipped ${plan.skipped.length} paths`;
  }

  return state.scan?.notice ?? "";
}

/** The intake panel: status, notices and the two "add" actions. */
export function IntakePanel(props?: { onAddFiles?: () => void; onAddFolder?: () => void }) {
  return (
    <View
      testID="intake-panel"
      class="w-96 max-w-full gap-3 rounded-(--radius) border border-border bg-card p-4 shadow-lg"
    >
      <View class="gap-1">
        <Text role="header" class="text-sm font-semibold text-foreground">
          Media intake
        </Text>
        <Text testID="intake-status" class="text-xs text-muted-foreground">
          {statusLine()}
        </Text>
      </View>

      {noticeLine().length > 0 ? (
        <Text testID="intake-notice" class="text-xs text-foreground">
          {noticeLine()}
        </Text>
      ) : null}

      {detailLine().length > 0 ? (
        <Text testID="intake-detail" class="text-xs text-muted-foreground">
          {detailLine()}
        </Text>
      ) : null}

      {intakeState().error !== null ? (
        <Text testID="intake-error" class="text-xs text-destructive">
          {intakeState().error ?? ""}
        </Text>
      ) : null}

      <View class="flex-row items-center gap-2">
        <Button
          variant="primary"
          size="sm"
          accessibilityLabel="Add files"
          testID="intake-add-files"
          onPress={() => {
            if (props?.onAddFiles) props.onAddFiles();
            else void addFiles();
          }}
        >
          <Text>Add files…</Text>
        </Button>
        <Button
          variant="outline"
          size="sm"
          accessibilityLabel="Add folder"
          testID="intake-add-folder"
          onPress={() => {
            if (props?.onAddFolder) props.onAddFolder();
            else void addFolder();
          }}
        >
          <Text>Add folder…</Text>
        </Button>
        <Button
          variant="ghost"
          size="sm"
          accessibilityLabel="Dismiss notices"
          testID="intake-dismiss"
          onPress={() => dismissNotices()}
        >
          <Text>Dismiss</Text>
        </Button>
        <Button
          variant="ghost"
          size="sm"
          accessibilityLabel="Clear intake"
          testID="intake-clear"
          onPress={() => clearIntake()}
        >
          <Text>Clear</Text>
        </Button>
      </View>
    </View>
  );
}
