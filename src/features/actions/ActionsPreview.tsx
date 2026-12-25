// Entry for the P1.7 verification screen (issue #13). `nsh test` opens this
// file through `ActionsPreview.tsx`; it has no production role (`App.tsx`
// stays the app's entry). The shell mounts `ActionRoot` instead — see
// `ActionRoot.tsx` for the integration contract.
import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { ActionRoot } from "./ActionRoot";
import { ActionsProbe, previewActionContext } from "./ActionsProbe";

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <ActionRoot ctx={previewActionContext}>
        <ActionsProbe />
      </ActionRoot>
    </View>
  </Window>
));
