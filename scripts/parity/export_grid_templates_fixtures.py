#!/usr/bin/env python3
"""Write the `.gpls` grid-template fixtures, or check that they are current.

Issue #26 (P3.2) needs the templates and the merged/split cells proved in both
directions: the app writes them and upstream GridPlayer reads them. These three
fixtures are the app's side of that — a `1 + 5` grid, a `2 + 8` grid, and a
grid whose cells were merged by hand — in the `.gpls` JSON upstream parses.

Usage:

    python3 scripts/parity/export_grid_templates_fixtures.py            # write
    python3 scripts/parity/export_grid_templates_fixtures.py --check    # fail if stale

`--check` writes nothing: it compares the files on disk with what this script
would write, byte for byte, and exits non-zero on any difference. It needs
neither Python packages nor Qt — the fixture is plain JSON, and upstream's own
reading of it is `scripts/parity/validate_grid_templates_gpls.py`'s job.

The video ids are UUID4s on purpose: upstream's `Video.id` is a `UUID4`, and its
`Playlist.parse` drops an entry it cannot validate (logging `Failed to add
video`) instead of failing the file.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FIXTURES = REPO / "ext" / "player-core" / "tests" / "fixtures" / "grid_templates"

# `20000000-0000-4000-8000-00000000000N`: a UUID4 with a readable prefix.
IDS = [f"20000000-0000-4000-8000-{index:012d}" for index in range(1, 11)]


def video(index: int) -> dict:
    """One video entry: an id and a file name (the fixtures are read with the
    temporary directory that holds matching files as their `base_dir`)."""
    letter = chr(ord("a") + index)
    return {"id": IDS[index], "uri": f"clip-{letter}.mp4"}


def cell(video_index: int, row: int, col: int, rowspan: int = 1, colspan: int = 1) -> dict:
    return {
        "video_id": IDS[video_index],
        "row": row,
        "col": col,
        "rowspan": rowspan,
        "colspan": colspan,
    }


def playlist(mode: str, rows: int, cols: int, cells: list[dict], count: int) -> dict:
    """A `.gpls` document: the grid state and the videos it places."""
    return {
        "format": "gridplayer-playlist",
        "version": 1,
        "settings": {
            "grid_state": {
                "mode": mode,
                "is_fit": True,
                "is_match_shapes": True,
                "rows": rows,
                "cols": cols,
                "preallocate": False,
                "cells": cells,
                "video_order": [entry["video_id"] for entry in cells],
            }
        },
        "videos": [video(index) for index in range(count)],
    }


# `1 + 5`: one 2x2 cell and five single ones (upstream's `GRID_TEMPLATES`).
ONE_PLUS_FIVE = playlist(
    "fixed",
    3,
    3,
    [
        cell(0, 0, 0, 2, 2),
        cell(1, 0, 2),
        cell(2, 1, 2),
        cell(3, 2, 0),
        cell(4, 2, 1),
        cell(5, 2, 2),
    ],
    6,
)

# `2 + 8`: two 2x2 cells across the top of a 4x4 grid and six single ones.
TWO_PLUS_EIGHT = playlist(
    "fixed",
    4,
    4,
    [
        cell(0, 0, 0, 2, 2),
        cell(1, 0, 2, 2, 2),
        cell(2, 2, 0),
        cell(3, 2, 1),
        cell(4, 2, 2),
        cell(5, 2, 3),
        cell(6, 3, 0),
        cell(7, 3, 1),
    ],
    8,
)

# Cells merged by hand: a 2x2 and a 2x1 (the 2x1 is what a Merge Down produces),
# then three single cells.
MERGED_CELLS = playlist(
    "fixed",
    3,
    3,
    [
        cell(0, 0, 0, 2, 2),
        cell(1, 0, 2, 2, 1),
        cell(2, 2, 0),
        cell(3, 2, 1),
        cell(4, 2, 2),
    ],
    5,
)

FIXTURES_TO_WRITE = {
    "sample_template_1_plus_5.gpls.json": ONE_PLUS_FIVE,
    "sample_template_2_plus_8.gpls.json": TWO_PLUS_EIGHT,
    "sample_merged_cells.gpls.json": MERGED_CELLS,
}


def rendered(document: dict) -> str:
    return json.dumps(document, indent=2, ensure_ascii=False) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="write nothing; exit non-zero when a fixture is stale",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=FIXTURES,
        help="where the fixtures live (defaults to the committed directory)",
    )
    arguments = parser.parse_args()

    stale = 0
    for name, document in FIXTURES_TO_WRITE.items():
        path = arguments.out / name
        text = rendered(document)

        if arguments.check:
            if not path.is_file():
                print(f"STALE {name}: missing")
                stale += 1
                continue
            if path.read_text(encoding="utf-8") != text:
                print(f"STALE {name}: not what this script writes")
                stale += 1
                continue
            print(f"OK {name}")
            continue

        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        print(f"wrote {name} ({len(text.encode('utf-8'))} bytes)")

    if arguments.check and stale:
        print(f"{stale} fixture(s) are stale: run without --check", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
