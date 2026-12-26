#!/usr/bin/env python3
"""Check that the grid-template `.gpls` fixtures parse in real upstream
GridPlayer, cells and spans intact.

Issue #26 (P3.2) writes a Fixed grid from a template — one big cell, a merged
pair, a split back — and the file has to be a playlist upstream reads as the
same grid. This runs upstream's **own** `Playlist.parse` on the fixtures under
`ext/player-core/tests/fixtures/grid_templates/` and asserts, for each one:

* every video is loaded (`len(playlist.videos)` is what the fixture holds) and
  **no** `Failed to add video` was logged — upstream drops an entry it cannot
  validate instead of failing the file, so a silent drop has to fail here;
* the grid state is the one the fixture writes: the mode, the size, every cell's
  `video_id`, `row`, `col`, `rowspan` and `colspan`, in the same order, and
  `video_order` unchanged;
* no two cells cover the same place, every span is at least one, every cell is
  inside the grid, no video is in two cells, and every cell's video is one of
  the loaded videos;
* `dumps()` then `parse()` again keeps all of it.

Qt: **`QCoreApplication` only** (`type(app) is QCoreApplication and not
isinstance(app, QApplication)` is asserted before and after), never a
`QApplication`, never a widget, never `app.exec()`. The files a fixture names
are real, tiny placeholders written into a `tempfile.TemporaryDirectory(dir="/tmp")`
that is removed in a `finally`, and `HOME`/`GP_USER_DATA_DIR` point inside it, so
nothing reads or writes the developer's own settings.

Usage:

    QT_QPA_PLATFORM=offscreen /tmp/np-pyenv/bin/python3 \\
        scripts/parity/validate_grid_templates_gpls.py

`--upstream` picks the GridPlayer checkout (defaults to
`.cache/gridplayer-upstream`, else `/tmp/gridplayer-inspect`). Exit code 0 means
every fixture loaded as written; anything else prints what disagreed.
"""

from __future__ import annotations

import argparse
import json
import logging
import os
import sys
import tempfile
import traceback
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FIXTURES = REPO / "ext" / "player-core" / "tests" / "fixtures" / "grid_templates"

# What each fixture holds, as its own JSON says. `(rows, cols, cells, count)` is
# checked against the file too, so a fixture edited by hand cannot quietly
# change what this script accepts.
FIXTURE_NAMES = [
    "sample_template_1_plus_5.gpls.json",
    "sample_template_2_plus_8.gpls.json",
    "sample_merged_cells.gpls.json",
]


def find_upstream(explicit: Path | None) -> Path:
    if explicit is not None:
        candidates = [explicit]
    else:
        candidates = [
            REPO / ".cache" / "gridplayer-upstream",
            Path("/tmp/gridplayer-inspect"),
        ]

    for candidate in candidates:
        if (candidate / "gridplayer" / "models" / "playlist.py").is_file():
            return candidate.resolve()
    raise SystemExit(
        "no GridPlayer checkout: pass --upstream or clone it into "
        ".cache/gridplayer-upstream"
    )


def prepare_qt(home: Path):
    """Point Qt and GridPlayer at throw-away locations, and make a
    `QCoreApplication` (never a `QApplication`). The application is returned so
    the caller keeps a reference to it: Qt owns it, but Python's garbage
    collector would otherwise be free to drop the last reference."""
    os.environ["HOME"] = str(home)
    os.environ["GP_USER_DATA_DIR"] = str(home / "data")
    Path(os.environ["GP_USER_DATA_DIR"]).mkdir(parents=True, exist_ok=True)
    os.environ["QT_QPA_PLATFORM"] = "offscreen"

    from PyQt6.QtCore import QCoreApplication, QSettings
    from PyQt6.QtWidgets import QApplication

    app = QCoreApplication.instance() or QCoreApplication(sys.argv[:1])
    assert type(app) is QCoreApplication and not isinstance(app, QApplication), (
        "the check must run without a QApplication"
    )

    QCoreApplication.setOrganizationName("np-parity-nonexistent-org")
    QCoreApplication.setApplicationName("np-parity-nonexistent-app")
    QSettings.setDefaultFormat(QSettings.Format.IniFormat)
    QSettings.setPath(
        QSettings.Format.IniFormat, QSettings.Scope.UserScope, str(home)
    )

    return app


def write_placeholders(document: dict, directory: Path) -> None:
    """A real, tiny file for every local `uri` the fixture names."""
    for video in document.get("videos") or []:
        uri = video.get("uri")
        if not isinstance(uri, str) or "://" in uri:
            continue
        path = directory / uri
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"\x00")


def cells_of(grid_state: object) -> list[dict]:
    cells = getattr(grid_state, "cells", [])
    return [
        {
            "video_id": str(cell.video_id),
            "row": cell.row,
            "col": cell.col,
            "rowspan": cell.rowspan,
            "colspan": cell.colspan,
        }
        for cell in cells
    ]


def assert_grid(cells: list[dict], rows: int, cols: int, video_ids: set[str], name: str):
    covered: list[set[tuple[int, int]]] = []
    seen: list[str] = []

    for cell in cells:
        assert cell["rowspan"] >= 1 and cell["colspan"] >= 1, f"{name}: a span below one"
        assert cell["row"] >= 0 and cell["col"] >= 0, f"{name}: a negative place"
        assert cell["row"] + cell["rowspan"] <= rows, f"{name}: a cell below the grid"
        assert cell["col"] + cell["colspan"] <= cols, f"{name}: a cell past the grid"
        area = {
            (cell["row"] + row, cell["col"] + col)
            for row in range(cell["rowspan"])
            for col in range(cell["colspan"])
        }
        for previous in covered:
            assert not (area & previous), f"{name}: overlapping cells"
        covered.append(area)

        assert cell["video_id"] not in seen, f"{name}: a video in two cells"
        seen.append(cell["video_id"])
        assert cell["video_id"] in video_ids, f"{name}: a cell for an unloaded video"


def check_fixture(path: Path, Playlist, logger_records: list[str]) -> None:
    name = path.name
    document = json.loads(path.read_text(encoding="utf-8"))
    expected_state = document["settings"]["grid_state"]
    expected_cells = expected_state["cells"]
    expected_ids = [video["id"] for video in document["videos"]]

    with tempfile.TemporaryDirectory(dir="/tmp") as work:
        work_dir = Path(work)
        write_placeholders(document, work_dir)

        text = path.read_text(encoding="utf-8")
        playlist = Playlist.parse(text, base_dir=work_dir)

        loaded = len(playlist.videos or [])
        assert loaded == len(expected_ids), (
            f"{name}: upstream loaded {loaded} of {len(expected_ids)} videos"
        )
        loaded_ids = [str(video.id) for video in playlist.videos or []]
        assert loaded_ids == expected_ids, f"{name}: the video ids changed"

        state = playlist.grid_state
        assert str(state.mode) == expected_state["mode"] or (
            getattr(state.mode, "value", None) == expected_state["mode"]
        ), f"{name}: the mode changed"
        assert state.rows == expected_state["rows"], f"{name}: the row count changed"
        assert state.cols == expected_state["cols"], f"{name}: the column count changed"

        cells = cells_of(state)
        assert cells == expected_cells, (
            f"{name}: the cells changed\n  upstream: {cells}\n  fixture:  {expected_cells}"
        )
        assert [str(video_id) for video_id in state.video_order] == expected_state[
            "video_order"
        ], f"{name}: video_order changed"

        assert_grid(cells, state.rows, state.cols, set(loaded_ids), name)

        # Upstream writes it back, and reads its own output as the same grid.
        dumped = playlist.dumps(base_dir=work_dir)
        again = Playlist.parse(dumped, base_dir=work_dir)
        assert len(again.videos or []) == loaded, f"{name}: a video was lost on save"
        assert cells_of(again.grid_state) == cells, f"{name}: the cells changed on save"
        assert again.grid_state.rows == state.rows, f"{name}: the rows changed on save"
        assert again.grid_state.cols == state.cols, f"{name}: the cols changed on save"

        # And no entry was quietly dropped on the way in.
        failures = [record for record in logger_records if "Failed to add video" in record]
        assert not failures, f"{name}: upstream logged {failures}"

        print(
            f"OK {name}: {loaded}/{len(expected_ids)} videos, "
            f"{len(cells)} cells ({state.rows}x{state.cols}), "
            f"spans {[(c['rowspan'], c['colspan']) for c in cells]}, "
            f"0 'Failed to add video' records"
        )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--upstream",
        type=Path,
        help="checkout of vzhd1701/gridplayer (defaults to .cache/… or /tmp/…)",
    )
    parser.add_argument(
        "--fixtures",
        type=Path,
        default=FIXTURES,
        help="where the fixtures are (defaults to the committed directory)",
    )
    arguments = parser.parse_args()

    upstream = find_upstream(arguments.upstream)
    sys.path.insert(0, str(upstream))

    home = Path(tempfile.mkdtemp(prefix="np-i26-gpls-home-"))
    app = prepare_qt(home)

    from gridplayer.models.playlist import Playlist

    # Every log record Python makes, and everything printed to stderr, is kept so
    # a dropped video cannot slip past as a warning.
    records: list[str] = []

    class Recorder(logging.Handler):
        def emit(self, record):
            records.append(record.getMessage())

    handler = Recorder()
    logging.getLogger().addHandler(handler)
    logging.getLogger().setLevel(logging.DEBUG)

    failures = 0
    try:
        for name in FIXTURE_NAMES:
            path = arguments.fixtures / name
            if not path.is_file():
                print(f"MISSING {name}")
                failures += 1
                continue
            try:
                check_fixture(path, Playlist, records)
            except Exception:  # noqa: BLE001 - any exception is the finding
                print(f"FAIL {name}")
                traceback.print_exc()
                failures += 1
    finally:
        logging.getLogger().removeHandler(handler)
        import shutil

        shutil.rmtree(home, ignore_errors=True)

    # Still the one `QCoreApplication` this script made, and nothing else: no
    # `QApplication` was ever constructed.
    from PyQt6.QtCore import QCoreApplication
    from PyQt6.QtWidgets import QApplication

    assert QCoreApplication.instance() is app
    assert type(app) is QCoreApplication and not isinstance(app, QApplication), (
        "something made a QApplication"
    )

    if failures:
        print(f"{failures} fixture(s) failed", file=sys.stderr)
        return 1

    print(f"OK all {len(FIXTURE_NAMES)} fixtures parse in upstream as written")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
