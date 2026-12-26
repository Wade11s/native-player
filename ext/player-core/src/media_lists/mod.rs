//! Local list files, list order, bookmarks backups and safe Move to Trash
//! (P3.5, issue #29).
//!
//! Four pure pieces and one native call, all of them testable with
//! `cargo test` and none of them needing a window, a panel, mpv or the
//! network:
//!
//! - [`m3u`] — upstream `utils/list_files.py`'s M3U reader and writer, with
//!   the local-only wrapper Issue #29 asks for (network entries counted, local
//!   entries kept in order, missing ones kept and flaggable);
//! - [`order`] — upstream `utils/list_order.py`: name (natural), length,
//!   group, views, published and shuffle, stable and with the same base-folder
//!   naming;
//! - [`delete_policy`] — upstream `player/managers/delete_file.py`'s predicate
//!   and orchestration, with Issue #29's boundary: **the only way a file
//!   leaves is the macOS Trash**, never a permanent delete, never a fallback;
//! - [`bookmarks_io`] — upstream `FileBookmarks` backups, read with upstream's
//!   per-bookmark tolerance;
//! - [`trash_macos`] — the one real operation:
//!   `-[NSFileManager trashItemAtURL:resultingItemURL:error:]`;
//! - [`bridge`] — the `MediaLists` nshm TSX imports.
//!
//! The upstream reference is `vzhd1701/gridplayer` commit
//! `0d395209d6a59a98c64019ab0fbe92d147602f83` (GPL-3.0-or-later), and the
//! behaviour is pinned by the prebuilt oracle
//! `tests/fixtures/library/m3u_delete_oracle.json` (1,012 cases across seven
//! buckets) plus this module's own temp-file tests.

pub mod bookmarks_io;
pub mod bridge;
pub mod delete_policy;
pub mod m3u;
pub mod order;
pub mod trash_macos;

pub use bookmarks_io::{
    BookmarkImport, BookmarkImportError, export_bookmarks_json, file_bookmarks,
    parse_bookmarks_import,
};
pub use bridge::MediaLists;
pub use delete_policy::{
    ASK_BEFORE_DELETE_DEFAULT, DELETE_MODE_DEFAULT, DeleteBlock, DeleteList, DeleteListItem,
    DeleteMode, DeleteSettings, DeleteVideoParams, FlowEvent, GoOnOutcome, PERMANENT_BLOCKED_NOTICE,
    TrashFlowOutcome, TrashFlowPorts, cells_of, execute_trash_flow, go_on_from_deleted,
    is_active_deletable, remove_items_matching,
};
pub use m3u::{
    ListFileError, M3uError, M3uItem, M3uList, M3uLocalList, PROGRESS_EVERY_ITEMS,
    SUPPORTED_LIST_EXT, SUPPORTED_M3U_EXT, URL_ALLOWED_SCHEMES, decode_list_text, entry_uri,
    from_list_item, is_hls_playlist, is_list_file_name, is_list_path, is_strm_file_name, m3u_text,
    next_item_key, one_line, parse_m3u, parse_m3u_local, parse_uri, pure_path, read_m3u_file,
    relative_to, relativize_uri, seconds_of, to_list_item, uri_name,
};
pub use order::{OrderItem, in_order, item_name, list_base, sorted_indices, sorted_items};
pub use trash_macos::move_to_trash;
