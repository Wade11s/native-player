// The "Check for Updates…" application-menu item (P3.8, issue #32).
//
// The item is a plain `nsh/desktop` `MenuItem` (`label`, `disabled`,
// `onSelect`), so the shell can splice it into the App menu next to
// "Settings…" without this feature owning the menu. `buildCheckForUpdatesItem`
// is called when the menu is built (so `disabled` reflects the current state);
// [`insertUpdateMenuItem`] gives the documented spot: immediately before
// Settings…, or before Quit when a translation renamed Settings.
//
// The ellipsis is U+2026, as the issue and macOS use.

import type { MenuItem } from "nsh/desktop";
import type { UpdateController } from "./updateController";

/** The menu item's label, exactly as the issue words it. */
export const CHECK_FOR_UPDATES_LABEL = "Check for Updates…";

/** The App-menu label the item goes before (English; the placement helper
 * also accepts a translated list). */
export const SETTINGS_MENU_LABELS = ["Settings…", "Settings", "Preferences…"];

/** The menu item's shape (assignable to `nsh/desktop`'s `MenuItem`). */
export interface UpdateMenuItem {
  label: string;
  disabled?: boolean;
  onSelect?: () => void;
}

/** A "Check for Updates…" item for the current state: disabled while a check
 * is running. */
export function buildCheckForUpdatesItem(controller: UpdateController): UpdateMenuItem {
  return {
    label: CHECK_FOR_UPDATES_LABEL,
    disabled: controller.state().checking,
    onSelect: () => {
      void controller.checkNowManual();
    },
  };
}

/** Insert the item immediately before the App menu's Settings entry (or before
 * the last item, which is Quit), without mutating the caller's array. */
export function insertUpdateMenuItem(
  items: readonly MenuItem[],
  item: MenuItem,
  beforeLabels: readonly string[] = SETTINGS_MENU_LABELS,
): MenuItem[] {
  const next = [...items];
  const index = next.findIndex((candidate) => {
    const label = "label" in candidate ? candidate.label : undefined;
    return label !== undefined && beforeLabels.includes(label);
  });
  if (index >= 0) {
    next.splice(index, 0, item);
    return next;
  }
  if (next.length > 0) {
    // No Settings entry: keep Settings…-like placement just above Quit.
    next.splice(next.length - 1, 0, item);
    return next;
  }
  next.push(item);
  return next;
}
