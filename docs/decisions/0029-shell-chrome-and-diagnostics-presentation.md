# ADR 0029: Shell chrome presentation — footer diagnostics opt-in, scroll-contained workspace

Status: accepted (issue #76 UI polish follow-up to ADR 0028 root shell integration).

## 1. Context

The local non-headless native round that shipped with PR #75 (`2243717`) captured
real AppKit screenshots of the integrated root shell and found three non-blocking
presentation defects (issue #76):

1. The `Active session` inner box at the bottom of the **Audio and session** card sat
   flush against the bottom status card.
2. The production footer of the root shell rendered **nine raw developer probe
   rows** (`notice=… · intent=… · intake=…`, `decodeOptions=…`, `grid=… big=…`,
   `bookmarks=…`, `checkup=…`, `updateMsg=…`, `probe=off`, `mediaNotice=… handle=…`).
   They were useful anchors while integrating the shell (PR #74) but are not
   end-user copy, and their nine `text-xs` rows also consumed the vertical budget
   that caused defect 1.
3. The `IntakePreview` test host's four-button row had no `flex-wrap`, so in a
   `w-96` card its last button (`Intake demo`) touched the card's right border.

## 2. Decision

### 2.1 Footer diagnostics become an opt-in mount-fixed prop

`AppShellProps` gains `showDiagnostics?: boolean` with default `false`:

```tsx
export interface AppShellProps {
  deps?: ShellDeps;            // fixed for the mount (ADR 0028)
  showDiagnostics?: boolean;   // fixed for the mount, default false
}
```

It is read **once** in the component body, next to `props.deps`, following the same
mount-fixed convention as ADR 0028 (never a signal, never re-read in an effect, so
the footer never flickers between the two presentations):

```tsx
const showDiagnostics = props.showDiagnostics ?? false;
```

- `true` — one bordered card `testID="shell-diagnostics"` holding the nine
  `<Text testID="shell-*">` probe lines, with their inner template strings
  unchanged so `AppShell.test.tsx`'s `lineOf(...)` assertions remain non-vacuous
  byte-for-byte.
- `false` (production default) — one compact card with a single
  `<Text testID="shell-footer-status" class="text-xs text-muted-foreground">`
  rendering `statusNotice()`: `rounded-(--radius) border border-border bg-card
  px-4 py-2.5`. No `key=value` dumps, no JSON, no handle integers, no
  `deps.probeText`.

`src/features/shell/AppShellPreview.tsx` is the **only** host that passes
`showDiagnostics`; production `App.tsx` never does, and no production module
imports `memoryShellDeps`/`memoryPorts`/`fakes`, so the probe card cannot reach the
shipped window. The seam stays inside `AppShell` — no `ShellDeps` field, no
`ShellLaunchOverrides` flag, and no test-only branch in production deps.

`statusNotice` already carries short human strings (initial `"ready"`, playlist
and settings notices, language and grid messages), so one line is enough for a
non-blocking status surface. `shell-footer-status` surfaces `statusNotice()`,
which now also covers intake outcomes: pressing **Add Files…** / **Add Folder…**
writes `Open files: <outcome>` / `Open folder: <outcome>` (for example
`Open files: cancelled (no plan)` when the picker returned no plan), so the
shipped footer gives real feedback instead of a silent button. The nine probe
values remain observable through `AppShellPreview`, and `App.test.tsx` asserts
their **absence** in production (`shell-diagnostics` and all nine IDs hidden, no
raw `key=value` line in `app.texts()`), so moving them out of the shipped footer
cannot silently regress.

### 2.2 Workspace scroll containment separates the cards

The root column stays a plain `flex-1 gap-4 p-5` `View`, so `gap-4` deterministically
separates its three children:

1. the header/toolbar card (`testID="shell-card"`) — intrinsic height, above;
2. `<Scroll testID="shell-workspace-scroll" class="flex-1" contentClass="gap-4">`
   holding one `flex-row flex-wrap items-start gap-4` `View` with `<IntakePanel />`
   and the **Audio and session** card;
3. the footer card (diagnostics or the single status line) — intrinsic height, below.

`Scroll` + `flex-1` is the layout already verified in this repository
(`src/features/parameters/ParametersPanelContent.tsx:180`); no unsupported utility
(`min-h-0`, `flex-none`, `shrink-0`) is used. With the workspace in the scroll
viewport the two cards take their natural intrinsic content height instead of being
vertically compressed against a fixed box, so:

- the **Audio and session** card keeps its own `p-4`, which always leaves at least
  one padding step between the `Active session` inner box border and the card
  border;
- the card's bottom edge is separated from the footer by the root `gap-4`;
- on a short window or a large text scale the workspace scrolls instead of
  intruding into the footer spacing.

The nine-row probe card was ~230 px tall, so the compact status footer alone makes
every workspace card fit comfortably in the default 1440×900 window with no
scrolling needed; the scroll container is the safety net for the minimum window
size and for enlarged text.

### 2.3 `IntakePreview` button row wraps

`src/features/intake/IntakePreview.tsx:34` becomes
`<View class="flex-row flex-wrap items-center gap-2">`. The four host buttons wrap
onto a second row inside the card's `p-4` padding at the `w-96` card width, so
`Intake demo` never touches the right border (also at narrow windows). The card
width, all four labels, `accessibilityLabel`s and `testID`s are unchanged.
`IntakePanel.tsx` (production) is untouched.

## 3. Motion and `DESIGN.md`

`DESIGN.md` needs **no edit**:

- Its shell motion inventory already describes this surface as a *non-blocking
  status footer* (`text-muted-foreground`) whose text updates instantly through a
  signal binding with no transition class on the text. `shell-footer-status` is
  exactly that line, so the recorded "Instant text swap (no motion)" line stays
  accurate.
- The card keeps the existing `transition-colors duration-[180ms] ease-out
  motion-reduce:transition-none` treatment through its semantic tokens
  (`bg-card`/`border-border`), and the entry motion (`motion.slow` 360 ms) is
  unchanged on `shell-card`.
- `Scroll` introduces no motion of its own beyond the platform's scroll surface.

No new colour, radius, typography or spacing token is introduced: the footer uses
the same `rounded-(--radius)`, `border-border`, `bg-card` and `text-xs
text-muted-foreground` tokens as the rest of the shell.

## 4. Test coverage after the change

- `src/features/shell/AppShell.test.tsx` — mounted through `AppShellPreview.tsx`
  (which now passes `showDiagnostics`), so all existing probe assertions run
  unchanged, plus one additive test asserting the preview host renders
  `shell-diagnostics` with all nine probe IDs and the `shell-workspace-scroll`
  container.
- `App.test.tsx` — production `./App.tsx`: a new test asserts
  `shell-footer-status` shown, `shell-diagnostics` plus all nine probe IDs hidden,
  and no `key=value` probe line in `app.texts()`. The intake launch-override test
  now waits for the causal outcome copy in the clean footer
  (`Open files: cancelled (no plan)` then `Open folder: cancelled (no plan)`)
  instead of a fixed sleep, and still asserts no URL hand-off and that Move to
  Trash stays gated; intent recording itself remains covered in
  `AppShell.test.tsx` through the preview's `shell-status` line.
- `src/features/shell/AppShellVisual.native.test.tsx` (new, cross-mode) — on a
  native host it captures real `app.screenshot()` PNGs of the light and dark root
  shell (`/tmp/np-i76-visual-evidence/root-shell-{light,dark}.png`) and of the
  intake preview at 1024 px and 680 px widths, re-asserting that the probes stay
  hidden in production, that pressing **Add Files…** fills the clean footer
  (`Open files: cancelled (no plan)`) with no browser hand-off, and that the
  intake host's appearance button visibly flips the `Appearance:` label with all
  four `preview-*` buttons still shown and enabled. On pure headless `nsh test` it
  returns from the `nativeHost()` guard before any assertion or capture.

## 5. Consequences

- The shipped root shell shows one readable status line; developer telemetry is
  available only where tests need it.
- No production import graph change: `AppShellPreview.tsx` (memory deps) remains
  test-only, and the `ErrorBoundary` → `AppShell` production path is unchanged.
- The three affected files are UI-only (`AppShell.tsx`, `AppShellPreview.tsx`,
  `IntakePreview.tsx`); `ext/`, `Cargo.*`, `nsh.json`, `src/ui/` and `src/runtime/`
  have zero diff.
## Visual acceptance and post-review verification record (AGENTS.md §4 carve-out)

- **L-1 closure from r1 review**: `src/features/shell/AppShell.test.tsx` test `"shell intake toolbar buttons call injected intake ports and summarize plans"` now also asserts `lineOf(app, "shell-status")` contains `"intent=toolbar:addFiles"` after pressing `shell-add-files` and `"intent=toolbar:addFolder"` after pressing `shell-add-folder`, so both press-transition intent recording and intake outcome summaries are asserted non-vacuously in the preview host (`12/12` passed on pure headless, commit `f30300f`).
- **Local non-headless visual acceptance (policy PR #77 / AGENTS.md §4 carve-out)**: the orchestrator ran `nsh test --target macos src/features/shell/AppShellVisual.native.test.tsx` on this Mac without `--headless` and without `--foreground` at code HEAD `f30300f7db6f4d540a5c82e8b1a7cd3e9a87b8d9`. Result: **3 tests: 3 passed, 0 failed**, 0 warning lines, zero leftover test windows/processes (`CGWindowList` and `comm` checks), and unchanged user `Application Support` entries. All four real captures (`root-shell-light.png`, `root-shell-dark.png`, `intake-preview.png`, `intake-preview-narrow.png`) were visually inspected and verified by pixel statistics (`/tmp/np-i76-visual-evidence/pixel-verification.json`), then optimized with `sips -Z 1200` into the new `docs/screenshots/issue-76/` directory.
- **Measured geometry on 2x Retina captures**: `Active session` inner box bottom padding `32 px` (`16.0 pt` = `p-4`); `Audio and session` bottom border to footer top border window background band `75 px` (`37.5 pt`); compact footer card height `76 px` (`38.0 pt`) containing only the human status line; mean luma `249.11` (light) vs `20.17` (dark); `Intake demo` button right edge to card right border `550 px` (`275.0 pt`) in both wide (`1024`) and narrow (`680`) windows.
- **Pure headless CI gate after non-headless run and final non-`.md` files**: unmodified `./scripts/ci-verify.sh` exited `0` with `OK: no warnings, all checks and tests passed`, `0` warning lines, explicit `scan` exit `0` (`SCAN EXIT:0`), TS **2831/2831** passed, Cargo **1832 passed / 0 failed / 0 ignored across 76 suites** (`/tmp/np-i76-ci-verify.log`, `/tmp/np-i76-ci-verify-scan.log`); all non-`.md` files in the pure diff precede the `ci-verify` log by at least `242.5 s`. Only `.md` files were edited after `ci-verify`.
