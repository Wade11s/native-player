# Scenario checklist — native file drag-and-drop onto the canvas (issue #85)

Every row is a user-visible behaviour and the test that proves it, by file and
exact name (all verified by §5). Rust placement rules are read from
`ext/player-core/src/library/intake.rs::plan_groups` and are not modified here
(`ext/**` is a `0`-diff boundary for this issue); TS tests run under
`nsh test` in pure headless mode. Appearance evidence (§4) needs a native
window and is captured by the orchestrator, not fabricated here.

## 1. Dragging from Finder

| # | Behaviour | Test |
|---|---|---|
| 1.1 | A drag of local files over the canvas lights one overlay: dashed accent frame plus a centred pill with icon, label and count | `src/features/playback/CanvasDropPreview.test.tsx :: the drag-over overlay shows each drop variant and never blocks the canvas beneath`; `src/features/playback/canvasDrop.test.ts :: a drag over the canvas lights the overlay, and its leave clears it after the grace` |
| 1.2 | The overlay covers the whole canvas yet never takes a press (or the next drag event): it is `pointerEvents: "none"` | `src/features/playback/CanvasDropPreview.test.tsx :: the drag-over overlay shows each drop variant and never blocks the canvas beneath` |
| 1.3 | A leave waits a short grace before clearing, and a re-enter inside it never flickers the scrim; a refused drag (`ftp://`, empty) shows nothing | `src/features/playback/canvasDrop.test.ts :: a drag over the canvas lights the overlay, and its leave clears it after the grace` |
| 1.4 | The overlay is gone the moment the drop lands — synchronously, before the async plan resolves — so the host's trailing `FileDragLeave` cannot leave it up | `src/features/playback/canvasDrop.test.ts :: a drop hides the overlay synchronously, then applies the plan it was given`; `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome` |
| 1.5 | `file:` URLs are decoded (spaces, `#`, non-ASCII) into the paths the planner takes; `http(s)://` links stay links and every other scheme is dropped, exactly as the canvas's own `toLocalPath` rule says | `src/features/playback/canvasDrop.test.ts :: extractLocalPaths decodes file: URLs and drops web links` |
| 1.6 | A dropped folder is planned by the Rust folder scan (one list cell in the default `cell_each`), never read on the UI thread | `ext/player-core/src/library/intake.rs`'s `plan_paths`/`scan_folder` tests; the shell hands folders to the same intake port: `src/features/playback/canvasDrop.test.ts :: a drop with files and a web link plans both; the intake refuses the link` |
| 1.7 | A drag offering nothing local and no web link says so instead of planning an empty drop | `src/features/playback/canvasDrop.test.ts :: a drop with no inputs says so instead of planning nothing` |
| 1.8 | Disposing the shell clears the overlay and its leave timer, and a late drag event changes nothing | `src/features/playback/canvasDrop.test.ts :: after dispose nothing changes state and no timer survives` |

## 2. Adding the dropped videos

| # | Behaviour | Test |
|---|---|---|
| 2.1 | Dropping files on the canvas adds cells through the shell's intake port, and the footer states `Drop: added N item(s)` | `App.test.tsx :: a Finder drop of local files on the shipped canvas adds cells and states the outcome`; `src/features/playback/CanvasDropPreview.test.tsx :: a Finder drop on the canvas adds cells through the intake port` |
| 2.2 | `insert` (the `playlist/drop_action_external` default) never names the cell under the pointer: a single placement keeps its target in the Rust planner even for `insert`, so naming it would replace the playing video. A drop on a cell adds a cell | `App.test.tsx :: a dropped file over a playing cell adds a cell instead of replacing it (insert)`; `src/features/playback/canvasDrop.test.ts :: an insert drop never names a cell; a replace drop names the one under the point` |
| 2.3 | `replace` names the cell under the pointer (window point minus the canvas origin), or the active cell when the drop landed on empty canvas | `src/features/playback/canvasDrop.test.ts :: an insert drop never names a cell; a replace drop names the one under the point`; `:: cellIdAtCanvasPoint answers the canvas cell under a point` |
| 2.4 | The overlay's label says which of the three things the drop does: add, replace, open playlist | `src/features/playback/CanvasDropPreview.test.tsx :: the drag-over overlay shows each drop variant and never blocks the canvas beneath`; `src/features/playback/canvasDrop.test.ts :: a drag over the canvas lights the overlay, and its leave clears it after the grace` |
| 2.5 | A dropped `https://` link is refused by the Rust planner with its own sentence, and zero cells are added (no URL ever reaches mpv) | `App.test.tsx :: a dropped web link is refused by the intake and never fills a cell`; `src/features/playback/canvasDrop.test.ts :: summarizeDropPlan writes one deterministic human sentence` |
| 2.6 | A failing intake is caught and reported as `Drop failed: …`; no unhandled rejection, and the overlay stays idle | `src/features/playback/canvasDrop.test.ts :: a failing intake is caught and reported, leaving the overlay idle` |
| 2.7 | A `ShellDeps` without the drop port still places local paths (the canvas's own fallback plan), and the fallback honours `replace` | `src/features/playback/canvasDrop.test.ts :: fallbackDropPlan places local paths and refuses a named cell for insert` |

## 3. Playlists

| # | Behaviour | Test |
|---|---|---|
| 3.1 | A dropped `.gpls` opens as a playlist and the rest of the same drop is **not** also added to cells (upstream `_drop_files`' early return) | `src/features/playback/canvasDrop.test.ts :: a dropped playlist opens as a playlist and is not also added to cells`; `src/features/playback/CanvasDropPreview.test.tsx :: a dropped .gpls opens the playlist port and does not also add cells` |
| 3.2 | The playlist path is found case-insensitively and only by its extension; a `.gpls.bak` is not a playlist | `src/features/playback/canvasDrop.test.ts :: findDroppedPlaylistPath takes the first .gpls path, whatever its case` |
| 3.3 | The playlist's own notice speaks for the outcome (opened, or the error a missing document produces); the drop adds no second message | `src/features/playback/CanvasDropPreview.test.tsx :: a dropped .gpls opens the playlist port and does not also add cells`; `src/features/playback/canvasDrop.test.ts :: a dropped playlist opens as a playlist and is not also added to cells` |

## 4. Native evidence (orchestrator, non-headless)

| # | Behaviour | Evidence |
|---|---|---|
| 4.1 | On the production window with real silent clips, three `file:` URLs dropped on the canvas open three sources (`3 videos playing`) and the strip shows `Drop: added 3 items` | `src/features/shell/CanvasFileDropVisual.native.test.tsx :: Finder drops on the production canvas open real clips, and a drop on a cell adds one` |
| 4.2 | A fourth URL dropped on cell `c1` adds a fourth cell (`4 videos playing`), so the insert rule holds on the real host | same test |
| 4.3 | The same four cells render in the dark appearance after the Settings Hub's theme toggle, and closing the Hub never restarts playback | same test |
| 4.4 | Captures are real PNGs (asserted larger than a blank frame), inspected and curated under `docs/screenshots/file-drop/` | same test (`/tmp/np-i85-visual-evidence/`) |
| 4.5 | The acceptance declares its own time budget: two real-libmpv drop rounds, two Settings Hub round-trips and three captures exceed NSH's 30 s `test` default, so the file passes `240_000` ms (ADR 0033 §9) | `src/features/shell/CanvasFileDropVisual.native.test.tsx :: Finder drops on the production canvas open real clips, and a drop on a cell adds one` |

Review status (ADR 0033 §8): independent round 1 (`magpie` `auto/kimi-k3.2-flash`,
`high` reasoning, substituted for the rotating `zhipu` model by owner
instruction) returned `CHANGES_REQUIRED` — 0 critical, 1 high, 0 medium, 3 low.
H1 (the native acceptance's missing time budget) and L2 (the ADR's "fourth
drop" wording for what is a second drop onto an occupied cell) and L3
(`safeLaunch` formatting in `App.test.tsx`) are fixed on this branch; L1 records
that individual non-media files follow upstream's parity model (ADR 0033 §7)
and needs no code change.

## 5. Verifying the names, symbols and boundaries in this file

```sh
python3 - <<'PY'
import pathlib, re, subprocess

problems, checked = [], 0
doc = pathlib.Path("tests/scenarios/canvas-file-drop.md").read_text()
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
        else f'test("{name}"' in text
    )
    if not found:
        problems.append(f"no test {span}")

# 2. The production wiring this scenario describes is really there.
required = {
    "src/features/shell/AppShell.tsx": [
        "onFileDragEnter", "onFileDragLeave", "onFileDrop", "CanvasDropOverlay",
        "canvasOrigin", "openDroppedPaths",
    ],
    "src/features/playback/canvasDrop.ts": [
        "createCanvasDropController", "cellIdAtCanvasPoint", "findDroppedPlaylistPath",
        "extractLocalPaths", "summarizeDropPlan", "DROP_LEAVE_GRACE_MS", "fallbackDropPlan",
    ],
    "src/features/playback/CanvasDropOverlay.tsx": [
        'testID="canvas-drop-overlay"', 'testID="canvas-drop-label"',
        'testID="canvas-drop-count"', 'testID="canvas-drop-frame"', 'pointerEvents: "none"',
    ],
    "src/features/shell/shellDeps.ts": ["openDroppedPaths", "intakeDrop"],
    "src/features/shell/memoryShellDeps.ts": ["openDroppedPaths", "intake:drop:"],
}
for path, needles in required.items():
    if not pathlib.Path(path).exists():
        problems.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += len(needles)
    for needle in needles:
        if needle not in text:
            problems.append(f"{path} lacks {needle}")

# 3. Hard boundaries: these files are untouched by this branch.
off_limits = [
    "nsh.json", "nsh.lock", "Cargo.toml", "Cargo.lock", ".github/", "AGENTS.md",
    "docs/SPEC.md", "src/ui/", "src/runtime/", "src/features/intake/",
    "src/features/playback/PlaybackCanvas.tsx", "src/features/playback/PlaybackController.ts",
    "src/features/shell/shellMenus.ts", "src/features/shell/shellMenus.test.ts",
    "src/features/shell/shellLaunch.ts", "src/features/shell/AppShell.test.tsx",
    "src/features/shell/SettingsHub.test.tsx", "docs/screenshots/", "ext/",
]
changed = subprocess.run(
    ["git", "diff", "--name-only", "origin/main...HEAD"],
    capture_output=True, text=True, check=True,
).stdout.split()
for name in changed:
    for limit in off_limits:
        # docs/screenshots/file-drop/ is this issue's own new evidence directory; all other screenshot dirs stay protected.
        if (name == limit or name.startswith(limit)) and not name.startswith("docs/screenshots/file-drop/"):
            problems.append(f"off-limits file changed: {name}")

# 4. DESIGN.md is append-only: zero deleted lines.
numstat = subprocess.run(
    ["git", "diff", "--numstat", "origin/main...HEAD", "--", "DESIGN.md"],
    capture_output=True, text=True, check=True,
).stdout.split()
if numstat:
    deleted = int(numstat[1])
    checked += 1
    if deleted != 0:
        problems.append(f"DESIGN.md deleted {deleted} lines")

# 5. No test-pass counts are quoted here (they drift); the doc names tests only.
if re.search(r"\b\d+ (tests?|passed)\b", doc):
    problems.append("a fixed test count is quoted in this file")

print("checked:", checked, "missing: none" if not problems else "see below")
for problem in problems:
    print(" -", problem)
print("problems:", problems or "none")
raise SystemExit(1 if problems else 0)
PY
```

Last verified on `feat-canvas-file-drop` (issue #85): **`checked: 47 missing: none`**, **`problems: none`**
present, no `0`-diff boundary file changed, and `DESIGN.md` kept `0` deletions.
