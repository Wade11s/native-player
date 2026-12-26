// The Settings → General language section the shell mounts (P3.4, issue #28).
//
// Issue #15's `SettingsDialog` renders its own language `Select` from
// `languageOptions()` (the bundled `locales/` tags). This section is the
// richer replacement the shell can mount above or instead of that row: the same
// controlled value, plus each language's progress and the translator credits,
// without editing `src/features/settings/` (ADR `0021` records the wiring).

import type { JSX } from "nsh";
import { signal, Text, View } from "nsh";

import { Button } from "../../ui";
import { LanguageSelector } from "./LanguageSelector";
import { TranslationsCredits } from "./TranslationsCredits";
import type { I18nController } from "./runtime";
import { ensureI18nInitialized } from "./runtime";
import { tSource } from "./t";

/** Props of `<I18nSettingsSection>`. */
export interface I18nSettingsSectionProps {
  /** The controller that applies the language (the shell's owner). */
  controller?: I18nController;
  /** The `player/language` value, when the caller owns it instead. */
  value?: string;
  /** The user chose a language (with `value`). */
  onChange?: (event: { value: string }) => void;
  /** Open a URL (the credits' Crowdin link); the shell calls `openUrl`. */
  onOpenUrl?: (url: string) => void;
  /** A stable id for tests. */
  testID?: string;
}

/**
 * The language row and the credits' entrance, as one section.
 *
 * The credits' open state is local to the section (a dialog the section owns);
 * the language itself stays controlled by the caller.
 */
export function I18nSettingsSection(props: I18nSettingsSectionProps): JSX.Element {
  ensureI18nInitialized();
  const creditsOpen = signal(false);

  return (
    <View testID={props.testID ?? "i18n-settings-section"} class="gap-3">
      <View class="flex-row items-end justify-between gap-3">
        {props.controller === undefined ? (
          <LanguageSelector value={props.value} onChange={props.onChange} class="flex-1" />
        ) : (
          <LanguageSelector controller={props.controller} class="flex-1" />
        )}
        <Button
          size="sm"
          variant="outline"
          accessibilityLabel={tSource("Translations and credits")}
          onPress={() => creditsOpen.set(true)}
        >
          <Text>{tSource("Credits…")}</Text>
        </Button>
      </View>

      <TranslationsCredits
        open={creditsOpen()}
        onOpenChange={(event) => creditsOpen.set(event.open)}
        onOpenUrl={props.onOpenUrl}
      />
    </View>
  );
}
