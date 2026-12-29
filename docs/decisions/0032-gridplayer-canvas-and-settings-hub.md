# ADR 0032: A GridPlayer-style player-only window and a dedicated Settings Hub

Status: accepted (issue #83, on the shell of ADR 0028/0029/0030 and the icon
family of ADR 0031).

## 1. Context

The owner asked, in their own words:

> 参考原本的 GridPlayer 的应用界面对 UI/UX 进行重新设计；注意应用本身显示的只有视频
> 播放器部分，其余选项的应该都放在另外的 settings 页面之类的

Two requirements, one sentence each: **the window is the player** and **every
other option belongs on a Settings page**. What shipped through PR #82 was the
opposite of both. `src/features/shell/AppShell.tsx` rendered, above and below the
canvas, a header card (title, `player-core` version, appearance label and theme
toggle), a 17-button toolbar of options (`Settings…`, `Checkup…`, `Add Bookmark`,
`Grid Templates…`, `Keyboard Shortcuts…`, `Import from GridPlayer…`, `Language
& Updates…`, `Decoding & Playback…`, `Translation Credits…`, `Move to Trash`), an
intake card, an `Audio and session` card (mute + volume) and a footer card. The
video canvas was one `flex-1` box among seven, so the player — the only thing the
app exists for — took roughly half the window's height and never filled it.

Upstream GridPlayer (read-only checkout in `.cache/gridplayer-upstream`) has
neither a toolbar nor a status bar: `gridplayer/player/player.py` is the video
canvas plus a menu bar, a context menu and per-cell overlays;
`gridplayer/widgets/empty_cell.py` paints a dashed outline with a large centred
`+` on the empty canvas; and **every** option lives in
`gridplayer/dialogs/settings.py`, a `PagedDialog`
(`gridplayer/dialogs/paged_dialog.py`) with a searchable left index of icon+label
pages, one current page on the right and a `Done` row at the bottom.

## 2. Decision: the window is the canvas, the Hub is everything else

### 2.1 The window (`App.tsx`, `AppShell.tsx`)

```text
Window "main" 1440×900
└── View h-full flex-1 bg-video-bg                    (App.tsx)
    └── ErrorBoundary → AppShell
        └── View relative h-full flex-1 bg-video-bg   (AppShell)
            ├── View#shell-main-column  flex-1 overflow-hidden
            │   ├── View#playback-canvas  flex-1 (basis 0) → PlaybackCanvasStage
            │   │      └── EmptyCell state | video cells with their own bars
            │   ├── View#player-transport-bar  height 44, border-t
            │   │      ├── [ + ] [ folder ] [ playlist ]   (ghost icon buttons)
            │   │      ├── #shell-footer-status  (one status line, min-w-0 flex-1)
            │   │      └── [ gear ]  → Settings Hub
            │   └── View#shell-diagnostics  (test host only, absolute overlay)
            └── View style={{ width: 0, height: 0 }}  → every dialog
```

- The canvas is a **direct JSX child of `AppShell`** (`flexGrow: 1`,
  `flexShrink: 1`, `flexBasis: 0`) with `PlaybackCanvasStage` inside it, the rule
  ADR 0030 proved for NSH 0.10.1's flex engine. It has no border, no rounded
  corner and no card padding: it is the window.
- A 44 pt transport strip is the only chrome: three ways to open media, one human
  status line, one gear. It carries **no** option buttons.
- `EmptyCell`: a 520 pt dashed frame on `bg-video-bg`, a 64 pt circular `+`
  (`canvas-open-files`), one hint line in `text-overlay-text` and the two
  secondary actions (`canvas-open-folder`, `canvas-open-playlist`). The previous
  `w-96 bg-card` welcome card is gone.
- Measured on a 900 pt window (headless `app.layout`, asserted in `App.test.tsx`
  and again natively in `GridPlayerUxVisual.native.test.tsx`):

  | view | y | height |
  |---|---|---|
  | `shell-main-column` | 0 | 900 |
  | `playback-canvas` | 0 | **856** (95.1% of the window) |
  | `player-transport-bar` | **856** | **44** |

Missing option → the Hub closes first and the sub-dialog opens alone, so exactly
one modal is on screen (`closeHubThen`).

### 2.2 The Settings Hub (`src/features/shell/SettingsHubDialog.tsx`)

A `ui` `Dialog` with the new `size: "wide"` box (880 pt wide, 838 pt inside, see
§2.4) whose body is a fixed `500` pt row:

- **Left index** (224 pt): `Field` `Search settings`, then one ghost/secondary
  `Button` per page (`settings-nav-<page>`) with its `Icon`
  (`icon-settings-nav-<page>`) and title.
- **Right page** (`min-w-0 flex-1`): the page's icon (24 pt), title
  (`text-base font-semibold`), subtitle (`text-xs text-muted-foreground`) and a
  `Scroll` with the active page's cards.
- **Footer**: one primary `Done`.

Eleven pages, in index order: `general` (`settings`), `playback` (`play`),
`audio` (`volume-2`), `decoding` (`sliders-horizontal`), `overlay` (`maximize`),
`mouse` (`mouse-pointer`), `grid` (`layout-grid`), `library` (`bookmark`),
`shortcuts` (`keyboard`), `language` (`globe`), `system` (`activity`). Only the
**active** page's body is mounted (`CurrentPageStackedWidget` upstream): every
`testID`, visible label and control exists once, so `label:Volume` is unique on
the Audio page (the master slider alone) and the playback page's `Volume` row
never collides with it.

Where the old surfaces live now:

| Old surface | New home |
|---|---|
| header card: `core-version`, `shell-version-line`, `scheme-label`, `theme-toggle` | `general` (Theme + About cards) |
| `Audio and session` card: `switch-mute`, `slider-volume`, mute/volume values | `audio` |
| `Decoding & Playback…` dialog (`DecodeSettingsSection`, `MediaSessionToggle`) | `decoding` (the media-keys switch beside the decode policy, the old grouping) |
| `IntakePanel`, `shell-add-bookmark`, `shell-open-bookmarks`, `shell-open-bookmark-library`, `shell-move-to-trash` | `library` |
| `shell-open-templates` | `grid` |
| `shell-open-shortcuts` | `shortcuts` |
| `shell-open-language-updates` dialog (`I18nSettingsSection`, `UpdateCenter`) | `language` |
| `shell-open-checkup`, `shell-open-legacy-import`, `shell-open-credits` | `system` |

The five `SettingsDialog` section bodies moved into one exported
`SettingsSectionFields` component that **both** the old dialog and the Hub
render, so the Hub reuses the shipped rows instead of duplicating them.
`SettingsDialog`'s own tree, labels, classes and behaviour are unchanged
(`SettingsDialog.test.tsx` and `SettingsPreview.tsx` pass unmodified, 10/10).

The search filters the index by page title or a curated keyword list (`mute`,
`volume`, `hwdec`, `gesture`, `bookmark`, `checkup`, …). The query handler also
re-points the Hub at the first visible match when the current page is filtered
out — in the handler, never during render.

### 2.3 Icons

`sliders-horizontal`, `globe` and `mouse-pointer` are added to
`src/assets/icons/` as the same Lucide 1.43.0 tint masks ADR 0031 established
(verbatim from `nsh-icon-lucide` 0.2.6, `stroke="#000"`, ISC attribution
comment), and registered additively in `src/ui/Icon.tsx`. No package, manifest or
lockfile changes.

### 2.4 The measurement that changed `src/ui/Dialog.tsx`

The first implementation kept all thirteen dialogs mounted as siblings of the
column, as ADR 0030 §8 apparently did. `app.layout` on the real window showed the
canvas at **406 pt**, not 856: a hidden `1440×450` view sat beside the column and
took half of it. Bisecting the dialog list found two independent causes:

1. A `nsh/base` `Dialog` element that is merely `open={false}` still lays out an
   empty box — it **is** a layout child of its parent — and swallows presses.
   ADR 0030's "closed dialogs never absorb flex height" held only because the
   column had an explicit `height: "100%"`; that percentage resolves to `auto`
   here, so the split became even.
2. `KeymapEditor` (a feature component the shell mounts unconditionally) wraps
   its content in `<View class="flex-1">`, which is another half-window flex
   child while closed.

The fix is in two shell-owned places and follows NSH's own rule for dialogs
("put it in the view to present it, leave it out to dismiss it"):

- `ui` `Dialog` renders `If when={open}` around the base dialog, so a closed
  dialog is not mounted at all. Every caller keeps its `open`/`onOpenChange`
  contract, its `testID`, and the tests that assert "shown/not shown".
- `AppShell` mounts all dialogs inside `View style={{ width: 0, height: 0 }}`:
  out of the flex flow and with no hit area, so a component that keeps an inner
  `flex-1` wrapper (the keymap editor) cannot take half the window either.

With those two changes the headless window measures the table in §2.1, and the
same numbers are asserted on the real AppKit host. `size="wide"` adds a second
box class (`w-[880px] max-w-full`) with the default box untouched, so no existing
dialog changed shape (`gallery.test.tsx` unchanged and green).

## 3. Behaviour kept

- `ShellMenuActions` and `shellMenus.ts` are unchanged: menu items still open
  their dialogs directly (as GridPlayer's menus do). Two items that used to open
  their own dialogs — `openPlaybackDecoding` and `openLanguageUpdates` — now open
  the Hub on the `decoding` / `language` page, because that content lives there.
- Intake keeps its exact copy and side effects: the transport strip's
  `Add Files…` / `Add Folder…` run the same handlers and the status line still
  reads `Open files: cancelled (no plan)` / `Open folder: plan with 1 placement`.
- Per-cell overlays are untouched: the same `overlay-*` and `icon-overlay-*`
  testIDs, labels, seek slider, active border and `pointerEvents` zones.
- The developer probe block moved from the footer to an **absolute overlay**
  (`pointerEvents: "none"`, `bottom-12 left-2`) in test hosts only, so the test
  probes cannot shrink or intercept the canvas; `shell-active-cell` and
  `playback-engine-status` joined it, and production mounts none of them.
- Playback is never restarted by opening or closing the Hub: `settings.flush()`
  runs on close and the controller is untouched.
- One entrance to the Hub: the gear, the menu's `Settings…` (`⌘,`, dispatched as
  the `openSettings` action intent) and any other settings action all call
  `openSettingsHub("general")`, which clears the index search and points at
  General, so a menu invocation never lands on the page or query of the last
  visit.
- A page action that jumps to a sub-dialog flushes first (`closeHubThen`), the
  same write the Hub's own close path performs: a slider still inside its 300 ms
  debounce is committed before the dialog that shows it unmounts.

## 4. Files and tests

- Production: `App.tsx` (wrapper `bg-video-bg`), `AppShell.tsx`,
  `SettingsHubDialog.tsx` (new), `SettingsDialog.tsx` (extraction only),
  `PlaybackCanvas.tsx` (empty state), `ui/Dialog.tsx` (`size`, closed-dialog
  mounting), `ui/Icon.tsx` + three SVGs, `features/settings/index.ts` (exports).
- Tests updated for the intentional navigation change: `App.test.tsx`,
  `App.stubs.test.tsx`, `AppShell.test.tsx`, `handleLifecycle.headless.test.tsx`,
  `AppShellVisual.native.test.tsx`, `RootPlaybackVisual.native.test.tsx`,
  `IconButtonsVisual.native.test.tsx`, `NativeOsBehavior.native.test.tsx`.
- Tests added: `SettingsHub.test.tsx` (pure headless: paged shape, one active
  page, search, sub-dialog routing) and `GridPlayerUxVisual.native.test.tsx`
  (empty canvas light, four-video light/dark, Hub General and Library, with the
  measured layout and no-restart assertions).
- Historical screenshots are untouched; the new native evidence goes to
  `/tmp/np-i83-visual-evidence/` and `/tmp/np-i83-shell-visual/` for the
  orchestrator to curate into `docs/screenshots/gridplayer-ux/`. Every capture
  parks the pointer on a tooltip-free spot first (the Hub's page subtitle, the
  transport strip's status line, or a cell's hit layer) and waits out the host's
  tooltip delay, so pressing `theme-toggle`, `Done` or a bar button can no
  longer leave a hint bubble in the PNG.

## 5. Risks and follow-ups

- The 44 pt strip is a fixed height, not a `motion`-animated surface: no layout
  tween on open/close of the Hub, which is what DESIGN.md's icon-button section
  already prefers.
- `KeymapEditor`'s `flex-1` wrapper is worked around rather than fixed; a future
  shortcuts change could simplify it to a fragment, and the zero-sized dialog
  region would remain correct either way.
- A closed dialog no longer plays its exit fade (it unmounts). Opening still
  fades. If a later NSH release renders closed dialogs without a layout box, the
  `If` could be dropped again; the layout assertions in `App.test.tsx` would
  catch a regression either way.


## 11. Independent review closeout and native visual acceptance

- **Independent review (`zhipu/glm-5.3-flash`, `open-code-review-delegate`)**:
  - Round 1 (`/tmp/np-review-reports/issue-83-review-r1.md`, reviewed `cb6c279`): **`VERDICT: CLEAN`**, `24/24` files (`100%` coverage), `0` Critical / `0` High / `0` Medium, 2 optional Low suggestions. Reviewer independently verified the 3 new Lucide SVG paths against cached `nsh-icon-lucide`, `SettingsSectionFields` parity with unmodified `SettingsDialog.test.tsx`, NSH `If` close semantics across all 19 `ui/Dialog` call sites, pre-`open` pure-headless skips in native tests and off-limits `0` diff.
  - Polish follow-up (`99c95eb` + `a13482c`, documented in `f6bc06a`): both Low suggestions were fixed anyway — (L1) `createSettingsActionIntents` `openSettings` now routes through the common Settings Hub entrance (`general` page, search cleared) so `⌘,` / menu Settings opens clean like the gear; (L2) `closeHubThen` calls `settings.flush()` before closing the Hub so pending debounced slider writes commit immediately when opening a sub-dialog. Native visual test capture hygiene also parks the pointer on a tooltip-free target before every screenshot so hover tooltips never photobomb evidence captures.
  - Final verification at code HEAD `f6bc06acddf64b45e792066c4a6fb065e1bf70fd` (logs `/tmp/np-i83-fix-nsh-check.log`, `/tmp/np-i83-fix-nsh-build.log`, `/tmp/np-i83-fix-all-ts.log`): `nsh check` and `nsh build` 0 warnings, and all 113 pure-headless TS test files **`1026` passed / `0` failed / `0` warnings** (strict line-start warning regex).
- **Local non-headless native visual acceptance** (`AGENTS.md` §4 visual-acceptance carve-out, orchestrator-run on `nsh test --target macos src/features/shell/GridPlayerUxVisual.native.test.tsx` without `--headless` and without `--foreground`, `playbackSilent: true`, all OS-disabling `ShellLaunchOverrides` with fresh `/tmp` `dataDir`):
  - First pass (`/tmp/np-i83-native-visual-1.log`) and post-polish pass at code HEAD `f6bc06a` (`/tmp/np-i83-native-visual-final.log`, summary `/tmp/np-i83-native-visual-final-summary.json`): both **`1 test: 1 passed, 0 failed`** (`69.2 s` test body on the post-polish run), **`0` warning lines**, **0** leftover `macos-host` processes, **0** leftover test windows (`CGWindowList`), user `~/Library/Application Support` unchanged, clean git porcelain.
  - Verified on real AppKit + real libmpv: main window is the video player only (`shell-card`, `intake-panel`, `theme-toggle`, `switch-mute` and all probe IDs absent until Settings is opened; `playback-canvas` height `856` of `900` pt = `95.1%`, `player-transport-bar` height `44` abutting at `y = 856` with no overlap); Settings Hub renders centered and unconstrained on AppKit (`880 pt` wide dialog) while **all 4 libmpv sources keep playing underneath** (frames and timestamps advance behind the open dialog and after closing it); light/dark switching inside the Hub repaints chrome and icons cleanly with no tooltip overlay in captures.
- **Curated screenshots** in `docs/screenshots/gridplayer-ux/` (real captures, `sips -Z 1200`, SHA-256 in `/tmp/np-i83-curated-pngs.json`):

| File | Size | SHA-256 |
|---|---|---|
| `player-4-videos-dark.png` | `1200×742` (305584 B) | `6260c26d82a79d358484b89a010d8e15ee458e725108ad05e148bb8006d45fc7` |
| `player-4-videos-light.png` | `1200×742` (307528 B) | `25e14277e1573e2bcef745f923e073686b1baff44a582e2137098ec90f10e665` |
| `settings-hub-general.png` | `1200×742` (304562 B) | `bfcae1a7cfc038d1be902cf0e4d639d0e624be20f386b53d9c868e408ca9ed31` |
| `settings-hub-library.png` | `1200×742` (293840 B) | `4cde64cf24badda3b9dd146e6d7b847a7ae66e23bbc0d13b3a5100c4e7bf699d` |

Historical screenshot directories (`issue-76`, `nsh-icon-buttons`, `playback-canvas`, `native-round`, …) are untouched.

### Final `ci-verify.sh` golden run (after curated PNGs were written)

With the four curated PNGs already in the tree (HEAD before this note `25fe9fec10c28490ff330ac07160c68dc8a32b5a`), unmodified `./scripts/ci-verify.sh` was run fresh with `NSH_CI_LOG_DIR=/tmp/np-i83-ci-logs`:
- Exit `0`, wall `315.2 s`, **strict warning scan matches: `0`**, `SCAN EXIT: 0`, final line **`OK: no warnings, all checks and tests passed`** (log `/tmp/np-i83-final-ci-verify.log`, meta `/tmp/np-i83-final-ci-verify-meta.json`).
- Direct `cargo test (player-core)` stage: **`1856` passed / `0` failed across `77` suites** (`0` ignored, real libmpv included).
- Log mtime exceeds the newest non-`.md` file in the pure diff by **`+337.9 s`**; only this `.md` note was appended afterwards. Working tree porcelain remained clean.
