# ADR 0020 — Bookmarks, chapters and seek-bar marks

- **Status**: accepted
- **Issue**: #20 (`P2.5`)
- **Upstream**: `vzhd1701/gridplayer` at commit
  `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later); every citation
  below is against that commit, read in `.cache/gridplayer-upstream`.
- **Depends on**: #8 (`.gpls` codec), #13 (actions/menus), #15 (settings store,
  playlist session), #16 (exact seek, loop bounds).
- **Oracles**: `ext/player-core/tests/fixtures/seek_bookmark/` (1,507 cases,
  SHA-256 `63fe43ac…01d8`) and `ext/player-core/tests/fixtures/chapters/`
  (11,259 cases, SHA-256 `5c3462a7…d51a`).

## 1. The problem and its shape

A viewer marks places in a file, jumps between them, and hops a file's
chapters, and the bar shows where those places are. Three separate questions
had to be answered before any code:

1. **What is a bookmark?** Upstream: `time_ms`, `name`, `color`
   (`models/bookmark.py:30-45`), in a file's list, one per place.
2. **Who owns a file's bookmarks?** Upstream: the **playlist**, by file and
   optionally by cell (`models/file_bookmarks.py:34-38`,
   `player/managers/bookmarks.py`). Issue #20 additionally asks for a **global
   per-file library** (`<dataDir>/bookmarks.json`) so bookmarks follow a file
   opened outside its playlist. Those two are different owners, and reconciling
   them is the decision this ADR's §4 records.
3. **Where do chapters come from?** mpv's `chapter-list` property, read and
   cleaned (`player/managers/bookmarks.py` has nothing to do with it;
   `mpv_player/player.py:2676-2680` converts, `utils/chapters.py` cleans).

## 2. What a bookmark is, and what is never written

- **Fields are upstream's, exactly `time_ms`, `name`, `color`.** The Rust type
  is the **playlist codec's own** `crate::playlist::Bookmark` (issue #8), not a
  second one: `.gpls` parity is then structural, and no key this issue invents
  can reach a file. The codec already models upstream's rules — `time_ms` a
  non-negative integer (an integral float or numeric string accepted),
  `color` only a lowercase `#rrggbb`, a broken bookmark dropped on its own
  (`models/bookmark.py:47-56`, `models/file_bookmarks.py:46-60`).
- **A bookmark's identity within a file is its `time_ms`.** `in_order`
  (`utils/bookmarks.py:77-83`) keeps one per place, so within a file's ordered
  list times are unique. Every internal handle — the manager's row id, a menu
  item's action, a rename, a delete, an undo — is `(file, cell, time_ms)`.
  **Never a label**: two bookmarks may be called the same thing, and a
  label lookup would jump to the wrong one. `bookmarkMenus.ts` captures the
  time in the item's closure, and `BookmarksDialog.tsx` reads `item()` (the
  live row) at press time rather than the snapshot the cell was built with.
- **Nothing internal is persisted.** `FileBookmarkEntry.cell` is this app's
  cell id (a string such as `cell-a`), not upstream's block UUID; §5 says what
  happens when a `.gpls` is written.

## 3. The rules, ported verbatim (two oracles)

| Upstream | Here | Oracle |
|---|---|---|
| `utils/time_txt.py` (9 functions) | `bookmarks/time_txt.rs` | 398 cases |
| `models/bookmark.py::bookmark_color` | `rules::bookmark_color` (the codec's) | 8 |
| `utils/bookmarks.py` (15 functions) | `bookmarks/rules.rs` | 845 |
| `models/seek_mark.py` (`chapter_at`, `segments_at`) | `bookmarks/seek_marks.rs` | 160 |
| `widgets/video_block_loop.py:30-58` (`set_start_time`/`set_end_time`) | #16's `crate::looping::LoopControl`, tested against the oracle | 96 |
| `utils/chapters.py` (10 functions) | `bookmarks/chapters.rs` | 11,259 |

Two details worth recording because they look like defects and are not:

- **`get_time_txt`'s `strip` left-strips the *formatted* clock** — an hour-long
  layout cut down for one second is `:00:01`. The oracle's own output, and what
  a menu's time column leans on.
- **The loop-control cases are tested against #16's `LoopControl`, not a copy.**
  Its `set_start_time`/`set_end_time` already port upstream's two rules (an
  invalid set point is **ignored**, and clearing emits a sentinel share `0` /
  `100.0`). All 96 cases assert the after-values *and* the emitted shares, so
  issue #20 proves #16's loop setters as a side effect instead of forking them.

The one documented oracle quirk: upstream's `default_bookmark_name` returns
`translate("Actions", "Bookmark {NUMBER}").format(...)`, and the generator's
`translate` stub answered with its context, so all 56 rows hold `"Actions"`.
The test asserts that marker on those 56 rows (no data skipped) **and**
production's English formula (`Bookmark {index+1}`) on the same indices; the
other 789 rows are compared exactly. UI translation of `Bookmark {NUMBER}` and
`Chapter {NUMBER}` is the UI's job, not the pure rule's.

## 4. Two owners: the playlist registry and the global library

**Playlist registry** (`bookmarks/registry.rs`, upstream
`player/managers/bookmarks.py`), keyed `(file_key(uri), effective cell)` where
the effective cell is `None` while shared (`:239`):

- `set`/`add`/`get` are `_put` (`:242`), `merged` and the entry list; `_put`
  keeps a file's **first-seen spelling**, ignores an unchanged set, and removes
  an entry whose list empties.
- `claim` (`:86`) gives a file's left-from-sharing entry to the first cell that
  opens it, only while each cell keeps its own.
- `load` (`:106`) replaces everything, skips empty entries, **rewrites a cell
  the playlist does not open to `None`** (kept for the first opener rather than
  lost), merges duplicate keys, and `_share`s when the playlist is shared.
- `set_shared` (`:180` onward): sharing keeps the open cells' entries and
  `_share`s them (`:263`) — a stable sort by grid position, then `merged`, so
  the name kept at a shared place is the first cell's; unsharing `_split`s
  (`:283`), copying the file's list to every open cell playing it and leaving
  a file no cell plays for the first to open it.
- `kept_entries` (`:213`) is `bookmarks_to_save`: **a closed cell's own
  bookmarks are dropped when the playlist is saved**, which is why unsharing
  says so first.
- `disagreeing` (`:193`) is what a merge would change; `forget_cells_gone`
  drops what a closed cell left.

**The questions** (`confirm_bookmarks_shared`, `:347`) are a *query*, kept apart
from the change:

| Change | Entries | Asked? | Prompt |
|---|---|---|---|
| none (same mode) | any | no | — |
| either | empty | no | — |
| → shared | no file's cells disagree | no | — |
| → shared | some disagree | yes | "Merge the bookmarks of each file?", rows `<file>` / `<n> cells`, first 8 and "and N more", **Merge** / **Keep Separate** |
| → unshared | any | yes | "Stop sharing bookmarks between cells?", info about a cell's going with it on save, **Stop Sharing** / **Cancel** |

`sharePrompt` answers the question and touches nothing; `setShared` makes the
change once the viewer has answered. The dialog rendering it is the app's own
`Dialog` (`BookmarksDialog.tsx`, testIDs `bookmarks-share-confirm` /
`bookmarks-share-cancel`) — **not** a native `NSAlert`: `AlertDialog.show` is a
real modal panel, which the owner's local headless rule forbids, and an in-app
dialog is keyboard-reachable and testable anyway.

**Global library** (`bookmarks/store.rs`): `<dataDir>/bookmarks.json`, atomic
through the settings store's `write_text_atomically` (`settings/store.rs:355`),
a deterministic document (`{"version": 1, "files": [...]}`, sorted by file
key), and **never destroyed by a read**: a corrupt or newer-version file loads
as an empty library with a warning and is only replaced once the viewer really
changes something.

### The truth table between them

| Event | Registry | Library |
|---|---|---|
| `attachCells` (a cell opens a file) | unshared: `claim`; a file with no entry takes the library's list at the cell's scope | read only |
| add / restore / rename / colour / remove / clear | that file and cell's entry | the same bookmark (merge on add, remove by time on delete) |
| `setShared` (after the question) | `_share`/`_split` over the cells | each file's shared list is written back |
| `.gpls` save | `kept_entries(openCells)` → `playlist_entries` | untouched |
| `.gpls` open | `load(entries, openCells)` | untouched (the playlist wins for the files it lists) |
| a corrupt library | — | warning; unchanged until a real change |

The rule the table encodes: **the playlist is the source for the files it
lists; the library is the source for a file it does not.** A file opened
outside any playlist therefore still finds its bookmarks, and a playlist's own
bookmarks are never silently overwritten by the library.

## 5. Writing a `.gpls`: ids, cells and `cell=None`

Upstream validates `cell` as a **UUID** and drops the whole entry when it is not
one (`_parse_json_bookmarks`; the codec's own rule, `playlist/json.rs:589`).
This app's cells are opaque strings (`cell-a`, `slot-1-1`), so:

- a registry entry whose cell **is a UUID** is written with it (upstream can
  read it back, and per-cell scope survives);
- a registry entry whose cell is **not** a UUID is written as its file's
  **shared** entry (`cell: None`), merged with any other such entry for the
  file.

The alternative — writing `cell-a` — would have the codec drop the entry on the
next read, losing bookmarks. Folding it into the shared entry keeps every
bookmark and always produces a file upstream opens. The trade is explicit:
per-cell scope survives a round trip only for UUID cell ids.

Paths are written the way the codec writes a video's: relative to the playlist
when `playlist/save_paths_relative` is on, absolute otherwise; a missing file
stays a path (`models/file_bookmarks.py:34`), so its bookmarks can still be seen
and cleared.

## 6. Jumps are exact seeks

`PlayerEngine.seekAbsolute(id, ms, exact)`; bookmark and chapter jumps pass
**`exact: true`** — upstream's `SeekAim.MARK` is documented as "a bookmark, a
chapter, a time typed in" (`params/static.py:713-726`) and `set_time` never
takes the key-frame shortcut. Proved on real media
(`cargo test --test bookmarks_real_session`): on a clip with a key frame every
10 s, a key-frame seek to the 15 s bookmark lands at **10,000 ms**; the exact
seek lands at **15,000 ms**. The TS side asserts the same
(`seekAbsolute(cell, ms, true)` on every jump, and only that).

Loop bounds still narrow a jump: Next/Previous take the loop's stretch
(`next_bookmark_index`/`previous_bookmark_index`,
`utils/bookmarks.py:266-322`), a chapter is joined where the loop starts if the
loop begins part way into it (`widgets/video_block_chapters.py:166-169`), and a
chapter outside the loop is disabled in the menu, never hidden.

## 7. Chapters: how they are read (and what is not observed)

The engine owns the sessions, so the bridge reads on demand:
`Bookmarks.readChapters(sessionId)` → `PlayerSession::chapter_list_json()`
→ the real `mpv_node` `chapter-list` walked exactly like `track-list`
(`engine/real.rs::chapter_list_json_of`, the pattern #7/#17 established) →
`parse_chapter_list_json` (seconds → milliseconds with Python's `round`,
half-to-even; a bad entry costs its own chapter only) → `clean_chapters`.

**No new engine observation was added.** `chapter-list`/`chapter` are not in
the observed set; the shell calls `refreshChapters(cellId, sessionId)` on
`file_loaded` and on its own poll tick. That keeps P1.1's event path untouched,
and the ADR's cost is explicit: a chapter list that changes without a file load
(a rare thing: chapters come from the container) is picked up on the next tick.
The engine additions are **pure insertions** (`chapter_list_json` on the
backend trait with a default, on the real adapter, and on the session); `git
diff --numstat` shows 0 deletions in `engine/`.

## 8. Menus and keys, exactly upstream's

Placement (`params/menu.py:480-511`, `tests/test_menu_bookmarks.py`,
`tests/test_menu_chapters.py`):

- Playback: `… Jump (to)`, **Chapters**, **Bookmarks**, **Loop** — chapters
  immediately before bookmarks, bookmarks immediately before the loop.
- Chapters: `Previous Chapter`, `Next Chapter`, `---`, then the list inline
  (the `Chapter List` title never appears). Items are `timed_title(name or
  Chapter N, start_ms, length)` — name, tab, clock — checked on the chapter the
  video is in, disabled outside the loop.
- Bookmarks: `Add Bookmark`, `Previous Bookmark`, `Next Bookmark`, `Manage
  Bookmarks…`, `---`, then the list inline. A file with no bookmarks keeps the
  four commands and shows no separator and no placeholder row.
- Loop: `Loop`, `Random Loop`, `---`, `Set Loop Start`, `Set Loop End`,
  **`Loop Chapter`**, `Loop Reset` — inserted by `insertLoopChapter`, so #16's
  loop submenu stays the one loop submenu.
- `[ALL] → Playback → Bookmarks`: only `Previous Bookmark [ALL]` and
  `Next Bookmark [ALL]`.
- Playlist Settings: `Edit Playlist Settings`, `---`, `Lists in Playlist`,
  `Bookmarks in Playlist`, `Share Bookmarks`, `---`; both bookmark items are
  there with no video open.

Keys: **no bookmark or chapter action has a default key** (`test_none_come_with_a_key`,
both files); each has `defaultKey: undefined`. All but the two menu generators
(`Bookmark List`, `Chapter List`) can be assigned one through `player/keymap`,
looked up by our id or by upstream's action name, and bound with
`when: "notEditing"` so a typed `n` in the manager's search field types. The
show rules are upstream's `show_if`s: `Add`/`Manage` on "the active video is
seekable", the jumps and the list on "it has bookmarks", the chapter actions on
"it has chapters".

This issue's registry lives in `src/features/bookmarks/bookmarkActions.ts`,
not in `src/runtime/actions.ts`: #20 owns no file under `src/runtime/`, and the
shell merges these descriptors into the menu it builds (§10).

## 9. `OverlayMark` is not `SeekMarkKind` — and where the loop band comes from

Two things are called "marks" upstream and they are unrelated:

- **`OverlayMark`** (`params/static.py`; `models/overlay_marks.py`) is a status
  **badge** drawn over the picture — paused, muted, speed, loop — and
  `playlist/overlay_marks` / `overlay_marks_shown` are the settings that show
  those. They are #12's, not this issue's.
- **`SeekMark`/`SeekMarkKind`** (`models/seek_mark.py`) is what the **bar**
  draws: `CHAPTER` (a start, running to the next), `SEGMENT` (a stretch in its
  own colour), `HIGHLIGHT` (a place), `BOOKMARK` (a place the viewer marked).
  They are drawn whenever the source has them
  (`widgets/video_overlay_elements.py:1670-1787`); upstream has no separate
  setting for the bar's ticks.

So `SeekBarMarks` takes explicit visibility props (`showMarks`,
`showLoopRange`, `showProgressLine`) whose values the shell reads from the
playlist session, and the marks' positions are pure TS
(`markPositions.ts`): a share of the bar clamped to it, a chapter notch omitted
at the bar's very ends, a segment clamped to its own end. The loop's band is
`loopBand` over #16's effective bounds; it is a band on the **bar**, not an
overlay badge, and it is `null` when there is no loop, no length, or no stretch.

The layer is `pointerEvents: "none"` (NSH's `ViewStyle`, the repo's own overlay
precedent): `SeekBarMarks.test.tsx` drags the slider through the band and the
ticks and proves the value still changes.

## 10. Shell integration (documented, not wired here)

`App.tsx` and `src/features/{grid,overlay,loop}` are outside issue #20's file
allowlist, so the wiring is this contract, and every piece it names is exported
from `src/features/bookmarks/index.ts`:

```tsx
// Once the first cell exists:
const bookmarks = createBookmarkController({
  port: createRustBookmarkPort(),          // player-core's `Bookmarks`
  format: createRustBookmarkFormat(),      // one implementation, oracle-tested
  dataDir,                                 // → <dataDir>/bookmarks.json
  cells: () => grid.cellsInOrder(),        // [{ cell, uri }], grid order
  playback: (cellId) => engine.playbackFor(cellId),
  seek: { seekAbsolute: (id, ms, exact) => PlayerEngine.seekAbsolute(id, ms, exact) },
  openFileAndSeek: (uri, ms) => grid.openInNewCellAndSeek(uri, ms),
  settings: { bookmarksShared, overlayLine, overlayMarks },
  persistShared: (shared) => playlistSession.setOverride("playlist/bookmarks_shared", shared),
  onSetLoopRange: (start, end) => loopController.setRange(start, end),
  sessionFor: (cellId) => engine.sessionIdFor(cellId),
  activeCell: () => activeCellStore.id(),
});
bookmarks.attach();

// `file_loaded` and a poll tick:
bookmarks.refreshChapters(cellId, sessionId);

// A `.gpls` open, before `attach`: `initialEntries` = the document's bookmarks;
// a `.gpls` save: `playlistSession.setBookmarks(bookmarks.playlistEntries())`.

// The bar, inside the cell's seek-bar layer:
<SeekBarMarks marks={markPositions(marks, durationMs)} band={loopBand(...)} />;

// The manager, from `Playback → Bookmarks → Manage Bookmarks…`:
<BookmarksDialog ... />;
```

`playlist/bookmarks_shared` is persisted in the **playlist document**
(`PlaylistSettings`, upstream `PlaylistSettings().set`), never through the
global `SettingsStore`: `settings/schema.rs::is_known` does not know the key,
so a global write would be refused — and it is a playlist's setting anyway.

## 11. What is deferred, and why

The owner's temporary rule makes this Mac pure-headless only. Deferred to the
orchestrator's cloud `native-cloud` `workflow_dispatch` run, and **not
fabricated**:

- light and dark screenshots of the manager and of a cell's bar with marks;
- a real windowed run of a chaptered clip;
- native menu popups (the menu trees are asserted directly instead).

The M4 Pro's `cargo test` does prove the parts that need real media: a sparse-key
frame exact bookmark jump, and a real `ffmpeg` chaptered clip's `chapter-list`
through the production reader, with silent window-less sessions.

## 12. Alternatives considered

- **A second `Bookmark` type under `bookmarks/`.** Rejected: the codec's type is
  already upstream-exact, and two types drift.
- **Persist a stable bookmark id in `extra`.** Rejected: upstream's `Bookmark`
  has no such field, and Pydantic would ignore or reject it; identity is the
  time, as upstream's own rules already assume.
- **Native `NSAlert` for the two questions.** Rejected: a real modal panel, and
  untestable headless.
- **Observe `chapter-list` in the engine.** Rejected: #20 must not touch the
  engine's observation path; a poll tick is cheap (a property read per second at
  most) and is the shell's business.
- **Key-frame seeks for bookmarks when the user chose "fast".** Rejected: it is
  the acceptance criterion's own defect (a jump 5 s from the mark).
