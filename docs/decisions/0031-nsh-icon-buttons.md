# ADR 0031: Icon buttons from the official NSH Lucide family (`nsh-icon`)

Status: accepted (issue #81, on the shell of ADR 0028/0029/0030).

## 1. Context

The owner asked to **use `nsh-icons` instead of some text buttons** (Chinese
original: `使用nsh-icons来代替一些文字部分的button`). Every control the shell draws
was a text button: the per-cell transport bars said `Prev` / `Next` / `Mute` /
`Close` / `Play` / `Pause` / `Single`, the theme toggle stacked a cross-fading
sun and moon above a `Light` / `Dark` word, and the toolbar mixed long labels
(`Settings…`, `Checkup…`, `Add Bookmark`, `Grid Templates…`, `Keyboard
Shortcuts…`) with the three primary actions. A player's transport and a utility
toolbar read better as icons, as long as selectors, accessibility and the click
targets stay exactly as they are.

`nsh-icons` maps to the official NSH packages **`nsh-icon`** and
**`nsh-icon-lucide`** (Lucide vectors).

## 2. Finding: the `nsh-icon` crates cannot coexist with NSH `0.10.1`

The orchestrator tried the official path first, in this worktree:

```text
nsh add nsh-icon@0.2.5        -> resolved 0.2.6 from crates.io
nsh add nsh-icon-lucide@0.2.5 -> resolved 0.2.6 from crates.io
nsh check                     -> error[E0308]: mismatched types
                                 nsh_core::element::Registry: expected 0.10.1, found 0.11.1
```

Root cause, verified in the installed manifests and `nsh.lock`: both crates
declare `nsh-core = ">=0.7"`. Cargo treats a `0.x` minor as a **compatibility
boundary**, so `>=0.7` does not mean "whatever version this app runs"; the
solver satisfied it with a **second** `nsh-core 0.11.1` beside our workspace's
pinned `nsh-core = "=0.10.1"`. NSH 0.10.1 only retargets a dependency manifest
whose `nsh-core` requirement **excludes** the running version, and `>=0.7`
includes `0.10.1`, so no retarget happened and two `nsh_core::element::Registry`
types met in one binary.

Both packages were removed again with the official `nsh remove nsh-icon` and
`nsh remove nsh-icon-lucide`, leaving `nsh.json` and `nsh.lock` with **zero
diff** against `origin/main`. That state is a hard constraint of this ADR: no
NSH upgrade rides along with an icon change.

## 3. Decision: the official Lucide vectors, drawn through `src/ui/Icon`

`nsh-icon-lucide` is, at its TSX surface, a table of **Lucide SVG `data:` URI
strings** (`tsx/index.ts`, generated from Lucide 1.43.0, ISC License); the
`nsh-icon` `<Icon>` merely renders one through the native image pipeline. The
vectors themselves are therefore usable without the crate, and the app already
has exactly one icon pipeline: `src/ui/Icon.tsx` renders an `<Image>` whose
`style` sets `width`, `height` and `tintColor: token(...)`.

So the app keeps a single icon family and adopts the official artwork:

- **`src/assets/icons/*.svg`** — 17 Lucide outline vectors copied verbatim from
  `nsh-icon-lucide` 0.2.6, as monochrome **tint masks**: `stroke="#000"` and no
  `currentColor`, with an XML comment recording the icon name, package, Lucide
  version and license. AGENTS.md §5 allows black in an SVG source only as this
  tint-mask convention; the rendered color always comes from `tintColor`, so no
  presentation code carries a raw hex value.
- **`src/assets/icons/LICENSE-lucide.txt`** — the ISC license text copied
  verbatim from the package, next to the vectors it covers.
- **`src/ui/Icon.tsx`** — the `icons` map gains the 17 keys (`play`, `pause`,
  `volume-2`, `volume-x`, `close`, `skip-back`, `skip-forward`, `maximize`,
  `plus`, `folder-open`, `list-video`, `settings`, `activity`, `bookmark`,
  `layout-grid`, `keyboard`, `circle-x`). `Icon`, `iconStyle`, `IconProps` and
  `IconTone` are **unchanged**, so `Select`'s `chevron-down`, the theme toggle's
  `sun`/`moon` and `gallery.test.tsx` keep working untouched. `IconName` stays
  `keyof typeof icons`, so a typo is a type error.

Because features import `Icon` only from `src/ui`, migrating the internals to
`nsh-icon`'s `<Icon>` is a **one-file swap** once NSH and `nsh-icon` can share
one `nsh-core`.

## 4. Button `tooltip`: an element, not a string

`src/ui/Button` gains an optional `tooltip?: string`, forwarded to the
`nsh/base` button, which passes host props through. Two facts shaped the
implementation:

- The host prop's type is `tooltip?: JSX.Element`, and **text alone is not an
  element**: `nsh_core::js::host_values::tooltip` keeps only a node and warns
  "`tooltip` takes an element: text goes in a `Tooltip` of `nsh/base`" for a
  truthy string. A string would show nothing and log a warning, which our
  warning-free CI gate treats as a finding.
- `nsh/base`'s `Tooltip` **is** the bubble ("a `Tooltip` of `nsh/base` is the
  tooltip itself, with its placement, delay and events").

`Button` therefore wraps the string in a `Tooltip` styled with the existing
semantic tokens (`bg-popover`, `text-popover-foreground`, `border-border`,
`rounded-(--radius)`, `text-xs`, `shadow-lg`) and passes that element. The
public API stays the simple `tooltip?: string`, and the words are real tooltip
text.

## 5. What was converted, and what stays text

| `testID` | `accessibilityLabel` | Icon (`IconName`) | Lucide export | Tooltip |
|---|---|---|---|---|
| `overlay-play-pause-<cell>` | `Play` / `Pause` | `play` / `pause` | `Play` / `Pause` | `Play` / `Pause` |
| `overlay-mute-<cell>` | `Mute or unmute cell` | `volume-2` / `volume-x` | `Volume2` / `VolumeX` | `Mute` / `Unmute` |
| `overlay-close-<cell>` | `Close cell` | `close` | `X` | `Close` |
| `overlay-previous-<cell>` (list > 1) | `Previous file` | `skip-back` | `SkipBack` | `Previous file` |
| `overlay-next-<cell>` (list > 1) | `Next file` | `skip-forward` | `SkipForward` | `Next file` |
| `overlay-single-<cell>` | `Toggle single mode for cell` | `maximize` | `Maximize` | `Single mode` |
| `theme-toggle` | `Toggle color scheme` | `sun` / `moon` | `Sun` / `Moon` (existing assets) | `Toggle color scheme` |
| `shell-open-settings` | `Open Settings` | `settings` | `Settings` | `Settings…` |
| `shell-open-checkup` | `Open Checkup` | `activity` | `Activity` | `Checkup…` |
| `shell-add-bookmark` | `Add Bookmark` | `bookmark` | `Bookmark` | `Add Bookmark` |
| `shell-open-templates` | `Open Grid Templates` | `layout-grid` | `LayoutGrid` | `Grid Templates…` |
| `shell-open-shortcuts` | `Open Keyboard Shortcuts` | `keyboard` | `Keyboard` | `Keyboard Shortcuts…` |
| `shell-close-all` | `Close All Videos` | `circle-x` **leading** + `Close All` text | `CircleX` | — |

Three primary actions keep their visible words and gain a leading icon (no
selector, label or handler change):

| `testID` | Leading icon | Visible text |
|---|---|---|
| `shell-add-files` | `plus` | `Add Files…` |
| `shell-add-folder` | `folder-open` | `Add Folder…` |
| `shell-open-playlist` | `list-video` | `Open Playlist…` |

Every other toolbar control stays a text button (`Bookmarks…`, `Bookmark
Library…`, `Import from GridPlayer…`, `Language & Updates…`, `Decoding &
Playback…`, `Translation Credits…`, `Move to Trash`) and so do the stage's empty
state and the dialogs.

Sizes: per-cell bars are `size="icon" class="size-6"` (24 × 24 pt, 14 pt glyph)
so the seek bar keeps the room it had; the toolbar uses the default `size-8`
(32 × 32 pt, 16 pt glyph). Every icon that carries the only meaning of its
control has a `testID` of the form `icon-<button testID>`.

Unchanged on purpose, because the redesign must not cost behaviour:

- the per-cell bars' `pointerEvents` layering (`pointerEvents: "auto"` boxes,
  `zIndex: 50` over the `box-none` row) from PR #80's click-through fix;
- each button's `testID`, `accessibilityLabel` and `onPress` handler;
- `Text testID="scheme-label"` (`Appearance: Light|Dark`) beside the theme
  toggle — the label is the theme's visible state, and tests read it;
- the stage, `shell-main-column`, the `Scroll`, the footer and every dialog
  (ADR 0030 §8's containment is byte-identical).

## 6. Alternatives rejected

- **`nsh add nsh-icon`** — fails today (§2); a duplicate `nsh-core` in one
  binary is not shippable.
- **Upgrade NSH mid-issue to a version `nsh-icon` accepts** — a version upgrade
  is its own reviewed chore with its own breaking-change review
  (`https://nsh.dev/releases/upgrade`); riding one on an icon change would blur
  both.
- **Patch the cached `nsh-icon` manifest / `~/.cargo` sources** — forbidden by
  AGENTS.md §5 and unreproducible on CI.
- **Text glyphs or emoji (`▶`, `✕`)** — forbidden by AGENTS.md §5; a real SVG
  family is the rule.
- **Per-button SVG imports inside features** — would create a second icon
  pipeline; features import `Icon` from `src/ui` only.

## 7. Verification

- `nsh check` / `nsh build`: exit 0, no type errors, zero warnings (the
  `size-6`/`size-8` classes produce no unknown-class warning).
- `./scripts/ci-verify.sh`: `OK: no warnings, all checks and tests passed`;
  2875 TS tests passed, 0 failed; 77 Cargo suites passed, 0 failed, 0 ignored;
  explicit scan `SCAN EXIT:0`.
- `src/features/shell/AppShell.test.tsx :: the theme toggle and toolbar draw
  ui/Icon glyphs while icon-only cell bars still take presses` (17/17 in the
  file) proves the glyphs render, the `Appearance:` label still flips, and the
  icon-only Play/Pause and Close still reach the engine (`playing=0`,
  `cells=0`).
- `src/ui/gallery.test.tsx` (4/4), `App.test.tsx` (9/9), `App.stubs.test.tsx`
  (1/1), `src/features/playback/playbackController.test.ts` (11/11),
  `handleLifecycle.headless.test.tsx` (1/1) unchanged.
- `src/features/shell/IconButtonsVisual.native.test.tsx` skips before `open` on
  pure headless (1/1, 0 ms, no libmpv) and is the non-headless visual-acceptance
  case: three PNGs to `/tmp/np-i81-visual-evidence/` (`icon-canvas-light.png`,
  `icon-paused-icons.png`, `icon-canvas-dark.png`), each asserted > 10 000 bytes.

## 8. Review and native visual-acceptance record

Native non-headless capture (orchestrator, §4 visual-acceptance carve-out):

```text
command:  nsh test --target macos src/features/shell/IconButtonsVisual.native.test.tsx
run at:   (orchestrator fills after the run)
result:   (orchestrator fills: pass count, capture log path)
pngs:     docs/screenshots/nsh-icon-buttons/{icon-canvas-light,icon-paused-icons,icon-canvas-dark}.png
pixels:   (orchestrator fills: sizes, light/dark luma check, no overlap at bar bounds)
```

Independent review:

```text
r1:       (orchestrator fills: reviewer model, round, verdict, findings fixed)
```
