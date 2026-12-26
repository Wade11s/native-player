// The localized menu's headless test screen (P3.4, issue #28).
//
// It mounts P1.7's real action probe (fixture cells, recording engine and
// intents, diagnostics lines) with the localized `ActionContext`:
//
// - `<LocalizedApplicationMenuHost>` installs the menu bar once, from the
//   localized context (the effect inside `installApplicationMenu` reads `t` and
//   so rebuilds on a language switch, under the same owner);
// - one extra cell target opens a **context menu** built by
//   `showCellContextMenu` with the localized context, which is what a test can
//   read (`app.menu()`) and choose from (`app.chooseMenuItem`).
//
// Buttons switch the language inside the app's own JS surface (each surface has
// its own dictionary and locale, `nsh-core` `i18n`), five times back and forth
// in the test, so a leaked menu owner would show as a double dispatch.

import { mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { showCellContextMenu } from "../../runtime/actionMenus";
import { Button } from "../../ui";
import { ActionsProbe, previewActionContext } from "../actions/ActionsProbe";
import { applyLanguageSetting } from "./runtime";
import { createLocalizedActionContext, initializeI18n, LocalizedApplicationMenuHost } from "./index";

function Screen() {
  initializeI18n();
  const localized = createLocalizedActionContext(previewActionContext);

  return (
    <View class="flex-1 flex-col gap-2 bg-background">
      <LocalizedApplicationMenuHost baseContext={previewActionContext} />

      <View class="flex-row flex-wrap gap-1 p-1">
        <Button size="sm" testID="menu-lang-de" onPress={() => applyLanguageSetting("de_DE")}>
          <Text>de</Text>
        </Button>
        <Button size="sm" testID="menu-lang-ja" onPress={() => applyLanguageSetting("ja_JP")}>
          <Text>ja</Text>
        </Button>
        <Button size="sm" testID="menu-lang-fr" onPress={() => applyLanguageSetting("fr_FR")}>
          <Text>fr</Text>
        </Button>
        <Button size="sm" testID="menu-lang-en" onPress={() => applyLanguageSetting("en_US")}>
          <Text>en</Text>
        </Button>
      </View>

      <View
        testID="ctx-target"
        class="h-16 w-48 bg-popover"
        onContextMenu={(event) => showCellContextMenu("a", event.pagePosition, localized)}
      >
        <Text class="text-sm text-foreground">cell A context menu</Text>
      </View>

      <ActionsProbe />
    </View>
  );
}

mount(() => (
  <Window id="main">
    <Screen />
  </Window>
));
