# Scenario checklist — root `App.tsx` shell integration (ADR `0028`)

Each row is a user-visible shell behaviour and the pure-headless `nsh test` test that proves it, by file and exact test title. Every test in this file runs without libmpv, ffmpeg, network access, native panels, OS media-key centres, clipboard or real Trash.

## Pure headless and CI safety contract

- `AppShell.test.tsx` mounts `AppShellPreview.tsx` with `createMemoryShellDeps()` (`src/features/shell/memoryShellDeps.ts`), using feature memory ports and `fakeDiagnostics()`. Observations go through rendered `<Text>` testIDs and `app.texts()`/`app.shows()` inside the app VM.
- Cross-mode `App.test.tsx` opens real `./App.tsx` without `modules` stand-ins and passes `host.params` (`ShellLaunchOverrides`, ADR `0028` §4): explicit unique `/tmp` `dataDir` per test, `nativeMediaSession: false` (in-memory `MediaSession.create` host, never `MPNowPlayingInfoCenter`), `nativeLegacyImport: false` (`discover() => []`, no user `~/Library` scan), `nativeDiagnostics: false` (logger toggle not mutated), `nativeOpenUrl: false`, `installLogging: false`, `nativeIntake: false`, `allowQuit: false`.
- `App.test.tsx` also proves handle lifecycle: `SettingsStore.count()` and `MediaSession.count()` increase while mounted and return exactly to their pre-open baseline after `app.window("main").pressClose()` and `app.dispose()`.
- Production bundle purity: `nsh build` output (`bundle.js`) contains zero occurrences of `createMemoryShellDeps`, `createMemorySettingsPort`, `fakeDiagnostics` or `createMemoryBookmarkPort` (test-only modules never enter the shipped bundle).

## 1. Launch parameter overrides

| # | Behaviour | Test |
|---|---|---|
| 1.1 | ReadShellLaunchConfig defaults to full native behaviour when params are absent | `src/features/shell/shellLaunch.test.ts :: readShellLaunchConfig defaults to full native behaviour when params are absent` |
| 1.2 | ReadShellLaunchConfig honours explicit false flags and a trimmed dataDir | `src/features/shell/shellLaunch.test.ts :: readShellLaunchConfig honours explicit false flags and a trimmed dataDir` |
| 1.3 | ReadShellLaunchConfig rejects wrong types and blank strings safely | `src/features/shell/shellLaunch.test.ts :: readShellLaunchConfig rejects wrong types and blank strings safely` |

## 2. Single-owner application menu composition

| # | Behaviour | Test |
|---|---|---|
| 2.1 | Check for Updates… appears exactly once in the whole menu bar, right before Settings… | `src/features/shell/shellMenus.test.ts :: Check for Updates… appears exactly once in the whole menu bar, right before Settings…` |
| 2.2 | Move to Trash carries the #29 predicate and policy, never a shortcut, and is disabled on permanent mode | `src/features/shell/shellMenus.test.ts :: Move to Trash carries the #29 predicate and policy, never a shortcut, and is disabled on permanent mode` |
| 2.3 | Feature entrances appear in their documented menus with no duplicate labels and dispatch once | `src/features/shell/shellMenus.test.ts :: feature entrances appear in their documented menus with no duplicate labels and dispatch once` |
| 2.4 | CreateLocalizedActionContext translates application menu labels and restores English | `src/features/shell/shellMenus.test.ts :: createLocalizedActionContext translates application menu labels and restores English` |

## 3. Shell settings and panel port adapters

| # | Behaviour | Test |
|---|---|---|
| 3.1 | JsonSettingsPort round-trips JSON text through SettingsPort typed values and handles refusals | `src/features/shell/shellPorts.test.ts :: jsonSettingsPort round-trips JSON text through SettingsPort typed values and handles refusals` |
| 3.2 | PlaylistPanelFromPicker returns first path or null and forwards save name | `src/features/shell/shellPorts.test.ts :: playlistPanelFromPicker returns first path or null and forwards save name` |
| 3.3 | Production engine decode session driver handles empty plans without touching mpv | `src/features/shell/shellPorts.test.ts :: production engine decode session driver handles empty plans without touching mpv` |

## 4. Mounted integrated shell over memory ports

| # | Behaviour | Test |
|---|---|---|
| 4.1 | Integrated shell mounts clean with dialogs closed, decode pool cap set and zero startup fetches | `src/features/shell/AppShell.test.tsx :: integrated shell mounts clean with dialogs closed, decode pool cap set and zero startup fetches` |
| 4.2 | Shell intake toolbar buttons call injected intake ports and summarize plans | `src/features/shell/AppShell.test.tsx :: shell intake toolbar buttons call injected intake ports and summarize plans` |
| 4.3 | Settings and Checkup dialogs mount and run Checkup entirely against fakes | `src/features/shell/AppShell.test.tsx :: Settings and Checkup dialogs mount and run Checkup entirely against fakes` |
| 4.4 | Bookmarks and Bookmark Library share one BookmarkController with working Add, Delete, Undo and safe Export | `src/features/shell/AppShell.test.tsx :: Bookmarks and Bookmark Library share one BookmarkController with working Add, Delete, Undo and safe Export` |
| 4.5 | Grid Template Manager applies a built-in preset through the real Rust planner | `src/features/shell/AppShell.test.tsx :: Grid Template Manager applies a built-in preset through the real Rust planner` |
| 4.6 | Keymap Editor filters real rows by search and unbinds store cleanly on unmount | `src/features/shell/AppShell.test.tsx :: Keymap Editor filters real rows by search and unbinds store cleanly on unmount` |
| 4.7 | Decoding & Playback section switches hwdec to Software with extra-frames=0 and toggles Now Playing memory session | `src/features/shell/AppShell.test.tsx :: Decoding & Playback section switches hwdec to Software with extra-frames=0 and toggles Now Playing memory session` |
| 4.8 | Language & Updates runs a manual update check against fake fetcher and never auto-fetches at startup | `src/features/shell/AppShell.test.tsx :: Language & Updates runs a manual update check against fake fetcher and never auto-fetches at startup` |
| 4.9 | Window close runs shell cleanup so a fresh mount starts with zero leftover state | `src/features/shell/AppShell.test.tsx :: Window close runs shell cleanup so a fresh mount starts with zero leftover state` |
| 4.10 | Credits dialog opens Crowdin link through injected OpenUrlPort and never opens a browser | `src/features/shell/AppShell.test.tsx :: Credits dialog opens Crowdin link through injected OpenUrlPort and never opens a browser` |
| 4.11 | Legacy Import manual open presents review dialog over memory port and closes cleanly | `src/features/shell/AppShell.test.tsx :: Legacy Import manual open presents review dialog over memory port and closes cleanly` |

## 5. Cross-mode root App.tsx

| # | Behaviour | Test |
|---|---|---|
| 5.1 | Renders the shell with the Rust core's version | `./App.test.tsx :: renders a player-only main window and keeps every option inside Settings` |
| 5.2 | The theme toggle changes the displayed scheme | `./App.test.tsx :: the theme toggle in Settings changes the displayed scheme` |
| 5.3 | The mute switch flips its state | `./App.test.tsx :: the mute switch on the Audio page flips its state` |
| 5.4 | The volume slider drags to a new value | `./App.test.tsx :: the volume slider on the Audio page drags to a new value` |
| 5.5 | The shell renders both appearances with real screenshots (on a target) | `./App.test.tsx :: the shell renders both appearances with real screenshots (on a target)` |
| 5.6 | The shell works with reduced motion | `./App.test.tsx :: the shell works with reduced motion` |
| 5.7 | Root shell opens and closes Settings, Checkup and Shortcuts dialogs safely | `./App.test.tsx :: root shell opens and closes the Settings Hub, Checkup and Shortcuts safely` |
| 5.8 | Root shell intake buttons stay in-process under host launch overrides and Trash stays gated | `./App.test.tsx :: root shell intake buttons stay in-process under host launch overrides and never open real panels or browsers` |

## 6. Headless stand-in replacement

| # | Behaviour | Test |
|---|---|---|
| 6.1 | Stand-ins replace player-core exports (headless) | `./App.stubs.test.tsx :: stand-ins replace player-core exports (headless)` |

## Deferred native / windowed verification (owner pure-headless policy)

These scenarios are **deferred** to `native-cloud` (`workflow_dispatch` only) or a maintainer VM in future/passive tense. None is claimed run locally, and no PNG is fabricated:

| # | Scenario | Status |
|---|---|---|
| D1 | Real macOS application menu bar clicks and keyboard navigation in a native AppKit window | Deferred to `native-cloud` VM |
| D2 | Real `MPNowPlayingInfoCenter` metadata updates and hardware media keys into macOS Control Center (`native: true` production deps) | Deferred to `native-cloud` / maintainer VM (`nativeMediaSession` true) |
| D3 | Real `NSOpenPanel` / `NSSavePanel` flows for intake and `.gpls` Save/Open, and multi-cell libmpv grid decode from opened local files | Deferred to `native-cloud` / maintainer VM (`nativeIntake` true) |
| D4 | Light and dark native window screenshots and visual motion checks of the integrated shell and every mounted dialog | Deferred to `native-cloud` VM |
| D5 | Legacy import Choose-file native panel (requires async file-picker seam for synchronous `chooseFile` prop; see ADR `0028` §10) | Deferred to maintainer follow-up |

### Verifying the names in this file

```sh
python3 - <<'PY'
import re, pathlib
doc = pathlib.Path("tests/scenarios/root-shell.md").read_text()
# Only the prose's inline spans name tests: a fenced block is not a citation.
prose = re.sub(r"```.*?```", "", doc, flags=re.S)
missing, checked = [], 0
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue
    if not pathlib.Path(path).exists():
        missing.append(f"no file {path}")
        continue
    text = pathlib.Path(path).read_text()
    checked += 1
    found = (
        re.search(r"^fn " + re.escape(name) + r"\(", text, re.M)
        if path.endswith(".rs")
        else f'test("{name}"' in text
    )
    if not found:
        missing.append(span)
print("checked:", checked, "missing:", missing or "none")
PY
```

Last verified: **30 citations, none missing** (checked by the script above against the exact `test("…")` titles in each file).
