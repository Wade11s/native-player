//! Emit `.gpls` files written by **this** codec, for the upstream cross-check.
//!
//! `scripts/parity/check_rust_dumps_in_upstream.py` runs this and then loads
//! every file it wrote with real upstream GridPlayer (`Playlist.parse`) inside
//! an isolated `uv` environment. That proves the direction the golden oracle
//! fixtures cannot: files *we* write are readable by GridPlayer, not just the
//! other way round.
//!
//! ```sh
//! cargo run --example emit_gpls -- /tmp/np-rust-gpls
//! ```
//!
//! Each file is written through the app's own save path
//! ([`PlaylistDocument::save`]), so it is exactly what NativePlayer would put on
//! disk — including the entries it preserves that upstream would have dropped.

use std::path::{Path, PathBuf};

use player_core::playlist::{PlaylistDocument, parse_playlist_text, read_playlist};

/// Copy the fixtures' dummy files into `to`, so relative paths resolve.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a directory");

    for entry in std::fs::read_dir(from).expect("a readable directory") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());

        if entry.metadata().expect("metadata").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).expect("a copied file");
        }
    }
}

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/gpls")
}

/// One fixture's input text, with its `base_dir` substituted.
fn fixture_input(name: &str, base: &Path) -> String {
    let path = fixtures_root().join("cases").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).expect("the fixture is committed");
    let fixture: serde_json::Value = serde_json::from_str(&text).expect("fixture JSON");

    fixture["input_text"]
        .as_str()
        .expect("input_text")
        .replace("${BASE_DIR}", &base.to_string_lossy())
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("np-rust-gpls"));

    let work = out.join("base");
    let _ = std::fs::remove_dir_all(&out);
    copy_tree(&fixtures_root().join("base_files"), &work);

    let mut written: Vec<PathBuf> = Vec::new();

    // 1. The minimal document: no settings, no videos.
    let minimal = parse_playlist_text(r#"{"format": "gridplayer-playlist"}"#, None)
        .expect("the minimal playlist parses");
    written.push(write(&out.join("minimal"), "minimal.gpls", &minimal));

    // 2. A rich playlist: grid state, bookmarks, every selection kind, relative
    //    paths, save flags on.
    let rich = parse_playlist_text(
        &fixture_input("rich_full_relative_paths_save_and_read", &work),
        Some(&work),
    )
    .expect("the rich fixture parses");
    written.push(write(&out.join("rich"), "rich.gpls", &rich));

    // 3. The same, saved somewhere else: relative paths are recomputed.
    written.push(write(&out.join("moved"), "rich.gpls", &rich));

    // 4. A playlist whose file holds keys GridPlayer does not know — the
    //    documented superset. Upstream must ignore them and still load.
    let unknown_keys = format!(
        r#"{{
            "format": "gridplayer-playlist",
            "version": 1,
            "settings": {{"save_paths_relative": true, "future_setting": {{"a": 1}}}},
            "videos": [{{
                "uri": "{}/videos/Clip A.mp4",
                "future_video_field": [1, 2, 3],
                "picture": {{"brightness": 5, "future_picture_field": true}}
            }}]
        }}"#,
        work.display(),
    );
    let unknown = parse_playlist_text(&unknown_keys, Some(&work)).expect("it parses");
    written.push(write(&out.join("unknown-keys"), "unknown.gpls", &unknown));

    // 5. A playlist holding a missing local file and a streaming entry: what a
    //    save must keep, and what GridPlayer must still read.
    let mixed = format!(
        r#"{{
            "format": "gridplayer-playlist",
            "settings": {{"save_paths_relative": true}},
            "videos": [
                {{"uri": "{}/videos/Clip B.mkv"}},
                {{"uri": "{}/videos/gone-for-now.mp4"}},
                {{"uri": "https://example.com/live.m3u8"}}
            ]
        }}"#,
        work.display(),
        work.display(),
    );
    let mixed = parse_playlist_text(&mixed, Some(&work)).expect("it parses");
    written.push(write(&out.join("preserved"), "preserved.gpls", &mixed));

    // 6. Read back one of our own files, to prove the writer's output is also
    //    what the reader expects.
    let reloaded = read_playlist(&written[1]).expect("our own output loads");
    assert_eq!(
        reloaded.playlist.videos.len(),
        rich.playlist.videos.len(),
        "a reload keeps every video",
    );

    println!("{}", out.display());
    for path in &written {
        println!("wrote {}", path.display());
    }
}

/// Save a document and return the file written.
fn write(directory: &Path, name: &str, document: &PlaylistDocument) -> PathBuf {
    std::fs::create_dir_all(directory).expect("the output directory");
    let path = directory.join(name);
    document.save(&path).expect("the playlist saves");
    path
}
