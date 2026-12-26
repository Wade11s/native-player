# ADR 0028: Root `App.tsx` shell integration

Status: accepted (shell integration PR after all 31 scheduled sub-issues `#2`–`#32` merged into `main`).

## 1. Context and goal

By commit `ec6d8fe2460dd0291c2205f81b1097505d9d2dd4` all 31 scheduled sub-issues `#2`–`#32` had merged and closed on GitHub, and the cloud `release.yml` ad-hoc `workflow_dispatch` dry run `51953764172` had built, signed ad-hoc, verified, checksummed and uploaded `nativeplayer-adhoc-v0.1.0` (`NativePlayer-0.1.0-arm64.dmg` + `SHA256SUMS.txt`). Each feature PR deliberately left root `App.tsx` unwired and recorded its integration contract in its ADR or `index.ts` header; root `App.tsx` was still the Phase 0 bootstrap card.

This ADR is the single composition root that wires those merged features into the shipped desktop window, without editing `SettingsDialog.tsx`, `src/runtime/`, `src/ui/`, `src/features/*` (outside the new `src/features/shell/`), `ext/`, `Cargo.*`, or `nsh.json`.

## 2. Decision summary

- Root `App.tsx` is a thin entry: `mount(() => <Window id="main" title="NativePlayer" defaultSize={{ width: 1440, height: 900 }}>…<AppShell />…</Window>)` inside `ErrorBoundary`.
- All composition lives in `src/features/shell/`:
  - `AppShell.tsx` — presentation + controller lifecycle + the **one** application-menu effect and the **one** `KeymapStore` live-binding owner. Renders content only (never its own `<Window>`), so both root `App.tsx` and the headless test host `AppShellPreview.tsx` can mount it inside their own window.
  - `shellDeps.ts` — `ShellDeps` port bundle, `ShellLaunchOverrides` type, and `createProductionShellDeps(overrides)` (real Rust nshm bridges, `Panel` panels, real engine commands, real `Clipboard`, `openUrl`, `SettingsStore`, `Diagnostics`, `Decoding`, `Updates`, `Bookmarks`, `GridTemplates`, `MediaSession`, `LegacyImport`, `Library`). Imports **zero** test-support modules (`memoryPorts.ts`, `fakes.ts`, `memoryBookmarkPort.ts`, `memoryPort.ts`, `Memory*` classes).
  - `memoryShellDeps.ts` — `createMemoryShellDeps()` using the feature-owned in-memory ports and fakes (`createMemorySettingsPort`, `createMemoryPlaylistPort`, `createMemoryBookmarkPort`, `MemoryDecodeSettings`, `MemorySessionDriver`, `MemoryUpdateSettingsPort`, `MemoryOpenUrlPort`, `createMemoryMediaSessionPort`, `fakeDiagnostics`, `createMemoryLegacyImportPort`). **Imported only by tests and `AppShellPreview.tsx`**, never by `App.tsx` or any non-test production module (honouring the `memoryPorts.ts` "Test support only: the app never imports this module" rule).
  - `shellMenus.ts` — pure `buildShellApplicationMenuItems(state, ctx, menuState)` over `buildApplicationMenuItems` + `insertUpdateMenuItem` + feature menu builders, with pure helper tests.
  - `shellLaunch.ts` — pure parser of `ShellLaunchOverrides` from `host.params` (`HostParams` from `"nsh"`), pure unit-tested.
  - `shellPorts.ts` — small shared adapters over a `SettingsPort` + handle: `jsonSettingsPort` (serves both `DecodeSettingsPort` and `UpdateSettingsPort` JSON-text contracts), `playlistPanelFromModule` (`Panel` → `PlaylistPanelPort`), and `keymapFileDialogs` where wired.
  - `AppShellPreview.tsx` — pure-headless `nsh test` host entry (calls `mount` with `<Window id="shell-preview">` and `<AppShell deps={…memory…} />`); **never imported by production code**.
- Pure TypeScript composition: `ext/`, `Cargo.toml`, `Cargo.lock`, `nsh.json` have **0 diff**.

## 3. Single owner for application menu and keymap

### 3.1 Application menu (`Menu.setApplicationMenu`)

Exactly **one** `effect` in `AppShell` owns the application menu:

1. Reads `props.deps` / shell signals (`locale()` via `createLocalizedActionContext(baseCtx)` whose `translate` is `tSource`, plus `actionStateSnapshot()` and shell signals) so the effect re-runs on state or language change.
2. Builds `buildShellApplicationMenuItems(state, lctx, menuExtras)`:
   - starts from `buildApplicationMenuItems(state, lctx)` (every P1.7/P3.4 action label translated at render time through `ctx.translate` = `tSource`);
   - inserts `buildCheckForUpdatesItem(updateController)` into the **App menu** (`NativePlayer` top-level menu's submenu, which is where `buildApplicationMenuItems` puts `Settings…`) via `insertUpdateMenuItem(appSubmenu, item)` — note `insertUpdateMenuItem` expects the **submenu's item array** (the array containing `"Settings…"`), so `shellMenus.ts` locates the App top-level item by its `submenu` containing the settings label, inserts into that array (non-mutating copy of both the outer and submenu arrays), and also works on flat arrays if given one (pure unit-tested);
   - appends shell dialog entrances in documented groups into existing top-level submenus: App menu gets Credits (`TranslationsCredits`), File menu gets `Move to Trash` (disabled by the #29 predicate, no `shortcut` field), Playback menu gets `Manage Bookmarks…` and `Bookmark Library…`, View/Window menu gets `Grid Templates…`, Window/Help menus get `Keyboard Shortcuts…` and `Checkup…` (stable, deduplicated labels — if a label already exists in that submenu the pure builder skips it so neither label ever appears twice).
3. Calls `Menu.setApplicationMenu(items)` inside the `effect` and `cleanup(() => Menu.setApplicationMenu(null))`.

No `<ActionRoot>`, no `<LocalizedApplicationMenuHost>`, and no other `Menu.setApplicationMenu` call is mounted in the shell, so no two effects compete to overwrite the menu.

### 3.2 Keyboard keymap (`keymap.bind`)

`src/features/shortcuts/shortcutBindings.ts` states that `KeymapBindingPort` is the one module that calls `keymap.bind` for shortcuts: it wraps P1.7's `bindActionKeymap` (keyboard half, `when: "notEditing"`, single-owner unbind) plus extra keymap-eligible run entries, and unbinds before re-binding.

Therefore the shell's **only** keymap binder is one `KeymapStore` per `AppShell` mount:

```tsx
const keymapStore = createKeymapStore({
  port: settingsPort,
  handle: settings.state().handle,       // handle owned by settings controller
  binding: createKeymapBindingPort({ reopenClosedVideo: () => deps.reopenClosedVideo() }),
  dispatchContext: () => localizedActionContext,
  autoApplyBindings: true,
  labelOf: (chord) => qtChordLabel(chord, keystrokeLabel),
});
keymapStore.load();
cleanup(() => keymapStore.dispose());    // dispose() calls binding.unbind()
```

The shell never calls `bindActionKeymap` or mounts `<ActionRoot>` itself. `keymapStore.dispose()` calls `deps.binding?.unbind()`, which unbinds both manifest bindings and extra entries.

## 4. `ShellLaunchOverrides` (embedding host and cloud-VM launch contract, never a hidden test branch)

`AppShell` accepts an optional `deps?: ShellDeps` prop (default: `createProductionShellDeps(readShellLaunchConfig(host.params))`). `host` is imported from `"nsh"` (`import { host } from "nsh"` — verified by `nsh check`; `nsh/host` is not a module specifier in TSX).

`host.params` is NSH 0.10.1's documented mechanism (`OpenOptions.host.params`, `Host.params`) for an embedding host or `nsh test` launcher to pass launch parameters to the app on **both** pure headless and native `--target` runs. Flat keys read by `readShellLaunchConfig`:

| Key (`host.params`) | Type | Production default when absent | Meaning when overridden |
|---|---|---|---|
| `dataDir` | string | `process.dataDir` (fallback: explicit OS temp subfolder if null) | Explicit data directory for settings / logs / bookmarks / media-session state |
| `nativeMediaSession` | boolean | `true` | `false` uses the **real** `createRustMediaSessionPort()` with `MediaSessionController` `native: false` (`MediaSession.create` in-memory host; Rust `media_session/bridge.rs:541` never touches `MPNowPlayingInfoCenter` or media keys) |
| `nativeLegacyImport` | boolean | `true` | `false` keeps real `rustLegacyImportPort()` (all `offeredState`/`settingsExists`/`markOffered` I/O still confined to `dataDir`) but overrides `discover: () => []` and skips `legacyImport.start()` so user `~/Library` legacy files are never scanned |
| `nativeDiagnostics` | boolean | `true` | `false` wraps real `Diagnostics` with only `setDebugLogging` replaced by a local no-op (`() => '{"ok":true}'`) so constructing `CheckupController` never changes the process logger; probes still run only on explicit `Run` press (and tests never press real `Run`) |
| `nativeOpenUrl` | boolean | `true` | `false` records URLs in an in-process array and resolves without calling `openUrl` (host app owns browser hand-offs) |
| `installLogging` | boolean | `true` | `false` skips `Diagnostics.installLogging` and `Diagnostics.logStartup` at shell mount (host owns process logging) |
| `nativeIntake` | boolean | `true` | `false` routes shell toolbar Add Files / Add Folder and `intents.openFiles`/`openFolder` to an in-process recorder instead of opening native `NSOpenPanel`s |
| `allowQuit` | boolean | `true` | `false` makes `quitApp` an in-process recorder instead of `Application.quit()` |

These are documented **embedding-host launch flags** (an NSH host embedding the player in a VM or another process supplies them the same way it supplies `dataDir`), never `import.meta.env` or test-module branches. `createMemoryShellDeps()` (used by `AppShellPreview.tsx` and pure headless `AppShell.test.tsx`) supplies full memory ports for **all** OS-global side effects (settings, playlists, bookmarks, Checkup probes/clipboard/save/finder/folder, updates fetcher/settings/openUrl, Now Playing port, legacy import, intake, engine commands, Trash) so its tests can press **every** button and run Checkup safely.

## 5. Handle, timer and subscription ownership

Every controller is created **once inside the `AppShell` component body** (components run once in NSH), never at module scope, and released in `cleanup`:

| Owner | Resource | Release (`cleanup`) | Leak proof |
|---|---|---|---|
| `SettingsController` (`createSettingsController`) | Opens its own `SettingsStore` handle (`state().handle`) + debounce timer | `settings.dispose()` (`settingsController.ts:361` cancels timer and calls `port.destroy(handle)`; `settings.state().handle` becomes `""`) | `SettingsStore.count()` returns to pre-open baseline after `app.dispose()` |
| `KeymapStore` | Live keymap bindings through `KeymapBindingPort` (shares `settings.state().handle` — never creates or destroys its own handle) | `keymapStore.dispose()` (`binding.unbind()`) | `actionKeymapSize() === 0` / `isActionKeymapBound()` false after unmount; no use of the destroyed settings handle on dispose |
| `MediaSessionController` + 1 Hz pump | `MediaSession` handle (real Rust handle via `createRustMediaSessionPort`) + `setInterval` pump + `Application.on` quit listener (only in production native mode — omitted or disabled when `nativeMediaSession` false) | `clearInterval(pump)`, `media.dispose()` (destroys handle once), quit-listener unsubscribe | `MediaSession.count()` baseline preserved in memory/native-false runs |
| `BookmarkController` | Bookmarks store handle (`port.create(dataDir)`) | `bookmarks.dispose()` on `cleanup` | `createMemoryBookmarkPort().isOpen(handle)` false after dispose; Rust handle closed on `cleanup` |
| `UpdateController` | Auto-check timer scheduled by `startAutoChecks()` (`player/update_check` default `false` so no startup fetch happens; timer still scheduled per #32 policy and cleared on dispose) | `updateController.dispose()` (`stopAutoChecks` + marks inert) | Memory `ManualScheduler` / spy confirms no timer fires after unmount and fetch count is 0 at startup |
| Menu effect | `Menu.setApplicationMenu` | `Menu.setApplicationMenu(null)` | Fresh test app opens with clean menu |

`settings.dispose()` is registered so that `keymapStore` never touches its handle afterwards: `keymapStore.dispose()` only unbinds keys and clears in-memory listeners (`keymapStore.ts` `dispose()` calls only `deps.binding?.unbind()` and `listeners.clear()` — verified source: never reads `port`).

## 6. Mounted production components and exact prop contracts

Verified from each component's `*Props` source on `main` `ec6d8fe` (no component destructured in props, all signals read in JSX bindings):

| Component | Source | Props wired | `onOpenChange` shape |
|---|---|---|---|
| `SettingsDialog` | `src/features/settings/SettingsDialog.tsx` | `open`, `onOpenChange`, `controller` (real `createSettingsController`), `scope` (`"global"`), `playlist` (`PlaylistScopedSettings` over `playlistSession` overrides) | `({ open }) => settingsOpen.set(open)` (object `{ open: boolean }`) |
| `CheckupDialog` | `src/features/diagnostics/CheckupDialog.tsx` | `open`, `onOpenChange`, `controller` (real `createCheckupController` over `deps.diagnostics`/ports) | `({ open }) => checkupOpen.set(open)` (object) |
| `KeymapEditor` | `src/features/shortcuts/KeymapEditor.tsx` | `open`, `onOpenChange`, `store` (`keymapStore`), `labelOf` (`qtChordLabel(chord, keystrokeLabel)`), `fileDialogs` (from `deps.keymapFileDialogs`, supplied in memory deps; omitted in prod default when undefined via spread) | `({ open }) => shortcutsOpen.set(open)` (object) |
| `BookmarksDialog` | `src/features/bookmarks/BookmarksDialog.tsx` | `open`, `onOpenChange`, `isShared`, `rows`, `format`, `warning`, `undoLabel`, `onGoTo`, `onRename`, `onDelete`, `onUndo`, `onShareRequest`, `onShareApply` (same wiring as `BookmarksPreview`) | `(open) => bookmarksOpen.set(open)` (**bare boolean**) |
| `BookmarkLibraryDialog` | `src/features/libraryTools/BookmarkLibraryDialog.tsx` | `open`, `onOpenChange`, `rows={() => bookmarks.state().rows}` (`Accessor`), `context={() => scopeContext()}` (`Accessor<ScopeContext>`), `timeLabel`, `onGoTo`, `onRename`, `onDelete`, `confirmDelete` (`deps.confirmLibraryDelete`), `onExport` (`deps.libraryBackupExport`), `onImport` (`deps.libraryBackupImport`) | `(open) => libraryOpen.set(open)` (**bare boolean**) |
| `GridTemplateManagerDialog` | `src/features/gridTemplates/GridTemplateManagerDialog.tsx` | `open`, `onOpenChange`, `view`, `builtIns`, `suggestedName`, `error`, `onApplyBuiltIn`, `onApplyOwn`, `onSave`, `onRename`, `onDelete`, `onDeleteAll` (same controller method names as `GridTemplatesPreview`) | `(open) => templatesOpen.set(open)` (**bare boolean**) |
| `LegacyImportPrompt` | `src/features/settingsImport/LegacyImportPrompt.tsx` | `controller`, `canChooseFile` (`false` unless `deps.legacyChooseFile` supplied) | component manages controller phase |
| `LegacyImportDialog` | `src/features/settingsImport/LegacyImportDialog.tsx` | `controller`, `canChooseFile` | opens when phase is `review`/`applying`/`done`/`error` |
| `TranslationsCredits` | `src/features/i18n/TranslationsCredits.tsx` | `open`, `onOpenChange`, `onOpenUrl` (`(url) => void deps.openUrl.open(url)`) | `({ open }) => aboutOpen.set(open)` (object) |
| `UpdateCenter` | `src/features/updates/UpdateCenter.tsx` | `controller` (`createUpdateController`), `currentVersion` (from `nsh.json` imported `.ts` constant or `nsh.json` JSON? `.nsh/tsconfig.json` has no `resolveJsonModule` — so `currentVersion` comes from a small `.ts` constant in `src/features/shell/appInfo.ts` matching `nsh.json` `"version"` `"0.1.0"`, asserted by a test or `package` build) | rendered inside shell-owned `src/ui` `Dialog` ("Updates and Language", `onOpenChange: (open: boolean) => void` **bare boolean** from `src/ui/Dialog.tsx`) |
| `DecodeSettingsSection` | `src/features/decoding/DecodeSettingsSection.tsx` | `controller` (`createDecodeController` over `createRustDecodingBridge()` + `jsonSettingsPort` + `deps.decodeSessions`), `translate` (`tSource`) | rendered inside shell-owned `src/ui` `Dialog` ("Decoding & Playback") |
| `I18nSettingsSection` | `src/features/i18n/I18nSettingsSection.tsx` | `controller` (`createI18nController` synced with `settings` `player/language`), `onOpenUrl` | rendered inside shell-owned `src/ui` `Dialog` |
| `MediaSessionToggle` | `src/features/mediaSession/MediaSessionToggle.tsx` | `enabled` (`media.isEnabled()`), `onChange` (`({ checked }) => media.setEnabled(checked)`) | switch row (rendered in `Decoding & Playback` dialog and shell sidebar/status) |

### `.ts` version constant note
`nsh.json` holds `"version": "0.1.0"`. Because `.nsh/tsconfig.json` does not enable `resolveJsonModule`, `src/features/shell/appInfo.ts` exports `APP_VERSION = "0.1.0"` (read by `UpdateController` `currentVersion` and `Diagnostics.logStartup`), and a pure test reads `nsh.json`? A pure TS test under `nsh test` also has no `resolveJsonModule` for importing JSON — so `App.test.tsx` or a Node/Python check in the scenario script checks `appInfo.ts` against `nsh.json` at repo level (a tiny Python assertion run by orchestrator and recorded in ADR/scenario §6 script!). That keeps `nsh.json` at **0 diff**.

## 7. Cross-feature bridges and policy gates

- **Decode settings (#23)**: `jsonSettingsPort(settingsPort, settings.state().handle)` implements `get(key)` → `JSON.stringify(port.get(handle, key))` (`null` when `undefined`/`null`) and `set(key, valueJson)` → `port.set(handle, key, JSON.parse(valueJson)).ok`. Rust `hwdec/bridge.rs:90` `decode_mode` accepts JSON strings (`"\"auto\""`, `"\"software\""`) so this round-trips both Rust `SettingsStore` and `MemorySettingsStore` cleanly. New-session options helper exposed by shell calls `decodeController.sessionOpenOptions()` (`{"hwdec":"videotoolbox-copy","hwdec-extra-frames":"0"}` for `auto`, `{"hwdec":"no","hwdec-extra-frames":"0"}` for `software`); `decodeSessions` port is `deps.decodeSessions` (`MemorySessionDriver` in memory deps, no libmpv handle opened at mount in prod — production `DecodeSessionDriver` wraps live `engineCommands` sessions only when `reloadAll` invoked — use `MemorySessionDriver`? No: production needs real session driver or a driver adapter over `engineCommands` — implement `engineDecodeSessionDriver` in `shellPorts.ts` over `engineCommands`/`PlayerEngine` methods verified from `DecodeSessionDriver` interface in `src/features/decoding/types.ts`).
- **Updates (#32)**: `createUpdateController` with `createRustUpdateBridge()` (pure Rust semver/policy rules — safe without network), `deps.updateSettings` (`jsonSettingsPort` or `MemoryUpdateSettingsPort`), `deps.manifestFetcher` (`createNshManifestFetcher()` in prod, fake in memory deps), `deps.openUrl` (`createNshOpenUrlPort()` in prod, recorder in tests). `startAutoChecks()` called once at mount with `cleanup(() => updateController.dispose())`. Because `player/update_check` default is `false`, startup performs **0** manifest fetches — asserted in tests (`fetchCount === 0` after mount and after advancing startup delay with manual scheduler!). Manual "Check for Updates…" menu item and dialog button call `checkNowManual()` (with `include_dev = update_check && update_check_dev` per #32).
- **Bookmarks (#20) and Library/Trash (#29)**:
  - `BookmarksDialog` and `BookmarkLibraryDialog` share **one** `BookmarkController` per shell mount (`deps.bookmarksPort`, `deps.bookmarkFormat` = `createRustBookmarkFormat()` pure formatting), `cells` from `deps.bookmarkCells()` (production maps `playlistSession`/active store cells; memory deps provides two deterministic demo cells). `persistShared` routes to `playlistSession` override (never global `SettingsStore` for `playlist/bookmarks_shared`, per ADR `0020`!).
  - `Move to Trash` menu item (`DELETE_FILE_TITLE` = `"Move to Trash"`, id `file.moveToTrash`) is built through `buildFileMenuDeleteSection` / `deleteActionEnabled({ isDeletable, deleteMode, isDeleting })` and **never** has a `shortcut` field (`DELETE_FILE_ACTION.defaultKey === null` preserved). `deps.trashActionState()` supplies `{ isDeletable, deleteMode, isDeleting }` (`createProductionShellDeps` defaults it to `{ isDeletable: false, deleteMode: "trash", isDeleting: false }` so the shell chrome item is disabled and gated off until an active deletable local file predicate is supplied by the host). When disabled its `onSelect` is never invoked by NSH and is guarded again inside the closure (`if (!enabled) return`) — defence in depth per ADR `0024`. Actual execution calls `deps.moveToTrash` (spy in tests — no real Trash ever invoked in shell tests).
- **Legacy import (#24)**: `LegacyImportPrompt` + `LegacyImportDialog` share one `createLegacyImportController` over `deps.legacyImportPort`, `dataDir`, optional `chooseFile`, `applySettings` (refreshes settings / records notice) and `onNotice`. Production default calls `legacyImport.start()` once at mount (safe `offeredState`/`settingsExists`/`discover` on real first launch per #24; suppressed when `nativeLegacyImport` launch override is `false` and `discover` returns `[]`). File picker `chooseFile` is left `undefined` (`canChooseFile={false}`) because `Panel` methods are async while `LegacyImportControllerDeps.chooseFile` is synchronous — recorded honestly in §10 limitations.
- **Playlist session (#15)**: `createPlaylistSession` with `deps.playlistPanel`, `deps.playlistPort`, `settings`, `prompt: deps.unsavedPrompt`, `promptText: unsavedPromptText`, `texts: sessionTexts()`, `applyPlaylist: (result) => deps.applyPlaylist(result)`, `quit: () => deps.quitApp()`. `createSettingsActionIntents({ session, openSettings })` supplies `openPlaylist`, `savePlaylist`, `savePlaylistAs`, `openSettings`, `requestQuit`. Production `quitApp` uses `Application.quit()` from `"nsh/desktop"` (`desktop.d.ts:634`), injected and replaced by a recorder whenever `allowQuit` override is `false` or in `createMemoryShellDeps` — **`Application.quit()` is never called in tests**.
- **Action context (`src/runtime`)**: `state: actionStateSnapshot`, `engine: deps.engine` (production adapter over `engineCommands` for `play`/`pause`/`togglePause`/`stop`/`seekRelative`/`setVolumePercent`/`toggleMute` etc., recording adapter in memory deps), `intents` merging `createSettingsActionIntents` plus shell intents (`openFiles`, `openFolder`, `closeAllCells`, `checkForUpdates`, `reportIssue` via `deps.openUrl` to GitHub issues URL, window intents via `deps.windowActions` — no `WindowRef` direct guesses; supply only verified safe window intents or omit optional ones so disabled menu items reflect `isEnabled` cleanly, never stubbing them to throw). `createLocalizedActionContext(baseCtx)` supplies `translate`.

## 8. Motion, theme tokens and accessibility

- All surfaces and text use semantic tokens from `theme.json` (`bg-background`, `bg-card`, `text-foreground`, `text-muted-foreground`, `border-border`, `border-input`, `rounded-(--radius)`); zero raw hex/RGB in presentation code.
- All controls come from `src/ui/` (`Button`, `Dialog`, `Switch`, `Slider`, `Icon`) or `nsh`/`nsh/desktop` primitives (`View`, `Text`, `If`, `Each`), never raw `nsh/base` controls.
- Motion inventory is written in `DESIGN.md` under `## Root application shell (ADR 0028)` **before** the TSX screen code and references exact `src/ui/motion.ts` tokens (`fast` 180, `base` 240, `slow` 360, `enterRise` 8, `enterScale` 0.97). Every transition class carries `motion-reduce:transition-none` and `createMotion` entrance lands immediately under reduced motion.
- Accessibility & keyboard: every toolbar action uses `ui` `Button` with visible `<Text>` label and explicit `testID`; icon toggle has `accessibilityLabel="Toggle color scheme"`; switches have labels (`accessibilityLabel="Mute audio"`, `MediaSessionToggle` built-in label); dialogs are `ui`/feature `Dialog`s with titles, Escape dismissal and focus return owned by `nsh/base`. Application menu owns standard macOS menu keyboard navigation, and keymap bindings respect `when: "notEditing"` (owned by #27/#13) so shortcuts never fire while typing in fields.

## 9. Local pure-headless and CI verification plan

- Pure headless on developer Mac and GitHub `macos-15` CI (zero libmpv, zero ffmpeg, zero network beyond nothing):
  - `src/features/shell/shellLaunch.test.ts` (pure parsing tests of `readShellLaunchConfig`).
  - `src/features/shell/shellMenus.test.ts` (pure menu assembly: Check for Updates before Settings inside App menu, Trash item disabled & shortcut-free, feature entrances present, no duplicate labels, non-mutation of base menu arrays).
  - `src/features/shell/AppShell.test.tsx` (pure headless `open("./src/features/shell/AppShellPreview.tsx")` tests over `createMemoryShellDeps()` — real buttons, menus, switches, sliders, dialogs; probe state rendered as visible `<Text>` testID lines so assertions never cross the `open` JS-VM boundary via stale imported spies; local-timer polling `untilLocal` for async settle instead of stacked `await app.press` barriers).
  - Root `App.test.tsx` (cross-mode without `modules`, passing `host.params` safe launch overrides with unique per-test `/tmp` `dataDir` — verifies real `PlayerCore.version()` over bridge, theme toggle, mute/volume controls, opening/closing real shell dialogs, reduced motion, screenshot guard `"needs a real platform"`, and `SettingsStore.count()` handle-leak baseline across `app.dispose()`).
  - Root `App.stubs.test.tsx` (headless `modules` `"PlayerCore.version": "0.0.0-test"` stand-in + safe `host.params` — proves stand-in reaches new shell `core-version` line; retains `ERR_NSH_TEST_UNSUPPORTED` guard).
  - JSON `DecodeSettingsPort` round-trip unit test asserting `sessionOpenOptions()` for `"auto"` and `"software"` (`hwdec` and `hwdec-extra-frames` `"0"`).
- Full local gates: `nsh check` (0 warnings), `nsh build` (0 warnings — run as part of `ci-verify`), full pure headless `nsh test` twice `0 failed`, `cargo test --locked` (no Rust changes, still verified), `./scripts/ci-verify.sh` `OK` + `scan` exit 0.
- Independent review on `zhipu/glm-5.3-flash` until `VERDICT: CLEAN`, then serial PR `check` lane green and squash merge to `main`.

## 10. Honest limitations and deferred native verification (future/passive tense, no fabricated PNGs)

- **Native windowed screenshots and visual motion confirmation**: under the owner's local pure-headless override, no `--target` test host, `nsh run` or screenshot is run on the user's Mac. Light/dark native screenshots of the integrated window and running-app motion verification are **deferred** to `native-cloud` (`workflow_dispatch` only) or a maintainer VM; no PNGs are fabricated and Finishing-checklist items requiring screenshots are reported as deferred, not passed.
- **Real media keys / Control Center Now Playing**: production uses `native: true` with `createRustMediaSessionPort()`; automated tests never touch `MPNowPlayingInfoCenter`/`MPRemoteCommandCenter` (`native: false` in memory deps and launch overrides). Real media-key routing into macOS is deferred to `native-cloud` / maintainer VM.
- **Decode reload driver boundary**: `createEngineDecodeSessionDriver` (production `DecodeSessionDriver` over `PlayerEngine`) executes every `PlayerEngine` transport step (`reload`, position/playback/volume/volume-max/mute/rate/loop restore) against real `PlayerEngine` methods and treats `status === "ready"` from `PlayerEngine.snapshot()` as reload readiness; `PlayerEngine`'s public nshm surface exposes no per-handle `setOption`, so `set_decode_mode` and arbitrary `restore_property` steps return an explicit explanatory cell error rather than silently pretending success. Newly created sessions apply `decodeController.sessionOpenOptions()` (`hwdec` + `hwdec-extra-frames` `"0"`). Tests exercise the full `DecodeController` reload state machine through `MemorySessionDriver`.
- **Move to Trash execution port**: `moveToTrash` and `trashActionState` are `ShellDeps` ports. In production default the candidate predicate is not supplied by an active session (`isDeletable: false`), so both the File menu item and the shell toolbar button render disabled and their closures double-check `deleteActionEnabled` before calling `deps.moveToTrash`. Memory tests drive enabled and disabled states against a recording spy and never invoke `NSFileManager` Trash.
- **Library backup Export/Import ports**: `deps.libraryBackupExport` / `deps.libraryBackupImport` are injected ports (recording spies in memory tests); the shell surfaces a non-blocking status line on press.
- **Multi-cell video playback from an opened `.gpls`**: `PlaylistSession.applyPlaylist` forwards `PlaylistOpenResult` to `deps.applyPlaylist`, which in this PR updates the shell's playlist summary/open path state and intent diagnostics rather than constructing native libmpv decode cells in unit tests; full windowed multi-cell grid decode integration is verified by feature suites and deferred windowed scenarios (`native-cloud`).
- **Legacy import manual file chooser**: `chooseFile` is optional and synchronous (`() => string | null`) while `Panel` open methods are asynchronous (`Promise<string[]>`); the shell mounts `canChooseFile={false}` by default so the Choose button is hidden, while first-launch offer, `openManual()` review of discovered candidates, and `Settings → General` "Import from GridPlayer…" remain fully mounted. Wiring a native `.ini`/`.plist` picker requires an async-callback or sync helper seam and is left documented here rather than inventing an API.
- **Developer ID signing, notarization and real `v*` tag release** remain maintainer-credential steps (documented in ADR `0003` and `docs/RELEASING.md` in future tense).


## 11. Verified local evidence (recorded after gates, `.md`-only update)

All gates below ran locally in pure headless mode with zero open windows and zero `--target` invocations on the owner's Mac (code tree identical to the committed tree; only this ADR's `.md` notes were written after the logs):

- **`nsh check`**: `✓ No type errors in .`, **0 warnings** (verified inside `ci-verify` as well as standalone).
- **`nsh build`**: `✓ Built App.tsx into .nsh/out` (exit 0, **0 warnings**). Production bundle `.nsh/out/bundle.js` contains **0 occurrences** of `createMemoryShellDeps`, `createMemorySettingsPort`, `fakeDiagnostics`, `createMemoryBookmarkPort` — test-only ports never enter the shipped bundle.
- **`./scripts/ci-verify.sh`** (`/tmp/np-shell-ci-verify-2.log`): exit 0, `OK: no warnings, all checks and tests passed`, **0** `warn`/`warning` lines:
  - Pure headless TS `nsh test` (inside `ci-verify`): **`2821 tests: 2821 passed, 0 failed`** (`1m 52s`).
  - `cargo test --locked`: **`1832` passed, `0` failed across `76` test suites** (`0` `SKIP:` lines locally — Homebrew libmpv and ffmpeg present on this Mac, all real-libmpv suites ran and passed).
  - `./scripts/ci-verify.sh scan` logged `SCAN EXIT:0` in `/tmp/np-shell-ci-verify-2-scan.log`.
- **Second standalone full pure headless `nsh test`** (`/tmp/np-shell-nsh-test-standalone.log`): **`2821 tests: 2821 passed, 0 failed`** (`1m 48s`), **0** warning lines (proves cross-test state isolation, including settings handles, menus, keymaps and Now Playing teardown).
- **Log mtime ordering**: max non-`.md` source mtime `1798297717.770` < `ci-verify` log mtime `1798298639.771` < `scan` log mtime `1798298642.085`, and standalone second `nsh test` log mtime `1798298751.139` is newer still.
- **Scenario citations**: `tests/scenarios/root-shell.md` embedded verifier script executed verbatim → `checked: 30 missing: none`; `APP_VERSION` checked equal to `nsh.json` `"version"` (`"0.1.0"`).
- **Scope audit**: pure diff vs `origin/main` is exactly **18 files** — 6 root/doc/scenario files (`App.tsx`, `App.test.tsx`, `App.stubs.test.tsx`, `DESIGN.md` append-only with 0 deletions, `docs/decisions/0028-root-shell-integration.md`, `tests/scenarios/root-shell.md`) plus 12 files in `src/features/shell/` (8 implementation/preview files and 4 test files). `ext/`, `Cargo.toml`, `Cargo.lock`, `nsh.json`, `.github/`, `src/runtime/`, `src/ui/`, `SettingsDialog.tsx` and every pre-existing `src/features/*` directory are at **0 diff**. Zero `as any` / `as never` / `@ts-ignore` in changed TS files; zero raw hex colours in `App.tsx` / `AppShell.tsx`.
- **Transparent local flake note**: the first `ci-verify` run (`/tmp/np-shell-ci-verify-1.log`, whose TS phase already passed `2821/2821`) hit one pre-existing local-only libmpv test failure in `cargo test` parallel execution: `ext/player-core/tests/hwdec_real_session.rs` `a_hundred_open_close_cycles_return_rss_near_the_baseline` failed `line 947: assert!(result.frames > 0, "a warm-up cycle rendered")` (a 200 ms `Probe` window under parallel decoder test load; test finished at the 30s mark). File verified **0 diff vs `origin/main`** with standard `libmpv_available`/`ffmpeg_available` CI self-skip guards (GitHub `macos-15` has no libmpv or ffmpeg). It passed twice in isolation with `--exact --test-threads=1` (`1 passed` each in `/tmp/np-shell-hwdec-iso-1.log` and `-2.log`), and the subsequent complete `ci-verify.sh` run passed all `1832` Cargo tests with zero skips.
- **Independent review**: `zhipu/glm-5.3-flash` round-1 review (`/tmp/np-review-reports/shell-integration-review.md`, OCR delegate preview/rule, 18/18 files reviewed, 0 skipped, coverage 100%) ended `VERDICT: CLEAN` with **0 Critical / 0 High / 0 Medium / 2 Low**. Low 1 (one motion-inventory row mentioning a `120ms` wash class absent from the footer `View`) was corrected in a `.md`-only follow-up so the row describes instant text swap exactly as implemented; Low 2 (optional unit test for the defensive submenu-less fallback in `shellMenus.ts`) is non-blocking and left as accepted with `src/runtime/` at 0 diff.
