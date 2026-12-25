// The Settings dialog's headless test screen (P1.9, issue #15).
//
// The dialog itself is opened by the shell; this screen is the harness the
// pure-headless `nsh test` run drives (`SettingsDialog.test.tsx`), exactly as
// `src/ui/gallery.tsx` is the harness for the controls:
//
// - an in-memory settings port (`./memoryPorts.ts`), so no `settings.json` is
//   ever written and each run starts from the same defaults;
// - the real `settingsController` (signal, debounce, rollback);
// - the real `SettingsDialog`, in both scopes;
// - diagnostic lines a test reads to see the controller's state.
//
// The color scheme is **recorded**, never applied: `setColorScheme` is
// app-scoped and allowed, but a test has no reason to repaint the app. The
// locale is applied for real (`applyLocale`), because the runtime switch is the
// behaviour under test; the test restores `en-US` in its `finally`.

import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";

import { SettingsDialog, type PlaylistScopedSettings } from "./SettingsDialog";
import { applyLocale } from "./i18n";
import { createMemorySettingsPort } from "./memoryPorts";
import { createSettingsController } from "./settingsController";
import type { SettingsPatch } from "./types";

/** What the last writes did, as the test reads it. */
const notices = signal<string[]>([]);

/** The appearance the controller asked for (recorded, never applied). */
const scheme = signal("system");

/** Whether the dialog is open. */
const open = signal(false);

/** Which scope the dialog is in. */
const scope = signal<"global" | "playlist">("global");

/** The playlist's own overrides, for the playlist-scoped dialog. */
const overrides = signal<SettingsPatch>({ "video_defaults/rate": 2 });

/**
 * The store this preview writes. In memory on purpose: the harness must never
 * touch the user's `settings.json`, and a test reads the controller's own
 * published state through the diagnostics below. The native store's persistence
 * is proved by `cargo test` (`Store`), and the bridge's JSON translation by
 * `settingsBridge.test.ts`.
 */
const memory = createMemorySettingsPort();

/** The controller over the in-memory store, created once per process. */
const controller = createSettingsController({
  port: memory.port,
  dataDir: "settings-preview",
  // The dialog's close flushes; a zero debounce keeps the diagnostic lines in
  // step without a test having to wait 300 ms.
  debounceMs: 0,
  notify: ({ kind, message }) => notices.set([...notices(), `${kind}: ${message}`]),
  applyColorScheme: (next) => scheme.set(next),
  applyLocale,
});

/** The playlist session's override surface, over a signal. */
const playlist: PlaylistScopedSettings = {
  isOverridden: (key) => key in overrides(),
  overrideValue: (key) => overrides()[key],
  setOverride: (key, value) => overrides.set({ ...overrides(), [key]: value }),
  resetOverride: (key) => {
    const next: SettingsPatch = { ...overrides() };
    delete next[key];
    overrides.set(next);
  },
};

function SettingsPreview() {
  return (
    <Window id="settings-preview" title="Settings preview" defaultSize={{ width: 900, height: 720 }}>
      <View class="flex-1 gap-3 bg-background p-6">
        <View class="flex-row gap-2">
          <Text
            testID="open-global"
            class="rounded-(--radius) border border-input px-3 py-1.5 text-sm text-foreground"
            onPress={() => {
              scope.set("global");
              open.set(true);
            }}
          >
            Open settings
          </Text>
          <Text
            testID="open-playlist"
            class="rounded-(--radius) border border-input px-3 py-1.5 text-sm text-foreground"
            onPress={() => {
              scope.set("playlist");
              open.set(true);
            }}
          >
            Playlist settings
          </Text>
        </View>

        {/* Diagnostics: what the controller holds, so a press can be proved. */}
        <Text testID="diag-language">{`language=${controller.text("player/language")}`}</Text>
        <Text testID="diag-scheme">{`scheme=${scheme()}`}</Text>
        <Text testID="diag-rate">{`rate=${String(controller.value("video_defaults/rate"))}`}</Text>
        <Text testID="diag-unsaved">{`unsaved=${controller.text("playlist/unsaved_changes")}`}</Text>
        <Text testID="diag-overrides">{`overrides=${JSON.stringify(overrides())}`}</Text>
        <Text testID="diag-settings">{`settings=${JSON.stringify({
          rate: controller.value("video_defaults/rate"),
          volume: controller.value("video_defaults/volume"),
          volumeMax: controller.value("video_defaults/volume_max"),
          muted: controller.value("video_defaults/muted"),
          unsaved: controller.value("playlist/unsaved_changes"),
          savePosition: controller.value("playlist/save_position"),
          language: controller.value("player/language"),
        })}`}</Text>
        <Text testID="diag-notices">{`notices=${notices().join("|")}`}</Text>

        <SettingsDialog
          open={open()}
          onOpenChange={({ open: next }) => open.set(next)}
          controller={controller}
          scope={scope()}
          playlist={playlist}
        />
      </View>
    </Window>
  );
}

mount(SettingsPreview);
