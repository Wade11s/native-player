#!/usr/bin/env python3
"""Free Tiles, Mosaic and Fit Shapes parity harness (P3.1, issue #25).

Two jobs, both read-only on the repository:

1. ``--check`` (the default) verifies the committed golden oracle:
   its SHA-256, its byte size, the upstream commit it was generated from, and
   every bucket count issue #25 accepts on. Exit 0 means the fixture is exactly
   the one the port was proved against.

2. ``--validate-gpls`` runs the committed ``.gpls`` fixtures through
   **upstream GridPlayer's own** Pydantic ``Playlist`` model — the real
   ``gridplayer/models/playlist.py`` from the pinned checkout, imported with
   its Qt dependencies present but never started (``QT_QPA_PLATFORM``
   ``offscreen``, a ``QCoreApplication`` asserted to be exactly that, no
   ``QApplication``, no widget, no event loop, no file written inside the
   checkout).

   It is a real retention test, not just an envelope test: each fixture's
   ``videos[].uri`` files are written into a temporary directory under ``/tmp``
   and passed to ``Playlist.parse`` as ``base_dir``, every Python logging
   record is captured, and any ``Failed to add video`` fails the run. It then
   asserts that **every** fixture video survived, that every id the grid state
   names is one of the parsed videos' ids, and that dumping and reparsing keeps
   the ids, tiles, locks and sizes. It prints one ``OK`` line per fixture; a
   non-zero exit means a fixture is not what upstream would load.

``--write`` regenerates the oracle, and exists only for provenance: it runs the
generator prepared with the oracle (``generate.py`` beside it, or
``--generator PATH``), which is the only thing allowed to write it. Nothing
here ever writes into the upstream checkout.

Usage::

    python3 scripts/parity/export_free_tiles_cases.py --check
    python3 scripts/parity/export_free_tiles_cases.py --validate-gpls

The environment for ``--validate-gpls`` is isolated: the upstream model's
Python is ``sys.executable`` when it has ``pydantic`` and ``PyQt6``, else the
prepared ``/tmp/np-pyenv/bin/python3``, else ``uv run --isolated`` (pydantic,
pydantic-extra-types, pycountry, PyQt6) — with ``HOME`` under a temporary
directory and ``UV_CACHE_DIR`` under ``/tmp``, so nothing touches the user's
real caches or preferences.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parents[2]
FIXTURES = REPO_ROOT / "ext/player-core/tests/fixtures/freetiles"
ORACLE = FIXTURES / "freetiles_mosaic_oracle.json"
SIZE_STEP_ORACLE = FIXTURES / "freetiles_size_step_oracle.json"
GPL_SAMPLES = (
    FIXTURES / "sample_free_mosaic.gpls.json",
    FIXTURES / "sample_fit_shapes.gpls.json",
)

# The Fit Shapes sizes/size-step oracle (see the README beside it).
SIZE_STEP_SHA256 = "8dd1c85045c3231f45209f12d059651cef32d44d9fed652b46ba4670afb51c37"
SIZE_STEP_BYTES = 2_220_735
SIZE_STEP_COUNTS = {
    "shapes_boxes_cases": 100,
    "size_step_cases": 750,
    "sequence_size_step_cases": 80,
    "sequence_steps_total": 480,
}
SIZE_STEP_NON_VACUITY = {
    "boxes_differ_from_baseline_nonempty_sizes": 62,
    "size_step_non_null_results": 266,
    "size_step_null_results": 484,
    "size_step_nonlinear_vs_naive_linear": 223,
    "size_step_at_max_step_cap": 17,
}

# The oracle this port is proved against (see the fixture README).
ORACLE_SHA256 = "2226126bd671c714faa1228c771d65cc37b1829091ecca30f4f62beae7bfef06"
ORACLE_BYTES = 1_478_566
UPSTREAM_COMMIT = "0d395209d6a59a98c64019ab0fbe92d147602f83"

# Every bucket count issue #25 accepts on, plus the op-sequence step total.
EXPECTED_COUNTS = {
    "add_into_existing_cases": 48,
    "arrange_around_cases": 48,
    "arrange_giving_cases": 64,
    "basic_placement_cases": 28,
    "empty_add_leftover_cases": 2,
    "fit_shapes_cases": 118,
    "given_rect_cases": 3,
    "lock_stack_cases": 2,
    "mosaic_drag_cases": 96,
    "op_sequence_cases": 144,
    "op_sequence_step_count": 1656,
    "open_pieces_cases": 8,
    "resize_and_fill_cases": 2,
    "tile_drag_cases": 312,
}


def sha256_of(path: pathlib.Path) -> str:
    digest = hashlib.sha256()
    digest.update(path.read_bytes())
    return digest.hexdigest()


def check() -> int:
    problems = []

    if not ORACLE.exists():
        problems.append(f"missing oracle {ORACLE}")
    else:
        size = ORACLE.stat().st_size
        digest = sha256_of(ORACLE)
        if digest != ORACLE_SHA256:
            problems.append(f"oracle SHA-256 is {digest}, want {ORACLE_SHA256}")
        if size != ORACLE_BYTES:
            problems.append(f"oracle is {size} bytes, want {ORACLE_BYTES}")

        oracle = json.loads(ORACLE.read_text())
        if oracle.get("upstream_commit") != UPSTREAM_COMMIT:
            problems.append(
                f"oracle upstream commit is {oracle.get('upstream_commit')!r},"
                f" want {UPSTREAM_COMMIT}"
            )

        counts = oracle.get("counts", {})
        for key, want in sorted(EXPECTED_COUNTS.items()):
            got = counts.get(key)
            if got != want:
                problems.append(f"counts.{key} is {got!r}, want {want}")
        for key, want in sorted(EXPECTED_COUNTS.items()):
            if key == "op_sequence_step_count":
                continue
            got = len(oracle.get(key, []))
            if got != want:
                problems.append(f"{key} holds {got} cases, want {want}")

        steps = sum(len(case["steps"]) for case in oracle["op_sequence_cases"])
        if steps != EXPECTED_COUNTS["op_sequence_step_count"]:
            problems.append(
                f"op_sequence_cases hold {steps} steps,"
                f" want {EXPECTED_COUNTS['op_sequence_step_count']}"
            )

        # The two orders the issue's cases distinguish.
        for case in oracle["op_sequence_cases"][:8]:
            state = case["steps"][-1]["state"]
            if len(state["tiles_z_order"]) != len(state["tiles_boxes"]):
                problems.append("a state's stacking order and boxes disagree")

    # The Fit Shapes sizes / size-step oracle (M2/L3): same rules, read-only.
    if not SIZE_STEP_ORACLE.exists():
        problems.append(f"missing oracle {SIZE_STEP_ORACLE}")
    else:
        size = SIZE_STEP_ORACLE.stat().st_size
        digest = sha256_of(SIZE_STEP_ORACLE)
        if digest != SIZE_STEP_SHA256:
            problems.append(f"size-step oracle SHA-256 is {digest}, want {SIZE_STEP_SHA256}")
        if size != SIZE_STEP_BYTES:
            problems.append(f"size-step oracle is {size} bytes, want {SIZE_STEP_BYTES}")

        step_oracle = json.loads(SIZE_STEP_ORACLE.read_text())
        if step_oracle.get("provenance", {}).get("commit") != UPSTREAM_COMMIT:
            problems.append(
                "size-step oracle upstream commit is"
                f" {step_oracle.get('provenance', {}).get('commit')!r},"
                f" want {UPSTREAM_COMMIT}"
            )
        buckets = step_oracle.get("buckets", {})
        for key, want in sorted(SIZE_STEP_COUNTS.items()):
            if key == "sequence_steps_total":
                got = sum(len(case["steps"]) for case in buckets.get("sequence_size_step_cases", []))
            else:
                got = len(buckets.get(key, []))
            if got != want:
                problems.append(f"size-step buckets.{key} is {got!r}, want {want}")
        non_vacuity = step_oracle.get("non_vacuity", {})
        for key, want in sorted(SIZE_STEP_NON_VACUITY.items()):
            if non_vacuity.get(key) != want:
                problems.append(
                    f"size-step non_vacuity.{key} is {non_vacuity.get(key)!r}, want {want}"
                )

    if problems:
        for problem in problems:
            print(f"FAIL {problem}", file=sys.stderr)
        return 1

    print(
        "OK free tiles oracle:"
        f" sha256 {ORACLE_SHA256[:16]}…,"
        f" {ORACLE_BYTES} bytes,"
        f" {EXPECTED_COUNTS['op_sequence_cases']} sequences /"
        f" {EXPECTED_COUNTS['op_sequence_step_count']} steps,"
        " every bucket count as accepted"
    )
    print(
        "OK fit shapes sizes oracle:"
        f" sha256 {SIZE_STEP_SHA256[:16]}…,"
        f" {SIZE_STEP_BYTES} bytes,"
        f" {SIZE_STEP_COUNTS['shapes_boxes_cases']} boxes /"
        f" {SIZE_STEP_COUNTS['size_step_cases']} size steps /"
        f" {SIZE_STEP_COUNTS['sequence_size_step_cases']} sequences"
        f" {SIZE_STEP_COUNTS['sequence_steps_total']} steps,"
        " every non-vacuity count as accepted"
    )
    return 0


UPSTREAM_VALIDATE_SCRIPT = '''
"""Validate the .gpls fixtures with upstream GridPlayer's own Playlist model.

Imported from the pinned checkout, with Qt present but never started: no
QApplication, no widget, no window, no event loop, no file written into the
checkout. Each fixture's videos are real files in a temporary directory, so
upstream's `Playlist.parse` keeps them (a missing file is dropped with a log
line, which this script treats as a failure).
"""
import importlib
import importlib.machinery
import json
import logging
import pathlib
import sys
import tempfile
import types

UP = pathlib.Path(sys.argv[1])
FIXTURES = [pathlib.Path(p) for p in sys.argv[2:]]

for pkg, rel in [
    ("gridplayer", "gridplayer"),
    ("gridplayer.params", "gridplayer/params"),
    ("gridplayer.models", "gridplayer/models"),
    ("gridplayer.utils", "gridplayer/utils"),
    ("gridplayer.utils.layout", "gridplayer/utils/layout"),
]:
    module = types.ModuleType(pkg)
    module.__path__ = [str(UP / rel)]
    module.__spec__ = importlib.machinery.ModuleSpec(pkg, loader=None, is_package=True)
    sys.modules[pkg] = module

# `gridplayer.utils.qt` is the Qt-facing helper layer: the Playlist model only
# needs its translations, never a widget.
qt = types.ModuleType("gridplayer.utils.qt")
qt.translate = lambda context, text=None: text if text is not None else context
qt.count_txt = lambda count: str(count)
qt.percent_to_opacity = lambda percent: percent / 100
sys.modules["gridplayer.utils.qt"] = qt

# `gridplayer.settings` reads QSettings: replaced with the documented defaults
# of the fields a playlist model declares, so no preference file is touched.
DEFAULTS = {
    "playlist/grid_mode": "auto_rows",
    "playlist/grid_fit": True,
    "playlist/grid_match_shapes": True,
    "playlist/grid_crop": 0,
    "playlist/grid_reorder": False,
    "playlist/grid_link": True,
    "playlist/grid_size": 0,
    "playlist/grid_rows": 3,
    "playlist/grid_cols": 3,
    "playlist/grid_preallocate": False,
    "playlist/tile_resize": "fit",
    "playlist/tile_crop": 20,
    "playlist/save_window": False,
    "playlist/save_paths_relative": False,
    "playlist/save_position": True,
    "playlist/save_state": True,
    "playlist/save_all_settings": False,
    "video_defaults/audio_levelling": "off",
    "video_defaults/night_mode": False,
    "video_defaults/equalizer": "off",
    "video_defaults/color": "#000000",
}

from pydantic import Field

class _Field:
    def __init__(self, key):
        self.key = key

    def __call__(self, **kwargs):
        return Field(default=DEFAULTS.get(self.key))

class _Settings:
    def __new__(cls):
        if not hasattr(cls, "_instance"):
            cls._instance = super().__new__(cls)
            cls._instance.values = dict(DEFAULTS)
        return cls._instance

    def value(self, key, default=None):
        return self.values.get(key, default)

    def get(self, key, default=None):
        return self.values.get(key, default)

    def setValue(self, key, value):
        self.values[key] = value

    def field(self, key, **kwargs):
        return _Field(key)

    def bounded_field(self, key, **kwargs):
        return Field(default=DEFAULTS.get(key))

    def __getattr__(self, name):
        return lambda *args, **kwargs: Field(default=None)

settings = types.ModuleType("gridplayer.settings")
settings.default_field = lambda key: Field(default=DEFAULTS[key])
settings.Settings = _Settings
sys.modules["gridplayer.settings"] = settings

# Qt is never started: a QCoreApplication (`type(app) is QCoreApplication`) at
# most, never a QApplication, never a widget, never `exec()`.
from PyQt6.QtCore import QCoreApplication

app = QCoreApplication.instance() or QCoreApplication(sys.argv[:1])
assert type(app) is QCoreApplication, type(app)

playlist_module = importlib.import_module("gridplayer.models.playlist")
Video = importlib.import_module("gridplayer.models.video").Video


class Capture(logging.Handler):
    """Every log record the model writes, so a dropped video cannot pass."""

    def __init__(self):
        super().__init__()
        self.messages = []

    def emit(self, record):
        self.messages.append(record.getMessage())


capture = Capture()
capture.setLevel(logging.DEBUG)
root = logging.getLogger()
root.addHandler(capture)
root.setLevel(logging.DEBUG)


def grid_ids(state) -> set:
    ids = set(state.video_order)
    ids.update(cell.video_id for cell in state.cells)
    ids.update(tile.video_id for tile in state.tiles)
    ids.update(state.locked_tiles)
    ids.update(home.video_id for home in state.locked_homes)
    ids.update(state.sizes)
    return ids


def check(path) -> None:
    doc = json.loads(path.read_text(encoding="utf-8"))
    expected_ids = [video["id"] for video in doc["videos"]]
    state_in = doc["settings"]["grid_state"]

    with tempfile.TemporaryDirectory(dir="/tmp", prefix="np-i25-u-") as work:
        base = pathlib.Path(work)
        for video in doc["videos"]:
            uri = video["uri"]
            assert not pathlib.PurePath(uri).is_absolute(), (
                f"{path.name}: the fixture keeps its videos relative ({uri})"
            )
            target = base / uri
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(b"not a video, only a file that is there")
            assert target.is_file(), f"{path.name}: {target} was not written"

        capture.messages = []
        playlist = playlist_module.Playlist.parse(path.read_text(encoding="utf-8"), base)
        failed = [line for line in capture.messages if "Failed to add video" in line]
        assert not failed, f"{path.name}: upstream dropped videos: {failed}"

        assert isinstance(playlist.videos, list), f"{path.name}: no videos list"
        assert len(playlist.videos) == len(expected_ids), (
            f"{path.name}: {len(expected_ids)} fixture videos but"
            f" {len(playlist.videos)} parsed"
        )
        parsed_ids = [str(video.id) for video in playlist.videos]
        assert len(set(parsed_ids)) == len(parsed_ids), f"{path.name}: duplicate ids"
        assert set(parsed_ids) == set(expected_ids), (
            f"{path.name}: parsed ids {parsed_ids} != fixture ids {expected_ids}"
        )
        for video in playlist.videos:
            assert isinstance(video, Video), f"{path.name}: a video is not a Video"
            assert pathlib.Path(video.uri).is_file(), f"{path.name}: {video.uri} is gone"

        state = playlist.grid_state
        referenced = grid_ids(state)
        assert referenced <= set(parsed_ids), (
            f"{path.name}: the grid state names {sorted(referenced - set(parsed_ids))},"
            " which are no video"
        )
        assert {tile.video_id for tile in state.tiles} == {
            tile["video_id"] for tile in state_in.get("tiles", [])
        }, f"{path.name}: the tiles changed"
        assert list(state.locked_tiles) == list(state_in.get("locked_tiles", [])), (
            f"{path.name}: the locked tiles changed"
        )
        assert {home.video_id for home in state.locked_homes} == {h["video_id"] for h in state_in.get("locked_homes", [])}, (
            f"{path.name}: the locked homes changed"
        )
        assert dict(state.sizes) == dict(state_in.get("sizes", {})), (
            f"{path.name}: the sizes changed"
        )

        dumped = playlist.dumps(base_dir=base)
        assert '"is_tiles_as_placed"' not in dumped, f"{path.name}: is_tiles_as_placed was written"
        again = playlist_module.Playlist.parse(dumped, base)
        assert len(again.videos) == len(expected_ids), (
            f"{path.name}: the round trip dropped videos"
        )
        again_ids = [str(video.id) for video in again.videos]
        assert again_ids == parsed_ids, f"{path.name}: the round trip changed the ids"
        assert list(again.grid_state.locked_tiles) == list(state.locked_tiles), (
            f"{path.name}: the round trip changed the locked tiles"
        )
        assert [(t.video_id, t.box) for t in again.grid_state.tiles] == [
            (t.video_id, t.box) for t in state.tiles
        ], f"{path.name}: the round trip changed the tiles"
        assert dict(again.grid_state.sizes) == dict(state.sizes), (
            f"{path.name}: the round trip changed the sizes"
        )
        assert grid_ids(again.grid_state) <= set(again_ids), (
            f"{path.name}: the round trip lost a grid id"
        )

        print(
            f"OK {path.name}: videos retained {len(playlist.videos)}/{len(expected_ids)},"
            f" all grid ids covered by videos[].id ({len(referenced)} references),"
            " round-trip ids & tiles/locks/sizes preserved,"
            f" {len(capture.messages)} log records, none a dropped video"
        )


failures = 0
for fixture in FIXTURES:
    try:
        check(fixture)
    except Exception as error:  # noqa: BLE001 - report, never abort the sweep
        failures += 1
        print(f"FAIL {fixture.name}: {type(error).__name__}: {error}", file=sys.stderr)

sys.exit(1 if failures else 0)
'''


def find_upstream() -> pathlib.Path | None:
    """The pinned upstream checkout, wherever this machine keeps it.

    AGENTS.md §7 names the main checkout's ``.cache`` (which a worktree does
    not have) and ``/tmp/gridplayer-inspect``; ``NP_UPSTREAM`` overrides both.
    Read-only either way: nothing is ever written there.
    """

    candidates = []
    if os.environ.get("NP_UPSTREAM"):
        candidates.append(pathlib.Path(os.environ["NP_UPSTREAM"]))
    candidates += [
        REPO_ROOT / ".cache/gridplayer-upstream",
        pathlib.Path("/Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream"),
        REPO_ROOT.parent.parent / "NativePlayer/.cache/gridplayer-upstream",
        pathlib.Path("/tmp/gridplayer-inspect"),
    ]
    for candidate in candidates:
        if (candidate / "gridplayer/models/playlist.py").exists():
            return candidate
    return None


def interpreter() -> list[str]:
    """The Python that can import upstream's model: pydantic **and** PyQt6.

    The interpreter this script runs under when it has them, else the prepared
    ``/tmp/np-pyenv`` (the generator's environment), else ``uv run --isolated``
    with the packages pinned by name. Empty when none is available.
    """

    probe = "import pydantic, PyQt6.QtCore"
    candidates = [sys.executable, "/tmp/np-pyenv/bin/python3"]
    for candidate in candidates:
        if not candidate or not pathlib.Path(candidate).exists():
            continue
        try:
            result = subprocess.run([candidate, "-c", probe], capture_output=True)
        except OSError:
            continue
        if result.returncode == 0:
            return [candidate]
    if shutil.which("uv") is not None:
        return [
            "uv",
            "run",
            "--isolated",
            "--with",
            "pydantic",
            "--with",
            "pydantic-extra-types",
            "--with",
            "pycountry",
            "--with",
            "PyQt6",
            "python",
        ]
    return []


def validate_gpls() -> int:
    upstream = find_upstream()
    if upstream is None:
        print(
            "FAIL no upstream checkout (clone it into the main checkout's"
            " .cache per AGENTS.md §7, or set NP_UPSTREAM)",
            file=sys.stderr,
        )
        return 1
    missing = [str(path) for path in GPL_SAMPLES if not path.exists()]
    if missing:
        print(f"FAIL missing fixtures: {missing}", file=sys.stderr)
        return 1
    runner = interpreter()
    if not runner:
        print(
            "FAIL no Python with pydantic and PyQt6 (install the prepared"
            " /tmp/np-pyenv, or put uv on PATH)",
            file=sys.stderr,
        )
        return 1

    with tempfile.TemporaryDirectory(dir="/tmp", prefix="np-i25-gpls-") as work:
        script = pathlib.Path(work) / "validate_playlist.py"
        script.write_text(UPSTREAM_VALIDATE_SCRIPT)
        env = dict(os.environ)
        env.update(
            {
                "HOME": work,
                "UV_CACHE_DIR": env.get("UV_CACHE_DIR", "/tmp/np-uv-cache"),
                "QT_QPA_PLATFORM": "offscreen",
                "PYTHONDONTWRITEBYTECODE": "1",
            }
        )
        command = [
            *runner,
            str(script),
            str(upstream),
            *[str(path) for path in GPL_SAMPLES],
        ]
        result = subprocess.run(command, env=env, capture_output=True, text=True)
        sys.stdout.write(result.stdout)
        sys.stderr.write(result.stderr)
        return result.returncode


def write(generator: pathlib.Path | None) -> int:
    candidates = [generator] if generator else []
    candidates.append(ORACLE.parent / "generate.py")
    for candidate in candidates:
        if candidate and candidate.exists():
            print(f"running the oracle generator {candidate}")
            return subprocess.run([sys.executable, str(candidate)]).returncode
    print(
        "FAIL no generator found: pass --generator PATH (the oracle is only"
        " ever written by the generator it was prepared with, never by hand)",
        file=sys.stderr,
    )
    return 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--check", action="store_true", help="verify the oracle")
    group.add_argument(
        "--validate-gpls",
        action="store_true",
        help="run the fixtures through upstream's Playlist model",
    )
    group.add_argument("--write", action="store_true", help="regenerate the oracle")
    parser.add_argument("--generator", type=pathlib.Path)
    args = parser.parse_args()

    if args.validate_gpls:
        return validate_gpls()
    if args.write:
        return write(args.generator)
    return check()


if __name__ == "__main__":
    sys.exit(main())
