// The menu seam (P3.4, issue #28) over P1.7's action registry.
//
// `src/runtime/actionTypes.ts` defines `ActionContext.translate` as "a
// translation function applied to English source strings at render time", and
// `src/runtime/actionMenus.ts` builds every menu label through it
// (`menuItemFor` → `titleAtRender`). Nothing in `src/runtime/` changes: this
// module supplies the real function and mounts the menu once.
//
// The owner lifetime matters: `installApplicationMenu` runs
// `effect(() => Menu.setApplicationMenu(buildApplicationMenuItems(...)))` and a
// `cleanup` that clears it. The effect re-runs when a signal it read changes —
// and `ctx.translate` reads `locale()` through `tSource`/`t`, so a
// `setLocale` rebuilds the menu under the same owner, with no leaked handlers.
// `<LocalizedApplicationMenuHost>` is therefore mounted **once** per window.

import type { JSX } from "nsh";

import { installApplicationMenu } from "../../runtime/actionMenus";
import { titleAtRender, type ActionDef } from "../../runtime/actions";
import type {
  ActionContext,
  ActionContextState,
  CellActionState,
} from "../../runtime/actionTypes";
import { ensureI18nInitialized } from "./runtime";
import { tSource } from "./t";

/** The `translate` function menu labels go through. */
export function localizedTitle(source: string): string {
  return tSource(source);
}

/**
 * The base context with the app's translation of source strings.
 *
 * Everything else passes through: the snapshot, the engine commands, the
 * shell's intents and `observe` are the same objects, so a menu item still
 * dispatches its original `def.id` exactly once (only the label is localized).
 */
export function createLocalizedActionContext(base: ActionContext): ActionContext {
  return { ...base, translate: localizedTitle };
}

/** The title a keymap editor or a menu row shows for an action, localized. */
export function localizedActionTitle(
  def: ActionDef,
  state: ActionContextState,
  targetCell?: CellActionState,
): string {
  return titleAtRender(def, state, targetCell, localizedTitle);
}

/** Props of `<LocalizedApplicationMenuHost>`. */
export interface LocalizedApplicationMenuHostProps {
  /** The shell's context (state, engine, intents, observe). */
  baseContext: ActionContext;
}

/**
 * Installs the application menu with localized labels.
 *
 * Mount it once, at the root of the window's view tree: calling
 * `installApplicationMenu` twice would set the menu from two competing
 * effects. The catalogs are merged here (idempotently) so a shell that only
 * mounts this component still shows translated menus.
 */
export function LocalizedApplicationMenuHost(
  props: LocalizedApplicationMenuHostProps,
): JSX.Element {
  ensureI18nInitialized();
  installApplicationMenu(createLocalizedActionContext(props.baseContext));
  return null;
}
