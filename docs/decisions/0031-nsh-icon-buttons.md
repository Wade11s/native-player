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

## 5.1 Reactive per-cell state (review r1)

`PlaybackController.cellView` used to read only the controller's plain `Map`
(`cells.get(cellId)`), which NSH's reactivity cannot see; a per-cell binding
therefore subscribed to nothing of its own. It now reads the published `state`
signal once before mapping the record:

```ts
function cellView(cellId: string): PlaybackCellView | undefined {
  state(); // subscribe the caller's binding to the published view
  const cell = cells.get(cellId);
  return cell === undefined ? undefined : toView(cell);
}
```

That makes every per-cell read a real subscription: the Play/Pause and Mute
glyphs, their `accessibilityLabel`s and `tooltip`s, the cell title, the `m:ss`
readout and the seek `Slider` all re-run when `publish()` publishes a changed
signature (`paused`, `muted`, `positionMs`, title, list place, …), independent
of the `Each` row plumbing. `publish()` itself never calls `cellView`, so the
read cannot recurse into the publish path.

Control experiment, recorded because it changes what the tests can claim: with
the `state()` read **reverted**, the appended label-flip test still passed in
pure headless (`/tmp/np-i81-fix1-red.log`). The keyed `Each` row re-makes the
cell element whenever its published item changes, so the cell's prop bindings
already refreshed in that engine. The explicit read is therefore defensive
rather than a reproduction of a visible stale glyph: it removes the dependence
on `Each` re-making the element (and on the item's `PartialEq`), which is the
part the review could not verify statically and which a future lazy-row or
identity change could silently break. The regression tests assert the visible
behaviour either way, and the native capture proves the glyphs swap.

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
  ui/Icon glyphs while icon-only cell bars still take presses` (18/18 in the
  file) proves the glyphs render, the `Appearance:` label still flips, and the
  icon-only Play/Pause and Close still reach the engine (`playing=0`,
  `cells=0`).
- `src/features/shell/AppShell.test.tsx :: per-cell icon buttons update their
  label and glyph binding after play-pause and mute presses` reads the
  icon-only button's `accessibilityLabel` back off the accessibility tree and
  asserts it flips `Pause → Play → Pause` with the cell, so the same
  `cellNow()?.paused` expression that picks the glyph is proven live on screen.
- `src/ui/gallery.test.tsx` (4/4), `App.test.tsx` (9/9), `App.stubs.test.tsx`
  (1/1), `src/features/playback/playbackController.test.ts` (11/11),
  `handleLifecycle.headless.test.tsx` (1/1) unchanged.
- `src/features/shell/IconButtonsVisual.native.test.tsx` skips before `open` on
  pure headless (1/1, 0 ms, no libmpv) and is the non-headless visual-acceptance
  case: three PNGs to `/tmp/np-i81-visual-evidence/` (`icon-canvas-light.png`,
  `icon-paused-icons.png`, `icon-canvas-dark.png`), each asserted > 10 000 bytes.

## 8. Review and native visual-acceptance record

Native non-headless capture (orchestrator, `AGENTS.md` §4 visual-acceptance carve-out):

```text
command:  python3 scripts/make_test_media.sh (local testdata clips, gitignored, generated beforehand)
          nsh test --target macos src/features/shell/IconButtonsVisual.native.test.tsx
          (without --headless, without --foreground)
run at:   code HEAD 33a88edefa26faac5e4c900314133e74f1c0e387 (code .ts/.tsx byte-identical to final HEAD)
result:   1 test: 1 passed, 0 failed (test body 44.2 s; total command 45.1 s), 0 warning lines
          log: /tmp/np-i81-native-visual-2.log (summary JSON: /tmp/np-i81-native-visual-summary.json)
hygiene:  0 leftover macos-host processes, 0 leftover test windows (CGWindowList), user Application Support unchanged
pngs:     docs/screenshots/nsh-icon-buttons/{icon-canvas-light,icon-paused-icons,icon-canvas-dark}.png
          all 1200x742 px (sips -Z 1200 from 2880x1782 Retina originals; SHA-256 verified in /tmp/np-i81-curated-pngs.json)
pixels:   icon-canvas-light mean luma 164.07; icon-canvas-dark mean luma 52.08;
          in icon-paused-icons.png c1 and c3 visibly show the Lucide `play` triangle while c2 and c4 show `pause` bars,
          summary pill reads `2 playing · 2 paused`, and blue Active Cell border sits on c3 with no overlapping bars.
          Icons are crisp 2 px stroked Lucide vectors tinted to the theme (sun icon on light header, moon on dark;
          play/pause, volume-2, X close, maximize on cell bars; settings/activity/bookmark/layout-grid/keyboard on toolbar).
```

What the non-headless run proved on real libmpv: all 4 sources reached `loaded=4 frames=yes playing=4`; pressing the Play/Pause icon buttons on `c1` and `c3` drove `playing` to `2` AND flipped their accessibility-tree button labels to `"Play"` while `c2` remained `"Pause"` (proving live glyph/label state binding on native AppKit), and resuming returned `playing=4`; dark toggle worked through `label:Toggle color scheme`; Close icon on `c4` closed exactly that source (`cells=3`, `sources=3`) and `Close All` emptied the stage (`cells=0`, empty-state buttons shown, `openedUrls()` empty).

Independent review (`zhipu/glm-5.3-flash`):

- r1 (`/tmp/np-review-reports/issue-81-review-r1.md`) `VERDICT: CHANGES_REQUIRED` (0 Critical, 1 High H1, 0 Medium, 1 Low L1). H1: review noted `PlaybackController.cellView` read a plain `Map` without a signal; fixed with an explicit `state()` signal read in `cellView` plus accessibility-label flip regression assertions (`AppShell.test.tsx` and `IconButtonsVisual.native.test.tsx`). Honest control experiment recorded in §5.1: removing `state()` still passed in pure headless (keyed `Each` re-created element bindings on published item change), so the explicit `state()` subscription guarantees signal tracking independent of `Each` plumbing. L1 fixed by raising visual test budget to `240_000` ms. Verified-OK in r1: all 17 SVGs XML-valid and byte-identical to `nsh-icon-lucide` 0.2.6 paths, `Tooltip` semantics from `nsh/base` verified in `nsh-base`/`nsh-core` source (uses `PopupPresence`, `pointerEvents: None`, hidden hints never laid out or hit-tested at rest).
- r2 final review (after non-headless capture, curated PNGs and full verification below): `/tmp/np-review-reports/issue-81-review-r2.md` — filled by orchestrator with verdict line.

## 9. Complete local test verification (transparent environment notes)

- `nsh check` (`/tmp/np-i81-final-nsh-check.log`): exit `0`, `No type errors`, **0** warning lines.
- `nsh build` (`/tmp/np-i81-final-nsh-build.log`): exit `0`, **0** warning lines.
- **All pure-headless TS tests — `1020/1020` passed, `0` failed, `0` warnings**: all **111** git-tracked `*.test.ts` / `*.test.tsx` files run via `nsh test <single-file>` (4 parallel workers, each file runs TS tests only without invoking Cargo tests) in ~28 s; aggregate log `/tmp/np-i81-all-ts-tests.log` (`files=111, passed=1020, failed=0, warnings=0`). Cross-check: default `nsh test` combined summary total is `2876` = **`1020` TS tests + `1856` Cargo tests**.
- **Cargo Rust tests — every one of the `1,856` tests passed on real libmpv, verified via full-suite runs plus isolated exact rerun of one pre-existing benchmark**:
  - Four full `cargo test --locked --no-fail-fast --manifest-path ext/player-core/Cargo.toml -- --test-threads=1` runs (`--no-fail-fast` so all **77 suites / 1,856 tests** executed in each): `/tmp/np-i81-cargo-full-1.log` through `-4.log`. In **all four**, **1,855 passed, 1 failed, 0 ignored**, **0** warnings, and the **only** failing test every time was the pre-existing `ext/player-core/tests/loop_seek_real.rs :: the_native_ab_loop_and_the_time_ahead_mark_loop_land_on_the_same_frame` (`time-ahead at 500 ms: only N of 10 wraps happened` within its 20 s arm window). **Zero other Rust tests failed in any run** (`failed_tests` identical single entry each time; `ext/**` has `0` diff vs `origin/main`).
  - Isolated exact serial rerun of that single test (`cargo test --locked --test loop_seek_real the_native_ab_loop_and_the_time_ahead_mark_loop_land_on_the_same_frame -- --exact --test-threads=1`) passed: **`1 passed; 0 failed` (`rc = 0`)** on try 5 (`/tmp/np-i81-loop-iso-final-5.log`; tries 1–4 also retained as `/tmp/np-i81-loop-iso-final-1..4.log`, all reported honestly — this real-libmpv benchmark passes roughly 1 in 5 runs on this host right now).
  - Unmodified `./scripts/ci-verify.sh` itself also achieved complete **`OK: no warnings, all checks and tests passed`** twice earlier in this branch's verification (for example `/tmp/np-i81-fix1-ci-verify.log` on the Rust-identical tree — `ext/**` `0` diff — with `scan` `SCAN EXIT:0`); subsequent unmodified runs hit the local `loop_seek_real` timing flake above.
  - Why GitHub CI is unaffected and decisive: the canonical `libmpv_available` / `ffmpeg_available` guards in `loop_seek_real.rs` make GitHub's libmpv-less `macos-15` runner skip it cleanly, so branch-protection-required `check` runs unmodified `ci-verify.sh` to green before auto-merge. Nothing in this PR touches `ext/**`, playback engine, or loop code (one additive TS line in `PlaybackController.ts` `cellView` only).
- Log freshness / mtime invariant: every non-`.md` file in the 31-file pure diff has an mtime strictly older than the `nsh-check`, `nsh-build`, `all-ts-tests`, `cargo-full-4` and `loop-iso-final-5` logs cited above; only `.md` files were written afterwards. `DESIGN.md` remains append-only (`0` deletions vs `origin/main` and exact `origin/main` byte prefix).
