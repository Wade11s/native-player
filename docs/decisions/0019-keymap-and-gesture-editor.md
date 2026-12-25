# ADR 0019 — The keyboard shortcut and mouse gesture editor

- **Status**: accepted
- **Issue**: [#27](https://github.com/Wade11s/native-player/issues/27) (`P3.3`)
- **Builds on**: ADR `0011` (action registry and menus, `#13`), ADR `0012`
  (settings persistence, `#15`), ADR `0010` (overlay and input model, `#12`),
  ADR `0017` (legacy GridPlayer settings import, `#24`)
- **Upstream**: `vzhd1701/gridplayer` commit
  `0d395209d6a59a98c64019ab0fbe92d147602f83`

This ADR records the decisions behind `src/features/shortcuts/`: the canonical
notation, the one flat settings map, the single live binding owner, the recorder
and its Escape rule, the conflict policy, the mouse/gesture dispatcher, the
`Reopen Closed Video` port, the catalog audit and the exclusions, the file
format, and what is deferred to the shell and to the cloud CI VM.

---

## 1. Upstream sources this port is verified against

| Upstream | What is ported | Local file |
| --- | --- | --- |
| `gridplayer/utils/keymap.py` (694 lines) | `MouseButtonSequence`, `WheelNotches`, `normalize_shortcut`, `normalize_shortcuts`, `default_shortcuts`, `default_keymap`, `drag_problem`, `fit_shortcuts`, `merge_keymap`, `dedupe_keymap`, `sparse_overrides`, `gesture_shortcuts`, `is_gesture_press`, `modifiers_after`, `drop_switch_modifier`, `normalize_key_sequence`, `key_sequence_from_event`, `split_shortcuts`, `find_duplicate_shortcuts`, `HOLD_KEYS`, `WHEEL_NOTCH`, `WHEEL_PAUSE_MS` | `keymapRules.ts` |
| `gridplayer/params/gestures.py` (61 lines) | `GESTURES`, `GestureKind`, `HOLD_KEYS`, `gesture_title` | `keymapRules.ts` |
| `gridplayer/models/keymap_overrides.py` (27 lines) | the `KeymapOverrides` root model (sparse map, `bool`/`items`/`get`/`[]`) | `keymapRules.ts` |
| `gridplayer/player/managers/actions.py:212-360` | `apply_bindings` (one keymap, `split_shortcuts`, the mouse reverse index), `handle_mouse_event` (click/wheel gating, one trigger per notch) | `shortcutBindings.ts`, `mouseGestureDispatcher.ts` |
| `gridplayer/widgets/video_block.py:912-960` | `wheelEvent` gated by `playlist/disable_mouse_wheel_events`; `mouseReleaseEvent`/`mouseDoubleClickEvent` gated by `playlist/disable_mouse_click_events`; the press **not** gated | `mouseGestureDispatcher.ts` |
| `gridplayer/player/managers/pan.py:150-170`, `zoom_select.py:270`, `drag_n_drop.py:461`, `free_tiles.py:193,328` | a gesture press is `is_gesture_press`; the drop key is `drop_switch_modifier` | `mouseGestureDispatcher.ts` |
| `gridplayer/player/managers/closed_videos.py` (146 lines), `utils/time_txt.py` (`get_time_txt`, `timed_title`), `utils/qt.py` (`count_txt`) | `KEPT_CLOSES`, `remember`, `forget`, `reopen`, `menu_generator`, `_menu_title`, `timed_title`, `count_txt` | `closedVideos.ts` |
| `gridplayer/tests/test_closed_videos.py` | every branch's expected value (including `"d.mp4 and 2 more"`, `"b && c.mp4"`, `"a.mp4\t01:42"`) | `closedVideos.test.ts` |

**Verification**: `src/features/shortcuts/fixtures/keymap_gestures_oracle.json`
(725,725 bytes, SHA-256 `bee6c2193f178dc2bb362a976ea9fb5b063ce432e7ca9e77a4e82bb8d32382de`)
was produced by executing those upstream functions **verbatim** (AST-extracted)
against real PyQt6 value types in an isolated `QT_QPA_PLATFORM=offscreen`
process that never created a `QCoreApplication`, so no AppKit object was ever
initialized. `keymapRules.test.ts` replays **all 21 case buckets** — 1,726 entries
(1,716 non-wheel case rows plus the 10 wheel sequence rows, which hold 41 wheel steps
between them) — and its first test pins
every bucket's length against `oracle.counts` so no case can be skipped
silently. The committed JSON
is byte-identical, and the typed literal the tests read
(`fixtures/keymapOracleData.ts`) carries the SHA-256, byte length, canonical
JSON length and a 64-bit FNV-1a digest, all asserted.

---

## 2. One flat map, one settings key, one notation

**Decision.** Every keyboard shortcut, mouse chord and gesture override lives in
the single setting `player/keymap` as a sparse map of `string → string[]`:

```json
{
  "playback.playPause": ["P"],
  "file.closeVideo": ["Ctrl+W", "Ctrl+F4"],
  "video.zoomIn": ["+", "Ctrl+Wheel-Up"],
  "gesture:pan": ["Ctrl+Drag", "Alt+Drag"],
  "gesture:drop_switch": ["Hold Alt"]
}
```

**Why.** This is exactly upstream's `models/keymap_overrides.py` shape — one
`KeymapOverrides` root model holding `action_id → [shortcuts]`, where the keys
are upstream action names and the four `gesture:*` ids and the values may hold
mouse sequences (`"Click"`, `"Ctrl+Wheel-Up"`) beside keyboard chords. The
issue's shorthand "(gesture_id → action_id)" describes the *UI* mapping options;
what upstream persists is the gesture's **shortcuts**, and mirroring that means
an imported GridPlayer settings file, a NativePlayer export and the editor all
speak one language.

**Storage proof.** `#15` maps `"player/keymap"` to `Kind::Keymap`
(`ext/player-core/src/settings/schema.rs:190`), whose validation is
`value.as_object().is_some_and(|map| map.values().all(|b| b.as_array().is_some_and(|keys| keys.iter().all(Value::is_string))))`
(`schema.rs:307`) — any object of string arrays passes, `[]` and `gesture:*`
included, and `"playback.playPause": "mod+right"` or `[1]` or a top-level array
is refused with a message (`schema.rs:331`). `keymapOverrides(handle)`
(`schema.rs:489`, `bridge.rs:225`) reads it back as `BTreeMap<String, Vec<String>>`.
`keymapStore.test.ts` proves both halves against the **real** Rust store on a
unique temporary data directory: a persisted map round-trips, and the three
malformed shapes are refused while the previous settings stay intact.

**Canonical notation.** The internal and persisted notation is upstream's **Qt
portable text** (`"Ctrl+Shift+O"`, `"Enter"`, `"Esc"`, `"Middle-Drag"`,
`"Hold Shift"`), because that is what `normalize_shortcut` produces and what the
oracle pins. NSH's own keystroke syntax (`"mod+p"`, `"space"`, `"ctrl+right"`) is
a *boundary* notation: applied on the way into `keymap.bind`, accepted on the way
in from a `#24` import, and printed on the way out by `keymap.label`.

`canonicalizeKeymapInput` therefore accepts three shapes and answers canonical
Qt overrides:

1. upstream names (`"Play / Pause"`) mapped through `ActionDef.upstreamKey`;
2. local ids (`"playback.playPause"`);
3. `gesture:*` ids and the extra `shortcuts.reopenClosedVideo`.

A value may be a single string (a hand-written or migrated file that lost its
array — documented tolerance) or an array; anything else is dropped with a
reason. Unknown keys are reported, and are exactly what upstream's
`merge_keymap` skips. `looksLikeNshChord` is the deterministic NSH/Qt test: a
chord whose **first** token is lowercase `mod` or `ctrl` is NSH (that is the
spelling `toNshKeystroke` writes), and so is an all-lowercase chord whose key is
one of NSH's own names (`space`, `escape`, `pagedown`, `plus`, …); everything
else is Qt. `toCanonicalQt` retries the other reading when Qt refuses a string,
so an unusual modifier order never silently drops a binding.

**Round-trip proof.** `nshChordToQtChord` is the exact inverse of
`toNshKeystroke` (`src/runtime/actionTypes.ts`), including the two shifted
punctuation keys — NSH `shift+plus` is Qt's `+` (Key_Plus) and NSH `shift+8` its
`*` (Key_Asterisk), the spellings upstream's defaults use for `Zoom In` and
`Zoom Reset`. `canonicalMap.test.ts` asserts
`toNshKeystroke(normalizeShortcut(nshChordToQtChord(k))) === k` for **every**
one of the 28 `ActionDef.defaultKey` values, and the modifier mapping is the
inverse of `QT_MODIFIERS`: `mod` ↔ Qt `Ctrl` (Command on macOS), `ctrl` ↔ Qt
`Meta` (the physical Control key).

---

## 3. Local defaults, and the snapshot test

`localDefaults()` is the map every override is compared against: all 102 local
actions (`#13`), the extra `shortcuts.reopenClosedVideo`, and the three settable
gestures — 106 entries, the shape of upstream's `default_keymap()` for the local
subset.

`ActionDef.defaultKey` is **one** NSH keystroke, while upstream's default may
give an action several (a second alternative chord, a mouse chord, a media key,
a click). `EXTRA_DEFAULT_BINDINGS` carries exactly those, each cited from
`params/actions.py` as the oracle recorded it:

| Action | Extra default | Upstream |
| --- | --- | --- |
| `file.closeVideo` | `Ctrl+F4` | `Close`: `["Ctrl+W", "Ctrl+F4"]` |
| `playback.pauseAll` | `Media Pause` | `Pause [ALL]` |
| `playback.toggleSingleMode` | `Double Click` | `Single Mode ON / OFF` |
| `video.zoomIn` | `Ctrl+Wheel-Up` | `Zoom In`: `["+", "Ctrl+Wheel-Up"]` |
| `video.zoomOut` | `Ctrl+Wheel-Down` | `Zoom Out`: `["-", "Ctrl+Wheel-Down"]` |
| `playback.playPause` | `Click` | `Play / Pause`: `["Ctrl+Space", "Click"]` (its keyboard chord is a documented `#13` deviation) |

**Acceptance test.** `canonicalMap.test.ts` and `keymapStore.test.ts` compare
every catalog entry whose `upstreamKey` names a non-empty upstream default, and
which `KEYMAP_DEVIATIONS` does not list, against the oracle's
`default_keymap_upstream_full` — **24 actions, exact list equality**, with the
deviation count (6 by this filter, 7 in the registry) and the extras' count (5
outside the filter) asserted so neither can drift silently. The three settable
gestures are compared exactly; `gesture:move_video` is `FIXED` and has no
upstream default entry.

**Media keys.** `Media Pause` is stored and displayed but **never bound**: NSH's
keystroke grammar (`.nsh/types/nsh/index.d.ts`, `Keymap`) has no media keys, and
`toNshKeystroke` would lowercase it into a nonsense keystroke instead of
refusing. `isNshKeystroke` filters every chord whose key token has a space, so
`Media Play` and `Toggle Media Play/Pause` are shown, persisted and never handed
to `keymap.bind`. This is the one honest runtime gap in the defaults table.

---

## 4. The single live binding owner

Two owners, one disposer (`shortcutBindings.ts`):

1. **`bindActionKeymap`** (`#13`) keeps every action with a `defaultKey`
   (`keymappedActions()`, 19 of them): it applies `when: "notEditing"`, the
   `repeat` flag and the single-owner unbinding. It is given only the
   **keyboard half** of the effective map (`toNshKeymapOverrides`, built from
   `splitShortcuts`), so a mouse sequence or a hold key can never reach
   `keymap.bind` and never produces the `console.error` a rejected binding
   does.
2. **`bindShortcutEntries`** owns what it cannot: actions with no `defaultKey`
   that the user bound, the extra `Reopen Closed Video` entry, and a
   **menu-owned** action whose list the user changed. The same
   `when: "notEditing"` and `repeat` apply.

Menu-owned actions (App/File items, ADR `0011`) keep macOS's own key equivalent
until the user changes them; binding *their* untouched default through the
keymap is both redundant and refused by NSH for reserved keystrokes
(`keymap.bind("mod+q")` fails with "it quits the app"), so the port binds them
only once overridden. The keymap handler wins over the menu (`key=1 menu=0`,
P0.4), so a changed chord really takes effect; the menu item keeps *displaying*
upstream's default until the menu builder reads overrides — see §12.

`KeymapStore` is the only writer of `player/keymap` and the only caller of the
binding port. `applyLive()` binds; `beginRecording()`/`endRecording()` keep a
depth counter and suspend/resume, so nested recorders and a double close are
safe; `dispose()` unbinds.

---

## 5. The recorder, and the Escape rule

**Key capture.** NSH delivers hardware keys to a **focused view** that declares
`captureKeys` and `onKeyDown` (`.nsh/types/nsh/types.d.ts:1041-1043,1106-1108`;
`KeyEvent` at `:559-576`: `key`, `code`, `modifiers { control, alt, shift,
platform, altGraph }`, `repeat`, `defaultPrevented`, `timestamp`, `cancelled`,
`isComposing`). `KeyRecorderDialog` is that view: `focusable`, `captureKeys="all"`,
`ref` → `focus()`, `onKeyDown` → `ShortcutRecorder`.

**The chord is built from `code`, not `key`.** NSH's keystroke grammar names
"the character a key types on the US layout without Shift", so Shift+1 reports
`key: "!"` — which NSH cannot name — while `code: "Digit1"` gives `1` plus the
Shift modifier. Qt's two shifted-punctuation names are honoured, so Shift+= and
Shift+8 record `+` and `*`, the defaults' own spellings.

**Nothing fires while recording.** The dialog alone cannot stop an app shortcut
(a `keymap.bind` binding is asked *before* the view), so the store suspends the
whole keymap for as long as the recorder is open. `KeymapEditor.test.tsx` drives
the real keyboard: with the recorder closed, `space` runs the Active Cell's
pause; with it open, `space` and `mod+right` run **nothing** and `isBound()` is
false; cancel rebinds and `space` pauses again.

**Escape rule** (deterministic, implemented and tested):

- a bare `Escape` with nothing showing **arms** the Escape binding — the dialog
  says "Press Escape again to bind Escape";
- a second `Escape` with nothing showing **binds `Esc`**;
- a bare `Escape` with a candidate showing **clears** it and arms, so a
  mistyped chord needs no Cancel;
- **Bind Escape** does in one press what two Escapes do;
- **Cancel**, the dialog's Escape dismissal and the backdrop close the dialog
  and write nothing.

**Headless limitation (probed, documented, not worked around).** `nsh test`'s
headless engine routes `app.keyboard.press` to the app keymap, then the menu,
then a focused input, then Escape — it never synthesizes a hardware key into a
view's `onKeyDown`. The probe and its exact observations are in
`docs/spike/p3.3-shortcuts-verification.md` §2. The tests therefore feed the
recorder's own capture handler through a documented **harness slot**
(`KeyRecorderDialog.harness` / `KeymapEditor.recorderHarness`, which the app
passes nothing to), using the same `KeyEvent` shape the platform sends; the
keyboard itself still proves the suspension. Native key delivery is verified on
the cloud VM (`native-cloud-test.yml`) with the app's real AppKit host.

---

## 6. Conflict policy

`recordCandidate` normalizes the candidate and asks `fitShortcuts` whether the
target can hold it at all (a drag on an action, a hold key anywhere but the
drop-switch gesture, a second hold key are refused with a reason). It then names
every other action already holding the chord in the same
`(shares_keys, chord)` bucket that `dedupeKeymap` uses.

| Choice | What it does |
| --- | --- |
| **Reassign** | Computes the next effective map with the chord moved to the candidate's action and removed from every conflicting owner, then stores `sparseOverrides(next, defaults)`. The old owner keeps its other bindings (Play/Pause keeps `Click`) and remains a manifest action, so a menu choice still runs it — proven in `keymapStore.test.ts` with `dispatchAction`. |
| **Keep Both** | Writes the candidate and lets upstream's `dedupeKeymap` decide. Because it groups by `(shares_keys, chord)`, both owners genuinely coexist only when they are in different buckets; otherwise the first non-default owner in the manifest's order wins and the store returns `lostChords` naming the chord and the winner, which the editor states in as many words instead of claiming both are bound. |
| **Cancel** | Nothing is written: `{ ok: false, reason: "cancelled" }`, the settings' write count unchanged. |

The editor's row badge reflects `findDuplicateShortcuts` on the effective map.
For the local subset it is unreachable by construction — `dedupeKeymap` never
leaves two owners in one bucket and no local action has `shares_keys` — so it is
the recorder's conflict panel, not the badge, where a user meets a conflict; the
badge remains for a keymap a caller injects with sharing rules.

---

## 7. Mouse and gesture runtime

`createMouseGestureDispatcher` is the pure resolution `handle_mouse_event` and
the gesture callers perform:

- **click / double click / wheel** → `MouseButtonSequence.from_event` names the
  chord; the first action in the effective map holding it runs.
- `playlist/disable_mouse_click_events` gates **click and double click**;
  `playlist/disable_mouse_wheel_events` gates **wheel**; a press that starts a
  drag is **not** gated, exactly as upstream's `video_block.py:912-960` gates
  the release and the double click only. All four combinations are tested.
- a wheel chord fires **once per whole notch** (`WheelNotches`: 120 per notch,
  reset on a direction, axis or modifier change, and after **more than** 500 ms
  of rest — 500 ms does not reset, 501 does), mirroring
  `actions.py:340-357`.
- a **gesture press** is `from_drag_press(button, queryKeyboardModifiers |
  eventModifiers)` matched against `gesture:pan` / `gesture:zoom_select` with
  the keys held **exactly**: Ctrl+Drag and Ctrl+Shift+Drag are different
  gestures, and one extra Shift makes Ctrl+Drag stop matching.
- `dropSwitchModifier()` answers the Qt mask of the configured hold key.
- the effective map is read **live** on every event, which is the acceptance
  test "changing Wheel-Up takes effect without a restart": re-pointing
  `Ctrl+Wheel-Up` from `Zoom In` to `Seek Forward (Short)` changes what the very
  next turn dispatches, in the same dispatcher instance.

`gesture:move_video` (`FIXED`) is not a press intent: a plain left drag moves a
video, which is the grid's drag-and-drop path, not a gesture a press resolves.

---

## 8. `Reopen Closed Video`

`createClosedVideosStore` ports `closed_videos.py`:

- `KEPT_CLOSES = 10`, and a close is a **group** (the videos closed together
  come back together, in order, at the places they had);
- `remember` skips a cell with no video or one still waiting for its list
  (`read_as_list`), and a group where nothing is kept emits no change;
- `reopen(0)` is the last close; an out-of-range or negative index is a no-op;
- no room (`gridFreeCapacity() < group.length`) emits
  `"No room to reopen. Make the grid bigger."` and **keeps** the close;
- a media list a save let go of is added again and the video's `list_id` updated;
- `menuGenerator()` titles match upstream exactly: `"{NAME} and {COUNT} more"`
  (English comma-grouped `count_txt`), `timed_title(name, position, 0)` past
  1000 ms (`"name\t01:42"`), and `&` doubled to `&&`;
- `toJSON`/`fromJSON` are this app's own addition (upstream keeps the closes in
  memory per session), so the shell may persist them with a playlist; the port
  and every branch of the title rules are tested against upstream's own
  expectations.

**The extra shortcut.** `shortcuts.reopenClosedVideo` is not in the action
manifest (P3.3 owns it), so it is a catalog entry of its own with
`Ctrl+Shift+T` (upstream's legacy key for `Reopen Closed Video`, and the
oracle's `default_keymap` entry). It is bound by `bindShortcutEntries` through
the same disposer as everything else, and `KeymapEditor.test.tsx` proves the
bound chord changes when reassigned and that the disposer removes it.

---

## 9. Catalog coverage and the exclusion list

`shortcutCatalog()` lists **107** entries: all **102** local `ActionDef`s (9
categories: file 10, playback 25, video 32, audio 9, subtitles 4, window 4, view
13, playlist 3, help 2 — asserted from `ACTIONS.length`), the extra
`Reopen Closed Video`, and the four gestures. Every one but the `FIXED` gesture
is editable. The 10 menu-owned actions carry `menuOwned` and the shortcut the
menu still displays.

`#13`'s manifest is the local subset of upstream's 606 actions. The upstream
actions it deliberately does **not** have, with the reason they stay out of the
shortcut editor (they have no local action to bind, so listing them would be a
dead row):

| Group | Examples | Why it is out |
| --- | --- | --- |
| Streaming / URL | `Add - URL(s)`, `Copy URL`, `Copy URL at Current Time`, `Open in Browser`, `On Network Error …`, `Auto Reload` | Deferred scope: no `yt-dlp`, `streamlink` or URL resolution (SPEC §1). |
| VLC / alternate engines | every `Deinterlace …` and `Video Parameters` item | No libVLC engine and no per-cell picture-parameter surface yet (SPEC §7). |
| Windows/Linux display paths | `Compositor`, `Wayland`, `Win32 …` | macOS-only product. |
| Grid authoring beyond P1 | `Shuffle Grid`, `Free Tiles`, `Mosaic`, `Arrange Tiles`, `Tile Overlap …`, `Grid Template …`, `Save/Load Snapshot …`, grid undo/redo | The grid engine (`#14`) has no free-tiles/mosaic/template surface; they arrive with P3.1/P3.2. |
| Playlist/bookmark managers | `Manage Bookmarks`, `Bookmarks in Playlist`, `Lists in Playlist`, `Share Bookmarks` | Bookmark and list managers are later phases. |
| Per-cell server-side actions | `Duplicate`, `Rename`, `Delete File`, `Show in Folder`, `Take Screenshot` | `#13` keeps the manifest to what a cell can do today; each needs its own intent (trash via `NSFileManager`, a screenshot path, a rename dialog). |
| `[ALL]` duplicates | `Play / Pause [ALL]`, `+5s [ALL]`, … | `#13` has no all-cells duplicates; the `all` target covers the useful ones without a doubled manifest. |
| Crop / equalizer / audio-mode / deinterlace families | `Crop …`, `Equalizer …`, `Audio Mode …` | No local engine surface yet (P2.2 covers delay/EQ; the rest is later). |

The omission list is `#13`'s, not this issue's: `#27` adds the **editor** over
that registry, plus the one cheap local convenience the issue names
(`Reopen Closed Video`). `playback.toggleSingleMode` ("Show Big"-adjacent),
`video.zoomIn/Out`, wheel volume and the click-to-pause defaults are already in
the manifest with upstream's exact defaults, so nothing local is missing from
the editor.

---

## 10. The export/import format, and upstream's absence of one

**Upstream has no keymap export/import file.** `git grep` over
`gridplayer/utils/keymap.py`, `widgets/keymap_tree_view.py` and
`player/managers/` finds no writer or reader of a file: the overrides live only
in `QSettings` under `player/keymap`.

**Decision.** `Export Keymap…` writes a documented NativePlayer format v1:

```json
{
  "format": "nativeplayer-keymap",
  "version": 1,
  "player/keymap": { "playback.playPause": ["P"] }
}
```

Two-space indented, trailing newline, deterministic (the exact string is
snapshot-tested). `Import Keymap…` accepts that document **or** a bare upstream
`KeymapOverrides` object (`{"Play / Pause": ["Ctrl+Alt+P"]}`) or a P2.9-era NSH
map; an unknown `format`, a version other than 1, invalid JSON, or anything that
is not an object of string arrays is refused with a readable message and
**zero writes**. A valid import **replaces** the overrides (canonicalized, then
merged over the defaults and stored sparse), so export → import restores the
exact effective table — tested.

NSH 0.10.1 exposes no text-file panel (its `Panel` covers media files and
folders), so the panels are an injected port: `KeymapEditorProps.fileDialogs`
with `saveTextFile`/`openTextFile`. The app's shell supplies the real panel
calls when it mounts the editor; the tests supply an in-memory pair, and no test
ever opens `NSSavePanel`/`NSOpenPanel`. Until the shell wires them the two
buttons are disabled — a visible, honest gap rather than a broken panel.

---

## 11. Settings, `.pre-import-backup`, and what happens on a refused write

- **Persistence is `SettingsStore`'s**: `settings.json` under the data
  directory, so `#15`'s `.pre-import-backup` and the save/load flow already
  include `player/keymap`. No new file, no second copy.
- **Writes are atomic and validated by Rust.** `applyAssignment` (and every
  reset/import) writes through `SettingsPort.set`, checks
  `SettingsMutation.ok`, and only updates the store's state on success; a
  refused write returns `{ ok: false, reason: "write-failed", error }` and
  leaves the store and the settings exactly as they were (tested).
- **`load()` only reads.** A P2.9 NSH map is canonicalized in memory and becomes
  canonical on the first write; the file is not rewritten merely by opening the
  editor.
- **Sparse means "differs from the defaults"**: assigning an action its own
  default stores nothing; an empty list (`[]`) differs from the default and is
  kept, so a deliberate unbind survives a reload.

---

## 12. What is deferred, and to whom

| Deferred | Why | Where |
| --- | --- | --- |
| Menu items showing the **overridden** shortcut | `src/runtime/actionMenus.ts` builds `shortcut` from `ACTIONS`' `defaultKey`; the keymap wins at input time, so the item's label is a stale display hint for a menu-owned action the user changed. Wiring it needs the menu builder to read the store, which is `#13`'s file and out of this issue's allowlist. | Follow-up in the shell/menu PR; ADR `0011` §overrides. |
| Real native file panels for Export/Import | NSH 0.10.1 has no text-file panel. | Shell wiring when available. |
| Capturing a **drag** for `gesture:pan` / `gesture:zoom_select` by pressing the mouse | Needs a drag-capture surface over the grid (a modal drag region). The gesture rows offer every drag `dragProblem` allows instead (derived from upstream's `drag_map`), so the gesture is fully editable now. | Grid integration (P3.1/P3.2). |
| Native key-event delivery into the recorder | Headless NSH never synthesizes hardware keys into a view (`docs/spike/p3.3-shortcuts-verification.md` §2). | Cloud `native-cloud-test.yml` run (deferred by the owner's local headless-only rule). |
| Light/dark screenshots of the editor | The owner's temporary rule forbids `nsh test --target` and `nsh run` on this machine, and `app.screenshot` works only on a native target. **No screenshot was captured and none is fabricated.** The theme tokens, layout classes and text are asserted headlessly. | Cloud `native-cloud` artifacts. |

---


- To be verified on the cloud VM (deferred, not yet run): assert that with the
  recorder's capture `View` focused (as on open), the first bare `Escape` reaches
  the capture handler (`captureKeys="all"`) rather than the native dialog's Escape
  dismissal — confirming that the on-screen hint (`Escape clears and arms...; Cancel closes.`)
  matches the host's actual consumer.
## 13. Shell wiring (the snippet the shell PR follows)

```tsx
// once, at the shell's root
const keymapHandle = settingsPort.create(dataDir);
const closedVideos = createClosedVideosStore({
  lists,                                        // the media-list registry
  gridFreeCapacity: () => gridEngine.freeCapacity(),
  putBackVideos: (videos, places) => gridEngine.putBack(videos, places),
  gridPlaceOf: (videoId) => gridEngine.placeOf(videoId),
  onWarning: (message) => notices.warn(message),
});
const keymap = createKeymapStore({
  port: settingsPort,
  handle: keymapHandle,
  binding: createKeymapBindingPort({ reopenClosedVideo: () => closedVideos.reopenLast() }),
  dispatchContext: () => actionContext,
  autoApplyBindings: true,
  labelOf: (chord) => qtChordLabel(chord, keystrokeLabel),
  reopenClosedVideo: () => closedVideos.reopenLast(),
});
keymap.load();
// on unmount: keymap.dispose(); settingsPort.destroy(keymapHandle);

const mouse = createMouseGestureDispatcher({
  effectiveMap: keymap.effectiveMap,
  settings: () => ({
    disableMouseClickEvents: Settings.get("playlist/disable_mouse_click_events"),
    disableMouseWheelEvents: Settings.get("playlist/disable_mouse_wheel_events"),
  }),
});
// the grid's mouse sink:
for (const intent of mouse.handleMouseEvent(event)) {
  if (intent.type === "action") dispatchAction(intent.actionId, actionContext, { targetCellId });
  else gridGestures.press(intent.gestureId, targetCellId);   // pan / zoom-selection
}

// Settings → Keyboard Shortcuts… (a `keyOwner: "menu"` action, no default key)
<KeymapEditor open={shortcutsOpen()} onOpenChange={({ open }) => shortcutsOpen.set(open)}
              store={keymap} labelOf={labelOf} fileDialogs={nativePanels} />
```

`App.tsx`, `src/runtime/*`, `src/ui/*` and `src/features/{settings,overlay}/*`
are untouched by this issue: the shell integration above is the next PR's job,
and every seam it needs exists and is tested.

---

## 14. Testing summary

- `keymapRules.test.ts` — the 21 oracle buckets, 1,726 entries (1,716 non-wheel case rows + 10 wheel sequences) and 41 wheel steps,
  master count assertions, the digest of the committed bytes.
- `canonicalMap.test.ts` — the NSH↔Qt inverse over all 28 defaults, the catalog
  shape, the input canonicalizer, the keyboard-only projection, the upstream
  snapshot comparison (24 actions, exact).
- `keymapStore.test.ts` — filters, conflicts (all three), reset, export/import,
  recording depth, refusal atomicity, the real Rust store's round-trip and
  `Kind::Keymap` guard, the mouse panel, the extra entry, the upstream snapshot.
- `mouseGestureDispatcher.test.ts` — the four setting combinations, per-notch
  wheel firing, exact-modifier gesture presses, a live rebind.
- `closedVideos.test.ts` — every branch of the upstream port and its titles.
- `shortcutRecorder.test.ts` — the chord built from `code`, the Escape rule, the
  save rules.
- `KeymapEditor.test.tsx` — the mounted editor over the real store and live
  keymap: filters, recording, suspension, the conflict branches, resets with the
  platform alert (confirm, cancel and dismiss), export/import round-trip, P2.9
  and bare imports, the mouse panel.
- `index.test.ts` — the public surface.
