// The snapshot toast stack (P2.6, issue #21).
//
// A screenshot's feedback is **non-blocking and never modal**: upstream says
// "Screenshot saved" on the cell (`video_block_screenshot.py`), and the issue
// asks for a Toast with a "Show in Finder" action. This is that stack —
// semantic tokens only (`bg-card`, `border-border`, `text-card-foreground`,
// `text-muted-foreground`, `border-destructive`), one row per notice, drawn
// above the grid.
//
// It never takes focus: the stack itself has `pointerEvents: "none"` so a
// click between toasts reaches the video beneath, and only the toast's own
// card and buttons take clicks. The motion is the `src/ui/motion` `fast`
// token, collapsed under `reduceMotion` through `motion-reduce:transition-none`
// (DESIGN.md's "Motion inventory — Snapshot toast (P2.6)").
//
// Everything that changes is read in the JSX: the toast list comes from the
// controller's accessor, so the component body runs once and the list follows
// its signal (NSH's reactivity rule).

import { Text, View } from "nsh";

import { Button } from "../../ui";
import { SNAPSHOT_TEXT } from "./labels";
import type { SnapshotController } from "./snapshotController";
import type { SnapshotToastKind } from "./types";

export interface SnapshotToastsProps {
  /** The controller whose stack is drawn. */
  controller: SnapshotController;
  /** The stack's test id prefix (default `snapshot-toasts`). */
  testID?: string;
}

/** The toast card's class, by kind: the whole look in one place. */
export function snapshotToastClass(kind: SnapshotToastKind): string {
  const base =
    "pointer-events-auto max-w-md flex-row items-center gap-3 rounded-(--radius) border bg-card px-3 py-2 shadow-lg transition duration-[180ms] ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none";
  return kind === "error" ? `${base} border-destructive` : `${base} border-border`;
}

/** What a toast says under its message: the path it saved to, or the error. */
export function snapshotToastDetail(toast: {
  detail?: string;
  path?: string;
  message: string;
}): string | undefined {
  if (toast.detail !== undefined && toast.detail !== toast.message) return toast.detail;
  if (toast.path !== undefined) return toast.path;
  return undefined;
}

/**
 * The toast stack. The shell mounts it once at the root, next to the grid and
 * above everything else (see `src/features/snapshot/index.ts`).
 */
export function SnapshotToasts(props: SnapshotToastsProps) {
  const prefix = props.testID ?? "snapshot-toasts";

  return (
    <View
      class="absolute inset-x-0 bottom-0 items-center gap-2 px-4 pb-4"
      style={{ pointerEvents: "none" }}
      testID={prefix}
    >
      {props.controller.toasts().map((toast) => {
        const detail = snapshotToastDetail(toast);
        return (
          <View
            class={snapshotToastClass(toast.kind)}
            testID={`snapshot-toast-${toast.id}`}
          >
            <View class="flex-1 gap-0.5">
              <Text class="text-sm text-card-foreground" testID={`snapshot-message-${toast.id}`}>
                {toast.message}
              </Text>
              <If when={detail !== undefined}>
                <Text
                  class="text-xs text-muted-foreground"
                  testID={`snapshot-detail-${toast.id}`}
                >
                  {detail ?? ""}
                </Text>
              </If>
            </View>
            <If when={toast.actionLabel !== undefined && toast.path !== undefined}>
              <Button
                size="sm"
                variant="secondary"
                testID={`snapshot-reveal-${toast.id}`}
                onPress={() => props.controller.showInFinder(toast.path ?? "")}
              >
                <Text>{toast.actionLabel ?? ""}</Text>
              </Button>
            </If>
            <Button
              size="sm"
              variant="ghost"
              testID={`snapshot-dismiss-${toast.id}`}
              onPress={() => props.controller.dismissToast(toast.id)}
            >
              <Text>{SNAPSHOT_TEXT.dismiss}</Text>
            </Button>
          </View>
        );
      })}
    </View>
  );
}
