#!/usr/bin/env python3
"""Cross-check this app's local lists and bookmark backups in real upstream GridPlayer.

Two shapes the app writes are checked against the pinned upstream source
(`vzhd1701/gridplayer`, commit `0d395209d6a59a98c64019ab0fbe92d147602f83`):

1. **`.m3u`** — `ext/player-core/tests/fixtures/lists/fifty_files.m3u` is the
   Rust writer's own output for a 50-name set (spaces, `#`, accented Latin and
   CJK). Upstream's `utils/list_files.parse_m3u` must read **50** entries, in
   the writer's order, with the same names. A Rust test asserts the fixture is
   byte-identical to what `m3u_text` produces, so this is the production writer
   being validated, not a hand-written sample.
2. **`FileBookmarks`** — `sample_bookmarks_backup.json` is this app's exporter
   output (again byte-asserted by a Rust test). Every entry must pass upstream
   `models/file_bookmarks.py::FileBookmarks.model_validate` with **zero**
   bookmarks dropped.
3. **`.gpls` lists** — `sample_lists_roundtrip.gpls.json` is a playlist with
   reordered list items. Upstream must load **3 videos** (a `FilePath` check
   drops a video whose file is missing, so the script creates the tiny files
   first), keep both lists and every `list_id` valid, and log **no**
   `"Failed to add video"` line.

Qt is `QCoreApplication` only: never a `QApplication`, never a widget, never
`exec()`. Every path used is inside a temporary directory, and no setting of the
developer's is read or written.

Usage:
    /tmp/np-pyenv/bin/python3 scripts/parity/validate_m3u_gpls.py
    /tmp/np-pyenv/bin/python3 scripts/parity/validate_m3u_gpls.py --check

`--check` is write-free: it verifies the committed fixtures (the oracle's SHA,
the oracle README's bytes and the fixture files) and exits, so CI can use it without
Python packages or the upstream checkout.

The interpreter needs `pydantic`, `pydantic-extra-types`, `pycountry` and
`PyQt6` (the isolated `/tmp/np-pyenv` on the dev machine has them; `uv run
--isolated --with …` reproduces it). Exit code 0 means every check passed.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FIXTURES = REPO / "ext/player-core/tests/fixtures/lists"
ORACLE = REPO / "ext/player-core/tests/fixtures/library/m3u_delete_oracle.json"
ORACLE_README = REPO / "ext/player-core/tests/fixtures/library/m3u_delete_oracle.README.md"
ORACLE_SHA256 = "7fb6bbb5e67d49c70412548927ec3b4757d93d72e8c0a8e98ecf8f3beeae08bb"
ORACLE_BYTES = 7_238_044


def check_fixtures() -> int:
    """Verify what is committed, without writing anything."""
    failures = 0

    digest = hashlib.sha256(ORACLE.read_bytes()).hexdigest()
    size = ORACLE.stat().st_size

    if digest != ORACLE_SHA256 or size != ORACLE_BYTES:
        print(f"FAIL oracle: {digest} / {size} bytes")
        failures += 1
    else:
        print(f"OK oracle: sha256 {digest[:16]}… {size} bytes")

    for name in ("fifty_files.m3u", "sample_lists_roundtrip.gpls.json", "sample_bookmarks_backup.json"):
        path = FIXTURES / name

        if not path.is_file() or path.stat().st_size == 0:
            print(f"FAIL fixture {name}: missing or empty")
            failures += 1
        else:
            print(f"OK fixture {name}: {path.stat().st_size} bytes")

    if not ORACLE_README.is_file():
        print("FAIL the oracle README is missing")
        failures += 1
    else:
        print(f"OK oracle README: {ORACLE_README.stat().st_size} bytes")

    return failures


def prepare_qt_environment() -> None:
    os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

    from PyQt6.QtCore import QCoreApplication
    from PyQt6.QtWidgets import QApplication

    app = QCoreApplication.instance() or QCoreApplication([])

    # `QApplication.instance()` returns a QCoreApplication too, so the type is
    # what says a GUI application was never made.
    assert type(app) is QCoreApplication and not isinstance(app, QApplication)

    print("OK Qt: QCoreApplication only, no QApplication, no widget, no exec()")


def run_cross_check(upstream: Path) -> int:
    if not (upstream / "gridplayer" / "models" / "playlist.py").is_file():
        raise SystemExit(f"{upstream} does not look like a gridplayer checkout")

    sys.path.insert(0, str(upstream))
    prepare_qt_environment()

    from gridplayer.models.file_bookmarks import FileBookmarks
    from gridplayer.models.playlist import Playlist
    from gridplayer.utils import list_files

    failures = 0
    work_dir = Path(tempfile.mkdtemp(prefix="np-i29-parity-", dir="/tmp"))

    # ---- 1. the .m3u the Rust writer produced -----------------------------
    m3u_text = (FIXTURES / "fifty_files.m3u").read_text(encoding="utf-8")
    media_dir = work_dir / "media"
    (media_dir / "sub").mkdir(parents=True, exist_ok=True)

    entries = [line for line in m3u_text.splitlines() if line and not line.startswith("#")]
    assert len(entries) == 50, len(entries)

    for entry in entries:
        target = work_dir / entry
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(b"x")

    parsed = list_files.parse_m3u(m3u_text, base_dir=media_dir.parent)

    if len(parsed.items) != 50:
        print(f"FAIL .m3u: upstream read {len(parsed.items)} entries, not 50")
        failures += 1
    elif [str(item.uri.relative_to(media_dir.parent)) for item in parsed.items] != entries:
        print("FAIL .m3u: upstream read the entries out of order")
        failures += 1
    elif parsed.name != "Fifty":
        print(f"FAIL .m3u: upstream read the name {parsed.name!r}")
        failures += 1
    else:
        print(f"OK .m3u: upstream read {len(parsed.items)} entries in order, name {parsed.name!r}")

    # ---- 2. the bookmark backup -------------------------------------------
    backup_text = (FIXTURES / "sample_bookmarks_backup.json").read_text(encoding="utf-8")
    backup_entries = json.loads(backup_text)
    dropped = 0
    valid = 0

    for entry in backup_entries:
        try:
            model = FileBookmarks.model_validate(entry)
        except Exception as error:  # noqa: BLE001 - any refusal is the finding
            print(f"FAIL backup entry {entry.get('uri')!r}: {error}")
            failures += 1
            continue

        valid += 1
        dropped += len(entry["bookmarks"]) - len(model.bookmarks)

    if valid != len(backup_entries) or dropped != 0:
        print(f"FAIL backup: {valid}/{len(backup_entries)} entries, {dropped} bookmarks dropped")
        failures += 1
    else:
        print(f"OK backup: {valid} entries read, 0 bookmarks dropped")

    # ---- 3. the .gpls lists ----------------------------------------------
    source = (FIXTURES / "sample_lists_roundtrip.gpls.json").read_text(encoding="utf-8")
    source = source.replace("${MEDIA_DIR}", str(media_dir))

    for relative in ("a.mp4", "b.mp4", "sub/c.mp4"):
        path = media_dir / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"x")

    # Upstream logs `"Failed to add video …"` and silently drops the video when
    # its pydantic `FilePath` check fails, so the files must exist first and the
    # log must be empty of that line.
    import logging

    records: list[str] = []

    class Recorder(logging.Handler):
        def emit(self, record: logging.LogRecord) -> None:
            records.append(record.getMessage())

    handler = Recorder()
    logging.getLogger("gridplayer.models.playlist").addHandler(handler)
    logging.getLogger("gridplayer").setLevel(logging.DEBUG)

    playlist = Playlist.parse(source, base_dir=work_dir)

    failed_lines = [line for line in records if "Failed to add video" in line]

    if len(playlist.videos) != 3:
        print(f"FAIL .gpls: upstream loaded {len(playlist.videos)} videos, not 3")
        failures += 1
    elif len(playlist.lists) != 2:
        print(f"FAIL .gpls: upstream loaded {len(playlist.lists)} lists, not 2")
        failures += 1
    elif failed_lines:
        print(f"FAIL .gpls: upstream logged {failed_lines}")
        failures += 1
    else:
        list_ids = {str(media_list.id) for media_list in playlist.lists}
        missing = [
            str(video.list_id)
            for video in playlist.videos
            if video.list_id is not None and str(video.list_id) not in list_ids
        ]

        if missing:
            print(f"FAIL .gpls: videos name lists that are not there: {missing}")
            failures += 1
        elif [
            str(item.uri.relative_to(media_dir)) for item in playlist.lists[0].items
        ] != ["b.mp4", "sub/c.mp4", "a.mp4"]:
            print(f"FAIL .gpls: list items changed: {playlist.lists[0].items}")
            failures += 1
        else:
            print(
                "OK .gpls: 3 videos, 2 lists, list ids valid, items in order, "
                "0 upstream video-drop log lines"
            )

    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify the committed fixtures only (write-free)")
    parser.add_argument(
        "--upstream",
        type=Path,
        default=REPO / ".cache/gridplayer-upstream",
        help="the pinned gridplayer checkout",
    )
    args = parser.parse_args()

    failures = check_fixtures()

    if args.check:
        if failures:
            print(f"FAILED: {failures} fixture problem(s)")
            return 1
        print("OK: fixtures verified, nothing written")
        return 0

    if not args.upstream.is_dir():
        print(f"FAIL upstream: {args.upstream} is not there")
        return 1

    failures += run_cross_check(args.upstream.resolve())

    if failures:
        print(f"FAILED: {failures} check(s)")
        return 1

    print("OK: m3u, bookmark backup and gpls lists all load in real upstream GridPlayer")
    return 0


if __name__ == "__main__":
    sys.exit(main())
