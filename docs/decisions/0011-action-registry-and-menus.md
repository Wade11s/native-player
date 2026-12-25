# ADR 0011 — Unified action registry, macOS menus, keymaps and the Active Cell (P1.7)

Status: Accepted · Issue: [#13](https://github.com/Wade11s/native-player/issues/13) · Baseline: NSH 0.10.1, upstream GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`.

## Context

Upstream GridPlayer routes commands through a flat string namespace
(`gridplayer/player/manager.py`: every command is a string and `[ALL]` is a
separate signal per command). The architecture review (Findings #2 and #4)
calls that out: a misspelled command silently does nothing, a target is
implicit, and menus, keys, overlay buttons and gestures can disagree about
what a command means. SPEC §5.5 replaces it with one typed pipeline:

```text
Menu onSelect / Menu.popup onSelect / keymap.bind / cell button
  → dispatchAction(actionId, { targetCellId })     (src/runtime/actions.ts)
      ├── isEnabled(state, target)                 (the disabled guard)
      ├── resolve: active | all | contextCell | none
      └── typed engine command or injected UI intent
```

## Decision

### 1. One manifest, 102 local actions, 606 upstream actions excluded by scope

`src/runtime/actions.ts` holds every local action as an `ActionDef`: stable
`id`, English `title` (a `titles` pair for toggles, `menuTitle` for upstream's
`+%v` seek items), `category`, `target`, `defaultKey`, `upstreamKey`,
`repeat`, `keyOwner`, `menuPath`, `isEnabled`, `isChecked`, `run`. The
`ActionId` union is exhaustive: a manifest entry with an unknown id does not
type-check.

The golden oracle is `ext/player-core/tests/fixtures/actions/upstream_actions.json`
(606 `ACTIONS`, 63 submenus, 4 menu sections, `eval_error_count == 0`), copied
unchanged from `/tmp/np-actions-oracle/actions_oracle.json` (SHA-256
`e2f974fa…91deed`, provenance in the fixture's `README.md`).

| Group | Actions | Upstream keys used |
|---|---:|---|
| File / App | 10 | `Add - Files`, `Add - Folder`, `Open Playlist`, `Save Playlist`, `Save Playlist As`, `Close`, `Close Playlist`, `Settings`, `About`, `Quit` |
| Playback | 25 | `Play / Pause`, `Play [ALL]`, `Pause [ALL]`, `Stop`, `Play Next File`, `Play Previous File`, the six `±5s/±15s/±30s` seek entries, `Faster`, `Slower`, `Normal`, `When Finished Loop File`, `Set Loop Start`, `Set Loop End`, `Loop Reset`, the three `Sync …` toggles, `Single Mode ON / OFF` |
| Video | 32 | `View Mode Fill/Fit/Stretch`, `Aspect Ratio …` (9), the eight `Transform` entries, the nine `Align …` anchors, `Zoom In/Out/Reset` |
| Audio | 9 | `Audio Volume - Increase/Decrease`, `Audio Volume - Mute / Unmute`, `Maximum Volume 100/150/200%`, plus local `trackSelect`, `trackOff`, `cycleTrack` |
| Subtitles | 4 | local `trackSelect`, `trackOff`, `cycleTrack`, `loadExternal` |
| Window | 4 | `Fullscreen`, local Minimize, Zoom, Always on Top |
| View / grid | 13 | `Show Grid Lines`, `Show Overlay Border`, `Overlay When Pointer Stops/Always/Never`, plus grid mode/size/fit/lock |
| Playlist | 3 | `Seek Sync (Disabled/Percent/Timecode)` |
| Help | 2 | local Check for Updates, Report Issue |

**Why 606 → 102.** The excluded 504 upstream actions are not "unimplemented
dead menu items"; they are out of NativePlayer's documented scope or belong to
a later phase, and SPEC §9.7 says to omit rather than show a broken item:

- **Streaming/VLC/network** — `Resolve URL`, `yt-dlp`, `streamlink`, proxy,
  cookies, SponsorBlock, stream quality ladders, VLC-only audio modes,
  equalizer/levelling (SPEC §2.2, issue #13 out-of-scope).
- **Parameters dialogs** — every `Picture`/`Deinterlace`/`Crop`/delay setter
  that P2.2/P2.3 will own; issue #13 explicitly prefers omitting
  `Parameters…` until then.
- **Later features** — chapters and bookmarks (P2.1/P2.5), snapshots and
  screenshots (P2.6), grid templates/tiles/mosaic (P3.1/P3.2), recent
  files/closed (P1.9), playlist item management (P3.5), updater (P3.8).
- **Duplicate `[ALL]` variants** — only `Play [ALL]` and `Pause [ALL]` are
  kept (target `all`); their `[ALL]` seek/rate/aspect/track twins would be a
  second binding per key with no P1 function.

### 2. Default shortcuts: 22 upstream-exact, 7 documented deviations

The parity test (`src/features/actions/shortcutParity.test.ts`) reads the
oracle's keyboard-only subset from `ActionCommands.keymapOracle()` (the Rust
port of `utils/keymap.py` filters out `Click`, `Double Click`, `Wheel-*`,
`*-Drag`, `Hold …`, media keys) and asserts every non-deviating entry is
exactly `toNshKeystroke(upstream first chord)`. It also runs the normalizer
over **every** upstream chord, catching an unhandled shape beyond the ones the
manifest uses.

Deviations (`KEYMAP_DEVIATIONS`, each with a reason in the manifest):

| Action | Upstream | Local | Why |
|---|---|---|---|
| `file.openFiles` | `Add - Files` Ctrl+A | `mod+o` | SPEC §9.7 macOS Open convention; Cmd+A is Select All |
| `file.openFolder` | `Add - Folder` (no chord) | `mod+shift+o` | documented addition, the companion to Open |
| `file.openPlaylist` | `Open Playlist` Ctrl+O | `mod+alt+o` | Open Files takes Cmd+O |
| `file.settings` | `Settings` F6 | `mod+,` | SPEC §9.7 |
| `file.about` | `About` F1 | none | macOS App-menu About has no shortcut |
| `file.quit` | `Quit` `Q` | `mod+q` | SPEC §9.7; Quit runs `requestQuit()` so P1.9 can prompt |
| `playback.playPause` | `Play / Pause` Ctrl+Space | `space` | issue #13: Space drives the Active Cell; upstream's Space is `[ALL]`, which the local registry does not have |

`toNshKeystroke` maps Qt portable notation to NSH's keystroke grammar:

- Qt `Ctrl` is macOS **Command** → NSH `mod`; Qt `Meta` is macOS **Control**
  → NSH `ctrl` (`gridplayer/utils/keymap.py:73-77` — "Meta is not one: the
  desktop has it, and on macOS it is the Control key, with which a click is a
  right click"; `modifier_map` at `:95-101`).
- NSH names keys by the character they type on the US layout without Shift
  (`.nsh/types/nsh/index.d.ts`, `Keymap`), so Qt `+` (`Shift+=`) is
  `shift+plus`, `*` (`Shift+8`) is `shift+8`, `=` is `plus`, `-` is `minus`,
  and `[`, `]`, `'`, `;`, `,`, `.`, `/` stay themselves.
- A capital letter is the same key, not Shift (`"N"` → `"n"`); a trailing
  `+` is the `+` key (`"Ctrl++"` → `mod+shift+plus`).

### 3. One owner per keystroke, single dispatch proved

P0.4 measured NSH 0.10.1's precedence on the macOS host
(`docs/spike/p0.4-input-and-overlay.md` §5): with a `keymap.bind("space", …)`
and a menu item `{ label: "Play/Pause", shortcut: "space" }`, one press gave
`key=1 menu=0`; a menu-only shortcut fired its item. `Keyboard.press`'s own
documentation says it: "the app's shortcut of it hears it (`onKeyCommand`),
else on a desktop the application menu's item with that shortcut is chosen".

Therefore:

- **Keymap-owned** (`keyOwner: "keymap"`, transport/video/audio/rate/seek/
  loop/fullscreen): bound by `keymap.bind` with `when: "notEditing"` and
  `repeat: def.repeat`. Their menu items carry **no** `shortcut`: NSH's
  `MenuItem` has no display-only shortcut field on macOS, and an AppKit key
  equivalent for an unmodified key (Space) is claimed before a focused text
  field sees it. The keymap is the only dispatcher, so a focused `Input`
  always keeps the keys it types (SPEC §9.7's recommended solution).
- **Menu-owned** (`keyOwner: "menu"`, App/File globals: open/save/settings/
  quit/close): the menu item's `shortcut` is the dispatcher and the display
  (NSH formats it as `⌘S`); no keymap binding exists, so there is no second
  path.
- The P0.4 measurement still explains NSH's precedence if an app ever puts
  the same chord on both; P1.7 removes the ambiguity structurally instead of
  relying on it.
- **Disabled actions stay bound.** The binding stays registered and
  `dispatchAction`'s `isEnabled` guard refuses it; unbinding would let the
  same key fall through to the menu item and run the disabled action. The
  tests prove a disabled shortcut increments the dispatch counter with
  `reason: "disabled"` and calls no engine command.

Measured headless evidence (this branch, `nsh test`):

| Trigger | Observation |
|---|---|
| Space, once | `dispatch=1`, `last=1|playback.playPause|a|ok`, `engine=pause a` (the key has one owner: the keymap) |
| `mod+s`, once | `last=1|file.savePlaylist||ok`, `intent=savePlaylist` (menu-owned path) |
| 5 × `mod+right` | `dispatch=5`, `seeks=5`, every step `5000` ms |
| Space with an `Input` focused | `filter=a ` (the space typed), `dispatch=0`, `engine=-` |
| Space with an empty Active Cell | `last=1|playback.playPause|c|disabled`, `engine=-` |

**Repeat.** NSH's `repeat: true` means "fire again on the auto-repeats of a
held key"; the default fires once until release. The keymap sends the OS's
repeats, so the step per dispatch stays bounded (`+5 s` each). NSH 0.10.1's
test API has no press-and-hold for character keys (`keyboard.down` holds
modifiers only), so the suite asserts the binding's `repeat` configuration and
sends five separate presses with one dispatch each; a hardware hold is a
manual/CI-native check, not fabricated here.

`keymap.label("mod+s")` returns **`⌘S`** and `keymap.label("mod+shift+o")`
returns **`⇧⌘O`** (asserted in `Actions.test.tsx`); `MenuItem.shortcut` takes
the NSH keystroke (`mod+s`) and NSH formats it the same way, so the menu bar
and help hints agree.

### 4. The Active Cell

`src/runtime/activeCellStore.ts` mirrors the snapshot; every transition goes
through the pure Rust reducer (`ext/player-core/src/actions/active_cell.rs`,
`ActionCommands.activeCellReduce`), which is the one canonical rule:

- A press inside a cell makes it active
  (upstream `update_active_pressed` → `_update_active_block`,
  `player/managers/active_block.py:1323-1350`); the previous active cell is
  remembered.
- A load into an **empty** cell makes it active: it adds a video, and upstream
  re-chooses the cell under the pointer on `video_count_changed`
  (`player/player.py:162`). A replacement in a cell that already held a video
  does not change the count, so it does not steal the active cell.
- Closing the active cell falls back to the **previously active** cell when it
  still holds a video, else the **first non-empty** cell in layout order, else
  `None`. Upstream `forget_closed` (`active_block.py:1305-1322`) drops the
  closed cell and falls back to the only video shown alone, else "no active
  block"; issue #13 pins the deterministic previous/first rule that also works
  with no pointer, and the last close matches upstream's `None`.
- Pressing an empty slot still marks it (a pointer press is a pointer press),
  but every video action's guard disables, so Space does nothing.
- **A context menu never changes the active cell.** Upstream
  `contextMenuEvent` (`player/managers/menu.py:25-47`) records the pointer
  position and the add-anchor only; the clicked cell is passed to the
  commands. `dispatchAction` resolves `contextCell`/an explicit `targetCellId`
  and leaves `activeCellId` alone (tested: right-click B while A is active,
  choose Mute → B changes, A does not).

The indicator is a 2 pt `border-primary` ring on the active cell
(`ActiveCellFrame`), suppressed when `showOverlayBorder` is off. Upstream:
`models/overlay_rules.py:52-53,73` — `is_border` reads
`playlist/show_overlay_border` and is commented "the active cell's border";
`widgets/video_overlay.py:1238-1240,1349-1355` shows it only for
`_is_active`. Both theme tokens (light/dark) are asserted off-screen in pure
headless tests (`app.setColorScheme` + `app.viewStyle` border colors).

### 5. Menus

Bar order: **App, File, Playback, Video, Audio, Subtitles, Window, View,
Help** (ADR-recorded; the App menu is the first submenu, which AppKit titles
with the app's name). The App menu has About (our intent), Settings… (`mod+,`),
native `hide`/`hideOthers`/`showAll` roles, and a custom Quit (`mod+q` →
`requestQuit()`), not `role: "quit"`, so P1.9's unsaved-changes flow can run
(SPEC §9.7). Window uses the native `minimize`, `zoom` and `toggleFullScreen`
roles.

`installApplicationMenu` runs `Menu.setApplicationMenu` inside an `effect`
that reads `actionStateSnapshot()`, so checkmarks (`checked`), `disabled` and
toggle labels follow the active cell, mute/rate/volume, track lists, view
mode/aspect/transform, grid/sync settings and window state live. Its
`cleanup` restores `null`, so a test or a hot update in the same process
starts without stale menu items.

`Menu.popup(items, e.pagePosition)` opens a cell's context menu. The context
menu mirrors upstream `params/menu.py`'s `video_active` section restricted to
local playback: Play/Pause, Stop, Previous/Next File, Audio (dynamic Audio
Track list + Disable Audio, Maximum Volume, volume ±, Mute), Video (View Mode,
Aspect Ratio, Transform, Zoom), Subtitles (dynamic track list + Off, Cycle,
Load External…), Sync toggles, Close Video. Omitted (documented above):
chapters/bookmarks, snapshots, Parameters, grid/tile edits. Every item
dispatches with `{ targetCellId: cellId }`; the popup promise's rejection is
handled (Escape dismissal resolves per P0.4, a refusal is logged, never an
unhandled rejection).

Dynamic track submenus come from `state.cells[id].audioTracks`/`subtitleTracks`
with the chosen id's `checked` set. The shell supplies the list from the
engine's track data when P2.2 lands; P1.7's fixtures and tests inject it, and
the engine call is the real verified `PlayerEngine.selectTrack(id, kind,
trackId)`.

### 6. Commands and injected UI intents

`ActionEngine` is the typed subset of `PlayerEngine` the manifest may call
(`play`, `pause`, `stop`, `seekRelative`, `setVolumePercent`, `setVolumeMax`,
`setMuted`, `setRate`, `setLoopRange`, `clearLoop`, `setEndAction`,
`selectTrack`). Nothing stringly: no upstream `func` tuple is evaluated, and
every method name was checked in `.nsh/types/player-core.d.ts`.

Everything a shell owns is an `ActionIntents` callback the shell injects:
`openFiles`/`openFolder`/`openPlaylist`/`savePlaylist`/`savePlaylistAs`
(`Panel` + intake), `closeCell`/`closeAllCells`, `openSettings`/`openAbout`,
`checkForUpdates` (P3.8 placeholder), `reportIssue` (the shell calls `openUrl`
at its level; `nsh.json` is untouched and no test opens a browser),
`setFullscreen`/`minimizeWindow`/`zoomWindow`/`setAlwaysOnTop`/`requestQuit`,
`nextFile`/`previousFile` (P1.9 list navigation), `setCellPicture` (view mode,
aspect, transform, zoom — the renderer's state), `loadExternalSubtitle`
(the shell's panel; P0.5 `Panel` has no subtitle filter, which P2.2 adds),
`applyLayout` (`GridEngine.apply` JSON), `setSingleMode`, `setViewSetting`
(the menu-owned settings). Tests pass recording stand-ins, so no automated
run opens a panel, a dialog, a browser or a session.

`src/features/actions/ActionRoot.tsx` is the production mount: it installs the
menu and binds the keymap, then renders the shell's content. The shell builds
the `ActionContext` (snapshot + engine adapter + intents) and wraps each grid
cell in `<ActiveCellFrame cellId={id}>` (or uses `testID={id:cell-<id>}` as the
grid's cell identifier, which satisfies #12's N-2 note). `ActionRoot`'s
cleanup removes every binding and resets the menu.

### 7. Pause/rate sync (P1 basics, P2.4 completes)

`playback.togglePauseSync`, `playback.toggleRateSync`,
`playback.toggleViewSync` and the three Seek Sync choices are wired as menu
state; Pause Sync and Rate Sync additionally broadcast a pause/play or rate
change to the other **playable** cells. `src/runtime/actionBroadcast.ts` is the
pure planner: it excludes the origin (even if a target list contains it) and
counts a revision so an `applied` echo answers no command — proven by unit
tests in both modes. Seek Sync modes and View Sync are state now; the
coordinator lands in P2.4. Loop start/end use the real
`PlayerEngine.setLoopRange`, with precision scheduling left to P2.1.

### 8. Testing and the temporary local headless-only rule

- Rust: `ext/player-core/src/actions/` (logic, predicates, active cell,
  keys, steps, bridge) with unit tests; `tests/actions_oracle.rs`,
  `tests/actions_logic.rs`, `tests/actions_active_cell.rs` against the golden
  fixture.
- TSX: `src/features/actions/actions.test.ts` (pure manifest/menus/dispatch/
  broadcast), `Actions.test.tsx` (mounted menu/keymap/active-cell/context/
  tokens), `shortcutParity.test.ts` (oracle, headless), `actionCommands.test.ts`
  (bridge, headless, with the `PlaylistCodec` self-skip under `--target`).
- **No native host was run locally.** The owner's temporary rule forbids
  `nsh test --target …`/`nsh run` on this Mac (the AppKit host steals the
  pointer and frontmost window), so the native screenshot step is deferred to
  the cloud CI VM's native verification. Light/dark theme-token values are
  asserted in pure headless through `app.setColorScheme` and `app.viewStyle`
  border colors; no screenshot is fabricated. The CI-required gate
  (`scripts/ci-verify.sh`: `nsh check`, `nsh build`, pure headless `nsh test`,
  `cargo test --locked`) is run locally.

### 6. Shell adapter `seekRelative` `exact` seam

`ActionEngine.seekRelative(id, deltaMs)` passes `deltaMs` in **milliseconds**
(never seconds). `PlayerEngine.seekRelative(sessionId, deltaMs, exact)` also
takes an `exact` flag: when wiring the shell adapter that owns sessions,
forward `exact = false` for upstream's default keyframe-relative seek (the
manifest's `±5s/±15s/±30s` commands) and reserve `exact = true` for explicit
exact-seek callers — never leave the third argument implicit at the seam.

## Consequences

- The registry is the only place a new local action is added; menus, keys and
  tests read it, and the oracle parity test fails if an upstream default is
  retyped wrongly or silently changed.
- P2.2/P2.3 add Parameters actions by appending manifest entries and shell
  intents, not by growing the engine module; P2.4 replaces the broadcast
  planner's wiring, keeping the pure reducer's no-loop proof.
- The `ActionContextState` snapshot is the contract the shell mirrors from the
  roster; a new per-cell field is one `CellActionState` addition and one
  `setCellActionState` call.
- Local native screenshots remain the cloud CI step under the temporary
  headless-only rule; no P1.7 appearance claim rests on an unverified image.
