# Scenario checklist — whole-window canvas, global Space, default mute and modern Settings (issue #87)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified by §5). Upstream's chords and group semantics are read
from the pinned GridPlayer checkout (`params/actions.py`,
`player/video_blocks.py::cmd_all_play_pause`) and are not modified here; the Rust
core is a `0`-diff boundary for this issue. TS tests run under `nsh test` in pure
headless mode; the appearance evidence (§4) needs a native window and is captured
by the orchestrator, never fabricated here.

Design and the three measured layout/parity traps are recorded in
`docs/decisions/0034-player-space-mute-and-modern-settings.md`.

## 1. The canvas is the whole window

| # | Behaviour | Test |
|---|---|---|
| 1.1 | The 44 pt bottom strip is gone: `player-transport-bar` is not mounted anywhere, and `playback-canvas` measures the whole content viewport from the top edge — exactly the 900 pt window in pure headless (`900 ± 2`, equal to `shell-main-column`) and, since issue #91 hides the title bar (ADR 0036), the whole 900 pt window on the real AppKit host too (it was 891 pt under the system bar) | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings`; `src/features/shell/AppShell.test.tsx :: preview host opts into the diagnostics footer, keeps all nine probe lines and scrolls its workspace` |
| 1.2 | The empty window carries exactly one chrome control — the Settings gear inside the `EmptyCell` dashed frame — and no open-media button; the gear and the shipped `⌘,` both open the Hub on General | `App.test.tsx :: renders a player-only main window and keeps every option inside Settings`; `App.stubs.test.tsx :: stand-ins replace player-core exports (headless)` |
| 1.3 | The three open-media buttons live on the Hub's Library page with their old testIDs, labels, tooltips, intents and handlers (`toolbar:addFiles` / `toolbar:addFolder` / `toolbar:openPlaylist`) | `App.test.tsx :: root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers`; `src/features/shell/AppShell.test.tsx :: shell intake toolbar buttons call injected intake ports and summarize plans` |
| 1.4 | The status sentence is a floating OSD pill above the per-cell bottom bars, keeps `shell-footer-status`, and still reports intake and drop outcomes as one human sentence | `App.test.tsx :: production window shows one clean human status line and no developer probes`; `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome` |
| 1.5 | The canvas summary pill keeps `playback-canvas-summary` and `shell-close-all`, and Close All still empties the stage. Since issue #89 (ADR 0035) that capsule lives in the canvas's **top hover bar**: it is revealed by the pointer reaching the top band and unmounted at rest, and its Close All empties the stage just the same | `src/features/shell/AppShell.test.tsx :: the canvas opens an intake plan's file into a cell, pauses it and closes it`; `src/features/shell/AppShell.test.tsx :: closing the window with cells open leaves a fresh mount with an empty canvas` |
| 1.6 | The stage's own empty-state buttons keep driving the same intake ports | `src/features/shell/AppShell.test.tsx :: the Hub's Library page exposes Open Playlist and the stage's own buttons drive the same ports` |
| 1.7 | Reduced motion keeps every flow working with the strip gone (the Hub opens, the theme flips, mute flips, the Hub closes) | `App.test.tsx :: the shell works with reduced motion` |

## 2. GridPlayer's global Space

| # | Behaviour | Test |
|---|---|---|
| 2.1 | `Space` runs `Play / Pause [ALL]` over every video-bearing cell as ONE group dispatch: at least one playing → pause all; every paused → play all (upstream `cmd_all_play_pause`), and never a per-cell flip | `src/features/actions/Actions.test.tsx :: Space toggles every video as one group, the way upstream's [ALL] action does`; `App.test.tsx :: Space toggles every video, Control+Space only the active cell, and new videos start muted` |
| 2.2 | `Control+Space` runs the Active Cell's own Play/Pause (upstream `Play / Pause`), leaving the other cells alone | `src/features/actions/Actions.test.tsx :: Control+Space dispatches the Active Cell's pause exactly once, through the keymap`; `App.test.tsx :: Space toggles every video, Control+Space only the active cell, and new videos start muted` |
| 2.3 | The two chords stay keymap-owned (`keyOwner: "keymap"`, one dispatch, no menu double-fire) and the disabled guard still refuses the active toggle on an empty cell | `src/features/actions/Actions.test.tsx :: a shortcut whose action is disabled does not run its handler`; `src/features/actions/Actions.test.tsx :: Control+Space dispatches the Active Cell's pause exactly once, through the keymap` |
| 2.4 | Typing a space in a focused field still types a space and never toggles playback (`when: "notEditing"`), including the Hub's search box | `src/features/actions/Actions.test.tsx :: typing a space in the focused field types a space and never pauses`; `App.test.tsx :: Space toggles every video, Control+Space only the active cell, and new videos start muted` |
| 2.5 | The canvas draws both group toggles with live labels: `Pause all videos` / `Play all videos` and `Unmute all videos` / `Mute all videos`, and the pointer runs the same two behaviours as the keys. The play/pause predicate counts only healthy sources (`error === null`), the same target rule the action applies. The two toggles sit in the top hover bar, hidden at rest (issue #89), so a reader reveals them with the pointer in the canvas's top band | `App.test.tsx :: Space toggles every video, Control+Space only the active cell, and new videos start muted`; `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 2.6 | Every video starts muted: the open options carry `muted`, a `.gpls` entry's own `muted` wins, and the group mute button flips all-muted ↔ all-unmuted (a no-op with no cell) | `src/features/playback/playbackController.test.ts :: a cell opens muted when the shell asks for the default mute, and a playlist entry's own muted=false still wins`; `src/features/playback/playbackController.test.ts :: the canvas's global mute toggle mutes every cell, and unmutes them all once every cell is muted` |
| 2.6b | The default mute is read LIVE for every new cell: flipping the backing setting between two opens changes the second cell without restarting the window, and a getter that throws falls back instead of breaking the open | `src/features/playback/playbackController.test.ts :: the default mute is asked for every new cell, so a Settings change applies to the next open`; `src/features/playback/playbackController.test.ts :: a getter that throws falls back to the frozen mute instead of breaking the open`; `App.test.tsx :: the Settings toggle for Start new videos muted applies to the next video opened` |
| 2.7 | The mute is a real mpv `mute=yes` while `ao` stays the production device: the Rust option builder keeps `mute` and `ao` independent and de-duplicates each name | `ext/player-core/src/render/source_control.rs :: options_replace_rather_than_duplicate_a_base_option`; `ext/player-core/src/playlist/defaults.rs :: the_defaults_the_playlist_semantics_depend_on` |

## 3. Action registry and keymap parity

| # | Behaviour | Test |
|---|---|---|
| 3.1 | The new `playback.playPauseAll` mirrors upstream `Play / Pause [ALL]` exactly (`Space`), so the parity partition moves by one exact entry and the manifest to 103 actions | `src/features/actions/shortcutParity.test.ts :: every manifest entry mirrors a real upstream action and shortcut` |
| 3.2 | `playback.playPause` keeps a documented deviation (its `Control+Space` is the physical key; upstream's Qt `Ctrl+Space` is macOS `⌘Space` = Spotlight), and every documented deviation still names the upstream action it departs from | `src/features/actions/shortcutParity.test.ts :: the documented deviations cover the exact upstream actions intended`; `src/features/actions/shortcutParity.test.ts :: every manifest entry mirrors a real upstream action and shortcut` |
| 3.3 | The keymap catalog, defaults and Reset agree with the registry: 103 actions, 20 keymap-owned, and upstream's two media keys for the group action are displayed/persisted but never bound | `src/features/shortcuts/canonicalMap.test.ts :: the local keymap defaults describe all 103 actions`; `src/features/shortcuts/keymapStore.test.ts :: the oracle's upstream defaults agree with what Reset restores` |
| 3.4 | A recorded chord that collides names the right owner: `Space` now belongs to `Play / Pause All`, and Reassign moves it off that action only | `src/features/shortcuts/keymapStore.test.ts :: a conflict names the other action, and Reassign takes the chord`; `src/features/shortcuts/KeymapEditor.test.tsx :: a conflict offers Cancel, Keep Both and Reassign, and Reassign moves the chord` |
| 3.5 | The non-deviating keymap defaults still equal upstream's, including the new action's full keyboard+media list | `src/features/shortcuts/canonicalMap.test.ts :: the local defaults match upstream's for the non-deviating subset` |

## 4. The modern Settings surface

| # | Behaviour | Test |
|---|---|---|
| 4.1 | The Hub is a macOS-modern two-pane surface: a tinted 232 pt index rail (search + icon+label rows), then a 40 pt icon tile, page title, subtitle over a hairline rule, and a scroll of grouped cards, in a 838 × 540 pt body | `src/features/shell/SettingsHub.test.tsx :: the Hub renders the paged-dialog shape: searchable index, one current page, one Done`; `App.test.tsx :: renders a player-only main window and keeps every option inside Settings` |
| 4.2 | Only the active page is mounted, so no label or testID is duplicated and `label:Volume` stays unique | `src/features/shell/SettingsHub.test.tsx :: only the active page's body is mounted, so no label or testID is duplicated` |
| 4.3 | Every page's rows are the same card treatment, and the page header keeps its exact subtitle strings and `settings-page-subtitle` testID (captured and hovered by the native files) | `src/features/shell/SettingsHub.test.tsx :: the index search filters pages by title and keyword and keeps a visible page selected`; `src/features/shell/GridPlayerUxVisual.native.test.tsx :: production window is the player only and the Settings Hub holds every option` |
| 4.4 | The shared settings rows render as cards without changing one label, value, handler or testID; in the 384 pt playlist scope the Select rows stack so the label keeps the row width beside a `Reset`. The standalone `SettingsDialog` suite and its preview stay unmodified, and the playlist override marker and Reset still work | `src/features/settings/SettingsDialog.test.tsx :: every section's controls are reachable by label`; `src/features/settings/SettingsDialog.test.tsx :: the playlist scope marks an overridden value and resets it` |
| 4.5 | `ui` `Dialog`'s new `headerless` prop suppresses only the duplicate heading: `title` still names the dialog for `accessibility`, and every other dialog renders its header unchanged | `src/ui/gallery.test.tsx :: button variant and icon tone restyle after mount (reactive props)`; `src/features/shell/SettingsHub.test.tsx :: the Hub renders the paged-dialog shape: searchable index, one current page, one Done` |

## 5. Native evidence (orchestrator, non-headless)

| # | Behaviour | Evidence |
|---|---|---|
| 5.1 | On the production window, the empty state is the canvas alone — 900 pt of a 900 pt window, no strip, no open-media button, one gear | `src/features/shell/PlayerPolishVisual.native.test.tsx :: production canvas fills the window, Space toggles every video and the modern Settings renders` |
| 5.2 | Four real silent clips open, all four report muted (`Unmute all videos`), and `Space` pauses then resumes all four on real `libmpv` **with the top bar hidden**; the pointer's two group toggles in the revealed top bar do the same | same test |
| 5.3 | The revealed top bar is centered on the canvas and sits at its top edge (never pinned to a corner, never over a cell's bottom bar or seek bar), and it is unmounted again once the pointer leaves the top band | same test |
| 5.4 | The dark modern Settings page renders over the still-playing grid from the `⌘,` entrance, and closing it never restarts playback | same test |
| 5.5 | Captures are real PNGs (asserted larger than a blank frame), inspected and curated under `docs/screenshots/player-polish/` | same test (`/tmp/np-i89-visual-evidence/` since issue #89; the pre-#89 captures came from `/tmp/np-i87-visual-evidence/`) |
| 5.5b | The single test's worst-case inner wait budget sums to 220 s inner (~223.6 s with park waits) (3 Hub opens, 3 closings, 2 appearance checks, 7 group/play-state budget waits, 2 mute round trips, 2 page switches, 2 four-source waits, 4 hide graces), comfortably inside its 240 s outer timeout | same test (`BUDGET` table in the module header) |
| 5.6 | All three measuring files compare `playback-canvas` against `shell-main-column` (±1.5 pt = 100% of the content viewport) with a `windowHeight − 16` floor that holds for both the old 891 pt native title-bar inset and the hidden bar's 900 pt (issue #91), and the older files still measure the new layout the same way (no strip, Hub from the gear or `⌘,`) | `src/features/shell/AppShellVisual.native.test.tsx :: production root shell is the player only, with the Settings Hub holding every option`; `src/features/shell/GridPlayerUxVisual.native.test.tsx :: production window is the player only and the Settings Hub holds every option` |
| 5.7 | The icon-only controls keep their glyphs and their presses in their new homes, and the four-clip and drop paths still drive real playback | `src/features/shell/IconButtonsVisual.native.test.tsx :: production App.tsx renders icon-only controls over four playing videos and drives them`; `src/features/shell/RootPlaybackVisual.native.test.tsx :: production App.tsx opens four local clips into live cells and plays, pauses and closes them silently`; `src/features/shell/CanvasFileDropVisual.native.test.tsx :: Finder drops on the production canvas open real clips, and a drop on a cell adds one` |
| 5.8 | On the real host, a fresh empty window's gear opens the Hub and native Escape closes it | `src/features/nativeCheck/NativeOsBehavior.native.test.tsx :: integrated root App.tsx renders native light and dark windows, closes the Settings Hub via native keyboard Escape, and closes cleanly` |

## 6. Verifying the names, symbols and boundaries in this file

```sh
python3 - <<'PY'
import pathlib, re, subprocess

problems, checked = [], 0
doc = pathlib.Path("tests/scenarios/player-polish.md").read_text()
prose = re.sub(r"```.*?```", "", doc, flags=re.S)

# 1. Every `path :: name` citation exists and names a real test (or Rust fn).
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += 1
    found = (
        re.search(r"^\s*fn " + re.escape(name) + r"\(", text, re.M)
        if path.endswith(".rs")
        else 'test("' + name + '"' in text
    )
    if not found:
        problems.append(f"no test {span}")

# 2. The production wiring this scenario describes is really there.
required = {
    "src/features/shell/AppShell.tsx": [
        'testID="shell-main-column"', 'testID="playback-canvas"',
        'testID="shell-footer-status"', "pointerEvents: \"none\"",
        "playback.setContainerSize", "onFileDrop", "playback.toggleAllMuted",
        "playback.playPauseAll", "video_defaults/muted", "defaultMuted",
    ],
    "src/features/playback/PlaybackCanvas.tsx": [
        'testID="playback-summary-pill"', 'testID="playback-canvas-summary"',
        'testID="canvas-toggle-all-playback"', 'testID="canvas-toggle-all-mute"',
        'testID="shell-open-settings"', 'testID="shell-close-all"',
        "onToggleAllPause", "onToggleAllMute", "onOpenSettings",
        "cell.error === null",
    ],
    "src/features/playback/PlaybackController.ts": [
        "toggleAllMuted", "muted: config.muted ?? false", "defaultMuted?: () => boolean",
        "defaultMutedNow", "entry.muted ?? defaultMutedNow()",
    ],
    "src/runtime/actions.ts": [
        '"playback.playPauseAll"', 'defaultKey: "space"', 'defaultKey: "ctrl+space"',
        '"Play / Pause [ALL]"', "KEYMAP_DEVIATIONS",
    ],
    "src/features/shell/SettingsHubDialog.tsx": [
        'testID="shell-add-files"', 'testID="shell-add-folder"',
        'testID="shell-open-playlist"', 'testID="settings-page-subtitle"',
        "settings-nav-${page().id}", "headerless", "bg-muted", "bg-accent",
    ],
    "src/features/settings/SettingsDialog.tsx": [
        "ROW_CARD_CLASS", "stacked: true", "settings.overridden",
        'stacked: scopeOf() === "playlist"',
    ],
    "src/ui/Dialog.tsx": ["headerless?: boolean", "<If when={props.headerless !== true}>"],
}
# The native visual files measure the live content viewport, not the outer window.
for path in [
    "src/features/shell/PlayerPolishVisual.native.test.tsx",
    "src/features/shell/GridPlayerUxVisual.native.test.tsx",
    "src/features/shell/AppShellVisual.native.test.tsx",
]:
    text = pathlib.Path(path).read_text()
    checked += 1
    if "id:shell-main-column" not in text or "WINDOW_HEIGHT - 16" not in text and "900 - 16" not in text:
        problems.append(f"{path} does not measure the content viewport")
    if "WINDOW_HEIGHT - 4" in text or "900 - 4" in text:
        problems.append(f"{path} still uses the outer-window threshold")

for path, needles in required.items():
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += len(needles)
    for needle in needles:
        if needle not in text:
            problems.append(f"{path} lacks {needle}")

# 3. The strip really is gone from the shipped window.
import fnmatch
for path in ["src/features/shell/AppShell.tsx", "src/features/playback/PlaybackCanvas.tsx"]:
    if 'testID="player-transport-bar"' in pathlib.Path(path).read_text():
        problems.append(f"{path} still mounts the transport strip")

# 4. No raw colour entered the changed presentation files.
colour = re.compile(r"#[0-9a-fA-F]{3,8}\b|\b(?:rgb|hsl|oklch)\(")
for path in [
    "src/features/shell/AppShell.tsx", "src/features/shell/SettingsHubDialog.tsx",
    "src/features/settings/SettingsDialog.tsx", "src/features/playback/PlaybackCanvas.tsx",
    "src/ui/Dialog.tsx",
]:
    for number, line in enumerate(pathlib.Path(path).read_text().splitlines(), 1):
        if colour.search(line) and "token(" not in line:
            problems.append(f"{path}:{number} has a raw colour")
    checked += 1

# 5. The mpv mute stays a real `mute` option independent of `ao`.
source_control = pathlib.Path("ext/player-core/src/render/source_control.rs").read_text()
checked += 2
for needle in ['("mute", if muted { "yes" } else { "no" }.to_owned())', "self.is_silent()"]:
    if needle not in source_control:
        problems.append(f"source_control.rs lacks {needle}")

# 6. Hard boundaries: these paths are untouched by this branch.
historical_shots = [
    "docs/screenshots/file-drop/", "docs/screenshots/gridplayer-ux/",
    "docs/screenshots/issue-76/", "docs/screenshots/native-round/",
    "docs/screenshots/nsh-icon-buttons/", "docs/screenshots/p0.1/",
    "docs/screenshots/p0.4/", "docs/screenshots/p03/", "docs/screenshots/p1.3/",
    "docs/screenshots/p1.4/", "docs/screenshots/p1.6/", "docs/screenshots/p1.8/",
    "docs/screenshots/playback-canvas/",
]
off_limits = [
    "nsh.json", "nsh.lock", "Cargo.toml", "Cargo.lock", ".github/", "AGENTS.md",
    "docs/SPEC.md", "ext/", "src/ui/Button.tsx", "src/ui/Select.tsx",
    "src/ui/Switch.tsx", "src/ui/Slider.tsx", "src/ui/Field.tsx",
    "src/ui/gallery.test.tsx", "src/features/settings/SettingsDialog.test.tsx",
    "src/features/settings/SettingsPreview.tsx", "src/features/shell/shellMenus.ts",
    "src/features/shell/shellMenus.test.ts", "src/features/shell/shellLaunch.ts",
    "src/features/shell/shellLaunch.test.ts", "App.stubs.test.tsx",
    "docs/decisions/0028", "docs/decisions/0029", "docs/decisions/0030",
    "docs/decisions/0031", "docs/decisions/0032", "docs/decisions/0033",
] + historical_shots
changed = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    capture_output=True, text=True, check=True,
).stdout.split()
checked += 1
for name in changed:
    for limit in off_limits:
        if name == limit or name.startswith(limit):
            problems.append(f"off-limits file changed: {name}")
# Issues #87, #89 and #91 each add only their own new evidence directory; every other screenshot dir stays protected.
for name in changed:
    allowed_shot_dirs = (
        "docs/screenshots/player-polish/",
        "docs/screenshots/canvas-topbar-drop-flash/",
        "docs/screenshots/window-titlebar/",
    )
    if name.startswith("docs/screenshots/") and not any(name.startswith(d) for d in allowed_shot_dirs):
        problems.append(f"historical screenshot changed: {name}")

# 7. DESIGN.md is append-only: zero deleted lines.
numstat = subprocess.run(
    ["git", "diff", "--numstat", "origin/main...HEAD", "--", "DESIGN.md"],
    capture_output=True, text=True, check=True,
).stdout.split()
if numstat:
    checked += 1
    if int(numstat[1]) != 0:
        problems.append(f"DESIGN.md deleted {numstat[1]} lines")

# 8. The new ADR and the new native acceptance file exist.
for path in [
    "docs/decisions/0034-player-space-mute-and-modern-settings.md",
    "src/features/shell/PlayerPolishVisual.native.test.tsx",
]:
    checked += 1
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")

# 9. No test-pass counts are quoted here (they drift); the doc names tests only.
if re.search(r"\b\d+ (tests?|passed)\b", doc):
    problems.append("a fixed test count is quoted in this file")

print("checked:", checked, "missing: none" if not problems else "see above")
for problem in problems:
    print(" -", problem)
print("problems:", problems or "none")
raise SystemExit(1 if problems else 0)
PY
```

Every `path :: test-name` span above must name a file and a test that exist (a
`test("…")` in TS, `fn …()` in Rust). It also proves the structural contract this
issue is about: the anchors are in the shell, the canvas and the Hub, the strip is
gone, no raw colour entered the changed presentation files, the Rust `mute`
option stayed independent of `ao`, the off-limits files (including every
historical screenshot directory) have **zero** diff against `origin/main`,
`DESIGN.md` is append-only, and no test count is hardcoded in the prose.
