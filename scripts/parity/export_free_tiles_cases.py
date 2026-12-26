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
   its Qt/PyQt dependencies present but never started (``QT_QPA_PLATFORM``
   ``offscreen``, no ``QApplication``, no widget, no window, no file written
   inside the checkout). It prints one line per fixture; a non-zero exit means
   a fixture is not what upstream would load.

``--write`` regenerates the oracle, and exists only for provenance: it runs the
generator prepared with the oracle (``generate.py`` beside it, or
``--generator PATH``), which is the only thing allowed to write it. Nothing
here ever writes into the upstream checkout.

Usage::

    python3 scripts/parity/export_free_tiles_cases.py --check
    python3 scripts/parity/export_free_tiles_cases.py --validate-gpls

The environment for ``--validate-gpls`` is isolated with ``uv run --isolated``
(pydantic, pydantic-extra-types, pycountry, PyQt6), ``HOME`` under a temporary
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
GPL_SAMPLES = (
    FIXTURES / "sample_free_mosaic.gpls.json",
    FIXTURES / "sample_fit_shapes.gpls.json",
)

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
    return 0


UPSTREAM_VALIDATE_SCRIPT = '''
"""Validate .gpls fixtures with upstream GridPlayer's own Playlist model.

Imported from the pinned checkout, with Qt present but never started: no
QApplication, no widget, no window, no file written into the checkout.
"""
import importlib
import importlib.machinery
import json
import pathlib
import sys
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

playlist_module = importlib.import_module("gridplayer.models.playlist")

failures = 0
for path in FIXTURES:
    text = path.read_text(encoding="utf-8")
    try:
        playlist = playlist_module.Playlist.parse(text)
        state = playlist.grid_state
        dumped = playlist.model_dump_json(exclude_none=True)
        assert '"is_tiles_as_placed"' not in dumped, "is_tiles_as_placed was written"
        print(
            f"OK {path.name}: mode {state.mode.value},"
            f" tiles {len(state.tiles)},"
            f" locked {len(state.locked_tiles)},"
            f" locked_homes {len(state.locked_homes)},"
            f" sizes {state.sizes},"
            f" page {state.page_shape}x{state.page_height}"
        )
    except Exception as error:  # noqa: BLE001 - report, never abort the sweep
        failures += 1
        print(f"FAIL {path.name}: {type(error).__name__}: {error}", file=sys.stderr)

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
    if shutil.which("uv") is None:
        print("FAIL uv is not on PATH", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory(prefix="np-i25-gpls-") as work:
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
