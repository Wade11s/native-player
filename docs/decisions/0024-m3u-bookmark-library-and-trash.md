# ADR 0024 — Bookmark library, local `.m3u` lists, the cell playlist view, and Move to Trash

- **Status**: accepted
- **Issue**: #29 (`P3.5`)
- **Upstream**: `vzhd1701/gridplayer` at commit
  `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later); every citation
  below is against that commit, read in `.cache/gridplayer-upstream`.
- **Depends on**: #7 (engine), #8 (`.gpls` codec), #9 (local intake and list
  navigation), #13 (actions/menus/keymap), #15 (settings store), #20 (bookmarks,
  chapters and the registry this feature's manager composes).
- **Oracle**: `ext/player-core/tests/fixtures/library/m3u_delete_oracle.json`
  (1,012 cases, SHA-256 `7fb6bbb5e67d49c70412548927ec3b4757d93d72e8c0a8e98ecf8f3beeae08bb`,
  7,238,044 bytes) plus the README beside it.

## 1. The problem and its four questions

Issue #29 rounds out local media organization with four pieces, and each had a
question that upstream answers somewhere unexpected:

1. **The bookmark library manager** — scopes, search, sort, rename, bulk
   delete, a `FileBookmarks` backup, and `Open & Play Bookmark` across files.
   *Whose bookmarks are these?* P2.5's registry owns them (the playlist plus a
   global per-file library); this feature is a **view** over its rows, so the
   manager never owns state of its own beyond the scope, the search, the sort
   and the selection set.
2. **Local `.m3u` / `.m3u8`** — import and export, local paths only.
   *What is a list entry?* Upstream `utils/list_files.py` answers in full: tags
   that belong to the next entry, `file:` URLs percent-decoded, paths resolved
   against the list's folder, and HLS playlists refused as not-a-list. Ported
   verbatim; the local-only wrapper is this issue's.
3. **The per-cell playlist view** — a virtualized 5,000-item list with play,
   remove, reveal and order controls. *Where does a cell's place live?*
   Upstream's `list_index` on its `MediaList`, which means a removal has to move
   the index atomically.
4. **Move to Trash** — the one destructive action in the product.
   *What is upstream's behaviour, and where does this app stop?* Upstream can
   delete permanently; Issue #29 forbids that, and this ADR records exactly how
   the refusal is implemented so nothing can drift back.

## 2. Upstream truths, verified rather than assumed

Read out of the pinned upstream source before any code was written:

- **`DeleteMode` has exactly two values**: `"trash"` and `"permanent"`
  (`params/static.py:562`, `AutoName` lowercase). **There is no `"disabled"`
  value.** The settings defaults are `player/delete_mode = "trash"` and
  `player/ask_before_delete = true` (`settings.py:107-108`).
  Issue #29's phrase "the disabled value" therefore does **not** mean a third
  enum value: upstream disables the action through the **predicate**.
- **One predicate disables all three surfaces.** `Delete File` carries
  `show_if: "is_active_deletable"` (`params/actions.py:1853`) and
  `cmd_delete_active_file` starts with `if not self.is_active_deletable():
  return`, so the File menu, the context menu and a keyboard shortcut all obey
  the same rule. The predicate is false when a delete is in flight, when there
  is no active cell, no `video_params`, a non-local entry, `read_as_list`, or a
  list file/folder (`player/managers/delete_file.py:39-56`,
  `utils/list_files.py:99-115`).
- **There is no default shortcut.** `Delete File` in `params/actions.py:1849-1854`
  has `title`, `icon: "trash"`, `func` and `show_if` — and **no `"key"`**. This
  app keeps that fact (`defaultKey: null`) and lets a viewer bind one through
  `player/keymap` rather than inventing a shortcut that would collide with
  play/pause.
- **`SUPPORTED_LIST_EXT` is `{m3u, m3u8, pls, xspf}`** (`params/extensions.py:212-218`):
  `.gpls` (this app's playlist) and `.strm` (a link file) are **not** list
  files. The oracle's `list_file_name_cases` pins the twelve answers.
- **The button label.** Upstream's confirmation verb is `Delete` and its title
  `Delete File`; Issue #29 asks for `Move to Trash`, which is what this app says
  (the truth of what happens) in the File menu, the context menu and the alert's
  destructive action. The upstream title is kept as data
  (`DELETE_FILE_UPSTREAM_TITLE`) so a future translation pass can match it.
- **`in_order` keeps the first bookmark at a place**: upstream fills
  `{time_ms: bookmark for bookmark in reversed(bookmarks)}`, so the first in the
  list wins; a later duplicate never replaces it.
- **A `.m3u` round trip is not lossless for `0`**: `m3u_text` writes
  `round(duration_ms / 1000)`, so `0` is `#EXTINF:0`, and `_seconds_ms` reads
  `<= 0` as `None`. The oracle's `roundtrip_items` captures that difference, and
  the replay asserts it rather than smoothing it over.
- **Python's rounding is half-to-even**, for both the parser
  (`round(seconds * 1000)`) and the writer (`round(duration_ms / 1000)`); the
  Rust port uses `f64::round_ties_even`, which is exact for the millisecond
  fractions a list can carry (`.5`, `.25`, `.75` are exact in binary).

## 3. The safety boundary: the Trash is the only door

**Issue #29 out-of-scope: "Permanently bypassing macOS Trash (no `rm` / unlink
user files)."** Upstream's `_delete` falls back to `path.unlink()` when
`player/delete_mode == "permanent"` and, after a failed move, offers "Delete
Permanently". **This app does neither.** Concretely:

1. **The only removal API** is
   `-[NSFileManager trashItemAtURL:resultingItemURL:error:]`
   (`src/media_lists/trash_macos.rs`), the same call Finder's *Move to Trash*
   uses, so Put Back restores the file. It runs in an autorelease pool and
   returns the system's `NSError.localizedDescription` on failure. The
   `objc2`/`objc2-foundation` bindings are the crate's existing pinned
   dependencies (`NSFileManager`, `NSURL`, `NSError` are default features), so
   **no `Cargo.toml` change** was needed.
2. **`permanent` is refused**, not honoured: `execute_trash_flow` returns
   before releasing anything, with the notice
   *"Permanent deletion is disabled in NativePlayer. Set delete mode to Trash
   to move files to the macOS Trash."* (exact string, tested). The UI shows the
   mode control as Trash (the only acting mode) and disables the action while a
   stored `permanent` value is in the settings, explaining why.
3. **A failed move reloads, never deletes**: the released cells reload (the
   oracle's `reload` events), the lists are untouched, and the notice carries
   the file's name and the system's reason.
4. **A guard test reads the production sources.** `no_production_source_deletes_a_file`
   scans every non-comment line of `src/media_lists/*.rs` and fails on
   `remove_file`, `unlink(`, `removeItemAtURL`, `removeItemAtPath`,
   `fs::remove`, `remove_dir_all`. A matching guard scans
   `src/features/libraryTools/*` for the same, so the UI cannot grow a delete
   either.
5. **The bookmarks are kept.** Put Back restores the video *with its marks*, so
   the flow never calls the bookmark store; the replay asserts the bookmark
   port's call count stays zero in all 444 cases.
6. **The real move is proved locally, safely**: `media_lists_trash_real.rs`
   trashes one uniquely named file in a `/tmp` temp dir, asserts the returned
   URL is under `.Trash` with the same bytes, then **immediately Put Backs that
   exact URL** and asserts the content is identical and the Trash no longer
   holds it. Nothing enumerates the Trash and no other item is touched.

### 3.1 The order: release before move, then go on

Upstream's reason is APFS: a decoder reading a file while it moves can fail
mid-move. The production flow therefore releases every cell with the file
(by `file_key`, including a cell whose `.strm` link points at it) **before**
asking the OS to move it, then, on success, advances each as Next from the
deleted item's place (closing a cell with nothing left, `can_reopen: false`) and
takes every occurrence of the file off every list. The replay asserts the exact
ordered event list (`release…` then `go_on…` or `reload…`) for all 444 cases.

### 3.2 The stale-cell guard

`go_on_from_deleted` carries upstream's `_deleted_key` idea as a pure rule: if
the cell loaded another file between the release and the move completing, the
step is a no-op (`GoOnOutcome::Stale`). Rust units test next/middle/last/empty/
stale, and the UI's `cellPlaylist` removal has the same shape for its index.

## 4. The bookmark library manager

**Composition, not modification.** `src/features/bookmarks/**` and
`ext/player-core/src/bookmarks/**` are unchanged (0 diff): the manager imports
P2.5's `BookmarkRow`, `BookmarkStorePort`, `BookmarkNameDialog` and format port
from `src/features/bookmarks/index.ts`, and its own modules add the scopes, the
search, the sorts, the selection set, the delete confirmation and the backup
shape.

Decisions worth naming:

- **The four scopes** are file sets: `current_file` is the active cell's file,
  `open_videos` every open cell's file, `all_library` everything the registry
  holds, `playlist` the files the playlist already names. All compare by
  `file_key` (`posixpath.normpath`, which is what upstream's `file_key` reduces
  to on macOS, where `normcase` is the identity).
- **The selection lives in a top-level `Set`**, keyed by `fileKey:timeMs`; NSH's
  `List` recycles cells, so a row may not own a signal. A rename keeps the key
  (the identity is the place, not the label).
- **Delete is scoped and counted.** With nothing checked it acts on the whole
  scope; the alert names the count and the scope ("Delete 3 bookmarks from
  Current File?") and its confirm is `Delete Bookmarks` (a metadata delete, not
  a file one — no trash is involved here). `outcome.confirmed === true` is the
  only acceptance; Cancel and Escape both leave the store untouched.
- **The backup is upstream's `FileBookmarks` shape**, field for field:
  `[{"uri", "cell": null | "<uuid>", "bookmarks": [{"time_ms", "name",
  "color"}]}]`. A bad colour degrades to `null`; a bad bookmark is dropped alone;
  a top-level non-array is a clean error; entries are sorted with one per place,
  first wins. The Rust half (`media_lists/bookmarks_io.rs`) and the TS half
  (`libraryRows.ts`) implement the same rules and are cross-checked against real
  upstream `FileBookmarks.model_validate` by `scripts/parity/validate_m3u_gpls.py`.
- **`Open & Play Bookmark`** seeks exactly (`exact: true`) when the file is
  open, and otherwise loads it into the Active Cell and records a pending seek
  guarded by a **per-cell generation counter and the expected `file_key`**
  (`libraryTools/pendingSeek.ts`). A second load in that cell bumps the
  generation and a late load event for the first file seeks nothing. The
  intended cell and an explicit `"new_cell"` choice are the shell's parameter;
  the guard is the same.

## 5. Local `.m3u` / `.m3u8`

- **Parsing and writing are Rust**, in `media_lists/m3u.rs`, ported from
  `utils/list_files.py` line by line and pinned by the oracle's 135 parse and
  188 export cases (plus 6 `relativize_uri`). No `.pls`/`.xspf` work is included:
  Issue #29 lists them as an optional stretch, and cutting them cleanly is
  better than half-porting two more grammars.
- **The local-only wrapper** keeps local entries in order, **keeps missing
  ones** (flagged, never stripped — an unplugged drive must not shorten a list),
  and counts the links it leaves out with the exact notice
  `"<N> network URLs skipped"`. The 3-local + 2-`https` acceptance case is
  asserted in Rust, in the controller and on the mounted dialog.
- **Export is relative to the `.m3u`'s own folder** when the paths are under it,
  so moving the list and the media together keeps it working: the 50-file test
  writes names with spaces, `#` and non-ASCII characters, moves the folder, and
  re-imports every one in order.
- **The labels say what each format keeps**: `Export .m3u (paths & order only —
  loops, volume, layout and bookmarks are not saved)` beside `Save .gpls (full
  fidelity: layout, loops, volume, aspect and bookmarks)`. Both strings are
  tested, because the difference is the whole reason `.gpls` exists.
- **No native panel in any test**: the controller takes a `PanelPort` and a
  `FileTextPort`, and every test supplies memory ones. Production adapters use
  #6's `Panel` and a Rust text-file bridge.

## 6. The per-cell playlist view

- **Virtualized `List` only** (`each`, `item()`, `keyExtractor`; never `Each`
  over the items). Rows carry their **original** number, computed before the
  search, so a filtered view still says `#0117`. The 5,000-item test counts the
  `#NNNN` texts in the accessibility tree: a window of rows, well under 500,
  with the first present and the last absent.
- **Remove from List is list-only**, and says so: *"Removes from playlist list
  only — does not delete the file on disk."* The view has no file API at all
  (asserted by listing its ports and by the source guard), and a linked list's
  removal would be recorded through `with_removed` semantics by the caller that
  owns the source.
- **`list_index` is remapped atomically**: items before the cell's place move it
  down; removing the current item lands on the one that took its place, else the
  new last, else nothing. Every edge is unit-tested.
- **Order controls** are upstream's `ListSort` values (name, length, group,
  views, published, shuffle) plus `Original Order` (a snapshot of the item keys
  at load) and a Reverse toggle. The Rust `sort_list_items` is the one
  implementation of the orders and is oracle-pinned (72 cases).
- **Reveal in Finder is an injected callback** (`onRevealInFinder`), so no
  `open -R` or `NSWorkspace` call exists in this repository's test path. The
  shell supplies it; the integration snippet is in `index.ts`'s header.
- **`.gpls` round trip** uses the existing codec (`PlaylistDocument::parse_text`
  / `.dumps`), unchanged (0 diff): a document with reordered and removed list
  items re-parses with the same `lists`, `id`s and `list_index` references, both
  in Rust and through real upstream `Playlist.parse()` in the parity script.

## 7. Settings

Two keys are added to `settings/schema.rs`, exactly four lines, no deletions:

- `player/delete_mode` default `"trash"`, constrained to `trash`/`permanent`;
- `player/ask_before_delete` default `true`, `Kind::Bool`.

The playlist's list keys (`playlist/list_view`, `playlist/list_update`, …) were
already in `play_defaults()` from #15 and are not repeated.

## 8. Deferred to the cloud native VM (not run locally)

Under the repository's temporary local headless-only rule, these need a real
macOS host window and are **not yet run**:

- light/dark screenshots of the Bookmark Library dialog, the Cell Playlist
  dialog and the Move to Trash alert;
- a real Finder drag-and-drop of a `.m3u` onto the window, and the native
  Open/Save panels' visual check;
- an actual Finder *Reveal* launch, and a Put Back performed in Finder by hand
  (the Put Back itself is verified locally through `NSFileManager.moveItemAtURL`).
