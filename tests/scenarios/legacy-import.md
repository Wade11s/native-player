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
| Backup, atomic apply, read-only-directory failure, invalid patch | `settings_import::store_io` tests, pipeline test |
| One-time offer, Start Fresh, relaunch, manual review/apply, parse failure, summary content, collisions | `src/features/settingsImport/{controller.test.ts,LegacyImportDialogs.test.tsx}` |
| Qt → NSH conversion (macOS modifiers), real `keymap.bind` acceptance | `src/features/settingsImport/qtKeymap.test.ts`, dialog test |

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
   error message, no summary, and `settings.json` plus its backup untouched.
9. **Keymap.** Import a keymap with `Ctrl+O`; on macOS ⌘O must trigger Open
   (portable Qt `Ctrl` = Command), and `Meta+K` must become ^K. Unknown actions,
   `[ALL]` variants, mouse sequences, gestures and unparseable shortcuts must
   appear in the summary, not silently vanish; a shortcut shared with Save
   (⌘S) must be listed as a collision.
10. **Language fallback.** Import `player/language = fr_FR`: the app stays
    English and the summary warns about the missing translation.
11. **No mpv driver leakage.** After any import, `settings.json` must contain no
    `player/mpv_output`, `player/video_driver`, network, proxy, streaming,
    cookie or SponsorBlock key.
12. **Visual.** Light and dark screenshots of the prompt and the summary dialog,
    both platforms' focus rings and Escape handling — cloud `native-cloud` run
    (not fabricated locally).
