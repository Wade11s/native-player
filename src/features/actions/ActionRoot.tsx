// The production mount point of the action registry (P1.7, issue #13).
//
// The shell mounts it once, around the grid:
//
// ```tsx
// const ctx: ActionContext = {
//   state: actionStateSnapshot,          // the store the shell mirrors
//   engine: engineActionAdapter,          // wraps engineCommands
//   intents: shellIntents,                // Panel / intakeStore / Window / settings
// };
//
// <ActionRoot ctx={ctx}>
//   <Grid … />
// </ActionRoot>
// ```
//
// `ActionRoot` installs the macOS application menu (inside an `effect`, so
// checkmarks and disabled items follow the store) and binds the keyboard
// keymap. Its cleanup restores the platform's menu and removes every
// binding, so nothing survives the component: a hot update, a test teardown
// or a second app in the same test process all start clean.
//
// The shell's `ActionContext` is deliberately *not* created here: the
// injected intents open panels, dialogs and windows, and only the shell may
// decide how (ADR `0011`). This component stays testable and side-effect
// free apart from the menu and keymap it owns.

import type { JSX } from "nsh";
import { cleanup } from "nsh";
import { bindActionKeymap } from "../../runtime/actionKeymap";
import { installApplicationMenu } from "../../runtime/actionMenus";
import type { ActionContext } from "../../runtime/actionTypes";

/** What the shell passes `ActionRoot`. */
export interface ActionRootProps {
  /** The injected snapshot, engine commands and UI intents. */
  ctx: ActionContext;
  /** A persisted keymap's overrides (P3.3; empty until then). */
  keymapOverrides?: Record<string, string[] | undefined>;
  /** The app's content. */
  children?: JSX.Element;
}

/**
 * Installs the app menu and the keyboard keymap for the life of the mounted
 * component, then renders the shell's content. Mount it above the grid and
 * below the shell's own state wiring.
 */
export function ActionRoot(props: ActionRootProps) {
  installApplicationMenu(props.ctx);

  const unbind = bindActionKeymap(props.ctx, { overrides: props.keymapOverrides });
  cleanup(unbind);

  return <>{props.children}</>;
}
