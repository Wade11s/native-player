// The i18n feature's public surface (P3.4, issue #28).
//
// The shell imports from here only: the runtime helpers, the controller, the
// localized `ActionContext`/menu host, the overlay/error seams and the two
// screens (the language selector and the credits). The generated catalogs,
// manifest and required-sources file are implementation data.
//
// Wiring (ADR `0021` has the full snippet):
//
//   initializeI18n();                                  // once, at startup
//   const ctx = createLocalizedActionContext(baseCtx);  // menus/context menus
//   <LocalizedApplicationMenuHost baseContext={baseCtx} />
//   <I18nSettingsSection controller={i18n} />           // Settings → General
//   <TranslationsCredits open={…} onOpenChange={…} />   // About

export {
  createLocalizedActionContext,
  LocalizedApplicationMenuHost,
  type LocalizedApplicationMenuHostProps,
  localizedActionTitle,
  localizedTitle,
} from "./actions";
export {
  createI18nController,
  applyLanguageSetting,
  applyLocaleTag,
  availableLocaleTags,
  ensureI18nInitialized,
  initializeI18n,
  isI18nInitialized,
  languageChoices,
  languageCodeForTag,
  localeMeta,
  resolveSystemLocaleTag,
  runtimeAvailableLocales,
  systemLanguageSetting,
  tagForLanguageCode,
  type I18nController,
  type LanguageChoice,
} from "./runtime";
export {
  errorDetails,
  friendlyErrorText,
  friendlyErrorTextFor,
  ERROR_CONTEXT,
  type ErrorDetails,
  type ErrorKind,
} from "./errors";
export {
  LanguageSelector,
  languageChoiceTitle,
  type LanguageSelectorProps,
} from "./LanguageSelector";
export {
  localizedOverlayLabels,
  overlayLabel,
  overlayMuteLabel,
  overlayPlaybackLabel,
  overlayTooltipText,
  type OverlayLabel,
} from "./overlayLabels";
export { I18nSettingsSection, type I18nSettingsSectionProps } from "./I18nSettingsSection";
export {
  TranslationsCredits,
  type TranslationsCreditsProps,
} from "./TranslationsCredits";
export {
  applyPositional,
  CONTEXT_SEPARATOR,
  contextKey,
  dictionaryChain,
  ENGLISH_TAG,
  interpolate,
  isMissingMarker,
  normalizeTag,
  pluralCategory,
  rawT,
  tPlural,
  tSource,
  tc,
  tp,
  translatedText,
  type FoundText,
  type PluralCategory,
  type SourceParams,
} from "./t";
export {
  CROWDIN_PROJECT_URL,
  LOCALE_MANIFEST,
  UPSTREAM_COMMIT,
  UPSTREAM_REPOSITORY_URL,
  type LocaleAuthor,
  type LocaleMeta,
} from "./manifest";
export {
  REQUIRED_CONTEXT_SOURCES,
  REQUIRED_SOURCES,
  LOCAL_KEY_SOURCES,
} from "./requiredSources";
