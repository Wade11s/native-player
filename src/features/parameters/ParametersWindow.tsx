// The Parameters inspector's production window wrapper (P2.2, issue #17).
//
// A non-modal `Window` of kind `panel` (SPEC §9.8): a floating inspector the
// user can keep beside the grid while the video plays. The shell mounts it
// inside `If when={controller.view().isOpen}`, which opens and closes the
// window without ever rendering a second one (see ADR `0013` for the exact
// snippet). Tests render `ParametersPanelContent` directly instead, so no test
// opens a native window.
//
// The panel's content is the same component in both places; this file only
// gives it the window chrome.

import { Window } from "nsh/desktop";
import { PARAMETERS_LABELS as L } from "./labels";
import { ParametersPanelContent } from "./ParametersPanelContent";
import type { ParametersController } from "./parametersController";

/** The app's Parameters window: 720 × 560, resizable, floating over the grid. */
export function ParametersWindow(props: { controller: ParametersController }) {
  return (
    <Window
      id="parameters"
      kind="panel"
      title={L.title}
      defaultSize={{ width: 720, height: 560 }}
      resizable
    >
      <ParametersPanelContent controller={props.controller} />
    </Window>
  );
}
