# 0008 — Local intake and per-cell lists: Rust scans and decides, TSX presents

- **Status:** accepted (P1.3, issue #9)
- **Date:** 2026-12-25
- **Context:** upstream GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`,
  `MediaSource` seam (SPEC §5.6), session engine (ADR 0005), `.gpls` model
  (P1.2 / issue #8), native panels (ADR on issue #6)
- **Evidence:** `ext/player-core/src/library/`,
  `ext/player-core/tests/{library_oracle,library_local}.rs`,
  `ext/player-core/tests/fixtures/library/upstream_oracle.json`,
  `src/features/intake/`, `Intake.test.tsx`, `Intake.native.test.tsx`,
  `docs/screenshots/p1.3/`
- **Number:** `0007` belongs to issue #10; `0000`–`0006` are taken, so this is
  `0008`.

## Decision

1. **Local media is one Rust module, `library`, behind one nshm, `Library`.**
   `extensions` (upstream's extension sets), `natural` (the sort),
   `scan` (the folder walk), `list` (a cell's items and the shuffle),
   `navigation` (the pure end-of-file reducers), `intake` (the placement
   planner), `executor` (the only `PlayerEngine` caller) and `bridge` (the
   TSX surface). Everything below `executor` is pure and covered by
   `cargo test` with no mpv, no window and (apart from the scanner's own
   temp-dir tests) no disk.
2. **A local `uri` is the plain absolute filesystem path, passed to
   `loadfile` as one argv element.** No `file://` is built, so `#`, `%`, `?`,
   spaces, Unicode and a leading `-` need no escaping, and a path can never be
   read as a URL or a flag. `MediaSource::local` (`engine/model.rs`) still
   accepts and percent-decodes a `file://` URI at the edge and refuses every
   other scheme; the intake refuses a streaming URL **before** any
   `MediaSource` exists. This settles the SPEC §5.6 "canonical encoding"
   question for local files: the canonical form is the path, the encoding is
   none.
3. **The natural sort is Python's tuple comparison, ported exactly.** A key
   is `(parts, folded_name, name)` where `parts` alternates text and number
   runs from `re.split(r"(\d+)", casefold(name))` — including the empty leading
   and trailing text runs, which is what makes `10.mp4` sort before `a.mp4`
   and `clip2` before `clip 1`. Numbers are arbitrary precision (leading zeros
   trimmed, length then lexicographic), so a 400-digit run never overflows and
   `x0`/`x00`/`x000` fall through to the name tiebreak exactly as Python's
   `int()` does. `casefold` is Unicode full folding for the characters local
   file names use: `ß`/`ẞ` → `ss`, `ς`/`Σ` → `σ`, `İ` → `i`+U+0307, ASCII
   lowered, Rust's full `to_lowercase` otherwise. **Deviations, documented:** a
   digit run is ASCII digits only (Python's `\d` also matches every Unicode
   decimal digit); a name written in Arabic-Indic or Devanagari digits sorts as
   text here instead of being half-converted. And `to_lowercase` is not quite
   `casefold` for the *fold-only* expansions (Armenian ech-yiwn U+0587 folds
   to `եւ`; a few others likewise), so such a name compares by its lower case
   here. Neither appears in local media file names; a full `CaseFolding.txt`
   table would close the case gap if a parity case ever does. `order_key`
   keeps upstream's `_FILE = 0` / `_FOLDER = 1` steps and its "not under the
   root → file name alone" fallback.
4. **The scan is upstream's walk.** Hidden skipping (`playlist/folder_skip_hidden`
   default `true`, `settings.py:226`), the system-clutter folder list and
   macOS `._` files, no folder symlink followed (`is_dir(follow_symlinks=False)`),
   a folder entered once by `(dev, ino)`, the `folder_max_entries` budget
   (`settings.py:227`, **50000**, counted over files *and* folders) with
   upstream's own wording ("Stopped looking after N files and folders"),
   unreadable folders passed over, and recursion bounded to the root because
   the walk only ever descends. The DFS keeps upstream's order, which a test
   proves equal to sorting by `order_key`.
5. **`AddMode` is upstream's mapping** (`media_import.py:333` `plan_cells`,
   `add_videos.py:943` `_add_mode`): `cell_each` one cell per thing (a folder
   is one cell playing a list), `cell_per_file` one cell per file, `one_cell`
   everything as one list, `ask` a question — and the plan reports
   `intent: "ask"` with the upstream options (`choices_for`) **plus** the
   deterministic `cell_each` placements, so an automated flow (drop, CLI,
   `openFiles`) never blocks on a dialog. The default is `cell_each`
   (`settings.py:233`). A dropped folder is read **recursively** and keeps
   every media kind (`media_import.py:163` `folder_list(..., is_recursive=True)`,
   `list_kinds`: a folder's list has no kind of its own), plays in the cell it
   was dropped on as a list, and `open_as_separate_cells` is the "each video in
   its own cell" override.
6. **`drop_action_external` (`insert` by default, `settings.py:232`) only
   decides whether the target cell's video is replaced.** `insert` puts the new
   thing in a cell of its own; `replace` puts it in the target's place
   (`PlannedItem::replaces_target`). A single thing keeps the target cell
   either way; several things get new cells. The modifier override lives in
   the shell's drop handler (upstream `drag_n_drop.py:451` `_is_replace`), which
   passes the resulting action down — the planner never reads a keyboard.
7. **`end_action` and `list_end_action` are two rules with one boundary.**
   At the end of a file (`video_block.py:1995` `loop_end_action`):
   `loop_file` → seek to the start and play, `next_file`/`previous_file`/
   `shuffle_file` → step, `pause` → pause on the last frame, `stop` → stop with
   the file loaded, `close` → close the cell. `list_end_action`
   (`list_navigator.py:197`, `_is_list_over` at `:224`) applies **only** when a
   step wraps an end of the list **and** the end of a file asked for it:
   `start_over` wraps, `pause`/`stop`/`close` end the list. A viewer pressing
   Next always wraps.
8. **Previous never restarts the file.** Upstream has no
   restart-if-played threshold: `params/actions.py:198` binds Previous to
   `navigation.previous` and `video_block_navigation.py:151` always steps to
   the item before (`git grep -n restart` over upstream's player finds only
   mpv's own playback restart handling). `PreviousPolicy { restart_after_sec:
   None }` records it; a later phase can set a threshold without pretending
   it was ever upstream's.
9. **A file that ends is a pure reducer.** `on_end_file(state, input, exists)`
   answers `ListEffect` commands (`LoadPath`, `Play`, `Pause`, `Stop`,
   `SeekZero`, `CloseCell`, `Notify`, `ScheduleFailAdvance`,
   `IgnoreStaleEnd`); it never sleeps, so `play_next` answers
   `ScheduleFailAdvance { after_ms: list_fail_wait_sec * 1000 }` and the caller
   schedules it (`video_block_recovery.py:608-609`; a wait of 0 advances at
   once). `show_error` leaves the error up. Missing items are skipped at most
   `MAX_MISSING_FILES` (10, `next_file.py:66`) in a row, so one corrupt file
   cannot hang the rotation.
10. **A stale end is ignored, not applied to the new file.** The session's
    `load_generation` must match the generation the event was reported for
    (ADR 0005); a mismatch answers `IgnoreStaleEnd` and the cell does not move.
11. **A file shorter than 200 ms is marked, not mistrusted.** mpv positions
    are sent at most once per 200 ms (`player.py:2224` `_follow_time`), so a
    shorter file can end before any position is reported and a loop's wrap
    cannot be inferred from a position going backwards: `is_short_file` is
    reported, the end action still runs, and a loop seeks to the start instead
    of trusting a time delta.
12. **What a cell keeps when it plays another file** is upstream
    `video_block_navigation.py:724` (`switch_to`): the cell and its settings
    stay; the position resets to 0, the A-B loop is dropped, the seek-sync
    offset is forgotten, the audio and subtitle delays are reset to 0, the
    external audio and subtitle files picked for that file are dropped, the
    title goes with the item, and the new file starts `playing`.
    `carried_item_settings()` is that table, line by line in a test. The
    settings that stay include volume, mute and rate, so the executor reads
    them from the session it replaces and re-applies them to the new one
    (`CarriedPlaybackSettings`); a fresh cell keeps the engine's defaults. A
    viewer pressing Previous on a shuffle cell with no history restarts the
    file playing, as upstream's `_shuffle_step` (`list_navigator.py:220`: `key
    = bag.previous(exists=exists) or current`) does, rather than warning.
13. **The bridge answers JSON text, never throws** (the `PlaylistCodec.inspect`
    convention): a missing folder, an empty intake and a cell with nothing to
    play are ordinary answers. `scan_folder` and `intake_paths` are `async`
    and run their filesystem work on the runtime's blocking threads
    (`nsh_core::prelude::blocking`), never on the JS/UI thread.
14. **`.strm` files are read, one small read.** A `.strm` is one line holding
    one link (`params/extensions.py`): the scan keeps it (upstream parity, so a
    folder list looks the same), and the intake reads up to 64 KiB — a link in
    it is refused with the streaming notice, a local path in it is placed as
    that path, an empty or unreadable file is a skipped path with a reason.
    `.webloc` files are plist URL documents, never media: refused the same way.

## Why

- **One decision-maker.** Scan ordering, placement, end-of-file and failure
  policy are exactly the rules where a UI-side reimplementation would drift
  from GridPlayer; keeping them in Rust with an executed-Python oracle is what
  makes "parity" checkable rather than claimed.
- **The oracle is the contract.** `upstream_oracle.json` was produced by
  AST-extracting upstream's pure `natural_key`/`order_key`/`neighbour_place`,
  its enums and its extension sets and evaluating them without executing any
  Qt module (see `tests/fixtures/library/README.md`); the tests assert 100 %
  (43 natural keys, 43 sorted names, 12 path orders, 48 neighbour cases,
  66+56+14+1 extensions, 7 enum tables). A number that drifts is a test
  failure, not a review opinion.
- **Pure reducers for the timing-sensitive rules.** Stale generations, the
  missing-file bound, the short-file guard and the fail-advance delay are
  where a real player is hardest to test; as pure functions with an injected
  "does it exist" test they are ordinary assertions, and the caller — not the
  reducer — owns the clock.
- **Plain paths are the only safe thing to hand mpv.** A `file://` built from a
  path is where `#`/`%`/`?` bugs come from; argv has no such failure mode. It
  also keeps the `MediaSource` seam clean for the deferred streaming work: a
  resolver will produce `MediaSource` values, not a second intake.

## Consequences / seams left for the shell

- **No grid is mounted yet.** `Library.applyEffects` runs list effects through
  `PlayerEngine` and reports notices/schedules, but nothing calls it until the
  grid owns cells (later phase). `src/features/intake/` is self-contained and
  `App.tsx` / `src/runtime/engineStore.ts` are untouched.
- **A new file in a cell is a new session — and the cell keeps its
  settings.** The engine has no "load into an existing session" command, so
  `LoadPath` reads the settings the cell's session shows now (`volume`,
  `volume_max`, `muted`, `rate` — upstream `switch_to` keeps `video_params`),
  closes that session and creates another, then puts those settings back on
  the new one (cap before volume, since the volume is clamped to the cap). A
  cell that had no session keeps the engine's defaults, and a setting the
  engine refuses is reported as the effect's error without undoing the load.
  When the grid binds a `gpuView` source to a session, that binding must still
  be re-made after a load — the join point noted in ADR 0005 ("the render
  context is not part of a session yet"). An additive `PlayerSession::load`
  would remove the close/open round trip (and the re-apply with it); it is
  deliberately not added here.
- **The cell → session map is a static in `executor`.** A cell is a UI
  identity and a session an engine one; the map is the one place they are
  joined, and it is dropped with `CloseCell` and, for every cell at once, with
  `Library.closeAll()` (`PlayerEngine.closeAll()` plus `EngineGateway::clear()`;
  the map cannot be reached from `src/engine/`, so the shell's close-all path
  goes through the library bridge). Left behind, it would hold dead ids and a
  later `Play`/`Stop` would report a session that is gone instead of "no
  session".
- **`SeekZero` is 0 in this phase.** The A-B loop start (SPEC §7.5, issue #16)
  becomes the seek target without changing this reducer's shape.
- **The folder snapshot is refreshed by the caller.** `CellListState::from_scan`
  takes a scan; a cell that should notice files added while it plays re-runs
  `Library.scanFolder` (off-thread) and rebuilds the state. Upstream's
  `folder_index` cache and its 10-missing-files rescan heuristic are honoured
  by the bound, not by a background index yet.
- **Where a cell list's items come from.** `resolve_list_target` implements
  upstream `_video_on_its_list` (`models/playlist.py:643`): a cell with a
  `list_id` plays the list's item, even where its file is gone, so it can go on
  along the list; a cell playing a file of its own has nothing else and goes.
- **Only the newest scan or intake answer reaches the panel.** `Library`
  answers asynchronously (a 50,000-entry folder on a share takes seconds), so
  the store keeps one request counter shared by both channels and writes the
  panel state only when the answer belongs to the newest request. An older
  call's late answer still goes to its own caller, but cannot overwrite a
  newer plan, leave a stale error up, or bring a dismissed notice back;
  `clearIntake()` takes the counter too, so a scan that is still running
  cannot restore what the viewer cleared. A scan and an intake share the
  counter because they write the same `status`/`plan`/`scan`/`error` state.
- **TCC/CI.** The native intake tests create nothing outside a temp dir, open
  no window on the screen (`--headless`), and touch no user settings, so they
  need no Accessibility or Screen Recording permission. They are not added to
  required branch-protection checks until proven on the runner.
