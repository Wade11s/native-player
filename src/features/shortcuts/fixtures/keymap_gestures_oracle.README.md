# Upstream Keymap & Mouse Gestures Golden Oracle (Issue #27)

- Upstream repository: `vzhd1701/gridplayer`, commit `0d395209d6a59a98c64019ab0fbe92d147602f83`.
- SHA-256 of `oracle.json`: `bee6c2193f178dc2bb362a976ea9fb5b063ce432e7ca9e77a4e82bb8d32382de` (725,725 bytes).
- Reproducible generator: `generate.py` in this directory. Run twice verified **byte-identical**.
- `actions_oracle.json` (606 upstream actions, sha256 `e2f974fa23fd17395e5858409c6c75ace6321098309d060b9493ad6f6f91deed`) is used verbatim as upstream `ACTIONS` (so `shares_keys`, `keys`/`key` defaults and `menu_generator` filtering match real upstream data).

## Safety & how it was produced
- Generator ran under `QT_QPA_PLATFORM=offscreen` in an isolated `uv` environment (`--with PyQt6 --with pydantic`) and **never created any `QCoreApplication` or `QApplication` instance** (asserted `QCoreApplication.instance() is None` both before and after all case generation — zero AppKit `NSApplication` initialization, zero windows ever created).
- Only pure value types/enums from PyQt6 were used (`Qt`, `QEvent`, `QKeySequence` PortableText). Non-executed GUI symbols (`QWheelEvent`, `QApplication.queryKeyboardModifiers`, `Settings().get("player/keymap")`) are minimal deterministic Python stubs with recorded inputs; `translate` is source-string identity.
- AST-extracts **verbatim** class/function bodies from `gridplayer/utils/keymap.py`, `gridplayer/params/gestures.py` (`GestureKind`, `Gesture`, `GESTURES`, `GESTURE_*` constants, `gesture_title`), and `gridplayer/models/keymap_overrides.py` (`KeymapOverrides` pydantic `RootModel`) and executes them with real `QKeySequence` and real upstream `ACTIONS`.

## Counts (verify all buckets in tests — no subset silently skipped)
- `mouse_sequence_cases`: **1,123**
- `drag_press_cases`: **30**
- `from_event_cases`: **94**
- `normalize_shortcut_cases`: **56**
- `normalize_shortcuts_cases`: **4**
- `default_shortcuts_cases`: **12**
- `qkeysequences_for_shortcut_cases`: **9**
- `split_shortcuts_cases`: **3**
- `drag_problem_cases`: **83**
- `fit_shortcuts_cases`: **56**
- `merge_keymap_cases`: **19**
- `dedupe_keymap_cases`: **7**
- `sparse_overrides_cases`: **5**
- `keymap_overrides_model_cases`: **3**
- `gesture_shortcuts_cases`: **20**
- `drop_switch_modifier_cases`: **5**
- `find_duplicate_shortcuts_cases`: **6**
- `is_gesture_press_cases`: **11**
- `modifiers_after_cases`: **51**
- `key_sequence_from_event_cases`: **119**
- `wheel_notches_sequence_cases`: **10**
- `wheel_notches_step_count`: **41**

## Key upstream semantics recorded faithfully (read carefully before implementing!)
1. **Modifier canonical order in mouse sequences**: `MouseButtonSequence.modifier_map` order is **`Ctrl`, `Alt`, `Shift`, `Meta`** (note `Alt` before `Shift` — different from keyboard `MODIFIER_ORDER` in some implementations!). Input like `"Meta+Shift+Alt+Ctrl+Click"` normalizes to `"Ctrl+Alt+Shift+Meta+Click"`. `modifiers` list preserves that order.
2. **Mouse button names** (`constants.click_map`, `constants.drag_map`, `constants.wheel_direction_map`): 27 click names (`Click`, `Right-Click`, ..., `Task-Click`, `Click-4`..`Click-24` — note `click_map` maps `ExtraButton4` → `"Click-4"`, etc.), drag names via `.replace("Click", "Drag")` (`"Click"` becomes **`"Drag"`** — plain left-button drag is literally `"Drag"`!), 4 wheel directions (`Wheel-Up`, `Wheel-Down`, `Wheel-Left`, `Wheel-Right`), and `Double <click_name>` variants (`Double Click` etc., `Double Wheel-Up` is NOT allowed). Exact `Qt.MouseButton` integer masks are in `constants.qt_constants.mouseButtons`.
3. **Keyboard normalization via real Qt PortableText** (`normalize_shortcut`):
   - Returns `None` for empty/whitespace input or when `QKeySequence` yields empty PortableText (e.g. `"Hyper+K"`).
   - `HOLD_KEYS` (`"Hold Shift"`, `"Hold Ctrl"`, `"Hold Alt"`) pass through unchanged.
   - Valid mouse sequences return canonical `str(MouseButtonSequence(...))`.
   - Keyboard chords round-trip through `QKeySequence(..., PortableText).toString(PortableText)` (so `"u"` → `"U"`, `"Ctrl+u"` → `"Ctrl+U"`, case-insensitive modifiers normalized) and then **`.replace("Return", "Enter")`** (so `"Return"` → `"Enter"` and `"Ctrl+Return"` → `"Ctrl+Enter"` — both main Return and numpad Enter collapse to logical `"Enter"` in stored strings!).
   - `qkeysequences_for_shortcut` expands logical `"Enter"` to both `"Enter"` and `"Return"` variants (deduped by `toCombined()` int code and non-empty `toString`) and returns `[]` for mouse sequences; outputs recorded with `portable`, `count`, and `combined` hex/int code.
4. **`fit_shortcuts` & `gesture` rules** (`constants.GESTURES`):
   - 4 gestures: `gesture:move_video` (`FIXED`, default `["Drag"]`, icon `"grid"`, title `"Move video to another cell"`), `gesture:drop_switch` (`HOLD`, default `["Hold Shift"]`, icon `"drop-switch"`, title `"Hold to switch drop action"`), `gesture:pan` (`DRAG`, default `["Middle-Drag"]`, icon `"anchor"`, title `"Move picture within its cell"`), `gesture:zoom_select` (`DRAG`, default `["Ctrl+Drag"]`, icon `"zoom-selection"`, title `"Zoom into a part of the picture"`).
   - Non-gesture actions: keep only non-`HOLD_KEYS`, non-drag shortcuts (mouse clicks and wheel are allowed on normal actions!).
   - `DRAG` gestures: keep only shortcuts where `drag_problem(s) is None` (`NOT_A_DRAG` for non-drags, `META` if `"Meta"` modifier, `RIGHT_BUTTON` if right-button drag — right button opens menu on macOS press — `MOVES_VIDEO` for plain unmodified `"Drag"`).
   - `HOLD` gesture: filters to `HOLD_KEYS` and takes `[:1]` (at most ONE hold key, first in list after normalization).
   - `FIXED` gesture: always returns `list(gesture.keys)` ignoring overrides.
5. **Dedupe ownership (`dedupe_keymap`) — subtle tuple key `(shares_keys(action_id), shortcut)`**:
   - Owners are grouped by **`(shares_keys(action_id), normalized_shortcut)`** — two actions only compete in the SAME bucket if they have the **same `shares_keys` boolean** (`True` with `True`, or `False` with `False`)! Two actions with different `shares_keys` values claiming the same shortcut are NOT deduplicated against each other and also NOT returned together in `find_duplicate_shortcuts` (check the exact recorded cases in `dedupe_keymap_cases` and `find_duplicate_shortcuts_cases` — oracle is ground truth!).
   - Within a bucket with >1 owners: if exactly ONE owner has the shortcut NOT in `defaults_norm[action_id]`, that non-default owner wins; if >1 non-default owners, first in `defaults_norm` order (then insertion order of `result`) wins; if all are default owners, first in `order` wins. Losers have that shortcut stripped from their list.
   - `merge_keymap`: starts from `defaults` (or `default_keymap()`), skips override `action_id` not in `defaults` result AND not in `ACTIONS`, runs `fit_shortcuts` per override, then `dedupe_keymap`. Empty override list `[]` clears bindings.
   - `sparse_overrides`: runs `dedupe_keymap` first, then keeps only entries where `list(shortcuts) != list(defaults.get(action_id, []))` — returns `KeymapOverrides` (`root` dict in JSON as `output_root`, plus `bool`, `items`).
6. **Gestures & modifiers**:
   - `gesture_shortcuts(gesture_id, overrides=None)` uses `_default_gesture_keymap()` + `fit_shortcuts` + `dedupe_keymap(gestures, defaults)` (dedupes ONLY among the 4 non-fixed gestures using their own defaults!). With `overrides=None` it reads `Settings().get("player/keymap")` (simulated via `fakeSettingsMapUsed`).
   - `is_gesture_press`: `held = queryKeyboardModifiers() | event.modifiers()` (union so unfocused window presses still see held keys!), builds `from_drag_press(event.button(), held)` and checks `drag.sequence in gesture_shortcuts(gesture_id)`. So held modifiers must match **exactly** (extra Shift held makes Ctrl+Drag fail!).
   - `modifiers_after`: for modifier keys (`Key_Shift`, `Key_Control`, `Key_Alt`, `Key_Meta`), `KeyRelease` clears that modifier bit (`& ~modifier`), otherwise sets it (`| modifier`); non-modifier keys leave modifiers unchanged. Output is integer bitmask (`qt_constants.modifiers` lists exact bit values: Shift=`0x02000000`, Control=`0x04000000`, Alt=`0x08000000`, Meta=`0x10000000`, Keypad=`0x20000000`, GroupSwitch=`0x40000000`).
   - `key_sequence_from_event` (present: `True`): returns `None` for pure modifier keys (`Control`, `Shift`, `Alt`, `Meta`, `AltGr`, `unknown`), strips `KeypadModifier`/`GroupSwitchModifier`, converts `Backtab` → `Tab` + `ShiftModifier`, formats via `normalize_key_sequence` (`Return` → `Enter`, first chord before `", "`).
7. **Wheel notches (`WheelNotches`)**:
   - `WHEEL_NOTCH = 120`, `WHEEL_PAUSE_MS = 500`. Vertical delta `dy` used if `dy != 0` else `dx`. `turned` identity tuple is `(is_vertical, turn > 0, modifiers_int)` — so **flipping direction, switching axis, OR changing modifiers resets `_rest` to 0**; also `ms - last_ms > 500` (**strict `>`**: exactly 500 ms does NOT reset, 501 ms DOES) resets `_rest`. Returns whole notches from `divmod(_rest + abs(turn), 120)`. See `wheel_notches_sequence_cases` (including explicit `500` vs `501` ms boundaries and `(0,0)` wheel deltas).

## Commit target
Copy `oracle.json` byte-identical to `ext/player-core/tests/fixtures/keymap/keymap_gestures_oracle.json` (or under `src/features/keymap/fixtures/` if pure TS — keep file bytes unchanged and assert sha256 `bee6c2193f178dc2bb362a976ea9fb5b063ce432e7ca9e77a4e82bb8d32382de` in tests). Save this README next to it as `keymap_gestures_oracle.README.md` (avoid overwriting an existing `README.md`).
