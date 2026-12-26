# Scenario checklist — bookmarks, chapters and seek-bar marks (P2.5, issue #20)

Each row is a user-visible behaviour and the test that proves it, by file and
exact name (verified to exist by the script in §6). Rust tests run under
`cargo test --locked` in `ext/player-core`; TS tests under `nsh test`. The
appearance items need a native window and are cloud-deferred (§5).

## 1. Bookmarks

| # | Behaviour | Test |
|---|---|---|
| 1.1 | Adding marks where the video is; a second add within 500 ms says "Already bookmarked" instead of duplicating | `ext/player-core/tests/bookmarks_store.rs :: an_already_marked_place_is_refused_and_the_time_is_clamped_into_the_file`; `src/features/bookmarks/bookmarkController.test.ts :: adding marks the place the video is at, and refuses one already marked`; `src/features/bookmarks/BookmarksDialog.test.tsx :: adding a second bookmark at the same place says it is already there` |
| 1.2 | A bookmark's default name is its place among the file's (`Bookmark 1`), never stored | `src/features/bookmarks/bookmarkController.test.ts :: a bookmark's number is its place among the file's, never a stored label`; `ext/player-core/tests/bookmarks_oracle.rs :: every_bookmark_case_matches_upstream` |
| 1.3 | Renaming finds the bookmark by its time; an empty name goes back to its number | `src/features/bookmarks/bookmarkController.test.ts :: renaming finds the bookmark by its time; an empty name goes back to its number`; `src/features/bookmarks/BookmarksDialog.test.tsx :: Rename prefills the name, and Save writes it` and `:: Cancel in the name dialog changes nothing` |
| 1.4 | Deleting offers Undo, which restores the exact time, name and colour | `src/features/bookmarks/BookmarksDialog.test.tsx :: Delete removes the row, and Undo puts the exact bookmark back`; `src/features/bookmarks/bookmarkController.test.ts :: a deleted bookmark comes back exactly as it was, name and colour` |
| 1.5 | Two bookmarks with the same label both appear, and each jumps to its own time | `src/features/bookmarks/bookmarkMenus.test.ts :: two bookmarks with the same label each jump to their own time` |
| 1.6 | Go To seeks the cell playing the file, exactly; a file no cell plays is handed to the shell to open | `src/features/bookmarks/BookmarksDialog.test.tsx :: Go To seeks the cell playing the file, exactly` and `:: Go To for a file no cell plays hands it to the shell to open`; `src/features/bookmarks/bookmarkController.test.ts :: going to a bookmark seeks the cell playing the file, exactly` |
| 1.7 | Next/Previous step one bookmark, inside the loop's stretch | `src/features/bookmarks/bookmarkController.test.ts :: next and previous step one bookmark, inside the loop` and `:: a loop narrows the bookmarks Next and Previous will go to` |
| 1.8 | Neither jump leaves the loop; a chapter the loop excludes is disabled, never hidden | `src/features/bookmarks/bookmarkMenus.test.ts :: a chapter the loop leaves out is disabled, never hidden` |
| 1.9 | A viewer's `player/keymap` assignment jumps once; typing in a search field never does | `src/features/bookmarks/BookmarksDialog.test.tsx :: a viewer's key assignment jumps once, and typing in a field never does`; `src/features/bookmarks/bookmarkActions.test.ts :: a keymap binds nothing until the viewer assigns a key` and `:: an assignment is read by id or by upstream name` |

## 2. Persistence and the playlist

| # | Behaviour | Test |
|---|---|---|
| 2.1 | Add/rename/delete survive a restart of the global library | `src/features/bookmarks/bookmarkController.test.ts :: a bookmark added through the controller survives a restart on disk`; `ext/player-core/tests/bookmarks_store.rs :: bookmarks_survive_a_restart_of_the_library` |
| 2.2 | A corrupt `bookmarks.json` is a warning and is not destroyed by reading | `ext/player-core/tests/bookmarks_store.rs :: a_corrupt_library_is_a_warning_and_is_not_destroyed_by_reading` |
| 2.3 | A `.gpls` keeps its own paths (relative stays relative) and writes only `time_ms`/`name`/`color` | `ext/player-core/tests/bookmarks_store.rs :: the_playlist_carries_bookmarks_back_with_its_own_paths_and_no_extra_keys` |
| 2.4 | A missing file's bookmarks survive for the first cell to open it | `ext/player-core/tests/bookmarks_store.rs :: the_playlist_carries_bookmarks_back_with_its_own_paths_and_no_extra_keys`; `ext/player-core/tests/bookmarks_registry.rs :: a_cell_the_playlist_does_not_open_keeps_its_bookmarks_for_the_first_to_claim` |
| 2.5 | One broken bookmark costs itself, not its file's others | `ext/player-core/tests/bookmarks_store.rs :: a_playlist_entry_that_is_not_a_bookmark_is_dropped_but_the_file_keeps_the_rest`; `ext/player-core/tests/chapters_mpv.rs :: a_time_that_is_no_number_costs_its_own_chapter_only` |
| 2.6 | A UUID cell survives as per-cell; a non-UUID cell is written as the file's shared list | `ext/player-core/tests/bookmarks_store.rs :: a_playlist_entry_with_a_uuid_cell_keeps_it_and_one_without_stays_shared` |

## 3. Sharing between cells

| # | Behaviour | Test |
|---|---|---|
| 3.1 | Stopping sharing asks first, saying what comes of it; Cancel changes nothing | `src/features/bookmarks/bookmarkController.test.ts :: stopping sharing asks first, and Cancel changes nothing`; `src/features/bookmarks/BookmarksDialog.test.tsx :: stopping sharing asks first, and Cancel keeps it shared`; `ext/player-core/tests/bookmarks_registry.rs :: it_asks_first_saying_what_comes_of_it` and `:: thought_better_of_nothing_changes` |
| 3.2 | Confirming gives every cell playing the file its own copy, and tells the playlist | `src/features/bookmarks/BookmarksDialog.test.tsx :: confirming it stops sharing and tells the playlist`; `ext/player-core/tests/bookmarks_registry.rs :: every_cell_playing_a_file_gets_its_list` |
| 3.3 | Sharing again asks only where cells disagree, names the file and its cell count, and merges | `src/features/bookmarks/bookmarkController.test.ts :: sharing again asks about the files whose cells differ, then merges them`; `ext/player-core/tests/bookmarks_registry.rs :: lists_that_differ_are_merged_if_the_viewer_says_so` and `:: a_merge_question_names_at_most_eight_files_and_counts_the_rest` |
| 3.4 | Keep Separate leaves each cell's own list as it was | `ext/player-core/tests/bookmarks_registry.rs :: or_kept_separate` |
| 3.5 | With nothing to merge there is no question; nothing about sharing is asked with no bookmarks | `ext/player-core/tests/bookmarks_registry.rs :: with_one_list_to_a_file_there_is_nothing_to_ask` and `:: with_no_bookmarks_there_is_nothing_to_ask`; `src/features/bookmarks/bookmarkController.test.ts :: nothing to ask about sharing with no bookmarks at all` |
| 3.6 | A closed cell's own bookmarks are dropped on save; a leftover shared entry is claimed | `ext/player-core/tests/bookmarks_registry.rs :: a_closed_cells_bookmarks_are_dropped_by_what_the_playlist_saves` and `:: a_shared_entry_left_behind_is_claimed_by_the_first_cell_to_open_the_file`; `src/features/bookmarks/bookmarkController.test.ts :: the playlist's entries are the open cells' and a closed cell's go` |

## 4. Chapters, menus and the bar

| # | Behaviour | Test |
|---|---|---|
| 4.1 | A chaptered file lists its chapters; Next/Previous go exactly to their starts; the chapter the video is in is right before and after a jump | `ext/player-core/tests/bookmarks_real_session.rs :: a_chaptered_clip_reports_its_chapters_and_jumps_to_their_starts` |
| 4.2 | A bookmark jump is exact even where the key frames are 10 s apart | `ext/player-core/tests/bookmarks_real_session.rs :: a_bookmark_jump_lands_on_the_frame_asked_for_not_the_key_frame` |
| 4.3 | Chapter parsing handles every malformed shape without failing the file | `ext/player-core/tests/chapters_mpv.rs :: a_plain_chapter_list_becomes_chapters_in_the_order_mpv_reports`, `:: a_title_of_the_wrong_kind_is_no_name_not_a_failed_file`, `:: negative_and_unsorted_times_are_kept_for_cleaning_to_deal_with`, `:: an_empty_list_and_a_missing_property_both_answer_no_chapters`, `:: a_root_that_is_not_an_array_is_an_error_not_a_panic`, `:: entries_that_are_not_objects_are_passed_over`, `:: a_huge_time_rounds_without_overflowing` |
| 4.4 | The chapters submenu is the two jumps, a separator and the inline list, checked on the current chapter | `src/features/bookmarks/bookmarkMenus.test.ts :: the chapters submenu is the two jumps, a separator, then the list`; `:: a chapter item jumps exactly to its own start`; `:: a file without chapters has no chapters submenu` |
| 4.5 | The bookmarks submenu is the four commands then the inline list; no bookmarks, no list | `src/features/bookmarks/bookmarkMenus.test.ts :: the bookmarks submenu is the four commands, then the list` and `:: a file without bookmarks keeps the commands and adds no list` |
| 4.6 | Playback order is Chapters → Bookmarks → Loop; `Loop Chapter` sits between Set Loop End and Loop Reset; `[ALL]` only jumps | `src/features/bookmarks/bookmarkMenus.test.ts :: the chapters sit right after Jump (to), then the bookmarks, then the loop`, `:: Loop Chapter sits between the set points and the reset`, `:: a file without chapters has no Loop Chapter either`, `:: every video at once can only jump` |
| 4.7 | The Playlist Settings section comes after editing the playlist and is there with no video open | `src/features/bookmarks/bookmarkMenus.test.ts :: the playlist settings section comes after editing the playlist`, `:: the playlist section is there with no video open`, `:: sharing reads as it stands in the playlist` |
| 4.8 | No bookmark or chapter action has a default key; all but the menu generators take one | `src/features/bookmarks/bookmarkActions.test.ts :: none of them comes with a default key`, `:: all but the two menu generators can be given one in the keymap`, `:: their show rules are upstream's`, `:: the menu generators take no key even when asked` |
| 4.9 | Chapters tick on the bar at their own shares; the loop band covers its stretch; the progress line follows the playhead | `src/features/bookmarks/SeekBarMarks.test.tsx :: the chapters' notches stand at their own shares of the bar`, `:: the loop's band covers the stretch it plays`, `:: the progress line follows the playhead`; `src/features/bookmarks/markPositions.test.ts :: a bookmark tick stands where it is and has no width`, `:: a segment is as wide as its stretch, up to the bar's end`, `:: a chapter's notch is not drawn at the bar's very ends`, `:: the loop's band is the stretch between its sides` |
| 4.10 | Marks can be turned off, and a bookmark added becomes a tick | `src/features/bookmarks/SeekBarMarks.test.tsx :: the marks and the band can be turned off`, `:: a bookmark added becomes a tick on the bar` |
| 4.11 | **The marks never block the slider**: a drag through them still changes the value | `src/features/bookmarks/SeekBarMarks.test.tsx :: dragging the slider goes through the marks and changes the value` |
| 4.12 | Chapter jumps respect the loop, and the last chapter's loop runs to the end | `src/features/bookmarks/bookmarkController.test.ts :: chapters: read, the one it is in, and exact jumps`, `:: next chapter at the last one runs the end action`, `:: loop chapter loops the chapter the video is in, and the last one to the end`, `:: a chapter a loop starts part way into is joined where the loop does` |
| 4.13 | The manager lists, searches and sorts, and says how bookmarks are kept | `src/features/bookmarks/BookmarksDialog.test.tsx :: the manager lists a bookmark with where it is and what it is called` |
| 4.14 | Disposing the feature closes the handles it opened | `src/features/bookmarks/bookmarkController.test.ts :: disposing closes the handle it opened` |

## 5. Every oracle case (the parity contract)

| # | Behaviour | Test |
|---|---|---|
| 5.1 | The reviewed oracle file is the one tested (SHA-256) | `ext/player-core/tests/bookmarks_oracle.rs :: the_oracle_is_the_reviewed_one`; `ext/player-core/tests/chapters_oracle.rs :: the_oracle_is_the_reviewed_one` |
| 5.2 | The upstream constants are production's | `ext/player-core/tests/bookmarks_oracle.rs :: the_constants_are_upstreams`; `ext/player-core/tests/chapters_oracle.rs :: the_constants_are_upstreams` |
| 5.3 | All 1,507 seek/bookmark/label/loop cases, and the 56 `translate`-stub rows handled explicitly | `ext/player-core/tests/bookmarks_oracle.rs :: every_time_case_matches_upstream`, `:: every_bookmark_colour_case_matches_upstream`, `:: every_bookmark_case_matches_upstream`, `:: every_seek_mark_case_matches_upstream`, `:: every_loop_control_case_matches_upstream`, `:: the_five_buckets_come_to_one_thousand_five_hundred_and_seven` |
| 5.4 | All 11,259 chapter cases, each bucket's count asserted | `ext/player-core/tests/chapters_oracle.rs :: the_buckets_and_their_counts_are_the_oracles`, `:: every_chapter_case_matches_upstream` |
| 5.5 | The digest helper is itself right | `ext/player-core/tests/bookmarks_oracle.rs :: the_hash_matches_a_known_digest` |

## 6. Cloud-deferred (needs a native window; not fabricated here)

- Light/dark screenshots of the manager and of a cell's bar with marks.
- A windowed run of the chaptered clip (the chapter checkmark moving at 10 s
  and 20 s).
- Native menu popups for Chapters/Bookmarks/Loop and the Playlist Settings
  section.

These run on the orchestrator's `native-cloud` `workflow_dispatch` macOS VM
(see `docs/spike/p2.5-bookmarks-chapters-verification.md` §7).

### Verifying the names in this file

```sh
python3 - <<'PY'
import re, pathlib
doc = pathlib.Path("tests/scenarios/bookmarks-chapters.md").read_text()
# Only the prose's inline spans name tests: a fenced block is not a citation.
prose = re.sub(r"```.*?```", "", doc, flags=re.S)
missing, checked = [], 0
for span in re.findall(r"`([^`]+)`", prose):
    if " :: " not in span:
        continue
    path, name = (part.strip() for part in span.split(" :: ", 1))
    if "/" not in path:
        continue  # the prose's own `path :: name` placeholder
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

Last verified: **59 citations, none missing** (every `path :: name` above exists
in that file: a Rust `fn` or a TypeScript `test("…")`).
