# Scenarios — keyboard shortcuts and mouse gestures (P3.3, issue #27)

Derived from the issue's acceptance criteria, upstream GridPlayer's own code and
tests (`gridplayer/utils/keymap.py`, `player/managers/{actions,closed_videos}.py`,
`tests/test_closed_videos.py`) at commit
`0d395209d6a59a98c64019ab0fbe92d147602f83`, and this feature's implementation
(`docs/decisions/0019-keymap-and-gesture-editor.md`).

Legend: **A** = automated here (headless `nsh test`, no window), **N** = needs a
native window (cloud `native-cloud` runner, `workflow_dispatch`), **M** = manual
on a real machine by the owner.

> **Owner policy.** This machine forbids `nsh test --target …`, `nsh run`, `e2e`
> app launches and GUI automation while the owner uses the Mac. Every **N** row
> runs on the cloud runner, never here; no native result or screenshot is
> claimed in this repository.

## 1. Recording and binding

| # | Step | Pass condition | How |
|---|---|---|---|
| 1.1 | Open the editor, search "Play/Pause", press **Change**, feed `p`, **Save** | The row shows `P`; the effective map holds `["P"]`; `player/keymap` holds `{"playback.playPause": ["P"]}` (`KeymapEditor.test.tsx`: "recording a shortcut shows it, binds it and persists it") | A |
| 1.2 | Reopen the store over the same settings handle | The binding is still `P` (`keymapStore.test.ts`: "the store persists through the real Rust SettingsStore on a temp dir") | A |
| 1.3 | With the recorder closed, press `space` | The Active Cell pauses exactly once, through `keymap.bind` (`KeymapEditor.test.tsx`: "the recorder suspends the app keymap …") | A |
| 1.4 | Type a space in a focused text field | Nothing pauses: every binding keeps `when: "notEditing"` (`Actions.test.tsx`, unchanged by this issue) | A |
| 1.5 | Open the recorder and press `space` and `mod+right` | **No** playback action runs; `isBound()` is false (`KeymapEditor.test.tsx`: "the recorder suspends …") | A |
| 1.6 | Cancel the recorder | The keymap is bound again and `space` pauses (`KeymapEditor.test.tsx`: same test) | A |
| 1.7 | Press a modifier's own key, then a letter | The modifier press changes nothing and the recorder keeps waiting (`shortcutRecorder.test.ts`: "a modifier on its own …") | A |
| 1.8 | Record `Shift+=` on Zoom In | The chord is upstream's `+`, not a different spelling (`shortcutRecorder.test.ts`: "the physical key is used …") | A |
| 1.9 | Record `p` in a real window with modifier keys held | The recorder shows `⌘P`/`⌥`/`⇧` and binds that chord (`KeyEvent.modifiers` delivered by AppKit) | N |

## 2. The Escape rule

| # | Step | Pass condition | How |
|---|---|---|---|
| 2.1 | Press `Escape` once in the recorder | Nothing is bound; the dialog asks for a second Escape (`shortcutRecorder.test.ts`: "Escape cancels once and binds on the second press"; `KeymapEditor.test.tsx`: "Escape cancels once …") | A |
| 2.2 | Press `Escape` twice | The action binds `Esc` (`shortcutRecorder.test.ts`, `KeymapEditor.test.tsx`) | A |
| 2.3 | Press **Bind Escape** | The same binding in one press (`shortcutRecorder.test.ts`: "Bind Escape does in one press …") | A |
| 2.4 | Record a chord, then press `Escape` | The candidate clears and the escape binding arms; a second Escape binds `Esc` (`shortcutRecorder.test.ts`: "Escape after a candidate clears it …") | A |
| 2.5 | Press **Cancel** | The dialog closes and `player/keymap` is unchanged (`KeymapEditor.test.tsx`) | A |

## 3. Conflicts

| # | Step | Pass condition | How |
|---|---|---|---|
| 3.1 | Record `Space` on **Faster** | The conflict panel names `Play/Pause` (`KeymapEditor.test.tsx`: "a conflict offers Cancel, Keep Both and Reassign …") | A |
| 3.2 | Choose **Cancel** | Nothing is written; the settings' write count is unchanged (`keymapStore.test.ts`: "a conflict names the other action, and Reassign takes the chord") | A |
| 3.3 | Choose **Reassign** | `Faster` is `Space`, `Play/Pause` keeps `Click`, both are persisted, and `Space` now runs Faster (`KeymapEditor.test.tsx`); the old action still runs through `dispatchAction` (`keymapStore.test.ts`) | A |
| 3.4 | Choose **Keep Both** | Exactly one owner keeps the chord and the editor says so ("Upstream priority keeps Space on …") — never a false "both" (`keymapStore.test.ts`: "Keep Both is honest …"; `KeymapEditor.test.tsx`: "Keep Both tells the truth …") | A |
| 3.5 | Keep Both where the actions may share keys | Both keep the chord (different `(shares_keys, chord)` buckets) (`keymapStore.test.ts`, the injected sharing rules case) | A |
| 3.6 | Record a drag on an action, or a second hold key | Refused with a reason, nothing written (`keymapStore.test.ts`: "a candidate is refused when the target cannot hold it") | A |

## 4. Mouse and gestures

| # | Step | Pass condition | How |
|---|---|---|---|
| 4.1 | Scroll over a cell with Control held | `Zoom In` runs once per whole notch (`mouseGestureDispatcher.test.ts`: "a wheel fires once per whole notch …") | A |
| 4.2 | Move `Ctrl+Wheel-Up` to `Seek Forward (Short)` in the Mouse & Wheel panel | The very next turn dispatches the seek action, with no restart (`KeymapEditor.test.tsx`: "the Mouse & Wheel panel moves a wheel chord …"; `mouseGestureDispatcher.test.ts`: "moving a wheel chord takes effect without recreating the dispatcher") | A |
| 4.3 | Set `playlist/disable_mouse_wheel_events` | Wheel chords dispatch nothing; clicks still do (`mouseGestureDispatcher.test.ts`: "disable_mouse_click_events and disable_mouse_wheel_events gate exactly") | A |
| 4.4 | Set `playlist/disable_mouse_click_events` | Clicks and double clicks dispatch nothing; a drag press still starts its gesture (`mouseGestureDispatcher.test.ts`, same test) | A |
| 4.5 | Press the middle button on a cell | `gesture:pan` claims the press (`mouseGestureDispatcher.test.ts`: "a gesture press needs the drag and the keys held exactly") | A |
| 4.6 | Hold one modifier more than the gesture's drag | No gesture matches (`mouseGestureDispatcher.test.ts`, same test) | A |
| 4.7 | Change the drop-switch hold key to `Hold Alt` | `dropSwitchModifier()` answers Alt's mask at once (`mouseGestureDispatcher.test.ts`: "the drop-switch hold key is resolved from the effective map") | A |
| 4.8 | Choose another drag for `gesture:pan` | The picker offers only drags `dragProblem` allows (`canonicalMap.test.ts`: "a gesture's fixed keys are never overridable") | A |
| 4.9 | Scroll, click and drag in a real window | The same outcomes with real `NSEvent`s | N |

## 5. Reset, export and import

| # | Step | Pass condition | How |
|---|---|---|---|
| 5.1 | **Reset All Shortcuts to Defaults** → Cancel | Nothing changes (`KeymapEditor.test.tsx`: "Reset All Shortcuts and Reset All Gestures ask first …") | A |
| 5.2 | The same → Reset | The shortcuts go back to the upstream defaults and the gesture overrides stay (`KeymapEditor.test.tsx`; `keymapStore.test.ts`: "the oracle's upstream defaults agree with what Reset restores") | A |
| 5.3 | **Reset All Gestures to Defaults** → Reset, then dismiss the alert | Gestures restore; a dismissal (`null`) is not a confirmation (`KeymapEditor.test.tsx`) | A |
| 5.4 | **Export Keymap…**, wipe, **Import Keymap…** | The effective table is back, and the exported text is the v1 document with two-space JSON (`KeymapEditor.test.tsx`: "Export writes the file and Import restores it"; `keymapStore.test.ts`: "Export writes the documented v1 document …") | A |
| 5.5 | Import a P2.9 (#24) NSH map | Visible and editable in the rows, no format errors (`KeymapEditor.test.tsx`: "a P2.9 map imports into the editor's rows …") | A |
| 5.6 | Import a bare upstream `KeymapOverrides` object | Accepted, keyed by upstream name (`KeymapEditor.test.tsx`: "a bare upstream map imports …") | A |
| 5.7 | Import invalid JSON, a bad version, or a non-object | A readable error and **zero** writes (`KeymapEditor.test.tsx`, same test) | A |
| 5.8 | Export/Import in a real window | The platform's panels open, and the same file round-trips | N |

## 6. Reopen Closed Video

| # | Step | Pass condition | How |
|---|---|---|---|
| 6.1 | Close three videos one by one, then `Reopen Closed Video` | They come back last-first, as they were, where they were (`closedVideos.test.ts`: "the last close comes back first, as it was, where it was") | A |
| 6.2 | Close videos together and reopen | The group comes back together (`closedVideos.test.ts`: "videos closed together come back together") | A |
| 6.3 | Close more than ten times | Only the last ten closes are kept (`closedVideos.test.ts`: "only the last ten closes are kept") | A |
| 6.4 | Reopen into a grid with no room | The warning shows and the close stays (`closedVideos.test.ts`: "with no room it stays closed, says so, and comes back later") | A |
| 6.5 | Open the Recently Closed menu | Titles read `"d.mp4 and 2 more"`, `"b && c.mp4"`, `"a.mp4\t01:42"` (`closedVideos.test.ts`: "the Recently Closed menu lists the closes, the last first") | A |
| 6.6 | Press `Ctrl+Shift+T` in the app | `shortcuts.reopenClosedVideo` runs `reopenLast` once; after a reassignment the new chord does (`KeymapEditor.test.tsx`: "the recorder … persists it" over the extra entry; `keymapStore.test.ts`: "the extra Reopen Closed Video entry binds and unbinds cleanly") | A |
| 6.7 | The same with a real grid | The cells come back into the slots they had | N |

## 7. Native appearance (deferred)

| # | Step | Pass condition | How |
|---|---|---|---|
| 7.1 | Editor in light and dark appearance | Tokens only, no raw colors; the list rows, badges, conflict panel and pickers read as `DESIGN.md` describes | N |
| 7.2 | The recorder while keys are held | The preview updates as the platform delivers the press | N |
