# ADR 0012 — Settings persistence, playlist overrides, recent lists and the unsaved-session flow (P1.9)

Status: Accepted · Issue: [#15](https://github.com/Wade11s/native-player/issues/15) · Baseline: NSH 0.10.1, upstream GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`.

## Context

Upstream GridPlayer keeps every setting in `QSettings` under flat slash paths
(`gridplayer/settings.py` `_default_settings`, 217 keys), resolves a video's
parameters through three tiers (`playlist_settings.py`), keeps two recent lists
(`models/recent_list.py`) and asks before discarding an unsaved playlist
(`player/managers/playlist.py`). SPEC §6.4, §6.8, §9.8 and §10.9 fix the parts
this app must keep and the parts it may not (no streaming settings, no
VLC/driver pages). Issue #15 asks for the P1 behaviour: a human-readable
`settings.json`, the three-tier precedence, recent lists, Save/Save As relative
paths, and a dirty-state prompt that survives the window's close button.

What was already here: `ext/player-core/src/playlist/` (the `.gpls` codec with
`Defaults` pinned to upstream's `_default_settings`, `Playlist::playlist_overrides`,
`PLAYLIST_ATTRS`, `VIDEO_DEFAULT_ATTRS`, `GRID_SETTING_KEYS`, the atomic writer
and `relativize_uri`), `src/runtime/actionTypes.ts`'s `ActionIntents` (P1.7) and
the `src/ui` control layer. This issue reuses all of them and adds no second
codec, no second defaults table and no second set of key strings.

## Decisions

### 1. `settings.json` is a flat object keyed by upstream's own slash paths

`${dataDir}/settings.json` holds **only the keys the user changed**, keyed
exactly as upstream's `QSettings` paths spell them:

```json
{
  "player/language": "zh_CN",
  "player/keymap": { "seek.forward": ["mod+right"] },
  "playlist/save_position": true,
  "playlist/unsaved_changes": "auto_save_ask",
  "recent_list_playlists": [{ "path": "/lists/a.gpls", "opened_at": 1751040000000 }],
  "recent_list_videos": [],
  "video_defaults/rate": 1.5
}
```

Three consequences, all wanted:

- **One spelling per setting.** `settings.json`, a `.gpls` `settings` object,
  the three-tier override map and the playlist codec's defaults table all use
  `video_defaults/rate`, `playlist/save_position` — never a Rust field name, a
  TSX name and a file name for the same thing.
- **Sparse and forward-compatible.** Setting a key to its default removes it, so
  a later change of an upstream default reaches the user; a key this build does
  not know is refused by `settings_set` (never silently stored). One limit is
  inherited from the codec, not added here: a `.gpls` `settings` key this build
  does not model is dropped on open (upstream's own `extra="ignore"` semantics;
  videos, lists and bookmarks keep their unknown fields), and `src/playlist` is
  outside this issue's files, so that stays as it was.
- **Readable and hand-editable.** No nesting decisions to get wrong; a user (or
  the P2.9 legacy importer) can edit it with a text editor.

Every key this build accepts is in `ext/player-core/src/settings/schema.rs`
(a registry: key → kind → upstream default). Defaults for `playlist/…` and
`video_defaults/…` are read from the codec's pinned table, so there is exactly
one copy.

### 2. A typed registry, not one struct field per setting

`AppSettings` wraps the sparse map and exposes typed accessors
(`rate()`, `volume()`, `volume_max()`, `unsaved_changes()`, `save_flag()`,
`keymap_overrides()`), while `settings_set(key, value_json)` is keyed by the
upstream string. A 200-field struct would still need a 200-arm `match` in front
of that key (or lose the unknown-key tolerance a JSON file needs), and every
later phase would edit one more enormous literal. The registry keeps validation
in one table: `Kind::{Bool, Int{min,max}, Float{min,max}, Enum, IntChoice,
Text, TextArray, Array, Object, Keymap, RecentList}`.

The P1 keys the dialog exposes:

| Group | Keys (defaults) |
|---|---|
| Appearance & locale | `player/language` (`en_US`), `player/color_scheme` (`system`) |
| Interface | `player/inhibit_screensaver` (true), `misc/mouse_hide` (true), `misc/mouse_hide_timeout` (5 s), `screenshots/format` (`png`), `screenshots/dir` (`""`) |
| Playback | `video_defaults/rate` (1.0, 0.2–12.0), `video_defaults/volume` (1.0 multiplier, 0–2.0), `video_defaults/volume_max` (100, one of 100/150/200), `video_defaults/cell_view_mode` (`fill`/`fit`/`stretch`), `video_defaults/end_action` (`loop_file` … `close`), `video_defaults/muted` (true) |
| Overlay | `playlist/overlay_show` (`pointer`/`always`/`never`), `playlist/overlay_delay` (0.3 s, 0–10), `playlist/overlay_timeout` (3 s, 0–60), `playlist/overlay_opacity` (70, 10–100), `playlist/overlay_on_load` (false) |
| Mouse & gestures | `playlist/disable_mouse_click_events`, `playlist/drop_action_internal`/`_external` (`insert`/`replace`), `playlist/folder_skip_hidden`, `playlist/seek_step_short`/`_medium`/`_long` (5/15/30 s, 0–600) |
| Grid & saving | `playlist/grid_mode` (`auto_rows`…`fixed`), `playlist/grid_fit`, `playlist/single_mode_strip` (`off`/`swap`/`fixed`), `playlist/save_position`/`_state`/`_window`/`_paths_relative`/`_all_settings`, `playlist/unsaved_changes` (`ask`/`discard`/`auto_save_discard`/`auto_save_ask`) |
| Interaction (stored, edited later) | any other `playlist/…` or `video_defaults/…` key upstream defaults, typed by its default |
| Lists & keymap | `player/keymap` (`{}`), `recent_list_videos`/`recent_list_playlists` (`[]`), `player/recent_list_max_size` (10) |

**Units at the boundaries** (a rule for later phases): `playlist/seek_step_*`
is **seconds** in the settings file (upstream), while P1.7's action manifest
takes **milliseconds** (`src/runtime/actionTypes.ts` `seekRelative(deltaMs)`);
`video_defaults/volume` is a **multiplier** (0–2.0) while `volume_max` and the
engine's volume are **percent**; `video_defaults/rate` is the multiplier itself.

### 3. Rust is the single writer; TSX owns the signal and the debounce

- `SettingsStore` (Rust) validates, writes **atomically** (`settings.json.tmp`
  → `fsync` → `rename` in the same directory) and answers the resolved
  snapshot. Nothing else writes the file.
- `src/features/settings/settingsController.ts` holds the snapshot in one
  signal and never keeps a second mutable settings object.
- Discrete changes (Switch, Select) write at once (`set`).
- Rapid changes (Slider, text) update the signal at once and write **one
  batch 300 ms later** (`setSoon`, `DEBOUNCE_MS`); `flush()` is called on
  dialog close, before Save and before the Quit/Open guard, and by tests.
  `dispose()` cancels the timer, so no timer outlives its dialog.
- **Write failure rollback:** the optimistic value is shown while pending, and
  a refused/failed write restores the last known good values and shows an error
  notice. A validation failure never reaches disk, and a failed atomic write
  leaves the previous file intact — so disk and memory can never disagree.
- The controller's scheduler is injectable so a unit test steps the debounce
  with no real timer.

Path resolution: `SettingsStore.resolveDataDir(explicit, env, host)` —
`--user-data-dir` value > `NATIVEPLAYER_DATA_DIR` (test hook) > the host's own
`process.dataDir`. An empty value counts as unset, and the Rust store and TSX
are handed the same answer by the shell. Every test opens its own temporary
directory; nothing automated reads the user's real application support.

### 4. Corrupt and unreadable settings recover; they never stop the launch

- Missing file: defaults, no warning.
- Not JSON, or not a JSON **object**: the file is moved aside to
  `settings.json.corrupt-<epoch_ms>` (`-1`, `-2`… when that name is taken, so no
  backup is overwritten), the app starts on the defaults and the snapshot
  carries `warning` + `recoveredFromCorrupt` + `corruptBackup`; the shell shows
  the warning non-blockingly.
- One stored value of the wrong type or out of range: that key alone is
  dropped with a warning (listed in the message); every other setting loads.
- A directory that cannot be created or read: defaults plus a warning. Only an
  explicit write can then fail, and it answers `{ok:false, error}`.

### 5. Three-tier precedence and `suppress_capture`

```text
video's own stored parameter  >  playlist override  >  global setting
```

`PlaylistSettingsSession` (`playlist_settings.rs`) implements upstream
`_PlaylistSettings` exactly, verified by `tests/settings_playlist_oracle.rs`
against every case of the golden fixture:

| Upstream | Ours |
|---|---|
| `get` override else `Settings()` | `get(key, globals)` |
| `set` (no-op while suppressed) | `set` (no-op while `suppress_depth > 0`) |
| `suppress_capture` (saves/restores `prev`) | `begin_suppress`/`end_suppress` **depth counter** — nested blocks count, an unmatched end is a no-op |
| `set_from_now_on` | global write is the caller's step (TSX `controller.set`); the override is updated **only if `is_overridden(key)`** |
| `reset` / `replace` / `clear` / `as_dict` | same |
| `is_keeping_all` (`playlist/save_all_settings`) | same key |
| `kept()` | overrides, or every `PLAYLIST_ATTRS` + `VIDEO_DEFAULT_ATTRS` value while keeping all |
| `keep_all(live)` | kept + live grid values, **existing overrides win** |
| `playlist_kwargs` | `video_defaults` written only when non-empty |
| `grid_values_from_state` / `grid_overrides_from_state` / `grid_defaults` / `grid_state_for_dump` | same, on our `GridState` (`Option` = "the file stored it"; `null` in the upstream dump means the same as our absent field) |

Opening a `.gpls` installs the file's `settings` into the session's overrides
under suppression-equivalent semantics: the load applies values directly (it is
not a user change), so nothing is captured by side effect. `applied_grid_state`
gives the live grid the playlist's own attributes and the globals for the rest.

The issue's acceptance case is proved twice: a `.gpls` with
`video_defaults.rate = 1.5` gives a newly added video 1.5 (tier 2) while an
entry that stores `rate: 1.0` keeps 1.0 (tier 1) — `effective_value` /
`effective_tier` in Rust, `effectiveGet` over the bridge, and a real save in
`tests/settings_document.rs`.

### 6. Dirty tracking is a content fingerprint; positions are never in it

`src/features/settings/playlistSession.ts` keeps `revision`/`savedRevision` for
diagnostics, but `isDirty()` compares a **canonical fingerprint** of the
document's serializable state (videos, preserved entries, overrides, grid,
bookmarks, lists, window state, snapshots) with the fingerprint taken at the
last open/save. Reasons:

- a 200 ms position tick must not dirty the document (the issue's explicit
  rule) — positions are not in the fingerprint and `notePlaybackTick()` touches
  no state at all;
- a structural change reverted (add a cell, remove it; aspect A → B → A) is not
  a change, which a revision counter would get wrong;
- writing the **default** value of an override *is* a change (the file would
  then store `rate: 1`), so returning to the baseline means `resetOverride`,
  not writing the default. Recorded in the tests.

When `playlist/save_position` is on, positions are snapshotted from the engine
by the injected `snapshotPositions()` **at save time only** and written into the
video entries; the codec's own `save_position` rule decides whether they reach
the file (and `save_state` does the same for `playback_state`).

The baseline is reset **after** `applyPlaylist` gives the opened document to the
shell, so a clean file never opens dirty (the upstream regression the issue
names).

### 7. Save / Save As always compute paths against the target file's folder

`PlaylistSettings.save` (Rust) writes through the codec's atomic writer with
`base_dir = playlist_base_dir(target)`, so:

- `folderA/list.gpls` holding `../videos/a.mp4` reloads to the original
  absolute file;
- Save As into `folderB/sub/list.gpls` rewrites it to `../../videos/a.mp4`,
  which reloads to **the same file on disk** (`tests/settings_document.rs`
  asserts both the stored relative text and the resolved absolute path on a real
  temporary tree).

A new video's fields come from tier 2 then the globals; an entry that already
carries `rate: 1.0` keeps it. Entries preserved for a missing local file are
re-appended, so a save never deletes a file that is only away.

`Save`: untitled documents ask the panel first (default name from the first
video's title/file name, sanitized to `[/:\\NUL] → -`, else `Untitled.gpls`;
the `.gpls` extension is added when the panel left it out). A cancelled panel
answers `{ok:false, cancelled:true}` and writes nothing. `Save As` always asks.

### 8. The unsaved guard is upstream's `check_playlist_save`, verbatim

`src/features/settings/unsavedFlow.ts` ports
`gridplayer/player/managers/playlist.py:454-500`:

```text
clean                                        → proceed
mode == discard                              → proceed (nothing saved)
mode in {auto_save_discard, auto_save_ask}:
  titled document, save ok                   → proceed
  titled document, save cancelled/failed     → ask
  untitled and auto_save_discard             → proceed (discard)
  untitled and auto_save_ask                 → ask
otherwise                                    → ask

ask: Save → savePlaylist(); proceed only if it succeeded
     Discard → proceed
     Cancel  → stop; the dirty document is untouched
```

The guard is pure: the prompt and the save are injected. Quit and the window's
close button share one re-entrancy flag (`quitInFlight`): a second signal while
the prompt is up, or after the app was told to quit, is a no-op, so the user is
never asked twice; a Cancel clears the flag and never calls `Application.quit`.

The production prompt is the **only** place in this feature that imports
`nsh/base`: a three-action `AlertDialog` (Cancel / Discard / Save), because
`src/ui`'s `showAlert` is deliberately a two-action confirmation and `src/ui`
is outside this issue's ownership. `actionOf` maps the action id (never a
label) back to the guard. Tests never reach it: they script the prompt or drive
a mounted dialog.

### 9. Recent lists: stored in `settings.json`, capped at 20, never pruned silently

`recent_list_videos` / `recent_list_playlists` keep `{path, opened_at}` entries
under upstream's own key names: canonical absolute local paths (streaming URLs
are never recent-list entries here, since they never open), newest first,
deduplicated by path, capped at **20** (`RECENT_LIMIT`; upstream's
`recent_list_max_size` default of 10 stays a display setting).

`RecentList.add` keeps upstream's batch rule (`for item in reversed(items)`:
remove an earlier occurrence, insert at 0), so `add([a, b])` leaves `a` in front
of `b` — the multi-file open order. One open is `add([path])`.

Existence is the caller's injected answer (`recentLists.ts`), so a render never
stats the disk: a missing entry stays in the list, is shown dimmed with a
`File missing` tooltip, and picking it prunes it and says so instead of trying
to play. `pruneMissing()` is an explicit action. A recent playlist goes through
the dirty-guarded `openPath`; a recent video goes through the shell's injected
`openVideoPath` without a dirty prompt (it adds a cell rather than replacing
the document).

### 10. i18n: `locales/` only, no `nsh.json` edit, runtime switching

`locales/en-US.yml` and `locales/zh-CN.yml` are nsh's `_version: 1` per-language
format. `nsh-i18n-0.10.1` reads `LOCALES_DIR` beside `nsh.json` with no key of
its own (`read_translations`, `app_locales(translations, None)`), so **`nsh.json`
is untouched**; `nsh check` generates `Translations`/`TranslationLocales` from
the files, which is why `t("settings.title")` is type-checked and
`t("unsaved.title", { name })`'s parameter is too.

The controller applies `player/language` through the injected `applyLocale`
(`nsh/i18n` `setLocale`; `en_US` → `en-US`, `""`/`system` → `null`), so the
selector changes the running app with no restart, and `applyStartupSettings()`
applies the persisted choice at bootstrap. Because `setLocale` is app-wide in
the shared test process and `nsh/i18n` exports no `locale()` getter, every test
that changes it restores `en-US` in a `finally`.

### 11. Settings dialog and the playlist scope

`src/features/settings/SettingsDialog.tsx` is the `ui` `Dialog` with a row of
section buttons and a `Scroll` body. Every control has a visible label that is
also its `accessibilityLabel`, so a test presses it by name. Never read a prop
in the component body: `scopeOf()` is asked inside each JSX binding, and the
controller's `value(key)` reads its signal, so a change re-renders exactly the
rows that read it. Closing flushes pending writes first.

`scope: "playlist"` binds the playlist-scoped rows to the open document:
`isOverridden` shows the marker and a **Reset** button
(`resetOverride`), which is the issue's `is_overridden` / `reset_override` /
"Reset to default" requirement. The general app-scoped section is hidden there
(those settings are not part of a playlist).

The keymap overrides are exposed (`player/keymap`, `controller.keymapOverrides()`)
and the dialog shows their count; the graphical editor is P3.3.

### 12. Shell wiring this issue does not perform

The shell (orchestrator merge) wires two things, both import-only for this
branch:

```tsx
// src/features/settings/actionIntents.ts — spread into the action registry
const intents = {
  ...createSettingsActionIntents({
    session,
    openSettings: () => settingsOpen.set(true),
  }),
};
<ActionRoot intents={intents} … />

// The main window: the red button asks, `Application.quit` runs afterwards.
<Window
  id="main"
  closeOnPress={false}
  onClosePress={(event) => {
    void session.requestClose();      // reasons: closeButton | shortcut | menu | taskbar | system
  }}
  …
/>
```

`requestQuit`/`requestClose` guard re-entrancy and only call the injected
`quit` (production: `Application.quit()` from `nsh`) after the prompt passes.
Per NSH, `Application.on("quit")` cannot keep the app running, so a custom Quit
menu item must call `requestQuit` rather than `role: "quit"` (P1.7 already
declares the intent that way).

### 13. Verification posture

Pure headless only under the owner's temporary rule: `./scripts/ci-verify.sh`,
`nsh test` (no `--target`) and `cargo test`. No `--target` run, no native host,
no real `~/Library`, no real panel, no modal alert, no real quit, no clipboard.
The dialog's light/dark screenshots and the native alert's real appearance are
deferred to the orchestrator's cloud `native-cloud` workflow; no image was
fabricated. Evidence: `docs/spike/p1.9-settings-verification.md`.

### 14. The oracle fixture's own artifacts (documented, never silently skipped)

`tests/fixtures/settings/playlist_settings_oracle.json` was generated from real
upstream code with a JSON-safe seed and **no `Settings()` migrations**. Four
differences are therefore expected and each is handled by an explicit, counted
normalization in `tests/settings_playlist_oracle.rs`:

1. `video_defaults/audio_levelling`, `equalizer`, `subtitle_encoding` are absent
   from the fixture's globals, so its keep-all cases show `null`; the real
   post-migration defaults are `off`/`off`/`""` and are pinned by the codec's
   `tests/fixtures/parity/settings_defaults_table.json`.
2. `playlist/overlay_parts` is the raw `_default_settings` empty set; a real
   `Settings()` fills the ten default parts on first read (pinned there too).
3. `playlist/overlay_marks_shown` and `playlist/tile_snaps` come from Python
   `set`s, so the fixture's order is Python's; comparisons are
   order-insensitive.
4. `grid_dump_cases` record upstream's `model_dump(exclude_unset=True)`: the
   fixture's `cells`/`tiles`/`locked_*`/`sizes` shapes are simplified and empty
   arrays are explicit. Our `GridState` omits empty collections (absent and `[]`
   read the same) and its `cells` are objects; those fields are listed in the
   test as `SHAPE_MISMATCH` and asserted no broader. `model_fields_set` becomes
   our `Option::Some` — a loaded file's stored attributes are exactly the
   `Some`s, so `grid_overrides_from_state` is exact.

## Consequences

- One settings writer, one defaults table, one key vocabulary: a later phase
  adds a key to the registry and a control to the dialog, nothing else.
- A settings file can always be read by an older build (unknown keys are
  refused on write but a `.gpls` keeps them) and a newer build's defaults reach
  old files.
- The dirty rule is content-based, so no nagging about a reverted view or a
  playing video, and Save As is the only path that changes where a document
  lives.
- Cost: `settings.json` is read once per launch and written once per change
  batch; the store is not a reactive engine, and TSX must call `flush()` at the
  boundaries named above. Documented and tested.
- One inherited limit: an unknown `settings` key in a `.gpls` is dropped when
  the file is opened and saved again (the codec's upstream-compatible
  `extra="ignore"`; changing that means editing `src/playlist`, which this
  issue may not). Unknown per-video fields, lists and bookmarks do survive.
