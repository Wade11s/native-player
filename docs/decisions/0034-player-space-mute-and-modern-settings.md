# ADR 0034: Whole-window canvas, GridPlayer's global Space, default mute and a modern Settings surface

Status: accepted (issue #87, on the player-only window of ADR 0032, the
playback canvas of ADR 0030 and the drop path of ADR 0033).

Related: ADR 0011 (action registry and menus), ADR 0013 (audio parameters),
ADR 0019 (keymap and gesture editor), ADR 0029 (shell chrome and diagnostics),
ADR 0030 (playback canvas), ADR 0032 (player-only window and Settings Hub),
ADR 0033 (canvas file drop), SPEC §7.4 (render formats), SPEC §9.7 (macOS menu
conventions), upstream GridPlayer `params/actions.py`,
`player/video_blocks.py::cmd_all_play_pause`.

## 1. The owner's three requests

1. **「不需要最下方一栏」** — the bottom 44 pt transport bar must go; the video
   grid must fill the **whole** window.
2. **「增加和GridPlayer一致的全局空格，控制播放按钮；所有视频播放是默认禁音」**
   — a GridPlayer-consistent **global `Space`** that toggles **every** video,
   visible global play/pause and mute/unmute controls, and **all videos muted
   by default** when opened.
3. **「优化Settings的布局，更加modern和美观」** — a cleaner, macOS-modern
   Settings surface.

## 2. What upstream actually binds (verified, not assumed)

`gridplayer/params/actions.py`, read from the pinned upstream checkout:

```text
"Play / Pause":          keys: ["Ctrl+Space", "Click"]                 # active cell
"Play / Pause [ALL]":    keys: ["Space", "Media Play", "Toggle Media Play/Pause"]
                         func: "all_play_pause"
```

`player/video_blocks.py::cmd_all_play_pause` is a **group** toggle, not a
per-cell flip:

```python
if is_at_least_one_unpaused: set_pause.emit(True)    # ≥ 1 playing  → pause ALL
else:                        set_pause.emit(False)   # every paused  → play  ALL
```

The Rust keymap oracle (`ActionCommands.keymapOracle()`) filters the two media
keys out of the keyboard set, so the local keyboard default for
`Play / Pause [ALL]` is exactly `Space`.

## 3. Decision — the action registry and the two chords

### 3.1 `playback.playPauseAll` is a new, first-class action

`src/runtime/actions.ts` gains
`playback.playPauseAll` (`title: "Play / Pause All"`, `target: "all"`,
`defaultKey: "space"`, `keyOwner: "keymap"`, `upstreamKey: "Play / Pause
[ALL]"`, `menuPath: ["Playback"]`, `isEnabled: hasAnyVideo`). Its `run` copies
upstream's group rule literally:

```ts
const anyPlaying = videoTargets(run).some(([, cell]) => cell.playback !== "paused");
onVideos(run, (engine, id) => (anyPlaying ? engine.pause?.(id) : engine.play?.(id)));
```

It is a plain manifest action, so **`Space` and the canvas's global button run
the same code**: the button dispatches `playback.playPauseAll` through the
shell's one `localizedActionContext`, exactly as the `KeymapStore` binding does.
One action, one guard (`isEnabled`), one handler.

`Playback` menu arrays are untouched: `actionMenus.ts` lists its items
explicitly, so the new action appears in the keymap editor (where every action
belongs) and not as a new menu row.

### 3.2 `playback.playPause` moves to the physical Control+Space (a kept deviation)

Upstream's `Ctrl+Space` is a **Qt portable** chord: Qt's `Ctrl` is Command on
macOS, so `toNshKeystroke("Ctrl+Space")` is `mod+space` — and **`⌘Space` is
Spotlight**, a system-reserved chord the app can never receive. The Active
Cell's Play/Pause therefore binds the physical **`ctrl+space`**, the same class
of documented deviation the registry already carries for `Add - Files`
(upstream `Ctrl+A` → `⌘A` is Select All) and `Open Playlist` (`Ctrl+O` → `⌘⌥O`).

Consequences, all inside the honest edge the parity test allows:

- `KEYMAP_DEVIATIONS["playback.playPause"]` stays, with a new reason (the
  previous text described issue #13's temporary `Space` ownership).
- `shortcutParity.test.ts`: `exact` 22 → **23** (the new `[ALL]` action is an
  exact match), `deviations` **7**, `noUpstreamChord` **51**, local-only
  **22**, manifest **103**.
- `canonicalMap.test.ts` / `keymapStore.test.ts` / `index.test.ts`: the default
  keystroke counts move by the one new action (`keymappedActions` 19 → 20,
  catalog 102 → 103, round-trip defaults 28 → 29, upstream-compared 24 → 25),
  and `playback.playPause`'s canonical Qt default is now `Meta+Space` (Qt's
  name for physical Control) plus upstream's `Click`.
- `EXTRA_DEFAULT_BINDINGS["playback.playPauseAll"] = ["Media Play", "Toggle
  Media Play/Pause"]`: upstream's two media keys are **displayed and persisted**
  like `Pause [ALL]`'s `Media Pause`, and never bound (NSH's keystroke grammar
  has no media keys, ADR 0019).

Typing still wins: the binding keeps `when: "notEditing"`, so a space typed into
any `Input`/`Field` (the Hub's search box included) is a space. `App.test.tsx`
proves both directions on production deps: `Space` pauses/resumes two cells as a
group, `ctrl+space` flips exactly one, and `Keyboard` + `Space` + `Short` in the
Hub's search field filters to *Keyboard Shortcuts* — a concatenated query would
match nothing.

## 4. Decision — default mute

- `PlaybackController` already opens each source with `options.muted`, and the
  Rust bridge (`render/source_control.rs::playback_options_with`) turns it into
  `mute=yes`/`mute=no` **independently of `silent`** (which controls `ao`).
  `source_control.rs`'s unit tests assert both options, so a production build
  opens the real CoreAudio device muted and `setMuted(false)` restores sound at
  once — no `ao=null` in production.
- `AppShell` no longer hard-codes `muted: false`; it reads the stored default:

  ```ts
  const defaultMuted = settings.value("video_defaults/muted") !== false;
  ```

  GridPlayer's `video_defaults/muted` default is `true` (`ext/player-core/
  src/playlist/defaults.rs`), so a fresh store mutes and only an explicit stored
  `false` asks for audible playback. Nothing in `ext/**` changed.
- A `.gpls` entry that names its own `muted` still wins per cell
  (`entry.muted ?? baseOptions.muted`), proven in
  `playbackController.test.ts`.
- The mute applies **at source-open time** (mount, a drop, a playlist, a list
  step), which is the only moment mpv takes an open option. Changing
  `video_defaults/muted` in Settings therefore affects videos opened from then
  on; the master *Mute audio* switch on the Audio page is the live control for
  what is already playing.

## 5. Decision — the canvas is the window

- The whole `player-transport-bar` block is deleted. `playback-canvas` now
  measures **900 pt of a 900 pt window** (it measured `856` before; the header
  text of this ADR is the measurement, not an estimate: `App.test.tsx` asserts
  `900 ± 2` and `AppShell.test.tsx` asserts the test host's `960 ± 2`).
- The three open-media buttons (`shell-add-files`, `shell-add-folder`,
  `shell-open-playlist`) move to the Hub's **Library** page, in a new *Add
  media* card above the intake card, with their exact testIDs, labels, tooltips,
  intents and handlers. They are no longer duplicated anywhere, because the
  empty state's own buttons use different testIDs (`canvas-open-*`).
- The Settings gear becomes a single small button **inside the empty state's
  dashed frame** (rendered only when the host passes `onOpenSettings`, so a
  standalone `PlaybackCanvas` gains no control). A window with videos playing
  has no persistent chrome at all: Settings is `⌘,` (menu item *Settings…*) —
  the macOS-standard entrance — or the gear on the empty window.
- The status sentence becomes a **floating OSD pill** instead of a bar: an
  `absolute` wrapper at `bottom: 44` (just above the per-cell bottom bars at
  `bottom-1`, ~32 pt tall), `alignItems: "center"`, `pointerEvents: "none"` all
  the way down, in `bg-overlay-surface` with `text-overlay-text` so it reads on
  the black canvas in both appearances. It keeps `testID="shell-footer-status"`
  and every existing sentence (`ready`, `Open files: …`, `Drop: added …`), and
  is capped at 560 pt so the long streaming-refusal sentence clamps to one line
  instead of spanning the window.
- The canvas's own summary pill keeps its `top-12 left-2` position (so it never
  covers a cell's top or bottom bars) and becomes one translucent OSD capsule:
  the global play/pause toggle, the global mute toggle, the summary sentence and
  *Close All*. The two toggles are `variant="secondary"` icon buttons like every
  per-cell control in the same surface, with required `accessibilityLabel`s and
  tooltips; their labels are bound to the live state
  (`"Pause all videos"`/`"Play all videos"`,
  `"Unmute all videos"`/`"Mute all videos"`).
- The global mute button calls a new `PlaybackController.toggleAllMuted()`:
  every open cell muted → unmute all, otherwise mute all (a group toggle, like
  the play/pause one, and a no-op with no cell open).

## 6. Decision — the modern Settings surface

- `src/ui/Dialog.tsx` gains an optional `headerless` prop (default `false`, so
  all 18 other callers render byte-identical trees). The Hub uses it because it
  draws its own page header; `title` still names the dialog for
  `accessibility`/screen readers, and the dialog box, `size="wide"` (880 pt) and
  footer are unchanged.
- The Hub body is now a two-pane macOS Settings surface, `540` pt tall inside the
  same 880 pt box: a `bg-muted` index rail (232 pt) with the search `Field` and
  32 pt `variant="primary"`/`"ghost"` page rows (icon tone `primary-foreground`
  when selected), and a right pane with an **icon tile** (`size-10`,
  `bg-accent`), the page title (`text-lg`), the subtitle, a hairline
  `border-b border-border` rule, and the page's scroll of grouped cards.
- Every page body uses one shared card class
  (`gap-3 rounded-(--radius) border border-border bg-card p-4`) and a consistent
  12 pt gap, so pages read as grouped rows rather than a flat form.
- `SettingsSectionFields` (shared by this Hub and the standalone
  `SettingsDialog`) renders each row as its own card: `inline` cards put a
  Switch/Select on the right of its label, `stacked` cards give a Slider or the
  screenshot-path `Field` the full card width. The `<Text>` content formula
  (`Label — value`), every `accessibilityLabel`, every handler and every
  `testID` are unchanged, which is why `SettingsDialog.test.tsx` and
  `SettingsPreview.tsx` keep a `0` diff.
- Tokens only: `bg-card`, `bg-muted`, `bg-accent`, `bg-overlay-surface`,
  `text-foreground`, `text-muted-foreground`, `text-overlay-text`,
  `border-border`, `bg-primary`/`text-primary-foreground` — no raw colour, no
  palette class anywhere in the changed `.tsx`.

## 7. Tests

- `App.test.tsx` — production deps, pure headless: the 900 pt canvas and the
  absent bar; the empty state's gear and `⌘,` both open the Hub; the Hub's
  Library page holds the three open-media buttons; and one new end-to-end test
  drops two real files and proves default mute, `Space` pausing/resuming both,
  `ctrl+space` flipping exactly one, the group mute button in both directions,
  the group play/pause button, and that a space typed in the Hub's search is
  typed (never dispatched).
- `src/features/shell/AppShell.test.tsx` — the memory host: media now opens from
  the Library page (same intents, same probes), the canvas is full height with
  no strip, and the old icon assertions moved to their new home.
- `src/features/playback/playbackController.test.ts` — the controller alone:
  a muted config opens every cell muted, a `.gpls` entry's own `muted` wins, and
  `toggleAllMuted` flips the whole group on the bridge and in the action store
  (and is a no-op with no cell).
- `src/features/actions/Actions.test.tsx` — the registry screen: `Space`
  dispatches `playback.playPauseAll` over every video-bearing cell as one group
  (with upstream's pause-all/play-all rule), `ctrl+space` dispatches
  `playback.playPause` on the Active Cell, and the disabled guard still refuses
  the active toggle on an empty cell.
- `src/features/actions/shortcutParity.test.ts`, `src/features/shortcuts/`
  (`canonicalMap.test.ts`, `keymapStore.test.ts`, `KeymapEditor.test.tsx`,
  `index.test.ts`) — the partition counts and the canonical defaults of §3.2.
- `src/features/shell/PlayerPolishVisual.native.test.tsx` (new) — native
  acceptance: the strip-free 900 pt canvas, four real silent clips all muted,
  `Space` pausing/resuming all four on real `libmpv`, the pointer's group toggles
  and the modern dark Settings page over the playing grid, with PNGs written to
  `/tmp/np-i87-visual-evidence/` for the orchestrator to curate.

## 8. Verification

Pure headless (the CI gate): `nsh check`, `nsh build`, every tracked TS test
file in pure headless, `./scripts/ci-verify.sh`, and the verifier embedded in
`tests/scenarios/player-polish.md`.

Native acceptance (orchestrator): `PlayerPolishVisual.native.test.tsx` under the
AGENTS.md §4 visual-acceptance carve-out — scoped
`nsh test --target macos src/features/shell/PlayerPolishVisual.native.test.tsx`,
no `--headless`, no `--foreground`, every source `playbackSilent: true`
(`ao=null`), all eight `ShellLaunchOverrides` safe values — then the PNGs are
inspected, pixel-checked and curated under
`docs/screenshots/player-polish/`.

Placeholder: the orchestrator's native run results (measured `playback-canvas`
height on AppKit, the Space round-trip on four real sources, the curated PNG
list and any pixel statistics) are appended here after that run.

## 9. Rejected alternatives

- **`defaultKey: "mod+space"` for the Active Cell (literal oracle parity).**
  `⌘Space` is Spotlight: the binding would compile, pass the parity test, and
  never fire on a real Mac. The deviation is the honest answer (§3.2).
- **Keeping `Space` on the Active Cell only (issue #13's rule).** That was the
  documented deviation the owner asked to remove: GridPlayer's `Space` is the
  `[ALL]` toggle.
- **A per-cell flip for the group toggle.** Upstream's rule is "any playing →
  pause all", which is also the only rule that leaves a consistent state after a
  mixed grid (three playing, one paused).
- **A separate `PlaybackController.toggleAllPause()`.** Two implementations of
  one behaviour is how a button and a key drift apart; the button dispatches the
  same action the keymap does.
- **Keeping the transport bar and hiding it with `opacity: 0`.** The owner asked
  for the window height, not for an invisible strip; and a hidden-but-laid-out
  bar would still take 44 pt from the canvas.
- **A persistent gear in a corner over the video.** It would sit on top of a
  playing picture forever. The empty state's gear plus `⌘,` covers both
  situations without permanent chrome, and the drop path (#85) already fills the
  window from Finder.
- **`headerless` by threading a `title={null}`.** The title is the dialog's
  accessible name; suppressing the header and keeping the name are two
  independent needs.
- **Stacked rows for everything in Settings.** A 590 pt-wide right pane with a
  full-width Switch wastes the row and doubles its height; inline rows for
  discrete controls and full-width rows for sliders is the macOS System
  Settings shape.
