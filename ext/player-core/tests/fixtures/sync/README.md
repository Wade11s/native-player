# The upstream sync oracle (`P2.4`, issue #19)

`sync_oracle.json` is **generated, not written**: it is the output of executing
verbatim AST-extracted upstream code from
`vzhd1701/gridplayer` at commit `0d395209d6a59a98c64019ab0fbe92d147602f83`:

- `gridplayer/widgets/video_block_sync.py` — the whole `SyncControl` class
  (except `offset_dialog`, which opens a Qt dialog), the `SyncHold` enum and
  `is_clock`;
- `gridplayer/player/managers/video_blocks.py` — `seek_sync_percent`,
  `seek_sync_timecode`, `seek_others_timecode`, `is_seek_sync_mode_set_to`,
  `set_seek_sync_mode`, `line_up_offsets`, `has_offsets`,
  `_is_lined_up_on_play`, `sync_frame_step_pause`, `sync_frame_step`;
- `gridplayer/utils/time_txt.py` — `offset_txt`/`get_time_txt` (imported by the
  class above).

The harness replaces Qt's `QTimer` with an inert fake (nothing fires by wall
clock), freezes `monotonic()` at `100.0`, and models cells exactly as upstream's
own `tests/test_sync_offset.py` `Cell` fixture does (`seeks`/`percent_seeks`
recording lists, `arriving_time` as the last time, `MagicMock` signals). Hard
sanity asserts on the sign convention and the non-leader rule ran before the
file was written, and the corpus is generated from a fixed seed
(`random.Random(190019)`) plus four hand-crafted scenarios.

- **Scenarios**: 144 (4 crafted + 140 deterministic random)
- **Steps**: 2,136
- **SHA-256**: `b857a31a6b5a051bc44e76990bad3b966428d804d12618954a7cfc4d454aec7d`

`ORACLE_README.md` is the generator's own README (committed as generated).
**Neither file is ever edited by hand**: `tests/sync_oracle.rs` pins the scenario
count (144) and step count (2,136), asserts the exact recorded state after every
step, and asserts this fixture's `upstream_commit` and `total_steps`.

## One recorded limitation

The fixture's `offset_note` and `info_notes_count` fields are **empty/zero in
every step**. The generator modeled the signals as `MagicMock`s and called
`signal.emit(note)`: the call lands on the child `emit` mock, so
`signal.call_args_list` (which the snapshot reads) stays empty. The replay
asserts the fixture's recorded values exactly (they are part of the contract) and
therefore cannot verify the note text through the fixture; the text is asserted
directly by `tests/sync_offset_rules.rs` (`offset_txt`'s exact strings and the
`Starts in 0:02` / `Ended` labels). See ADR `0015` and
`docs/spike/p2.4-sync-verification.md`.
