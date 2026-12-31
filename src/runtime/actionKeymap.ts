// The keyboard bindings of the action registry (P1.7, issue #13).
//
// One owner per keystroke: the transport/video/audio/grid shortcuts are bound
// here with `keymap.bind`, never dispatched by the application menu item that
// also shows them. P0.4 measured NSH 0.10.1's precedence on the macOS host
// (`docs/spike/p0.4-input-and-overlay.md` §5): the keymap handler wins
// (`key=1 menu=0`), so a menu item's `shortcut` is a display hint and a
// second execution path never runs.
//
// Every binding:
//
// - calls `dispatchAction`, so the disabled guard runs for shortcuts too;
// - uses `when: "notEditing"`, so typing a space in an `Input`/`Field` types a
//   space and never pauses the Active Cell;
// - uses `repeat: true` for the continuous seek/volume/rate keys, which lets
//   the platform's own key auto-repeat fire the action again (the default is
//   once per press; NSH generates the repeats while the key is held).
//
// `bindActionKeymap` returns its own unbind function and also remembers the
// last bindings, so a test's `finally` (or a component's `cleanup`) can call
// `unbindAllActionKeymaps()` and leave no binding behind in the shared test
// process. Rebinding (a persisted keymap change, P3.3) unbinds the previous
// set first.

import { keymap } from "nsh";
import { actionById, dispatchAction, keymappedActions } from "./actions";
import type { ActionContext } from "./actionTypes";

/** One effective binding. */
export interface ActionKeyBinding {
  /** The action it runs. */
  actionId: string;
  /** The NSH keystroke (`"mod+right"`, `"space"`). */
  keystroke: string;
  /** Fire on the auto-repeats of a held key. */
  repeat: boolean;
}

/** A user keymap's overrides, keyed by action id (P3.3 fills it). */
export type KeymapOverrides = Record<string, string[] | undefined>;

/** The bindings the unbind function removes (module scope: one app). */
let activeUnbinds: (() => void)[] = [];

/**
 * The effective bindings: every keymap-owned default, overlaid with the
 * user's overrides by action id (or by upstream action name, which is how an
 * older settings JSON may carry them). An override to an empty list clears
 * the action's keys.
 */
export function effectiveBindings(overrides: KeymapOverrides = {}): ActionKeyBinding[] {
  const bindings: ActionKeyBinding[] = [];

  for (const def of keymappedActions()) {
    const custom = overrides[def.id] ?? (def.upstreamKey === undefined ? undefined : overrides[def.upstreamKey]);
    const keystrokes = custom ?? (def.defaultKey === undefined ? [] : [def.defaultKey]);

    for (const keystroke of keystrokes) {
      bindings.push({
        actionId: def.id,
        keystroke,
        repeat: def.repeat === true,
      });
    }
  }

  return bindings;
}

/** The default bindings as `actionId → keystrokes`. */
export function defaultKeyBindings(): Record<string, string[]> {
  const map: Record<string, string[]> = {};
  for (const binding of effectiveBindings()) {
    map[binding.actionId] = [...(map[binding.actionId] ?? []), binding.keystroke];
  }
  return map;
}

/**
 * Binds every effective key to its action. Call once from a component body
 * (the shell's `ActionRoot`) and keep the returned unbind for teardown.
 *
 * A keystroke NSH rejects (a malformed persisted override) is logged and
 * skipped, never silently rebound to something else; the defaults all pass
 * `keymap.bind` (proven by `Actions.test.tsx`).
 */
export function bindActionKeymap(
  ctx: ActionContext,
  options: { overrides?: KeymapOverrides } = {},
): () => void {
  unbindAllActionKeymaps();

  const unbinds: (() => void)[] = [];

  for (const binding of effectiveBindings(options.overrides)) {
    if (actionById(binding.actionId) === undefined) continue;

    try {
      const unbind = keymap.bind(
        binding.keystroke,
        () => {
          dispatchAction(binding.actionId, ctx);
        },
        {
          when: "notEditing",
          repeat: binding.repeat,
          ...(binding.keystroke.toLowerCase() === "space"
            ? { overFocused: "pointer" as const }
            : {}),
        },
      );
      unbinds.push(unbind);
    } catch (error) {
      console.error(`keymap: ${binding.actionId} (${binding.keystroke}) was not bound:`, error);
    }
  }

  activeUnbinds = unbinds;
  return unbindAllActionKeymaps;
}

/** Removes every binding this module made (idempotent). */
export function unbindAllActionKeymaps(): void {
  for (const unbind of activeUnbinds) unbind();
  activeUnbinds = [];
}

/** Whether any binding is live (a test asserts cleanup). */
export function isActionKeymapBound(): boolean {
  return activeUnbinds.length > 0;
}

/** How many bindings are live (the app binds every manifest default). */
export function actionKeymapSize(): number {
  return activeUnbinds.length;
}

/**
 * `keymap.label(keystroke)` — macOS symbols (`"⌘S"`, `"⇧⌘O"`). The menu bar's
 * `shortcut` field takes the NSH keystroke and formats it the same way; this
 * wrapper exists for hints outside menus (About/help text, technical
 * documentation) and for the test that pins the exact format.
 */
export function keystrokeLabel(keystroke: string): string {
  return keymap.label(keystroke);
}
