// The language selector (P3.4, issue #28).
//
// It lists the system choice, English and the 18 languages GridPlayer's
// community translated, each by its own name and its English name, with the
// share people checked on Crowdin and the share AI translated (upstream's
// transparency model). No flag emoji: the issue forbids them as icons, and a
// country flag would be wrong for most languages anyway.
//
// Controlled or driven by the controller: a shell that already owns an
// `I18nController` passes it, a test passes `value`/`onChange`. Every label is
// built inside the render through `tSource`, so switching the language
// re-renders the rows the strings are read in.

import type { JSX } from "nsh";
import { Text, View } from "nsh";

import { Select } from "../../ui";
import type { I18nController } from "./runtime";
import { ensureI18nInitialized, languageChoices, type LanguageChoice } from "./runtime";
import { tSource } from "./t";

/** Props of `<LanguageSelector>`. */
export interface LanguageSelectorProps {
  /** The controller that applies the choice (the shell's owner). */
  controller?: I18nController;
  /** The `player/language` value, when the caller owns it instead. */
  value?: string;
  /** The user chose a value (with `value`; the app sets it back). */
  onChange?: (event: { value: string }) => void;
  /** A stable id for tests. */
  testID?: string;
  /** The caller's layout classes. */
  class?: string;
  /** Show the checked/AI shares beside each language (default: yes). */
  showProgress?: boolean;
}

/** One choice's visible title. */
export function languageChoiceTitle(choice: LanguageChoice, showProgress: boolean): string {
  if (choice.tag === null) return tSource("System language");
  // A language whose own name is its English name shows it once.
  const names =
    choice.nativeName === choice.englishName
      ? choice.englishName
      : `${choice.nativeName} — ${choice.englishName}`;
  if (!showProgress) return names;
  return `${names} · ${choice.checked}% ${tSource("checked")}, ${choice.ai}% ${tSource("AI translated")}`;
}

/** The language selector. */
export function LanguageSelector(props: LanguageSelectorProps): JSX.Element {
  // The catalogs must be merged before the first label is read; the call is
  // idempotent and costs a boolean check after the first mount.
  ensureI18nInitialized();

  const chosen = (): string =>
    props.controller !== undefined ? props.controller.language() : (props.value ?? "en_US");

  const items = () =>
    languageChoices().map((choice) => ({
      value: choice.value,
      title: languageChoiceTitle(choice, props.showProgress ?? true),
    }));

  const choose = (value: string | null): void => {
    const next = value ?? "en_US";
    props.controller?.setLanguage(next);
    props.onChange?.({ value: next });
  };

  return (
    <View class={`gap-1.5 ${props.class ?? ""}`}>
      <Text class="text-sm font-medium text-foreground">{tSource("Language")}</Text>
      <Select
        items={items()}
        value={chosen()}
        accessibilityLabel={tSource("Language")}
        testID={props.testID ?? "i18n-language-select"}
        class="w-full"
        onChange={({ value }) => choose(value)}
      />
    </View>
  );
}
