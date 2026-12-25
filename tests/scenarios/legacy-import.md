# Scenario — Legacy GridPlayer settings import (P2.9, issue #24)

A one-time, opt-in import of GridPlayer's `QSettings` settings and keyboard
shortcuts into NativePlayer, from a legacy INI (`settings.ini`) or a macOS
`.plist`. One-way snapshot; the GridPlayer files are never written.

**Automated coverage** (pure headless only on this Mac — see
`docs/spike/p2.9-legacy-import-verification.md`):

| Step | Automated proof |
|---|---|
| 214 upstream migration cases (typed map + real INI text) | `ext/player-core/tests/settings_import_oracle.rs` |
| Real PyQt6 INI/XML/binary-plist fixtures import with expected values | `ext/player-core/tests/settings_import_pipeline.rs`, `settings_import::bridge` tests |
| Non-ASCII (CJK, emoji, quoted) values survive parsing, migration, validation and the write — never Latin-1 mojibake | `settings_import::ini::tests::{raw_utf8_values_are_decoded_without_mojibake,qt_byte_escapes_decode_the_way_qt_writes_them,invalid_utf8_values_are_skipped_and_never_mojibaked}`, `settings_import_oracle.rs::a_real_qt_ini_file_keeps_non_ascii_and_punctuated_values_exactly`, `settings_import_pipeline.rs::a_cjk_subtitle_font_survives_migrate_map_validate_and_apply` |
| `#`-colour and inline `;`/`#` values are not read as comments | `settings_import_oracle.rs::a_real_qt_ini_file_with_its_sections_lands_on_the_expected_flat_keys`, pipeline test `video_defaults/subtitle_color` assertion |
| Backup, atomic apply, read-only-directory failure, invalid patch, "imported but the record failed" | `settings_import::store_io` tests (`a_failed_offered_flag_write_reports_that_the_settings_were_applied`, …), `settings_import_pipeline.rs`, `settings_import::bridge::tests::apply_import_reports_an_applied_flag_failure_as_applied` |
| Recent-list child keys categorised as kept locally, not "no setting for this key" | `settings_import::map::tests::recent_list_child_keys_are_kept_locally_not_unmapped` |
| Portable candidate ordering follows upstream `app_dir.py` | `settings_import::locate::tests::a_portable_build_outranks_the_standard_locations_like_upstream` |
| One-time offer, Start Fresh, relaunch, manual review/apply, parse failure, summary content, collisions, truthful error wording | `src/features/settingsImport/{controller.test.ts,LegacyImportDialogs.test.tsx}` |
| Qt → NSH conversion (macOS modifiers, every button's click and drag sequence), real `keymap.bind` acceptance | `src/features/settingsImport/qtKeymap.test.ts`, dialog test |

## Steps for the native / cloud run (not executed locally)

1. **First launch, no settings, no GridPlayer.** Start NativePlayer with a fresh
   `--user-data-dir`. Expect: no prompt; `settings.json` is created normally.
2. **First launch with GridPlayer's file present.** Seed a temp home with
   `~/Library/Application Support/GridPlayer/settings.ini` (or
   `~/Library/Preferences/vzhd1701.GridPlayer.plist`). Expect: the prompt
   "Import settings from GridPlayer?" with the file path.
   1. Press **Import Settings** → summary shows settings/shortcut counts,
      skipped categories, unmapped keys and any collisions; `settings.json`
      holds the imported values; `legacy-import.json` has
      `decision: "imported"`.
   2. Quit and relaunch → no prompt.
3. **Start Fresh.** On a fresh profile press **Start Fresh**. Expect: no import,
   `legacy-import.json` has `decision: "start_fresh"`; relaunch → no prompt.
4. **Dismiss.** Press Escape/backdrop on the prompt → `decision: "dismissed"`;
   relaunch → no prompt.
5. **Existing settings.** With a `settings.json` present, launch with a legacy
   file: no prompt (never overwrite silently).
6. **Manual import.** Settings → General → "Import from GridPlayer…". Expect:
   review screen shows the source path, the replace warning and the automatic
   backup notice; **Import Settings** writes
   `<dataDir>/settings.json.pre-import-backup` first, then applies; the summary
   shows the backup path.
7. **Choose file.** The dialog's "Choose GridPlayer settings file…" opens a
   read-only panel filtered to `.ini`/`.plist`; a copied GridPlayer file imports
   the same way (the panel opens nothing in automated runs — the picker is
   injected).
8. **Corrupt file.** Point the picker at a truncated/garbage file. Expect: an
   error message, no summary, and `settings.json` plus its backup untouched;
   the error says nothing was changed (which is true for a parse failure).
8b. **Record write fails after the settings went in** (a full disk or a blocked
   `<dataDir>/legacy-import.json`). Expect: an error that says the settings
   **were** imported, points at `settings.json.pre-import-backup`, and never
   claims nothing was changed.
9. **Keymap.** Import a keymap with `Ctrl+O`; on macOS ⌘O must trigger Open
   (portable Qt `Ctrl` = Command), and `Meta+K` must become ^K. Unknown actions,
   `[ALL]` variants, mouse sequences (`Back-Drag`, `Forward-Drag`, `Task-Drag`
   included), gestures and unparseable shortcuts must appear in the summary, not
   silently vanish; a shortcut shared with Save (⌘S) must be listed as a
   collision.
9b. **Non-ASCII settings.** Import a GridPlayer file whose
   `[subtitles] font` is `思源黑体` (real Qt writes it as raw UTF-8). Expect:
   Settings → New Videos shows that exact font, and `settings.json` holds
   `video_defaults/subtitle_font: "思源黑体"` — never `æ\x80…` mojibake.
10. **Language fallback.** Import `player/language = fr_FR`: the app stays
    English and the summary warns about the missing translation.
11. **No mpv driver leakage.** After any import, `settings.json` must contain no
    `player/mpv_output`, `player/video_driver`, network, proxy, streaming,
    cookie or SponsorBlock key.
12. **Visual.** Light and dark screenshots of the prompt and the summary dialog,
    both platforms' focus rings and Escape handling — cloud `native-cloud` run
    (not fabricated locally).
