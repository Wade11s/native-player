// The live keyboard binding of the keymap (P3.3, issue #27).
//
// This is the only module that calls `keymap.bind` for shortcuts, and it is
// kept apart from `./canonicalMap.ts` on purpose: the canonical map, the rules
// and the store are pure and run in a test with no app, while this file holds
// the one impure seam (`nsh`'s `keymap`).
//
// Two owners, one disposer:
//
// 1. `bindActionKeymap` (P1.7) owns every action that has a `defaultKey`: it
//    applies `when: "notEditing"`, the `repeat` flag and the single-owner
//    unbinding. It is given only the **keyboard half** of the effective map
//    (`toNshKeymapOverrides`), so a mouse sequence or a hold key can never be
//    passed to NSH.
// 2. `bindShortcutEntries` owns what `bindActionKeymap` cannot: keymap-eligible
//    actions with **no** default key (an added binding on `Rotate 90`), and the
//    extra `Reopen Closed Video` entry this feature adds. Same options, same
//    cleanup.

import { keymap } from "nsh";

import { actionKeymapSize, bindActionKeymap } from "../../runtime/actionKeymap";
import type { ActionContext } from "../../runtime/actionTypes";
import {
  buildShortcutRunEntries,
  keymapActionDefaults,
  toNshKeymapOverrides,
  type ShortcutRunEntry,
} from "./canonicalMap";
import type { Keymap } from "./keymapRules";

/**
 * The live keyboard binding, as the store sees it. The store depends on this
 * interface, never on `nsh`, so its tests inject a recording stand-in and no
 * global keymap binding leaks between suites.
 */
export interface KeymapBindingPort {
  /** Bind this effective map for `ctx` (replacing whatever was bound). */
  bind(ctx: ActionContext, effective: Keymap): void;
  /** Remove every binding this port made (idempotent). */
  unbind(): void;
  /** Re-bind the last map passed to `bind` (after a recording session). */
  resume(): void;
  /** Whether any keystroke is bound. */
  isBound(): boolean;
  /** How many keystrokes are bound (manifest + extras). */
  size(): number;
}

/**
 * Binds the keyboard half of an effective map plus the run entries, and
 * answers one disposer that removes all of it. `bindActionKeymap` already
 * unbinds the previous action keymap, so calling this twice never doubles a
 * keystroke.
 */
export function bindShortcutEntries(
  ctx: ActionContext,
  entries: readonly ShortcutRunEntry[],
  overrides: Record<string, string[]>,
): () => void {
  const unbindManifest = bindActionKeymap(ctx, { overrides });
  const unbinds: (() => void)[] = [];

  for (const entry of entries) {
    for (const keystroke of entry.keystrokes) {
      try {
        unbinds.push(
          keymap.bind(keystroke, () => entry.run(), {
            when: "notEditing",
            repeat: entry.repeat === true,
          }),
        );
      } catch (error) {
        console.error(`keymap: ${entry.id} (${keystroke}) was not bound:`, error);
      }
    }
  }

  return () => {
    for (const unbind of unbinds.reverse()) unbind();
    unbindManifest();
  };
}

/** The production port: `bindShortcutEntries` over NSH's real `keymap`. */
export function createKeymapBindingPort(
  options: { reopenClosedVideo?: () => void } = {},
): KeymapBindingPort {
  let unbindAll: (() => void) | null = null;
  let entryCount = 0;
  let last: { ctx: ActionContext; effective: Keymap } | null = null;

  const port: KeymapBindingPort = {
    bind(ctx, effective) {
      port.unbind();
      last = { ctx, effective };
      const entries = buildShortcutRunEntries({
        effective,
        defaults: keymapActionDefaults(),
        dispatchContext: () => ctx,
        reopenClosedVideo: options.reopenClosedVideo,
      });
      entryCount = entries.reduce((sum, entry) => sum + entry.keystrokes.length, 0);
      unbindAll = bindShortcutEntries(ctx, entries, toNshKeymapOverrides(effective));
    },
    unbind() {
      if (unbindAll !== null) unbindAll();
      unbindAll = null;
      entryCount = 0;
    },
    resume() {
      if (last !== null) port.bind(last.ctx, last.effective);
    },
    isBound: () => unbindAll !== null && actionKeymapSize() + entryCount > 0,
    size: () => (unbindAll === null ? 0 : actionKeymapSize() + entryCount),
  };

  return port;
}
