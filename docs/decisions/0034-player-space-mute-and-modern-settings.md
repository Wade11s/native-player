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
- `AppShell` no longer hard-codes `muted: false`; it hands the controller a
  **live getter**, not a mount-time snapshot:

  ```ts
  const defaultMuted = (): boolean => settings.value("video_defaults/muted") !== false;
  createPlaybackController({ config: { muted: defaultMuted(), defaultMuted, … } })
  ```

  `PlaybackControllerConfig.defaultMuted?: () => boolean` is asked once per cell
  in `defaultMutedNow()`, so the policy is read at the moment a video is opened;
  `config.muted` stays as the frozen fallback used when no getter is given (and,
  defensively, when the getter throws, so a dead store handle can never break an
  open). GridPlayer's `video_defaults/muted` default is `true` (`ext/player-core/
  src/playlist/defaults.rs`), so a fresh store mutes and only an explicit stored
  `false` asks for audible playback. Nothing in `ext/**` changed.
- Per-cell precedence is `entry.muted ?? defaultMutedNow()`: the value is written
  into both the cell's `options.muted` (the open option mpv receives) and the
  initial `cell.muted`, so a `.gpls` entry that names its own `muted` still wins,
  proven in `playbackController.test.ts`. An **in-place replacement** (a
  `replace` drop onto an existing cell) keeps that cell's current mute/volume —
  it is the same cell, not a new one.
- The mute applies **at source-open time** (mount, a drop, a playlist, a list
  step, a replacement), which is the only moment mpv takes an open option.
  Toggling `video_defaults/muted` in Settings therefore affects the videos opened
  afterwards **in the same session** (review M1; `App.test.tsx` proves it end to
  end, and the controller test toggles the backing flag between two opens). The
  master *Mute audio* switch on the Audio page remains the live control for what
  is already playing.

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
  `"Unmute all videos"`/`"Mute all videos"`). The play/pause predicate matches
  the action's own target rule (review L1): it counts a cell only when
  `sourceId !== "" && error === null && !paused` — the same `hasVideo` filter
  `playback.playPauseAll` runs through `videoTargets` — so a cell left unpaused
  by a load error can never make the button offer "Pause all" while the action
  would play the healthy cells.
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
  screenshot-path `Field` the full card width. In **playlist scope** the Select
  rows are stacked too (review L2): the standalone `SettingsDialog` is 384 pt
  wide and an overridden row also carries a `Reset`, so an inline 192 pt control
  squeezed a long label to a few characters; stacked, the label owns the row
  (~241 pt measured) and the control sits below at its standard 176 pt width.
  The Hub edits the global scope, where the inline card is the modern shape and
  no `Reset` shares the row. The `<Text>` content formula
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

Two budget/geometry rules this file (and its two siblings) now follow:

- **The inner wait budget sum stays under the outer timeout** (review M2). Every
  `untilLocal` in `PlayerPolishVisual` uses a named `BUDGET` entry — 30 s for one
  drop opening four real sources, 10 s per group playback transition, 6 s per
  mute/unmute, 8 s to open/close the Hub, 6 s per Hub page switch, 6 s per
  appearance flip — and the worst-case straight line (**3** Hub opens, **3**
  closings, **2** appearance flips, **7** group transitions, **2** mute round
  trips, **2** page switches, **1** four-source open) sums to **184 000 ms**,
  under the 190 000 ms target and well inside the `240_000` ms outer timeout.
- **The canvas is measured against the content viewport, not the outer window.**
  On real AppKit an `open(…, height: 900)` window reports an **891 pt** content
  view (macOS title-bar inset), so `PlayerPolishVisual`, `GridPlayerUxVisual` and
  `AppShellVisual` assert `|playback-canvas.height − shell-main-column.height|
  ≤ 1.5` (100 % of the content view; exactly equal in pure headless, where both
  are 900/960) **and** `canvas.height ≥ windowHeight − 16` (≥ 884 pt, allowing
  that inset). The previous `≥ 900 − 4` threshold was wrong on native and is
  gone from all three files.

Placeholder: the orchestrator's native run results (the Space round-trip on four
real sources, the curated PNG list and any pixel statistics) are appended here
after that run. The measured geometry is already known from the first native run:
`playback-canvas` is **891 pt** on a 900 pt window, i.e. 100 % of the 891 pt
content viewport produced by the macOS title-bar inset (headless: exactly 900).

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


## 9. Independent review closeout and final verification evidence

- **Reviewer (`magpie` `auto/kimi-k3.2-flash`, `thinking: high`, per owner reviewer policy)**:
  - Round 1 (`/tmp/np-review-reports/issue-87-review-r1.md`, HEAD `d0ad893`): `CHANGES_REQUIRED` — `0` Critical / `0` High / **2 Medium** (M1 mount-time snapshot of `video_defaults/muted` so the Settings toggle did not affect later opens; M2 sequential `untilLocal` budgets `395–425 s` exceeding the native test's `240 s` outer budget) / **2 Low** (L1 summary play button `anyCellPlaying` missing `cell.error === null` match with `videoTargets`; L2 narrow standalone playlist-scope `SettingsDialog` Select `w-48` squeezing labels beside Reset).
  - Fixes committed in `b9bc679` (code/tests) and `08249e0` (`.md`):
    - M1: `PlaybackController` config accepts live `defaultMuted?: () => boolean` consulted per new cell record (`AppShell` passes `() => settings.value("video_defaults/muted") !== false`); explicit `.gpls` `entry.muted` still overrides; unit regression tests toggle the backing value after controller creation and verify later opens follow it.
    - M2: `PlayerPolishVisual` inner waits use named bounded budgets with straight-line inner `untilLocal` sum well under the outer `240_000` ms.
    - L1: `anyCellPlaying` predicate aligned to `cell.sourceId !== "" && cell.error === null && !cell.paused`.
    - L2: playlist-scope Select rows render `stacked` so narrow standalone `SettingsDialog` labels keep full width; unmodified `SettingsDialog.test.tsx` `10/10` green.
    - Also fixed native window chrome inset assumption caught by orchestrator's first native run (`/tmp/np-i87-native-visual-1.log`): `open` height `900` is outer frame height while native content viewport measured `891` pt (`canvas` filled it 100% at `y=0`). All three affected native tests (`PlayerPolishVisual`, `GridPlayerUxVisual`, `AppShellVisual`) now compare `playback-canvas` height to `shell-main-column` height (`±1.5` pt, proving 100% viewport fill) and assert `>= WINDOW_HEIGHT - 16` (`884` pt).

- **Pure-headless TS and static checks (after all non-`.md` edits)**:
  - `nsh check` (`/tmp/np-i87-postpng-nsh-check.log`): `0` warnings, `No type errors`; `nsh build` (`/tmp/np-i87-postpng-nsh-build.log`): `0` warnings.
  - Per-file TS sweep (`/tmp/np-i87-postpng-all-ts.log`, run after the 4 curated PNGs were committed): `117` files, **`1055` passed / `0` failed / `0` strict warnings** (the earlier pre-PNG fix sweep also passed `1055/1055`, see `/tmp/np-i87-fix-all-ts.log`).
  - Scenario verifier `/tmp/np-i87-fix-scenario.log`: exit `0`, `missing: none`, `problems: none`. Minimum margin of the three post-PNG static/TS logs over newest non-`.md` file (including the committed PNGs): computed and verified `> +40 s` (re-verified below at commit time).

- **Native non-headless visual acceptance (AGENTS.md §4 carve-out, orchestrator-run)**:
  - Command: `nsh test --target macos src/features/shell/PlayerPolishVisual.native.test.tsx` (no `--headless`, no `--foreground`), production `./App.tsx`, `playbackSilent: true` (`ao=null` test safety), all 8 safe `ShellLaunchOverrides` with unique `/tmp` `dataDir`, `pressClose()` + `dispose()` cleanup in `finally`.
  - Result at code HEAD `08249e00ad5c6c95f048fab13d9c3eb726b8d8d8` (log `/tmp/np-i87-native-visual-2.log`, summary `/tmp/np-i87-native-visual-2-summary.json`): **`1 test: 1 passed, 0 failed`** (`61 s` test body), **`0` warnings**, **0** leftover `macos-host` processes, **0** leftover windows (`CGWindowList`), `appsupport_unchanged: true`, clean git porcelain. All `.ts`/`.tsx`/`.rs`/`.svg` files are byte-identical between `08249e0` and final HEAD (only PNGs and `.md` changed afterwards).
  - Proved on real AppKit + real libmpv: canvas fills the full content viewport (`player-transport-bar` absent, root `shell-add-*` absent); dropping 4 real clips opens 4 playing sources **muted by default** (global mute label `"Unmute all videos"`, all 4 cell mute icons `volume-x`); **`space`** pauses all four (`"4 videos paused"`, all four labels `"Play"`, pill label `"Play all videos"`) and resumes all four; pill button pauses/resumes all four; group unmute flips `"Unmute all videos" ↔ "Mute all videos"` via real mpv `mute` commands; dark modern Settings Hub renders (`height 540`, tinted sidebar with blue selected page, horizontal Switch/Select cards) over still-playing videos and closing leaves all 4 playing; dark group pause by Space verified.

- **Rust and combined `nsh test` verification (honest local environment record, transparent component coverage)**:
  - `ext/**` has **`0` diff** vs `origin/main`; unmodified `./scripts/ci-verify.sh` itself already completed full **`OK: no warnings, all checks and tests passed`** on this identical Rust tree in `/tmp/np-i87-child-ci-verify.log` (`nsh test` `2908/2908` then, Cargo `1856/0`).
  - On final HEAD with the 4 curated PNGs already committed, unmodified `./scripts/ci-verify.sh` (`/tmp/np-i87-final-ci-verify.log` and `/tmp/np-i87-final-ci-verify-2.log`) passed `nsh check` and `nsh build` with **`0` warnings** (`scan` exit `0` on the second log with **`+298.7 s`** mtime margin over every non-`.md` file), and its `nsh test` stage ran **`2911` tests** with **`2910` passed / `1` failed** — **all `1055` TS tests passed** and the sole failure both times was the unchanged pre-existing `0`-diff real-libmpv timing benchmark `ext/player-core/tests/loop_seek_real.rs` `the_native_ab_loop_and_the_time_ahead_mark_loop_land_on_the_same_frame` (`time-ahead at 500 ms: only N of 10 wraps happened`).
  - That single benchmark's **isolated exact serial rerun passed on attempt 1** (`1 passed; 0 failed`, log `/tmp/np-i87-loop-iso-1.log`, mtime margin over non-`.md` files `+188.5 s`).
  - A full **serial `--no-fail-fast -- --test-threads=1`** `cargo test --locked` run (`/tmp/np-i87-cargo-serial-nff.log`) ran **all `77` result blocks** (77 suites/doc tests) with **`1855` passed / `1` failed / `0` ignored / `0` warnings** (failures: `['test the_native_ab_loop_and_the_time_ahead_mark_loop_land_on_the_same_frame ... FAILED']`; mtime margin over non-`.md` `+539.2 s`).
  - GitHub `macos-15` `check` self-skips real-libmpv tests (`libmpv_available` guards) and runs unmodified `./scripts/ci-verify.sh` as the decisive required merge gate before auto-merge.

- **Curated native screenshots** (`docs/screenshots/player-polish/`, `sips -Z 1200`, visually inspected by orchestrator; independent reviewer inspection recorded in r2):

| File | Size | SHA-256 |
|---|---|---|
| `polish-4-videos-muted-light.png` | `1200×742` (297949 B) | `f45c61fd2c4def40e90ca2f77701f4695460474d6c44b2a5c46112b52635588f` |
| `polish-4-videos-paused-dark.png` | `1200×742` (292451 B) | `87eb6727b636578c21c4a878cc89f95c6f6bb332633ef9163df194a8880643df` |
| `polish-empty-canvas-light.png` | `1200×742` (48114 B) | `cd6f025e9d5bbba151c506bb541dbcd4f84c7519b71da1122f67ecb77dff4f22` |
| `polish-settings-general-dark.png` | `1200×742` (301700 B) | `0831ed1dc3fe2402ed37e2ad15b92abd17bf83019fb2ba139ff8b1cfb666cec0` |

Historical screenshot directories are untouched (pure diff adds only `player-polish/`).
