// Entry for the P0.4 verification screen (issue #5). `nsh test` opens this
// file; it is never run with `nsh run` (the spike has no production UI role —
// `App.tsx` stays the app's entry). See `SpikeScreen.tsx` for what it proves.
import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { SpikeScreen } from "./SpikeScreen";

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <SpikeScreen />
    </View>
  </Window>
));
