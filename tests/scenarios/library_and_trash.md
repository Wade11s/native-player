# Scenarios — the bookmark library, local lists, the cell playlist and Move to Trash

Issue #29 (`P3.5`). Each row is one user-visible behaviour, where it is proved,
and whether it needs a real macOS host (**N**) or runs headless (**H**).
Everything marked **H** runs in `cargo test` and/or pure-headless `nsh test` on
CI; nothing marked **N** has been run on this machine under the temporary local
headless-only rule.

## Bookmark library manager

| # | Scenario | Kind | Where |
|---|---|---|---|
| 1 | Four scopes (Current File / All Open Videos / All Bookmarks Library / Saved in Playlist) each show their files' bookmarks | H | `libraryRows.test.ts`; `BookmarkLibraryDialog.test.tsx` counts per scope |
| 2 | Search by label or file name narrows the rows, case-insensitively | H | `libraryRows.test.ts`; dialog test types two searches |
| 3 | Sort by time, label or file, ascending or descending | H | `libraryRows.test.ts` pins the orders; dialog test presses the Select and the direction button |
| 4 | Selection by a top-level key set survives filtering (no per-row signal) | H | `libraryRows.test.ts` delete targets; dialog test bulk delete |
| 5 | Rename a bookmark | H | dialog test opens the name dialog, saves, and the row label changes |
| 6 | Rename survives a store restart | H | dialog test's `restart` closes and re-opens the real store on the same data directory |
| 7 | Bulk delete asks with the exact count and scope; Cancel deletes nothing | H | dialog test answers the real `showAlert` with `Cancel` |
| 8 | Confirming deletes exactly that scope, and it stays gone after a restart | H | dialog test answers with `Delete Bookmarks`, then restarts |
| 9 | Export writes upstream's `FileBookmarks` shape (`uri`, `cell`, `bookmarks[time_ms, name, color]`) | H | `libraryRows.test.ts`; dialog export line |
| 10 | A bad colour degrades to `null`, a bad bookmark is dropped alone, a non-array backup is a clean error | H | `libraryRows.test.ts`; `media_lists_bookmarks_io.rs` |
| 11 | A backup read by real upstream `FileBookmarks` keeps every valid bookmark | H | `scripts/parity/validate_m3u_gpls.py` (Python, `QCoreApplication`) |
| 12 | `Open & Play Bookmark` on an open file seeks exactly | H | dialog test's Go To on an open cell records `cell@ms/exact` |
| 13 | `Open & Play Bookmark` on a closed file loads it into the Active Cell and seeks once it loads | H | dialog test presses Go To then the simulated load event |
| 14 | Loading another file right after cancels the pending seek | H | `pendingSeek.test.ts`; dialog test's stale-load probe |
| 15 | A load failure clears the pending seek | H | `pendingSeek.test.ts` |
| 16 | The seek itself lands in mpv, and a real `file-loaded` event carries it | N | needs a real session (`PlayerEngine`), deferred to the cloud native VM |

## Local `.m3u` / `.m3u8`

| # | Scenario | Kind | Where |
|---|---|---|---|
| 17 | Import three local paths and two `https://` URLs: three imported, notice `2 network URLs skipped` | H | oracle case `issue_mixed_3local_2https` (Rust), `m3uController.test.ts`, transfer preview |
| 18 | A missing local file is kept and flagged, never stripped | H | `media_lists_workflow.rs`, `m3uController.test.ts` |
| 19 | A 50-file list exported with relative paths, the folder moved, then re-imported: 50 entries in order, names with spaces, `#` and non-ASCII | H | `media_lists_workflow.rs` |
| 20 | `#EXTM3U` / `#PLAYLIST` / `#EXTINF` lines match upstream's writer byte for byte | H | 188 oracle `m3u_export_cases` (Rust) |
| 21 | The writer and reader agree on upstream's round trip (`0` seconds reads back as none) | H | `media_lists_oracle.rs` round-trip assertions |
| 22 | The save panel starts with a `.m3u` name | H | `m3uController.test.ts` |
| 23 | The export labels distinguish `.m3u` (paths and order) from `.gpls` (full fidelity) | H | `m3uController.test.ts`; transfer dialog test |
| 24 | An HLS playlist is refused as not-a-list with a clear notice | H | oracle (`NotAListError` × 2), `m3uController.test.ts` |
| 25 | A real Finder drop of a `.m3u` onto the window imports it | N | windowed drag-and-drop, deferred to the cloud native VM |
| 26 | The native Open/Save panels show the curated `.m3u` filter | N | deferred to the cloud native VM |

## Per-cell playlist view

| # | Scenario | Kind | Where |
|---|---|---|---|
| 27 | 5,000 items stay virtualized (a window of rows, first present, last absent) | H | `CellPlaylistDialog.test.tsx` counts the rendered `#NNNN` rows |
| 28 | Play Selected loads the selected item by its original index and URI | H | `CellPlaylistDialog.test.tsx` (item #4999 and a filtered row) |
| 29 | The playing row is marked | H | `CellPlaylistDialog.test.tsx` |
| 30 | Remove from List takes the item off the list only, and the caption says so | H | `CellPlaylistDialog.test.tsx`; `cellPlaylist.test.ts` ports have no file API |
| 31 | The cell's `list_index` moves correctly at every removal edge | H | `cellPlaylist.test.ts` |
| 32 | Order controls: Original Order, upstream sorts, Reverse | H | `cellPlaylist.test.ts`; dialog test; 72 oracle `list_order_cases` (Rust) |
| 33 | Reveal in Finder calls the injected callback (no `open -R` in tests) | H | `CellPlaylistDialog.test.tsx` |
| 34 | `.gpls` round trip after reorder/removal keeps `lists`, `list_id` and `list_index` | H | `media_lists_workflow.rs`; `scripts/parity/validate_m3u_gpls.py` |
| 35 | A real Finder Reveal opens the file's folder | N | deferred to the cloud native VM |

## Move to Trash

| # | Scenario | Kind | Where |
|---|---|---|---|
| 36 | Cancel leaves the file, the cells and the lists untouched | H | `trash.test.ts`; `TrashConfirm.test.tsx` with the real alert |
| 37 | Escape dismissal leaves everything untouched | H | `TrashConfirm.test.tsx` returns `null` from `onDialog` |
| 38 | Confirming releases the cell first, then moves, goes on and updates the lists | H | `trash.test.ts` step order; `TrashConfirm.test.tsx` |
| 39 | A failed move reloads the released cell, keeps the lists, names the file and the reason, and never falls back to a permanent delete | H | `trash.test.ts`; `TrashConfirm.test.tsx`; 444 oracle `delete_cases` (Rust) |
| 40 | A stored `permanent` mode is refused with the exact explanation and nothing released | H | `trash.test.ts`; `TrashConfirm.test.tsx`; oracle cases |
| 41 | The menu, context menu and shortcut disable/refuse through the same predicate and policy | H | `trash.test.ts` (three surfaces + dispatcher) |
| 42 | `Delete File` has no default shortcut; a keymap can bind one | H | `trash.test.ts` (`defaultKey: null`) |
| 43 | The real `NSFileManager` move puts a temp file in the Trash and Put Back restores it | H | `media_lists_trash_real.rs` (real Trash, immediate Put Back, temp dir auto-removed) |
| 44 | A real file being moved while a decoder has it open behaves (APFS), and the cell's next file keeps playing | N | needs real libmpv sessions, deferred to the cloud native VM |
| 45 | Put Back performed by hand in Finder restores the video and its bookmarks | N | deferred to the cloud native VM (the filesystem Put Back is verified in #43) |
| 46 | Light/dark screenshots of the three dialogs and the alert | N | deferred to the cloud native VM under the headless-only rule; no image is fabricated |
