// The app's system alert: a `src/ui` wrapper over `nsh/base`'s `AlertDialog`
// (issue #5 review L1 — feature code must not import `nsh/base` directly).
//
// `nsh/base`'s `AlertDialog` is the *platform's* alert
// (`UIAlertController`/`NSAlert`): the system draws it, so no theme token or
// class reaches its surface — there is nothing to style, and the app only
// names the title, the message and the actions (`AlertDialogOptions` in
// `.nsh/types/nsh/base.d.ts` has no `class`/`testID`). What this wrapper adds
// is the app's own conventions instead:
//
// - a cancel action first (role `"cancel"`) unless the request says otherwise.
//   Note: Escape/backdrop dismissal closes with `action: null` (reported here
//   as `cancelled: false`), NOT as the cancel action;
// - Escape closes it (`closeOnEscape: true`) — the spike's tests verify that
//   dismissal is reported as "no action";
// - a destructive confirm is given role `"destructive"`, which is how macOS
//   and iOS mark the red action;
// - the result is read back semantically (`confirmed`, `cancelled`), not by
//   string-matching a label that changes with the app's language.
//
// For a dialog the app itself draws with theme tokens, use `src/ui`'s
// `Dialog` (`./Dialog.tsx`), which is a `nsh/base` `Dialog` styled from
// `theme.json`. The distinction is deliberate: a confirmation the user must
// answer even when the app's window is unfocused is a system alert; an
// in-app form is a themed dialog.

import { AlertDialog as BaseAlertDialog } from "nsh/base";

/** What to ask the user: one confirming action, optionally a cancel action. */
export interface AlertDialogRequest {
  /** Shown above the message. */
  title: string;
  /** The message below the title. */
  description?: string;
  /** The confirming action's label (`"Remove"`). */
  confirm: string;
  /** Its id in the result (`"confirm"`); keep it stable across languages. */
  confirmId?: string;
  /** It deletes or discards something: the platform draws it as destructive. */
  destructive?: boolean;
  /** The cancel action's label (`"Cancel"`); `null` asks for no cancel action.
   * Escape still dismisses with no action unless `closeOnEscape: false`. */
  cancel?: string | null;
  /** The cancel action's id (`"cancel"`). */
  cancelId?: string;
  /** Escape closes it without an action (default `true`). */
  closeOnEscape?: boolean;
  /** A press outside it closes it without an action (default `false`). */
  closeOnBackdropPress?: boolean;
}

/** How the user answered. */
export interface AlertDialogOutcome {
  /** The chosen action's id, `null` when it closed without one. */
  action: string | null;
  /** The text of its `input`, `null` without one. */
  value: string | null;
  /** The confirming action was chosen. */
  confirmed: boolean;
  /** The cancel action was chosen. */
  cancelled: boolean;
}

/** One action inside a custom multi-button platform alert. */
export interface AlertDialogAction {
  /** Stable id returned in `action` (keep stable across languages). */
  id: string;
  /** Visible button label. */
  label: string;
  /** Platform button emphasis role. */
  role?: "default" | "cancel" | "destructive";
}

/** Request for a custom multi-action platform alert (e.g. Save/Discard/Cancel). */
export interface CustomAlertDialogRequest {
  title: string;
  description?: string;
  actions: AlertDialogAction[];
  closeOnEscape?: boolean;
  closeOnBackdropPress?: boolean;
}

/**
 * Shows a platform alert with caller-defined actions (for three-button flows
 * such as Save/Discard/Cancel that need more than `showAlert`'s confirm/cancel pair).
 */
export async function showCustomAlert(
  request: CustomAlertDialogRequest,
): Promise<{ action: string | null; value: string | null }> {
  const result = await BaseAlertDialog.show({
    title: request.title,
    description: request.description,
    actions: request.actions,
    closeOnEscape: request.closeOnEscape ?? true,
    closeOnBackdropPress: request.closeOnBackdropPress ?? false,
  });
  return {
    action: result.action ?? null,
    value: result.value ?? null,
  };
}

/**
 * Shows the platform alert and resolves once the user answers it (or it is
 * dismissed when that is allowed). Rejects only for the app's own bugs
 * (no actions, an input in an action sheet), as `nsh/base` does.
 */
export async function showAlert(request: AlertDialogRequest): Promise<AlertDialogOutcome> {
  const cancelLabel = request.cancel === undefined ? "Cancel" : request.cancel;
  const cancelId = request.cancelId ?? "cancel";
  const confirmId = request.confirmId ?? "confirm";
  const actions = [
    ...(cancelLabel === null ? [] : [{ label: cancelLabel, role: "cancel" as const, id: cancelId }]),
    {
      label: request.confirm,
      role: request.destructive === true ? ("destructive" as const) : ("default" as const),
      id: confirmId,
    },
  ];
  const result = await BaseAlertDialog.show({
    title: request.title,
    description: request.description,
    actions,
    closeOnEscape: request.closeOnEscape ?? true,
    closeOnBackdropPress: request.closeOnBackdropPress ?? false,
  });
  const action = result.action ?? null;
  return {
    action,
    value: result.value ?? null,
    confirmed: action === confirmId,
    cancelled: action === cancelId,
  };
}
