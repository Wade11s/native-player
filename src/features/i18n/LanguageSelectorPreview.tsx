// The language selector's headless test screen (P3.4, issue #28).
//
// The selector and one translated label, nothing else: the reactive tests read
// it when a selector interaction (not a button) is what changes the language, so
// the mount-item count of the label's own screen is not disturbed by a select's
// list rebuild.

import { locale, mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { initializeI18n, type I18nController, createI18nController } from "./runtime";
import { LanguageSelector } from "./LanguageSelector";
import { tSource } from "./t";

/** The controller the selector drives (`setLocale` on a choice). */
const controller: I18nController = createI18nController("en_US");

function Screen() {
  initializeI18n();
  return (
    <View class="flex-1 gap-2 bg-background p-4">
      <Text testID="label-mute">{tSource("Mute")}</Text>
      <Text testID="diag-locale">{`locale=${locale()}`}</Text>
      <LanguageSelector controller={controller} testID="lang-selector" />
    </View>
  );
}

mount(() => (
  <Window id="main">
    <Screen />
  </Window>
));
