# Upstream action & menu oracle (Issue #13, P1.7)

`upstream_actions.json` is a **verbatim** copy of the golden oracle generated
for issue #13. Its SHA-256 is
`e2f974fa23fd17395e5858409c6c75ace6321098309d060b9493ad6f6f91deed`; the file is
never edited by hand. `tests/actions_oracle.rs` fails if the top-level shape or
the counts below drift.

## Provenance

- Upstream: `vzhd1701/gridplayer` at commit
  `0d395209d6a59a98c64019ab0fbe92d147602f83`.
- Sources evaluated: `gridplayer/params/actions.py` (`ACTIONS`) and
  `gridplayer/params/menu.py` (`SUBMENUS`, `SECTIONS`), imported in pure Python
  with the real `gridplayer.params.static` enums and the real
  `gridplayer.utils.command_helpers` logic classes. No Qt module was executed.
- `translate()` was replaced by the English source string (identity), so every
  `title` is the msgid the app will translate at render time.
- Enum values are serialized to their string values (`"auto_rows"`,
  `"loop_file"`, …).
- `LOGIC` predicate expressions (`AND`/`OR`/`NOT` over context flag names) stay
  as `{"__logic__": …, "args"/"arg": …}` trees, so NativePlayer can evaluate
  them against its own typed context state (`src/actions/logic.rs`).
- `eval_error_count` is `0`: every one of the 606 `ACTIONS` entries evaluated.

## Shape

| Key | Type | Meaning |
|---|---|---|
| `upstream_commit` | string | The pinned upstream commit. |
| `action_count` | number | `606`. |
| `eval_error_count` | number | `0`. |
| `field_frequency` | object | How many entries carry each optional field. |
| `actions` | object | 606 upstream action-name keys → their metadata. |
| `menu_submenus` | object | 63 named submenu trees (`title`, `icon`, optional `inline_if`). |
| `menu_sections` | object | 4 context-menu sections: `video_active`, `video_all`, `playlist`, `program` — each an ordered list of action names, nested submenu arrays and `"---"` separators. |
| `eval_errors` | array | Empty (every entry evaluated). |

Each `actions` entry may carry: `title` (a string, or `[off, on]` for a
toggle/choice), `keys` (a key/mouse sequence list) or `key` (a single one),
`icon`, `toggle`, `check_if`, `show_if`, `enable_if`, `func`,
`menu_generator`, `is_choice`, `value_getter`, `shares_keys`, `keymap_title`,
`is_menu_inline`, `is_keymapped`.

## NativePlayer's use

- `tests/actions_oracle.rs` asserts the counts, evaluates representative
  `toggle`/`check_if`/`show_if`/`enable_if` trees through the Rust evaluator,
  and builds the keyboard-only oracle summary the TSX parity test reads
  (`ActionCommands.keymapOracle()`): mouse sequences (`Click`, `Double Click`,
  `Wheel-*`, `*-Drag`, `Ctrl+Click`, `Hold Shift`, …) and media keys are
  filtered out, so only real keyboard chords remain.
- Streaming-only entries (`Resolve URL`, `yt-dlp`, `streamlink`, proxy/cookies,
  SponsorBlock, VLC-specific features) are **not** part of NativePlayer's
  manifest; see the ADR `0011` for the counted local subset.
