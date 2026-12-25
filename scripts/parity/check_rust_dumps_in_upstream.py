#!/usr/bin/env python3
"""Check that **Rust-written** `.gpls` files parse in real upstream GridPlayer.

The golden oracle fixtures prove one direction: upstream's output loads here.
This proves the other: our output loads there. It writes a handful of playlists
through the app's own save path (`cargo run --example emit_gpls`) and then runs
upstream's `Playlist.parse` / `Playlist.dumps` on them — in an isolated
environment, so nothing touches the developer's real settings.

Usage:

    PYTHONPATH=/path/to/gridplayer-checkout \\
    uv run --isolated \\
        --with 'pydantic>=2.12.5,<3' --with 'pydantic-extra-types>=2.10.6,<3' \\
        --with 'pycountry>=24.6.1' --with 'PyQt6==6.12.1' \\
        scripts/parity/check_rust_dumps_in_upstream.py \\
        --upstream /path/to/gridplayer-checkout

The upstream checkout must be the pinned commit in `scripts/parity/baseline.json`
(or `.cache/gridplayer-upstream` on a dev machine). `--work-dir` lets a caller
keep the emitted files for inspection; by default a temp directory is used.

Exit code 0 means every Rust-written file loaded with **no** `ValidationError`
and its video count matched what was written. A non-zero exit prints the
traceback of the first file that failed.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
import traceback
from pathlib import Path

# How many videos **upstream** is expected to load from each file we write.
# `preserved/preserved.gpls` is written with three entries (an existing file, a
# missing one, a streaming one) and upstream loads two: it drops the missing
# local file that is on no list. Our file keeping all three is the documented
# no-data-loss superset (SPEC §6.7) — upstream reading two of them is exactly
# the upstream behaviour we expect.
EXPECTED_UPSTREAM_VIDEOS = {
    "minimal/minimal.gpls": 0,
    "rich/rich.gpls": 3,
    "moved/rich.gpls": 3,
    "unknown-keys/unknown.gpls": 1,
    "preserved/preserved.gpls": 2,
}

# What upstream is expected to do with each file after loading it.
EXPECTED_NOTES = {
    "minimal/minimal.gpls": "an empty playlist",
    "rich/rich.gpls": "grid state, bookmarks, every selection kind",
    "moved/rich.gpls": "the same playlist saved into another directory",
    "unknown-keys/unknown.gpls": "keys GridPlayer does not know (ignored by it)",
    "preserved/preserved.gpls": "a missing local file and a streaming entry",
}


def prepare_qt_environment() -> str:
    """Point Qt and GridPlayer at throw-away locations (never the user's)."""
    tmp_home = tempfile.mkdtemp(prefix="np-rust-gpls-home-")
    os.environ["HOME"] = tmp_home
    os.environ["GP_USER_DATA_DIR"] = os.path.join(tmp_home, "data")
    os.makedirs(os.environ["GP_USER_DATA_DIR"], exist_ok=True)
    os.environ["QT_QPA_PLATFORM"] = "offscreen"

    from PyQt6.QtCore import QCoreApplication, QSettings

    QCoreApplication([])
    QCoreApplication.setOrganizationName("np-parity-nonexistent-org")
    QCoreApplication.setApplicationName("np-parity-nonexistent-app")
    QSettings.setDefaultFormat(QSettings.Format.IniFormat)
    QSettings.setPath(QSettings.Format.IniFormat, QSettings.Scope.UserScope, tmp_home)

    return tmp_home


def emit_rust_playlists(repo_root: Path, work_dir: Path, cargo_home: str) -> Path:
    """Write the Rust-serialized playlists through `emit_gpls`.

    `cargo_home` is the caller's real `HOME`: the isolated `HOME` this script
    sets for GridPlayer must not hide cargo's registry from `cargo run`.
    """
    manifest = repo_root / "ext" / "player-core" / "Cargo.toml"
    if not manifest.is_file():
        raise SystemExit(f"{manifest} is missing: run this from the repository")

    environment = dict(os.environ)
    environment["HOME"] = cargo_home

    completed = subprocess.run(
        ["cargo", "run", "--quiet", "--example", "emit_gpls", "--", str(work_dir)],
        cwd=manifest.parent,
        check=False,
        capture_output=True,
        text=True,
        env=environment,
    )

    if completed.returncode != 0:
        raise SystemExit(
            f"cargo run --example emit_gpls failed ({completed.returncode}):\n"
            f"{completed.stdout}\n{completed.stderr}"
        )

    return work_dir


def numeric_equal(left: object, right: object) -> bool:
    """`1.0` and `1` are the same number, as they are in the `dumps` output."""
    if isinstance(left, (int, float)) and isinstance(right, (int, float)):
        return abs(float(left) - float(right)) < 1e-9
    return left == right


def compare(ours: object, theirs: object, path: str = "") -> list[str]:
    """Differences between two JSON values, as human-readable lines.

    Only what *upstream* writes is checked: a key it drops (Pydantic
    `extra="ignore"`) may still be in our file, and that is the superset we
    promise, not a difference. A value that differs, a length that differs, or
    anything upstream wrote and we did not is a difference.
    """
    problems: list[str] = []

    if isinstance(theirs, dict):
        if not isinstance(ours, dict):
            return [f"{path}: ours is no object"]
        for key, value in theirs.items():
            if key not in ours:
                problems.append(f"{path}.{key}: upstream wrote it, we did not")
            else:
                problems.extend(compare(ours[key], value, f"{path}.{key}"))
    elif isinstance(theirs, list):
        if not isinstance(ours, list):
            return [f"{path}: ours is no array"]
        if len(ours) != len(theirs):
            problems.append(f"{path}: length {len(ours)} != {len(theirs)}")
        for index, (left, right) in enumerate(zip(ours, theirs)):
            problems.extend(compare(left, right, f"{path}[{index}]"))
    elif not numeric_equal(ours, theirs):
        problems.append(f"{path}: {ours!r} != {theirs!r}")

    return problems


def compare_without_videos(ours: dict, theirs: dict) -> list[str]:
    """Compare the document around the `videos` array."""
    ours_rest = {key: value for key, value in ours.items() if key != "videos"}
    theirs_rest = {key: value for key, value in theirs.items() if key != "videos"}

    return compare(ours_rest, theirs_rest)


def compare_videos(ours: list, theirs: list) -> list[str]:
    """Compare the videos upstream kept against ours, matched by uri."""
    by_uri = {video.get("uri"): video for video in ours}
    problems: list[str] = []

    for video in theirs:
        uri = video.get("uri")
        our_video = by_uri.get(uri)
        if our_video is None:
            problems.append(f".videos[{uri}]: upstream wrote it, we did not")
            continue
        problems.extend(compare(our_video, video, f".videos[{uri}]"))

    return problems


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--upstream",
        type=Path,
        required=True,
        help="checkout of vzhd1701/gridplayer at the pinned commit",
    )
    parser.add_argument(
        "--repo",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="NativePlayer checkout (defaults to this script's repository)",
    )
    parser.add_argument(
        "--work-dir",
        type=Path,
        help="where to write the Rust-emitted playlists (kept for inspection)",
    )
    args = parser.parse_args()

    upstream = args.upstream.resolve()
    if not (upstream / "gridplayer" / "models" / "playlist.py").is_file():
        raise SystemExit(f"{upstream} does not look like a gridplayer checkout")

    cargo_home = os.environ.get("HOME", "")
    sys.path.insert(0, str(upstream))
    prepare_qt_environment()

    from gridplayer.models.playlist import Playlist

    work_dir = args.work_dir or Path(tempfile.mkdtemp(prefix="np-rust-gpls-"))
    work_dir.mkdir(parents=True, exist_ok=True)
    emit_rust_playlists(args.repo.resolve(), work_dir, cargo_home)

    failures = 0
    checked = 0

    for relative, expected_count in EXPECTED_UPSTREAM_VIDEOS.items():
        path = work_dir / relative
        if not path.is_file():
            print(f"MISSING {relative}: emit_gpls did not write it")
            failures += 1
            continue

        ours_text = path.read_text(encoding="utf-8")

        try:
            playlist = Playlist.parse(ours_text, base_dir=path.parent)
        except Exception:  # noqa: BLE001 - any exception is the finding
            print(f"FAIL {relative}: upstream refused it")
            traceback.print_exc()
            failures += 1
            continue

        loaded = len(playlist.videos or [])

        if loaded != expected_count:
            print(
                f"FAIL {relative}: upstream loaded {loaded} videos, "
                f"we wrote {expected_count}"
            )
            failures += 1
            continue

        # Upstream must be able to write it back, and its own output must say
        # the same thing about the videos it kept.
        try:
            theirs = json.loads(playlist.dumps(base_dir=path.parent))
        except Exception:  # noqa: BLE001
            print(f"FAIL {relative}: upstream could not dump what it loaded")
            traceback.print_exc()
            failures += 1
            continue

        ours = json.loads(ours_text)

        if set(ours) - set(theirs):
            print(
                f"FAIL {relative}: keys upstream does not write: "
                f"{sorted(set(ours) - set(theirs))}"
            )
            failures += 1
            continue

        # Upstream ignores unknown keys, so its dump is a subset of ours; the
        # videos and settings it does write must match ours exactly. Videos are
        # matched by uri: our file may hold entries upstream dropped (a missing
        # local file), and their positions then differ.
        problems = compare_without_videos(ours, theirs)
        problems.extend(compare_videos(ours.get("videos", []), theirs.get("videos", [])))

        if problems:
            print(f"FAIL {relative}: upstream's re-dump differs from ours")
            for problem in problems[:20]:
                print(f"  {problem}")
            failures += 1
            continue

        checked += 1
        print(
            f"OK   {relative}: {loaded} videos, no ValidationError "
            f"({EXPECTED_NOTES.get(relative, '')})"
        )

    print()
    print(f"cross-checked {checked}/{len(EXPECTED_UPSTREAM_VIDEOS)} Rust-written files")
    print(f"work dir: {work_dir}")

    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
