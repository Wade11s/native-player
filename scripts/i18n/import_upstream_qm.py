#!/usr/bin/env python3
"""Import GridPlayer's community translations into NativePlayer's TS catalogs.

GridPlayer (GPL-3.0-or-later) keeps its translations as Qt **source catalogs**
(`resources/translations/<locale>.ts`, XML) and ships the compiled `.qm` files
it builds from them. NativePlayer's runtime localization is `nsh/i18n`, so this
script turns the upstream `.ts` catalogs into the TypeScript dictionaries the
app loads with `addTranslations` (P3.4, issue #28):

  scripts/i18n/import_upstream_qm.py            # regenerate src/features/i18n
  scripts/i18n/import_upstream_qm.py --check    # fail if committed files differ
  scripts/i18n/import_upstream_qm.py --verify-qm  # compare the .qm files (uv + PySide6)

Why the `.ts` files and not the `.qm` ones: the `.ts` files carry each message's
`type` attribute, which is what the upstream `lrelease` run turns into the
runtime dictionary. Upstream's `scripts/qt_resources/build_resources.py` runs

    lrelease <ts> -silent -qm <out>

**without `-nounfinished`**, so the compiled runtime catalog holds every message
whose translation text is non-empty, `type="unfinished"` (AI) included, and
keeps `type="vanished"` messages out. This script reproduces exactly that rule
(`STATUS_*` below, documented in `ext/player-core/tests/fixtures/i18n/`), so the
generated dictionaries hold the same strings a user of the Qt app sees:

  status 2  `type` absent / "finished": human-approved text    -> runtime
  status 1  `type="unfinished"` with non-empty text (AI)       -> runtime
  status 0  `type="unfinished"` (or absent text) and empty      -> omitted (English)
  status 3  `type="vanished"` / "obsolete"                      -> omitted

`--check` additionally reconciles the counts it computes with the golden oracle
manifest committed under `ext/player-core/tests/fixtures/i18n/`, so the
`status` mapping above cannot drift silently.

Default mode is **pure Python 3 standard library** (no Qt, no network): the
`.ts` XML is read with `xml.etree.ElementTree` and the translator tables with
`ast.literal_eval` (never `import continuation`: `gridplayer/params/languages.py`
imports PyQt6's `QLocale`). `--verify-qm` is the optional cross-check that
needs `lconvert` from a PySide6 wheel, run in an isolated environment:

  UV_CACHE_DIR=/tmp/np-uv-cache uv run --with PySide6 \
      python scripts/i18n/import_upstream_qm.py --verify-qm

It only spawns Qt's **command-line** tools (an argv list, never a shell string)
inside temporary directories under `/tmp`: `lrelease` recompiles each upstream
`.ts` with upstream's own invocation and the bytes are compared with the
committed `.qm` (**byte-identical on Qt 6.12.1**, which proves the status rule);
`lconvert`, where the wheel ships it, converts each `.qm` back and compares the
`(context, source) -> text` maps. PySide6 6.12 ships `lrelease` but no
`lconvert`. It never imports `QApplication`/`QGuiApplication`/`QWidget` and
shows no window.

The upstream checkout is read-only: nothing is ever written there.
"""

from __future__ import annotations

import argparse
import ast
import json
import re
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Iterable

# --------------------------------------------------------------------------
# Upstream facts the importer relies on
# --------------------------------------------------------------------------

#: `resources/translations/*.ts`, relative to the upstream checkout.
UPSTREAM_TS_DIR = Path("resources/translations")
#: The compiled catalogs, relative to the upstream checkout (English is source).
UPSTREAM_QM_DIR = Path("gridplayer/resources/translations")
#: The translator / progress tables.
UPSTREAM_CONTRIB = Path("gridplayer/params/languages_contrib.py")
UPSTREAM_PROGRESS = Path("gridplayer/params/languages_progress.py")

#: `addTranslations` key separator for a message that needs its Qt context.
CONTEXT_SEPARATOR = "::"

#: Native and English names for the languages upstream ships.
#:
#: Upstream derives the native name from `QLocale(...).nativeLanguageName()` at
#: run time; the importer must not instantiate Qt, so the table is written out
#: here and checked by the tests for completeness against `LANGUAGES_PROGRESS`.
LANGUAGE_NAMES: dict[str, tuple[str, str]] = {
    "ar_SA": ("العربية", "Arabic"),
    "cs_CZ": ("Čeština", "Czech"),
    "de_DE": ("Deutsch", "German"),
    "en_US": ("English", "English"),
    "es_ES": ("Español", "Spanish"),
    "fr_FR": ("Français", "French"),
    "hu_HU": ("Magyar", "Hungarian"),
    "it_IT": ("Italiano", "Italian"),
    "ja_JP": ("日本語", "Japanese"),
    "ko_KR": ("한국어", "Korean"),
    "nl_NL": ("Nederlands", "Dutch"),
    "no_NO": ("Norsk", "Norwegian"),
    "pl_PL": ("Polski", "Polish"),
    "pt_BR": ("Português (Brasil)", "Portuguese (Brazil)"),
    "ru_RU": ("Русский", "Russian"),
    "sv_SE": ("Svenska", "Swedish"),
    "vi_VN": ("Tiếng Việt", "Vietnamese"),
    "zh_CN": ("简体中文", "Chinese (Simplified)"),
    "zh_TW": ("繁體中文", "Chinese (Traditional)"),
}

#: Existing keys of the app's own `locales/*.yml` bundles that stand for an
#: upstream source string, so the Settings dialog (issue #15, untouched) also
#: follows a language change into the newly added languages.
#:
#: Only injected into languages whose `locales/<tag>.yml` does not exist, so
#: the hand-written English and Chinese bundles win for their own languages.
LOCAL_KEY_SOURCES: dict[str, str] = {
    "settings.title": "Settings",
    "settings.done": "Done",
    "settings.language": "Language",
    "settings.volume": "Volume",
    "settings.reset": "Reset",
}

#: Sources the app names from data rather than in a literal call, so the scan
#: cannot see them: the overlay's labels (`overlayLabels.ts`) and the error
#: kinds (`errors.ts`).
EXTRA_REQUIRED_SOURCES: tuple[str, ...] = (
    "Play",
    "Pause",
    "Mute",
    "Unmute",
    "Volume",
    "Close Video",
    "Fullscreen",
    "Previous File",
    "Next File",
    "Seek Backward",
    "Seek Forward",
    "Loop",
    "Network",
    "Server",
    "Player",
    "Certificate",
    "Proxy",
    "Link",
    "List",
    # The plural helper's own English forms and the positional-placeholder
    # example (`"Videos: {}"` is a real upstream message): the app's own
    # `%{name}` strings go through the same catalogs, so they are listed here
    # until a UI file writes them in a literal call.
    "Videos: {}",
    "Videos: %{count}",
    "%{count} video",
    "%{count} videos",
)

#: `(context, source)` pairs the app builds from data: the error tags
#: (`tc("Video Error", "File")`) and the `Speed` pair that proves a context
#: changes a translation (German has two different texts for it).
EXTRA_CONTEXT_SOURCES: tuple[tuple[str, str], ...] = tuple(
    ("Video Error", source)
    for source in (
        "File",
        "Network",
        "Server",
        "Player",
        "Certificate",
        "Proxy",
        "Link",
        "List",
    )
) + (("Actions", "Speed"), ("Show Overlay", "Speed"))

#: Message statuses (see the module docstring).
STATUS_MISSING = 0
STATUS_AI = 1
STATUS_HUMAN = 2
STATUS_VANISHED = 3
RUNTIME_STATUSES = (STATUS_AI, STATUS_HUMAN)

#: The URLs the generated manifest records (attribution, never invented).
CROWDIN_URL = "https://crowdin.com/project/gridplayer"
UPSTREAM_URL = "https://github.com/vzhd1701/gridplayer"

#: Where the generated files go, relative to the repository root.
OUT_DIR = Path("src/features/i18n")
ORACLE_DIR = Path("ext/player-core/tests/fixtures/i18n")

#: A dotted identifier is one of the app's own `locales/` keys, not a source
#: string the upstream catalog can have.
_KEY_PATTERN = re.compile(r"^[a-z][A-Za-z0-9]*(\.[A-Za-z0-9_]+)+$")

#: Literal string argument of a call, one level of escapes.
_LITERAL = r'"((?:[^"\\]|\\.)*)"'
_CALL_PATTERNS = (
    # tSource("source"), tp/tPlural("one", "other"), t("source")
    (re.compile(r"\b(?:tSource|t|tp|tPlural)\(\s*" + _LITERAL, re.S), "single"),
    # tc("context", "source")
    (
        re.compile(r"\btc\(\s*" + _LITERAL + r"\s*,\s*" + _LITERAL, re.S),
        "pair",
    ),
)


def eprint(*args: object) -> None:
    print(*args, file=sys.stderr)


def decode_js_literal(raw: str) -> str:
    """The text of a TS/JSON string literal's body (`\\"`, `\\\\`, `\\u2026`)."""
    return json.loads('"' + raw + '"')


# --------------------------------------------------------------------------
# Upstream catalogs
# --------------------------------------------------------------------------


class Message:
    """One `<message>` of a Qt `.ts` catalog."""

    __slots__ = ("context", "source", "text", "status", "plural")

    def __init__(self, context: str, source: str, text: str, status: int, plural: list[str]) -> None:
        self.context = context
        self.source = source
        self.text = text
        self.status = status
        self.plural = plural

    @property
    def compiled(self) -> bool:
        """Whether `lrelease` without `-nounfinished` puts it in the `.qm`."""
        return self.status in RUNTIME_STATUSES and self.text != ""


def message_status(translation: ET.Element | None) -> tuple[str, int]:
    """The translation text and its status, as the `lrelease` rule gives them."""
    if translation is None:
        return "", STATUS_MISSING

    kind = translation.get("type")
    forms = [form.text or "" for form in translation.findall("numerusform")]
    text = "\n".join(forms) if forms else (translation.text or "")
    text = text.strip()

    if kind in ("vanished", "obsolete"):
        return text, STATUS_VANISHED
    if kind == "unfinished":
        return text, STATUS_AI if text else STATUS_MISSING
    return text, STATUS_HUMAN if text else STATUS_MISSING


def parse_ts(path: Path) -> list[Message]:
    """The messages of a Qt `.ts` catalog, in document order."""
    root = ET.parse(path).getroot()
    messages: list[Message] = []
    for context in root.findall("context"):
        name = context.findtext("name")
        if name is None:
            raise SystemExit(f"{path}: a <context> has no <name>")
        for message in context.findall("message"):
            source = message.findtext("source")
            if source is None:
                raise SystemExit(f"{path}: a <message> of {name!r} has no <source>")
            translation = message.find("translation")
            text, status = message_status(translation)
            plural = (
                [(form.text or "").strip() for form in translation.findall("numerusform")]
                if translation is not None
                else []
            )
            messages.append(Message(name, source, text, status, plural))
    return messages


def status_counts(messages: Iterable[Message]) -> dict[str, int]:
    """The per-status counts of one catalog (the oracle manifest's fields)."""
    counts = {STATUS_MISSING: 0, STATUS_AI: 0, STATUS_HUMAN: 0, STATUS_VANISHED: 0}
    for message in messages:
        counts[message.status] += 1
    total = sum(counts.values())
    return {
        "total": total,
        "status0": counts[STATUS_MISSING],
        "status1": counts[STATUS_AI],
        "status2": counts[STATUS_HUMAN],
        "status3": counts[STATUS_VANISHED],
        "runtime": counts[STATUS_AI] + counts[STATUS_HUMAN],
    }


def tag_for_code(code: str) -> str:
    """The BCP 47 tag of an upstream locale code (`de_DE` → `de-DE`)."""
    return code.replace("_", "-")


# --------------------------------------------------------------------------
# Translator metadata (AST, never importing upstream's Python)
# --------------------------------------------------------------------------


def read_literal(path: Path, name: str) -> dict:
    """The table `name` of a small upstream Python module, as a literal."""
    tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
    for node in tree.body:
        if isinstance(node, ast.Assign) and any(
            isinstance(target, ast.Name) and target.id == name for target in node.targets
        ):
            return ast.literal_eval(node.value)
    raise SystemExit(f"{path}: no top-level {name} = {{...}}")


def read_metadata(upstream: Path) -> tuple[dict, dict]:
    """`LANGUAGES_PROGRESS` and `LANGUAGES_CONTRIB` from the upstream checkout."""
    progress = read_literal(upstream / UPSTREAM_PROGRESS, "LANGUAGES_PROGRESS")
    contrib = read_literal(upstream / UPSTREAM_CONTRIB, "LANGUAGES_CONTRIB")
    return progress, contrib


# --------------------------------------------------------------------------
# The sources NativePlayer uses
# --------------------------------------------------------------------------


def iter_source_files(root: Path) -> Iterable[Path]:
    """The app's TS/TSX sources that may name a translatable string.

    Tests and the `_`-prefixed scratch files are skipped: a probe string must
    never become a dictionary entry.
    """
    for path in sorted((root / "src").rglob("*")):
        if path.suffix not in (".ts", ".tsx"):
            continue
        name = path.name
        if name.endswith(".d.ts") or ".test." in name or name.startswith("_"):
            continue
        yield path


def collect_required_sources(repo: Path) -> tuple[list[str], list[tuple[str, str]]]:
    """The context-free and `(context, source)` strings the app asks for.

    Three inputs, merged deterministically:

    1. literal calls in `src/**` (`tSource`, `tc`, `tp`/`tPlural`, and `t` for
       the application menu's category labels, which the menu builder already
       routes through `ActionContext.translate`);
    2. the `ActionDef` titles of `src/runtime/actions.ts` — they are translated
       at menu-build time from data, so no literal call names them;
    3. `LOCAL_KEY_SOURCES`' upstream sources.
    """
    sources: set[str] = set()
    pairs: set[tuple[str, str]] = set()

    def accept_single(text: str) -> None:
        if len(text) < 2 or len(text) > 200 or "\n" in text:
            return
        if _KEY_PATTERN.match(text) or text.startswith("__"):
            return
        sources.add(text)

    for path in iter_source_files(repo):
        text = path.read_text(encoding="utf-8")
        for pattern, kind in _CALL_PATTERNS:
            for match in pattern.finditer(text):
                try:
                    if kind == "pair":
                        pairs.add((decode_js_literal(match.group(1)), decode_js_literal(match.group(2))))
                    else:
                        accept_single(decode_js_literal(match.group(1)))
                except json.JSONDecodeError:
                    # Not a plain literal (a template or a concatenation): the
                    # dynamic list below is where such strings live.
                    continue

    actions = repo / "src/runtime/actions.ts"
    actions_text = actions.read_text(encoding="utf-8")
    for pattern in (
        re.compile(r'\btitle:\s*"((?:[^"\\]|\\.)*)"'),
        re.compile(r'\bmenuTitle:\s*"((?:[^"\\]|\\.)*)"'),
    ):
        for match in pattern.finditer(actions_text):
            accept_single(decode_js_literal(match.group(1)))
    for match in re.finditer(
        r'\btitles:\s*\[\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*\]', actions_text
    ):
        accept_single(decode_js_literal(match.group(1)))
        accept_single(decode_js_literal(match.group(2)))

    for source in LOCAL_KEY_SOURCES.values():
        accept_single(source)
    for source in EXTRA_REQUIRED_SOURCES:
        accept_single(source)
    for context, source in EXTRA_CONTEXT_SOURCES:
        pairs.add((context, source))

    return sorted(sources), sorted(pairs)


# --------------------------------------------------------------------------
# Building one locale's dictionary
# --------------------------------------------------------------------------


def compiled_by_source(messages: Iterable[Message]) -> dict[str, list[tuple[str, str]]]:
    """`source -> [(context, text)]` for the messages that compile."""
    by_source: dict[str, list[tuple[str, str]]] = {}
    for message in messages:
        if not message.compiled:
            continue
        by_source.setdefault(message.source, []).append((message.context, message.text))
    return by_source


def representative_text(candidates: list[tuple[str, str]]) -> str | None:
    """One text for a context-free lookup of `source`.

    Rule (documented in `docs/i18n.md`): when every context that translates the
    source agrees, that text; otherwise the `Actions` context's (the application
    menu is where context-free titles are used), otherwise the first context in
    sorted order. Deterministic for a given upstream commit.
    """
    if not candidates:
        return None
    texts = {text for _, text in candidates}
    if len(texts) == 1:
        return candidates[0][1]
    for context, text in candidates:
        if context == "Actions":
            return text
    return sorted(candidates, key=lambda item: item[0])[0][1]


def build_dictionary(
    messages: list[Message],
    sources: list[str],
    pairs: list[tuple[str, str]],
    local_keys: dict[str, str],
    english_fallback: dict[str, str],
    english: bool,
) -> dict[str, str]:
    """The `addTranslations` dictionary of one language.

    `local_keys` maps the app's own `locales/*.yml` keys to upstream sources;
    it is empty for a language the app bundles itself and for English.
    """
    if english:
        # English is the source language: every required key maps to itself so
        # `t` never has to fall back to a `<locale>.<key>` marker.
        dictionary = {source: source for source in sources}
        for context, source in pairs:
            dictionary[f"{context}{CONTEXT_SEPARATOR}{source}"] = source
        return dictionary

    by_source = compiled_by_source(messages)
    by_context = {
        (message.context, message.source): message.text
        for message in messages
        if message.compiled
    }

    # The app's own bundle keys, in English, so the Settings dialog (issue #15,
    # untouched) never shows a marker when it has no text of its own.
    dictionary: dict[str, str] = dict(english_fallback)
    for source in sources:
        text = representative_text(by_source.get(source, []))
        if text:
            dictionary[source] = text
    for context, source in pairs:
        text = by_context.get((context, source))
        if text:
            dictionary[f"{context}{CONTEXT_SEPARATOR}{source}"] = text
    for key, source in local_keys.items():
        text = representative_text(by_source.get(source, []))
        if text:
            dictionary[key] = text
    return dictionary


# --------------------------------------------------------------------------
# Emitting files
# --------------------------------------------------------------------------


def js(value: str) -> str:
    """A TS/JSON string literal (non-ASCII kept: the catalogs are UTF-8)."""
    return json.dumps(value, ensure_ascii=False)


def emit_catalog(tag: str, stem: str, dictionary: dict[str, str], commit: str) -> str:
    lines = [
        "// Generated by scripts/i18n/import_upstream_qm.py — do not edit by hand.",
        f"// Upstream: {UPSTREAM_URL}@{commit}",
        f"// Source catalog: {UPSTREAM_TS_DIR.as_posix()}/{stem}.ts",
        f'// Locale: {tag} (English sources map to themselves; see docs/i18n.md)',
        "",
        "/**",
        " * One language's message catalog, merged into the running dictionary by",
        " * `addTranslations` (P3.4). Keys are English source strings and",
        ' * `"<Qt context>::<source>"` for a message its context disambiguates.',
        " */",
        "export const catalog: Record<string, string> = {",
    ]
    for key in sorted(dictionary):
        lines.append(f"  {js(key)}: {js(dictionary[key])},")
    lines.append("};")
    lines.append("")
    return "\n".join(lines)


def emit_index(tags: list[str], names: dict[str, str], commit: str) -> str:
    lines = [
        "// Generated by scripts/i18n/import_upstream_qm.py — do not edit by hand.",
        f"// Upstream: {UPSTREAM_URL}@{commit}",
        "",
        "// Every language's catalog, ready for `addTranslations`.",
    ]
    for tag in tags:
        lines.append(f'import {{ catalog as {names[tag]} }} from "./{tag}";')
    lines += [
        "",
        "/**",
        " * The dictionaries `initializeI18n()` merges into `nsh/i18n` (P3.4):",
        " * the 18 upstream non-English languages GridPlayer ships and English",
        " * (whose catalog maps every required source to itself, so a missing",
        " * translation falls back to readable English, never to a raw key).",
        " */",
        "export const UPSTREAM_ADD_TRANSLATIONS: Record<string, Record<string, string>> = {",
    ]
    for tag in tags:
        lines.append(f'  "{tag}": {names[tag]},')
    lines += ["};", ""]
    return "\n".join(lines)


def emit_manifest_ts(manifest: dict) -> str:
    lines = [
        "// Generated by scripts/i18n/import_upstream_qm.py — do not edit by hand.",
        f"// Upstream: {UPSTREAM_URL}@{manifest['upstreamCommit']}",
        "",
        "/** One translator of a language (upstream `LANGUAGES_CONTRIB`). */",
        "export interface LocaleAuthor {",
        "  name: string;",
        "  url: string | null;",
        "}",
        "",
        "/** One language GridPlayer ships, with its attribution and progress. */",
        "export interface LocaleMeta {",
        "  /** The upstream locale code (`de_DE`, the `player/language` value). */",
        "  code: string;",
        "  /** The BCP 47 tag `nsh/i18n` takes (`de-DE`). */",
        "  tag: string;",
        "  /** The language's own name (`Deutsch`). */",
        "  nativeName: string;",
        "  /** Its English name (`German`). */",
        "  englishName: string;",
        "  /** The Crowdin translators credited upstream. */",
        "  authors: readonly LocaleAuthor[];",
        "  /** The share of strings people checked on Crowdin, in percent. */",
        "  checked: number;",
        "  /** The share of strings AI translated, in percent. */",
        "  ai: number;",
        "  /** Messages upstream's `lrelease` run compiles (status 1 + 2). */",
        "  runtimeCompiledCount: number;",
        "  /** The keys this build's generated catalog holds for the language. */",
        "  dictionaryKeyCount: number;",
        "}",
        "",
        f"export const UPSTREAM_COMMIT = {js(manifest['upstreamCommit'])};",
        "",
        f"export const UPSTREAM_REPOSITORY_URL = {js(UPSTREAM_URL)};",
        "",
        f"export const CROWDIN_PROJECT_URL = {js(CROWDIN_URL)};",
        "",
        "/** The languages GridPlayer ships, sorted by code (English included). */",
        "export const LOCALE_MANIFEST: readonly LocaleMeta[] = [",
    ]
    for locale in manifest["locales"]:
        lines.append("  {")
        lines.append(f"    code: {js(locale['code'])},")
        lines.append(f"    tag: {js(locale['tag'])},")
        lines.append(f"    nativeName: {js(locale['nativeName'])},")
        lines.append(f"    englishName: {js(locale['englishName'])},")
        if locale["authors"]:
            lines.append("    authors: [")
            for author in locale["authors"]:
                url = "null" if author["url"] is None else js(author["url"])
                lines.append(f"      {{ name: {js(author['name'])}, url: {url} }},")
            lines.append("    ],")
        else:
            lines.append("    authors: [],")
        lines.append(f"    checked: {locale['checked']},")
        lines.append(f"    ai: {locale['ai']},")
        lines.append(f"    runtimeCompiledCount: {locale['runtimeCompiledCount']},")
        lines.append(f"    dictionaryKeyCount: {locale['dictionaryKeyCount']},")
        lines.append("  },")
    lines += ["];", ""]
    return "\n".join(lines)


def emit_required_sources(sources: list[str], pairs: list[tuple[str, str]]) -> str:
    lines = [
        "// Generated by scripts/i18n/import_upstream_qm.py — do not edit by hand.",
        "",
        "// The strings this build asks the dictionary for. The importer derives",
        "// them from `src/**`'s literal `tSource`/`tc`/`tp` calls, the `ActionDef`",
        "// titles of `src/runtime/actions.ts` (translated from data at menu-build",
        "// time), and the curated table below; a new dynamic source string belongs",
        "// in `scripts/i18n/import_upstream_qm.py`, then regenerate.",
        "",
        "/** Context-free English sources the UI shows. */",
        "export const REQUIRED_SOURCES: readonly string[] = [",
    ]
    for source in sources:
        lines.append(f"  {js(source)},")
    lines += [
        "];",
        "",
        "/** `(context, source)` pairs a `tc(context, source)` call needs. */",
        "export const REQUIRED_CONTEXT_SOURCES: readonly { context: string; source: string }[] = [",
    ]
    for context, source in pairs:
        lines.append(f"  {{ context: {js(context)}, source: {js(source)} }},")
    lines += [
        "];",
        "",
        "/**",
        " * Existing `locales/*.yml` keys mapped to the upstream source string with",
        " * the same meaning, so the Settings dialog (issue #15) follows a language",
        " * switch into the added languages without editing the dialog.",
        " */",
        "export const LOCAL_KEY_SOURCES: Readonly<Record<string, string>> = {",
    ]
    for key in sorted(LOCAL_KEY_SOURCES):
        lines.append(f"  {js(key)}: {js(LOCAL_KEY_SOURCES[key])},")
    lines += ["};", ""]
    return "\n".join(lines)


def dump_json(value: object) -> str:
    return json.dumps(value, ensure_ascii=False, indent=2, sort_keys=False) + "\n"


# --------------------------------------------------------------------------
# Generation
# --------------------------------------------------------------------------


def read_bundled_english(repo: Path) -> dict[str, str]:
    """The app's own English bundle, as `section.key -> text`.

    `nsh/i18n`'s fallback for a key a language lacks goes to the language
    without its last subtag and then to English **as the bundles name it**: the
    app's English bundle is `en-US`, so a language dictionary added at run time
    (whose chain ends at `en`, not `en-US`) would otherwise show a
    `<locale>.<key>` marker for every `settings.*` key. Each added language
    therefore carries these values as its English fallback; the five keys the
    Settings dialog gains a real translation for are overridden on top.
    """
    path = repo / "locales/en-US.yml"
    if not path.is_file():
        return {}

    values: dict[str, str] = {}
    section = ""
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("_version:") or line.strip() == "" or line.lstrip().startswith("#"):
            continue
        section_match = re.match(r"^([A-Za-z0-9_]+):\s*$", line)
        if section_match:
            section = section_match.group(1)
            continue
        entry = re.match(r'^\s+([A-Za-z0-9_]+):\s*"(.*)"\s*$', line)
        if entry is None:
            raise SystemExit(f"{path}: a line this reader does not understand: {line!r}")
        values[f"{section}.{entry.group(1)}"] = json.loads('"' + entry.group(2) + '"')
    return values


def bundled_locale_tags(repo: Path) -> set[str]:
    """The tags the app's own `locales/` files already provide."""
    directory = repo / "locales"
    if not directory.is_dir():
        return set()
    return {path.stem for path in directory.glob("*.yml")} | {
        path.stem for path in directory.glob("*.yaml")
    }


def generate(repo: Path, upstream: Path) -> dict[Path, str]:
    """Every generated file's path and text, relative to `repo`."""
    ts_files = sorted((upstream / UPSTREAM_TS_DIR).glob("*.ts"))
    if not ts_files:
        raise SystemExit(
            f"no .ts catalogs under {upstream / UPSTREAM_TS_DIR}: clone vzhd1701/gridplayer "
            "at the pinned commit first (AGENTS.md §7)"
        )

    commit = subprocess.run(
        ["git", "-C", str(upstream), "rev-parse", "HEAD"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()

    progress, contrib = read_metadata(upstream)
    messages_by_stem = {path.stem: parse_ts(path) for path in ts_files}

    missing_names = sorted(set(progress) - set(LANGUAGE_NAMES))
    if missing_names:
        raise SystemExit(f"no native name for {missing_names}: add them to LANGUAGE_NAMES")
    unknown_stems = sorted(set(messages_by_stem) - set(progress))
    if unknown_stems:
        raise SystemExit(f"catalogs without progress data: {unknown_stems}")

    sources, pairs = collect_required_sources(repo)
    bundled = bundled_locale_tags(repo)

    dictionaries: dict[str, dict[str, str]] = {}
    locales: list[dict] = []
    for code in sorted(progress):
        tag = tag_for_code(code)
        messages = messages_by_stem[code]
        counts = status_counts(messages)

        # English and the languages the app bundles itself keep their own
        # hand-written strings; the added languages get the curated mapping.
        added = code != "en_US" and tag not in bundled
        local_keys = LOCAL_KEY_SOURCES if added else {}
        dictionary = build_dictionary(
            messages,
            sources,
            pairs,
            local_keys,
            read_bundled_english(repo) if added else {},
            code == "en_US",
        )
        if "" in dictionary or any(value == "" for value in dictionary.values()):
            raise SystemExit(f"{tag}: an empty translation reached the dictionary")
        dictionaries[tag] = dictionary

        authors = [
            {
                "name": str(author.get("full_name", "")),
                "url": author.get("profile_url") or None,
            }
            for author in contrib.get(code, {}).get("authors", [])
            if author.get("full_name")
        ]
        entry = progress.get(code, {"checked": 100, "ai": 0})
        native, english_name = LANGUAGE_NAMES[code]
        locales.append(
            {
                "code": code,
                "tag": tag,
                "nativeName": native,
                "englishName": english_name,
                "authors": authors,
                "checked": int(entry["checked"]),
                "ai": int(entry["ai"]),
                "runtimeCompiledCount": counts["runtime"],
                "dictionaryKeyCount": len(dictionary),
                "messages": counts,
            }
        )

    # A TS import needs an identifier: `de-DE` becomes `de_DE`.
    names = {tag_for_code(code): code for code in progress}
    tags = sorted(dictionaries)

    manifest = {
        "upstreamCommit": commit,
        "upstreamUrl": UPSTREAM_URL,
        "crowdinUrl": CROWDIN_URL,
        "locales": locales,
    }

    files: dict[Path, str] = {}
    for tag in tags:
        stem = names[tag]
        files[OUT_DIR / "catalogs" / f"{tag}.ts"] = emit_catalog(
            tag, stem, dictionaries[tag], commit
        )
    files[OUT_DIR / "catalogs" / "index.ts"] = emit_index(tags, names, commit)
    files[OUT_DIR / "manifest.ts"] = emit_manifest_ts(manifest)
    files[OUT_DIR / "manifest.json"] = dump_json(manifest)
    files[OUT_DIR / "catalogs-data.json"] = dump_json(
        {"upstreamCommit": commit, "locales": {tag: dictionaries[tag] for tag in tags}}
    )
    files[OUT_DIR / "requiredSources.ts"] = emit_required_sources(sources, pairs)
    return {path: text for path, text in files.items()}


def reconcile_oracle(repo: Path, generated: dict[Path, str]) -> bool:
    """Compare this run's `status` counts with the committed oracle manifest.

    This is the guard that keeps the `lrelease` rule honest: if upstream's
    catalogs or our status mapping changed, the counts diverge and `--check`
    fails instead of committing dictionaries with the wrong messages.
    """
    oracle_manifest = repo / ORACLE_DIR / "i18n_manifest.json"
    if not oracle_manifest.is_file():
        eprint(f"note: no oracle manifest at {oracle_manifest}; reconciling nothing")
        return True

    committed = json.loads(generated[OUT_DIR / "manifest.json"])
    oracle = json.loads(oracle_manifest.read_text(encoding="utf-8"))
    by_stem = {entry["stem"]: entry for entry in oracle["locales"]}
    expected_commit = oracle["upstream_commit"]

    ok = True
    if committed["upstreamCommit"] != expected_commit:
        eprint(
            f"oracle: upstream commit {committed['upstreamCommit']} is not the pinned "
            f"{expected_commit}"
        )
        ok = False

    print("locale  total  status0  status1  status2  status3  runtime  oracle  ok")
    for locale in committed["locales"]:
        messages = locale["messages"]
        entry = by_stem.get(locale["code"])
        if entry is None:
            print(f"{locale['code']} is missing from the oracle manifest")
            ok = False
            continue
        expected = {
            "total": entry["total_messages"],
            "status0": entry["missing_empty_fallback_to_source"],
            "status1": entry["ai_unfinished_with_text_compiled"],
            "status2": entry["human_finished_compiled"],
            "status3": entry["vanished_excluded_from_runtime"],
            "runtime": entry["runtime_compiled_strings"],
        }
        match = all(messages[key] == value for key, value in expected.items())
        ok = ok and match
        print(
            f"{locale['code']:7} {messages['total']:6} {messages['status0']:8} "
            f"{messages['status1']:8} {messages['status2']:8} {messages['status3']:8} "
            f"{messages['runtime']:8} {entry['runtime_compiled_strings']:7}  "
            f"{'yes' if match else 'NO'}"
        )
    return ok


def write_files(repo: Path, files: dict[Path, str], check: bool) -> bool:
    """Write the generated files, or only verify them (`--check`)."""
    differing: list[Path] = []
    total = 0
    for relative, text in sorted(files.items()):
        target = repo / relative
        total += len(text.encode("utf-8"))
        if check:
            current = target.read_text(encoding="utf-8") if target.is_file() else None
            if current != text:
                differing.append(relative)
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text, encoding="utf-8")
        print(f"wrote {relative}")

    if check:
        if differing:
            for path in differing:
                eprint(f"out of date: {path}")
            eprint("run python3 scripts/i18n/import_upstream_qm.py to regenerate")
            return False
        print(f"OK: {len(files)} generated files are up to date ({total} bytes)")
        return True

    print(f"OK: wrote {len(files)} files ({total} bytes)")
    return True


# --------------------------------------------------------------------------
# Optional `.qm` cross-check (isolated PySide6 `lconvert`)
# --------------------------------------------------------------------------


def find_tool(name: str) -> Path | None:
    """A Qt tool of the PySide6 wheel in use, or `None` when it is not shipped.

    PySide6 6.12 ships `lrelease` but no `lconvert` (its Qt libexec directory
    holds only the code generators), so `--verify-qm` accepts either and says
    which one it used.
    """
    from pathlib import Path as _Path  # local: only `--verify-qm` needs the wheel

    entry_point = shutil.which(f"pyside6-{name}") or shutil.which(name)
    if entry_point:
        return Path(entry_point)

    import PySide6  # noqa: PLC0415

    package = _Path(PySide6.__file__).parent
    for candidate in (
        package / name,
        package / "Qt/libexec" / name,
        package / "Qt/bin" / name,
        package.parent / "PySide6/Qt/libexec" / name,
    ):
        if candidate.is_file():
            return candidate
    return None


def tool_version(tool: Path) -> str:
    """`lrelease version 6.12.1`, as the tool reports it."""
    result = subprocess.run([str(tool), "-version"], capture_output=True, text=True)
    return (result.stdout or result.stderr).strip()


def compile_qm(lrelease: Path, ts: Path, out: Path) -> None:
    """Compile one `.ts` with `lrelease` (argv list, never a shell string).

    No `-nounfinished`: exactly upstream's `build_resources.py` invocation.
    """
    result = subprocess.run(
        [str(lrelease), str(ts), "-qm", str(out), "-silent"],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        raise SystemExit(
            f"lrelease failed for {ts} ({result.returncode}): {(result.stderr or result.stdout).strip()}"
        )


def convert_qm(lconvert: Path, qm: Path, out: Path) -> None:
    """Convert one `.qm` into a `.ts` with the CLI binary (argv, never a shell)."""
    result = subprocess.run(
        [str(lconvert), "-i", str(qm), "-o", str(out), "-silent"],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        raise SystemExit(
            f"lconvert failed for {qm} ({result.returncode}): {result.stderr.strip()}"
        )


def verify_qm(upstream: Path) -> bool:
    """Cross-check the runtime rule against upstream's committed `.qm` files.

    **`lrelease` (always, when the wheel ships it)**: compiling each upstream
    `.ts` with the same invocation upstream uses and finding the bytes identical
    to the committed `.qm` proves the status rule — statuses 1 and 2 in, 0 and 3
    out — is the one that produced the catalogs users download, at the same Qt
    version. With that, the generated dictionary's texts (verified message by
    message against the `.ts` in `cargo test`) are the `.qm`'s texts.

    **`lconvert` (when the wheel ships it)**: converts each `.qm` back to `.ts`
    and compares the `(context, source) -> text` map with the one the status
    rule derives, message by message.
    """
    ts_dir = upstream / UPSTREAM_TS_DIR
    qm_dir = upstream / UPSTREAM_QM_DIR
    ts_files = sorted(ts_dir.glob("*.ts"))
    qm_files = sorted(qm_dir.glob("*.qm"))
    if not ts_files or not qm_files:
        raise SystemExit(f"no catalogs under {ts_dir} / {qm_dir}")

    lrelease = find_tool("lrelease")
    lconvert = find_tool("lconvert")
    if lrelease is None and lconvert is None:
        raise SystemExit(
            "neither lrelease nor lconvert is in this PySide6 wheel; "
            "install one (uv run --with PySide6)"
        )
    ok = True

    with tempfile.TemporaryDirectory(prefix="np-i18n-qm-", dir="/tmp") as work:
        if lrelease is not None:
            print(f"lrelease: {tool_version(lrelease)}")
            identical = 0
            differing = 0
            compared = 0
            for qm in qm_files:
                code = qm.stem
                ts_path = ts_dir / f"{code}.ts"
                if not ts_path.is_file():
                    print(f"{code}: no source .ts beside the .qm; skipped")
                    ok = False
                    continue
                compiled = Path(work) / f"{code}.qm"
                compile_qm(lrelease, ts_path, compiled)
                compared += 1
                if compiled.read_bytes() == qm.read_bytes():
                    identical += 1
                else:
                    differing += 1
                    print(f"{code}: compiled .qm differs from the committed one")
                    ok = False
            print(
                f"OK: {compared} catalogs compiled from .ts, {identical} byte-identical "
                f"to the committed .qm, {differing} differing"
                if ok
                else f"FAIL: {differing} of {compared} compiled catalogs differ"
            )

        total_expected = 0
        total_matched = 0
        total_missing = 0
        total_extra = 0
        total_differing = 0
        if lconvert is None:
            print(
                "lconvert: not shipped by this PySide6 wheel; the message-by-message "
                ".qm comparison is skipped (the byte-identical compile above covers it, "
                "and `cargo test --test i18n_catalogs` checks every text against the .ts)"
            )
        else:
            print(f"lconvert: {tool_version(lconvert)}")
            for qm in qm_files:
                code = qm.stem
                ts_path = ts_dir / f"{code}.ts"
                if not ts_path.is_file():
                    ok = False
                    continue
                converted = Path(work) / f"{code}.back.ts"
                convert_qm(lconvert, qm, converted)

                expected: dict[tuple[str, str], str] = {}
                for message in parse_ts(ts_path):
                    if message.compiled:
                        expected[(message.context, message.source)] = message.text
                compiled: dict[tuple[str, str], str] = {}
                for message in parse_ts(converted):
                    if message.text:
                        compiled[(message.context, message.source)] = message.text

                missing = sorted(set(expected) - set(compiled))
                extra = sorted(set(compiled) - set(expected))
                differing = sorted(
                    key for key in set(expected) & set(compiled) if expected[key] != compiled[key]
                )
                matched = len(set(expected) & set(compiled)) - len(differing)
                total_expected += len(expected)
                total_matched += matched
                total_missing += len(missing)
                total_extra += len(extra)
                total_differing += len(differing)
                print(
                    f"{code:6} expected={len(expected):5} matched={matched:5} "
                    f"missing={len(missing):3} extra={len(extra):3} differing={len(differing):3}"
                )
                if missing or extra or differing:
                    ok = False
            print(
                f"OK: lconvert {total_expected} runtime texts, {total_matched} matched, "
                f"{total_missing} missing, {total_extra} extra, {total_differing} differing"
                if ok
                else f"FAIL: {total_missing} missing, {total_extra} extra, "
                f"{total_differing} differing of {total_expected} runtime texts"
            )

    return ok


# --------------------------------------------------------------------------
# Entry point
# --------------------------------------------------------------------------


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Import GridPlayer's Qt translation catalogs into src/features/i18n."
    )
    parser.add_argument(
        "--upstream",
        type=Path,
        help="the GridPlayer checkout (default .cache/gridplayer-upstream)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="verify the committed generated files instead of writing them",
    )
    parser.add_argument(
        "--verify-qm",
        action="store_true",
        help="cross-check the compiled .qm catalogs with lconvert (needs PySide6)",
    )
    args = parser.parse_args(argv)

    repo = Path(__file__).resolve().parents[2]
    upstream = (args.upstream or (repo / ".cache/gridplayer-upstream")).resolve()
    if not upstream.is_dir():
        eprint(f"no upstream checkout at {upstream} (see AGENTS.md §7)")
        return 2

    if args.verify_qm:
        return 0 if verify_qm(upstream) else 1

    files = generate(repo, upstream)
    if not reconcile_oracle(repo, files):
        eprint("FAIL: the catalogs' status counts do not match the oracle manifest")
        return 1
    return 0 if write_files(repo, files, args.check) else 1


if __name__ == "__main__":
    sys.exit(main())
