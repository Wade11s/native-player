// The i18n feature beside issue #15's Settings dialog (P3.4, issue #28).
//
// It mounts the real Settings dialog over the real settings controller (an
// in-memory port, so no `settings.json` is written) in its own window, and this
// build's language selector in another: a dialog is modal to its window's root,
// so two windows let a test press the selector while the dialog is open — the
// same independence the shell has when it shows the dialog as its own window.
//
// The test proves the dialog's own labels follow a language switch made through
// the selector, and that `player/language` is what the store holds — with no
// edit to `src/features/settings/`.
//
// `applyLocale` is `applyLocaleTag`: the controller passes a BCP 47 tag (or
// `null` for the system choice), which is exactly what `nsh/i18n` takes.

import { locale, mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { createSettingsController, SettingsDialog } from "../settings";
import { createMemorySettingsPort } from "../settings/memoryPorts";
import { LanguageSelector } from "./LanguageSelector";
import { applyLocaleTag, initializeI18n } from "./runtime";

/** The in-memory store the controller writes (no user file is touched). */
const memory = createMemorySettingsPort();

/** The real controller over it; `applyLocale` is this feature's seam. */
const controller = createSettingsController({
  port: memory.port,
  dataDir: "i18n-settings-preview",
  debounceMs: 0,
  applyLocale: applyLocaleTag,
});

/** Whether the dialog shows. */
const open = signal(true);

/** The window with the selector and the diagnostics. */
function ControlSurface() {
  initializeI18n();
  return (
    <View class="flex-1 gap-3 bg-background p-4">
      <View class="flex-row gap-2">
        <Text testID="diag-language">{`language=${controller.text("player/language")}`}</Text>
        <Text testID="diag-locale">{`locale=${locale()}`}</Text>
      </View>

      <LanguageSelector
        value={controller.text("player/language")}
        onChange={({ value }) => controller.set("player/language", value)}
        class="w-96"
        testID="i18n-settings-language"
      />
    </View>
  );
}

/** The window with the real Settings dialog. */
function SettingsSurface() {
  return (
    <View class="flex-1 bg-background">
      <SettingsDialog
        open={open()}
        onOpenChange={({ open: next }) => open.set(next)}
        controller={controller}
        testID="i18n-settings-dialog"
      />
    </View>
  );
}

mount(() => (
  <>
    <Window id="main" defaultSize={{ width: 640, height: 320 }}>
      <ControlSurface />
    </Window>
    <Window id="settings" defaultSize={{ width: 900, height: 760 }}>
      <SettingsSurface />
    </Window>
  </>
));
