# 0021 — Full i18n: the four `nsh/i18n` exports, imported GridPlayer catalogs and the render-time seams

- **Status:** accepted (issue #28 / P3.4)
- **Date:** 2026-12
- **Upstream baseline:** GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`
  (`resources/translations/*.ts`, `gridplayer/resources/translations/*.qm`,
  `gridplayer/params/languages*.py`, `scripts/qt_resources/build_resources.py`,
  `scripts/translations/pipeline/ts_file.py`, `utils/error_txts.py`)
- **Supersedes:** nothing. Extends ADR `0012-settings-overrides-and-persistence.md`
  (`player/language`) and ADR `0011-action-registry-and-menus.md`
  (`ActionContext.translate`) without changing either.

## Context

Issue #28 asks for runtime-switchable localization in every user-visible string,
with a clean English fallback, translator attribution, and reuse of GridPlayer's
community translations. Three facts shaped the design and were verified before
writing code, not guessed:

1. **`nsh/i18n` exports exactly four functions** (`.nsh/types/nsh/i18n.d.ts`,
   `nsh-i18n-0.10.1/src/lib.rs`, `nsh-core-0.10.1/src/i18n.rs`): `t`,
   `setLocale`, `availableLocales`, `addTranslations`. There is no
   context-aware helper and no plural selector. `t`'s key type is the union of
   the bundled `locales/*.yml` keys, its `%{name}` parameters are the app's, and
   a key no language has renders as `<locale>.<key>` (measured: `"de-DE.__x__"`).
   The issue forbids ever showing that.
2. **`addTranslations` merges at run time** (`nsh-core` `Translations::extend`):
   keys of an existing language overwrite, new languages are added, and views
   reading `t`/`availableLocales` update in place. Each **surface has its own**
   dictionary and locale (`nsh-core/src/i18n.rs` module doc; measured: the test
   module's `setLocale` was not the opened app's).
3. **`nsh-i18n`'s `locales/` loader collects every `.yml`/`.yaml`/`.json`/`.toml`
   file recursively** (`nsh-i18n-0.10.1/src/lib.rs`, `LOCALES_DIR`). Dumping 18
   generated languages plus a manifest JSON there would have the manifest parsed
   as a locale file and `nsh check` type-check 18 more bundles.

Two more facts were measured on NSH 0.10.1 and are load-bearing below:

- `Intl` has **no members** in the app's JS runtime (`Object.keys(Intl)` is
  `[]`), so `Intl.PluralRules`/`Intl.Locale` cannot be used.
- `setLocale(null)` after an explicit tag leaves `locale()` on that tag (the
  documented "follows the user's again" does not happen), and
  `app.setLocaleSettings`/`open({ localeSettings })` leave
  `localeSettings().languages` at `["en-US"]` in the pure-headless runner. The
  system-follow path is therefore resolved by the app, not by `null` alone.

## Decision

### 1. Keys are English source strings; contexts use `::`

`tSource(source, params?)` looks up the English msgid; `tc(context, source,
params?)` looks up `"<context>::<source>"` (ASCII `::`, no `.`, no NUL — safe in
a JSON/TS key and free of YAML `: ` ambiguity). `tPlural(singular, plural,
count, params?)` (`tp`) selects the form. All three:

- read `locale()` and call `t` **synchronously**, so a view that renders them
  re-renders when the language or the dictionary changes — this is the fix for
  upstream's Finding #19 (never freeze a translation into a constant);
- consult the generated dictionaries (`translatedText`) before calling `t`, and
  fall back to the English source themselves, with a belt-and-braces
  `isMissingMarker` check for the `<locale>.<key>` shape. The UI can therefore
  never show a key or a marker.

`rawT` is the only place that casts a key into `t` (its `never` overload), so no
component carries a cast.

Placeholders keep upstream msgids verbatim: `%{name}` is filled by `t`;
positional `{}` is filled **after** the lookup (`params.args`), so translations
may reorder the values. Plurals: CLDR categories are computed by a written-out
`pluralCategory` (English/de/fr/pt/es/it/hu one-or-other, ru/pl/cs few/many, ar
zero/one/two/few/many, zh/ja/ko/vi other-only), because `Intl` is absent;
upstream's catalogs carry no `numerusform`, so the English forms (1 singular,
else plural) are what render today, and a catalog can add
`"<singular>#plural:<category>"` later without an API change.

### 2. Delivery: generated `.ts` catalogs merged with `addTranslations`

`src/features/i18n/catalogs/<tag>.ts` (one per language), `catalogs/index.ts`
(the `addTranslations` map), `manifest.ts` + `manifest.json`,
`catalogs-data.json` (a machine-readable dump for the Rust test),
`requiredSources.ts`. `initializeI18n()` calls `addTranslations` once, guarded by
a boolean, and is only ever called from an explicit function/component — never
as a module import side effect, because the dictionary is process-wide and would
change every other test and feature in the same process.

Why not `locales/`: see Context 3. The app's two hand-written bundles stay exactly
as they are (`locales/` has **0** diff, `nsh.json`/`tsconfig.json` unchanged), so
issue #15's typed keys and its tests are untouched. `manifest.json` lives under
`src/features/i18n/`, never in `locales/`.

**English fallback data.** `nsh/i18n` falls back language → language without its
last subtag → **`en`**, and the app's English bundle is `en-US`, so every added
language also carries the English bundle's `settings.*` values (90 keys) as its
English fallback, with five real translations on top (`settings.title`,
`settings.done`, `settings.language`, `settings.volume`, `settings.reset`, from
upstream's `Settings`/`Done`/`Language`/`Volume`/`Reset`). Measured before the
fix: `t("settings.description")` under `de-DE` rendered
`de-DE.settings.description`. Simplified Chinese keeps its own bundle's text
(no fallback injected there).

### 3. `lrelease` parity: statuses 1 and 2 in, 0 and 3 out

Upstream builds with `lrelease <ts> -silent -qm <out>` and **no
`-nounfinished`**, so a non-empty `type="unfinished"` (AI) text compiles into the
runtime `.qm`. The importer reproduces that rule exactly:

| `.ts` | status | runtime |
|---|---|---|
| `type` absent / finished, non-empty | 2 | yes |
| `type="unfinished"`, non-empty text | 1 | yes |
| `type="unfinished"`, empty / no text | 0 | no (English source) |
| `type="vanished"`/`"obsolete"` | 3 | no |

Reconciliation with the golden oracle manifest (`i18n_manifest.json`,
`i18n_oracle.json`, both byte-identical copies of the prebuilt oracle), computed
from the `.ts` XML for all 19 catalogs:

| locale | total | status 0 | status 1 | status 2 | status 3 | runtime (1+2) | oracle runtime |
|---|---|---|---|---|---|---|---|
| ar_SA | 2428 | 0 | 2196 | 168 | 64 | 2364 | 2364 |
| cs_CZ | 2443 | 0 | 2158 | 206 | 79 | 2364 | 2364 |
| de_DE | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| en_US | 2365 | 2365 | 0 | 0 | 0 | 0 | 0 |
| es_ES | 2428 | 0 | 2196 | 168 | 64 | 2364 | 2364 |
| fr_FR | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| hu_HU | 2407 | 0 | 2280 | 84 | 43 | 2364 | 2364 |
| it_IT | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| ja_JP | 2428 | 0 | 2196 | 168 | 64 | 2364 | 2364 |
| ko_KR | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| nl_NL | 2428 | 0 | 2196 | 168 | 64 | 2364 | 2364 |
| no_NO | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| pl_PL | 2428 | 0 | 2196 | 168 | 64 | 2364 | 2364 |
| pt_BR | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| ru_RU | 2449 | 0 | 1991 | 373 | 85 | 2364 | 2364 |
| sv_SE | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| vi_VN | 2449 | 0 | 2152 | 212 | 85 | 2364 | 2364 |
| zh_CN | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |
| zh_TW | 2449 | 0 | 2149 | 215 | 85 | 2364 | 2364 |

Every non-English catalog compiles 2,364 runtime strings; English is the source
language and ships no `.qm`. The table is enforced by the generator's `--check`
(it recomputes from the `.ts` XML and fails on a mismatch) and by
`cargo test --test i18n_catalogs`, which reconciles the generated manifest with
the oracle manifest for all 19 locales and checks every generated value against
the oracle's per-message status text.

Independent whole-catalog check: `lrelease` 6.12.1 (PySide6 wheel, isolated
`uv`) recompiles each upstream `.ts` with upstream's invocation and compares the
bytes with the committed `gridplayer/resources/translations/*.qm`:
**18/18 byte-identical**. The status rule therefore is the one that produced the
catalogs users download, and (with the per-message check) the generated texts are
the `.qm`'s texts. PySide6 6.12.1 and 6.7.3 ship `lrelease`/`lupdate` but not
`lconvert`, so `--verify-qm` runs the byte comparison and says so; its `lconvert`
text-map comparison runs where a full Qt install gives an `lconvert`.

### 4. Only the strings the UI uses

The importer scans `src/**` for literal `tSource`/`tc`/`tPlural`/`t` calls, the
`ActionDef` `title`/`titles`/`menuTitle` strings of `src/runtime/actions.ts`
(translated from data at menu-build time, so no literal call names them), and two
curated tables in the script: data-built sources (`overlayLabels.ts`'s overlay
labels, `errors.ts`'s `Video Error` tags, the plural/placeholder examples) and the
two `Speed` contexts that prove context separation. 163 context-free sources and
10 `(context, source)` pairs at the time of writing; a locale's catalog holds the
keys upstream actually translates (de-DE 104 of the 173 possible upstream keys,
plus the 90 bundle-fallback keys = 194; zh-CN 104, no fallback because it bundles
its own). Empty texts are never emitted; unmapped sources fall back to English.

The importer is pure Python 3 standard library for the `.ts` path
(`xml.etree.ElementTree`; `ast.literal_eval` for `LANGUAGES_CONTRIB`/
`LANGUAGES_PROGRESS`, never importing upstream's PyQt6-importing modules),
deterministic (sorted keys, UTF-8, fixed formatting), regenerates into memory for
`--check`, and never writes into the upstream checkout.

### 5. Menus, keymap rows, overlay and errors

`src/runtime/` is unchanged: `ActionContext.translate` (documented there as "P3.4
adds the real bundles") is the seam. `createLocalizedActionContext(base)` returns
`{...base, translate: tSource}`, so `buildApplicationMenuItems`,
`buildContextMenuItems` and `menuItemFor` localize labels at build time while
`def.id` and single dispatch stay untouched. `<LocalizedApplicationMenuHost>` calls
`installApplicationMenu` **once**; its `effect` reads `t` through `translate`, so
`setLocale` rebuilds the menu under the same owner, and its `cleanup` clears it.
`i18nMenu.test.tsx` switches five times and then chooses the item:
`dispatch=1`, `engine=muted a false`, `seeks=0`.

`localizedActionTitle` localizes a keymap editor/shortcut row's action title;
`keystrokeLabel("mod+s")` stays `⌘S` — glyphs are keyboard symbols, not text.
`overlayLabel`/`overlayPlaybackLabel`/`overlayMuteLabel` are the overlay's
adapter seam (no edit to `src/features/overlay/`), and `errorDetails` keeps the
friendly translated tag beside the raw mpv string (upstream
`utils/error_txts.py`).

### 6. The setting and the system language

`player/language` keeps issue #15's values (`system` or an upstream code) and
its `localeTagFor`/`languageSettingFor` interop. `applyLocaleTag(tag|null)` is the
controller's `applyLocale` seam: a tag → `setLocale(tag)`; `null` →
`applyLanguageSetting("system")`, which resolves the user's languages itself
(measured NSH 0.10.1 `null` limit) instead of leaving the previous language.
`resolveSystemLocaleTag`/`systemLanguageSetting` are pure and unit-tested over 43
preferred-language inputs, including the issue's `zh-Hans`/`zh-Hant`/`pt-BR`
cases and the documented `pt`/`pt-PT` → `pt_BR` choice (the only Portuguese
catalog). System-follow beyond English cannot be exercised in the pure-headless
runner (`setLocaleSettings` leaves `["en-US"]`); the mapping is tested as a pure
table and the wiring is tested through the controller.

### 7. Attribution, licence and RTL

`<TranslationsCredits>` lists every language's translators (upstream
`LANGUAGES_CONTRIB`), Crowdin's checked percentage and AI percentage
(`LANGUAGES_PROGRESS`), the Crowdin project URL
(<https://crowdin.com/project/gridplayer>) and the upstream repository URL, both
read from the generated manifest; pressing the Crowdin button calls the shell's
`onOpenUrl`. The catalogs are GPL-3.0-or-later, like the rest of the derived
data. No flag emoji is used.

RTL: `setLocale("ar-SA")` is documented to lay the app out right to left, and the
Arabic catalog is imported. On NSH 0.10.1 there is **no readable
layout-direction accessor** in `.nsh/types`, and a pure-headless `setLocale`
does not mirror frames (measured: a `flex-row`'s first child stays at `x = 0`), so
the tests prove the Arabic strings and locale, not the mirrored geometry; the
visual RTL audit is deferred to the cloud `native-cloud` workflow. The standard
`NSOpenPanel`/`NSSavePanel` buttons follow the **OS** language; that is platform
behaviour, documented rather than papered over.

## Consequences

- `locales/` (0 diff), `nsh.json`, `tsconfig.json`, `src/runtime/`,
  `src/features/settings/`, `src/ui/`, `App.tsx` are untouched; `Cargo.toml`/
  `Cargo.lock` are untouched (the new Rust check is a test-only file, and the
  dictionary dump it reads is JSON under `src/features/i18n/`).
- The generated catalogs add ~350 KB of committed text (19 languages); the Rust
  test reads a 9.7 MB oracle fixture at compile time only.
- Adding a language means adding it to `LANGUAGE_NAMES` in the importer and
  regenerating; adding a dynamic string means a curated entry plus regeneration.
- Never call `addTranslations`/`setLocale` at module import time, and never call
  `installApplicationMenu` from a loop: those are the two ways to leak
  process-wide state (the brief's hygiene rules, encoded in the tests'
  `finally` blocks).
- A future NSH release with a direction accessor should let the RTL geometry
  check move from the cloud to headless; the ADR should be revisited then.
