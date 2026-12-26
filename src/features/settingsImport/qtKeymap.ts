// Converting GridPlayer's Qt shortcut strings to NativePlayer's keystrokes
// (P2.9, issue #24).
//
// The conversion rule itself has **one** implementation: [`toNshKeystroke`] in
// `src/runtime/actionTypes.ts` (P1.7). This file never re-implements it; it
// only applies it to a legacy keymap, matches the legacy English action names to
// this build's manifest and reports everything it had to drop.
//
// # The macOS Qt modifier pitfall, settled
//
// Upstream stores `QKeySequence.toString()` — Qt's **portable** text
// (`utils/keymap.py`, `models/keymap_overrides.py`). On macOS Qt's portable
// `Ctrl` is the **Command** key (a real PyQt6 probe prints `Ctrl+Shift+O` in
// portable text and `⇧⌘O` in native text), and portable `Meta` is **Control**
// (`⌃K`). `toNshKeystroke`'s `QT_MODIFIERS` already follows that
// (`Ctrl → mod`, `Meta → ctrl`), so an imported `Ctrl+O` triggers on ⌘O, which
// is what the GridPlayer user pressed. Running `keymap.bind` on the result in a
// headless test proves NSH accepts it.
//
// # What is dropped, and why it is reported
//
// - a legacy action this build's manifest does not have (including `[ALL]`
//   variants: P1.7 has no all-cells duplicates);
// - a mouse sequence (`Click`, `Double Click`, `Wheel-Up`, `Middle-Drag`,
//   `Back-Drag`, `Ctrl+Back-Drag`, `Hold Shift`): upstream keeps those in the
//   same map, but they are not keystrokes and NSH's keymap binds keys only;
// - a gesture id (`gesture:pan`): this build has no pointer-gesture keymap;
// - an action with no keymap entry point yet (`View Mode Fill`, a menu-only
//   action): its override is **stored** in `player/keymap` but cannot fire
//   until that action is keymap-owned, so the summary says so instead of
//   pretending the key works;
// - a shortcut `toNshKeystroke` refuses (an empty string, an unknown modifier).
//
// An override to an empty list is kept: upstream's "this action has no keys"
// must survive the import, or the default would come back.

import {
  ACTIONS,
  keymappedActions,
  menuKeyActions,
  type ActionDef,
} from "../../runtime/actions";
import { effectiveBindings } from "../../runtime/actionKeymap";
import { toNshKeystroke } from "../../runtime/actionTypes";
import type { LegacyDroppedBinding, LegacyKeymapConversion } from "./types";

/** Upstream's mouse sequence names (`utils/keymap.py:103-141`). */
const MOUSE_SEQUENCE = [
  /^(?:Double )?Click$/,
  /^(?:Right|Middle|Back|Forward|Task)-Click$/,
  /^Click-\d+$/,
  /^Wheel-(?:Up|Down|Left|Right)$/,
  // Upstream derives the drag names from the click map by replacing `Click`
  // with `Drag`, so every button prefix has a drag form too (review L2).
  /^(?:Right|Middle|Back|Forward|Task)-Drag$/,
  /^Drag$/,
  /^Drag-\d+$/,
  /^Hold (?:Shift|Ctrl|Alt)$/,
];

/** Upstream's `MouseSequence` modifiers (`utils/keymap.py:96-102`). */
const MOUSE_MODIFIERS = new Set(["Shift", "Ctrl", "Alt", "Meta"]);

/**
 * Whether a legacy shortcut string names a mouse sequence, not a key.
 *
 * Upstream's `MouseSequence` takes `*modifiers, button` out of the `+`-split
 * string, so `Ctrl+Back-Drag` is the same sequence as `Back-Drag`; the
 * modifiers are stripped here for the same reason, and only when something is
 * left after them (`Ctrl` alone is not a mouse sequence).
 */
function isMouseSequence(shortcut: string): boolean {
  const parts = shortcut.trim().split("+");
  while (parts.length > 1 && MOUSE_MODIFIERS.has(parts[0] ?? "")) parts.shift();

  const name = parts.join("+");
  return MOUSE_SEQUENCE.some((pattern) => pattern.test(name));
}

/** How one legacy action resolves against this build's manifest. */
type Target = "action" | "unknown" | "gesture";

/**
 * Convert a legacy `player/keymap` map (`action name → Qt shortcuts`).
 *
 * `catalog` is injectable so a unit test can use a tiny manifest; the app
 * passes the real [`ACTIONS`].
 */
export function convertLegacyKeymap(
  legacy: Record<string, unknown>,
  options: { catalog?: readonly ActionDef[] } = {},
): LegacyKeymapConversion {
  const catalog = options.catalog ?? ACTIONS;
  const byId = new Map<string, ActionDef>(catalog.map((action) => [action.id, action]));
  const byUpstream = new Map<string, ActionDef>();

  for (const action of catalog) {
    if (action.upstreamKey !== undefined && !byUpstream.has(action.upstreamKey)) {
      byUpstream.set(action.upstreamKey, action);
    }
  }

  const boundIds = new Set(keymappedActions().map((action) => action.id));
  const overrides: Record<string, string[]> = {};
  const unknown = new Map<string, number>();
  const unbound = new Map<string, number>();
  const mouse = new Map<string, number>();
  const gestures = new Map<string, number>();
  const nonStrings = new Map<string, number>();
  const unparseable: LegacyKeymapConversion["unparseable"] = [];
  let imported = 0;

  const bump = (map: Map<string, number>, key: string, count = 1) => {
    map.set(key, (map.get(key) ?? 0) + count);
  };

  const resolve = (name: string): Target => {
    if (name.startsWith("gesture:")) return "gesture";
    return byId.has(name) || byUpstream.has(name) ? "action" : "unknown";
  };

  // The legacy map comes from Rust's sorted `BTreeMap`, so iteration is stable.
  for (const [name, raw] of Object.entries(legacy)) {
    const target = resolve(name);

    if (target === "gesture") {
      bump(gestures, name, Array.isArray(raw) ? raw.length : 1);
      continue;
    }

    if (target === "unknown") {
      bump(unknown, name, Array.isArray(raw) ? raw.length : 1);
      continue;
    }

    const shortcuts: unknown[] = Array.isArray(raw) ? raw : [raw];
    const action = byId.get(name) ?? byUpstream.get(name);

    // An empty legacy list means "this action has no keys": keep the clearing
    // override (or the action's default would come back on import).
    if (shortcuts.length === 0 && action !== undefined) {
      overrides[action.id] = overrides[action.id] ?? [];
      continue;
    }

    for (const shortcut of shortcuts) {
      if (typeof shortcut !== "string") {
        bump(nonStrings, name);
        continue;
      }

      if (shortcut.trim() === "") {
        unparseable.push({ action: name, shortcut, error: "an empty shortcut is not a keystroke" });
        continue;
      }

      if (isMouseSequence(shortcut)) {
        bump(mouse, name);
        continue;
      }

      let keystroke: string;
      try {
        keystroke = toNshKeystroke(shortcut);
      } catch (error) {
        // Only the normalizer's own refusal is expected here. Anything else is
        // a bug and must surface, not be swallowed into the report.
        if (!(error instanceof TypeError)) throw error;
        unparseable.push({ action: name, shortcut, error: error.message });
        continue;
      }

      if (action === undefined) continue; // cannot happen after `resolve`

      if (!boundIds.has(action.id)) bump(unbound, name);

      const bindings = overrides[action.id] ?? [];
      if (!bindings.includes(keystroke)) {
        bindings.push(keystroke);
        imported += 1;
      }
      overrides[action.id] = bindings;
    }
  }

  const toBindings = (map: Map<string, number>): LegacyDroppedBinding[] =>
    [...map.entries()]
      .map(([action, count]) => ({ action, count }))
      .sort((left, right) => left.action.localeCompare(right.action));

  return {
    overrides,
    imported,
    unknownActions: toBindings(unknown),
    mouseSequences: toBindings(mouse),
    gestures: toBindings(gestures),
    unparseable,
    nonStrings: toBindings(nonStrings),
    storedUnbound: toBindings(unbound),
    collisions: collisionsOf(overrides),
  };
}

/**
 * The keystrokes where two actions would answer the same key after the import.
 *
 * The defaults are included, because an imported shortcut that shadows another
 * action's default is exactly the surprise the summary must show. Only a group
 * with at least one **imported** action is reported, so the manifest's own
 * (deliberate) shared defaults never produce noise.
 *
 * Policy: the overrides are kept. The user's own binding wins over another
 * action's default in `effectiveBindings`, the imported keystroke still fires,
 * and the summary lists every collision so nothing is silent.
 */
function collisionsOf(overrides: Record<string, string[]>): LegacyKeymapConversion["collisions"] {
  const byKeystroke = new Map<string, Set<string>>();

  for (const binding of effectiveBindings(overrides)) {
    const actions = byKeystroke.get(binding.keystroke) ?? new Set<string>();
    actions.add(binding.actionId);
    byKeystroke.set(binding.keystroke, actions);
  }

  // The application menu owns its own shortcuts (`keyOwner: "menu"`): those
  // never go through `effectiveBindings`, but a key the user imports that the
  // menu already claims still collides in the running app.
  for (const action of menuKeyActions()) {
    if (action.defaultKey === undefined) continue;
    const actions = byKeystroke.get(action.defaultKey) ?? new Set<string>();
    actions.add(action.id);
    byKeystroke.set(action.defaultKey, actions);
  }

  // An override for an action the keymap does not bind yet still claims its
  // key, so include it when it shares one with a bound action.
  const bound = new Set(effectiveBindings(overrides).map((binding) => binding.actionId));
  for (const [actionId, keystrokes] of Object.entries(overrides)) {
    if (bound.has(actionId)) continue;
    for (const keystroke of keystrokes) {
      const actions = byKeystroke.get(keystroke) ?? new Set<string>();
      actions.add(actionId);
      byKeystroke.set(keystroke, actions);
    }
  }

  return [...byKeystroke.entries()]
    .filter(([, actions]) => actions.size > 1 && [...actions].some((id) => id in overrides))
    .map(([keystroke, actions]) => ({
      keystroke,
      actionIds: [...actions].sort(),
    }))
    .sort((left, right) => left.keystroke.localeCompare(right.keystroke));
}
