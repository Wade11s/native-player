#!/usr/bin/env python3
"""Generate the picture-geometry golden oracle bundle from real upstream GridPlayer.

Reads `gridplayer/utils/aspect_calc.py` (pure functions, no Qt) and records
(input kwargs, expected output) pairs as JSON. Deterministic: fixed seed,
fixed upstream revision, pinned Python.

The committed bundle is `tests/fixtures/geometry/`; `ext/player-core/tests/
geometry_parity.rs` is checked against it. Regenerating must leave that data
byte-identical (`diff -r`), so `--out` defaults to `/tmp`, never the repo.
Pinned upstream revision: `scripts/parity/baseline.json`.

Usage (writes only under --out; temp HOME is created and removed):
    upstream=.cache/gridplayer-upstream
    uv run --isolated --python 3.12 python scripts/parity/export_geometry_oracle.py \
        --out "$upstream/../np-geometry-oracle-check" --upstream "$upstream"
    diff -r "$upstream/../np-geometry-oracle-check" tests/fixtures/geometry \
        --exclude=export_geometry_oracle.py --exclude=replay_oracle.py

The script never imports Qt: `gridplayer.params.static` / `env` are plain
Python, so no QSettings is ever constructed. QT_QPA_PLATFORM and a temp HOME
are still set as a belt-and-braces guard.
"""
import argparse
import dataclasses
import inspect
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from enum import Enum
from fractions import Fraction
from pathlib import Path

SEED = 20261225
DEFAULT_UPSTREAM = "/Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream"

# never write .pyc into the read-only upstream checkout
sys.dont_write_bytecode = True

# Cases whose inputs make upstream raise: kept in errors.json as explicit
# probes of the real behaviour, with a note per probe.
ERROR_NOTES = [
    {
        "match": "calc_full_size / ZeroDivisionError / pixel_aspect 0.0",
        "note": (
            "calc_frame_pixel_shape -> calc_full_pixel_shape divides by "
            "unit_x = pixel_aspect, so pixel_aspect=0 raises ZeroDivisionError. "
            "calc_view_placement guards it (_Fit.of returns None for "
            "pixel_aspect <= 0), calc_full_size does not. Rust must decide on a "
            "documented behaviour (upstream raises)."
        ),
    },
    {
        "match": "_shape_override / ZeroDivisionError / shape_h 0",
        "note": (
            "The docstring says a degenerate shape returns (0,0), but "
            "Fraction(shape_w * region_y, shape_h * region_x) raises "
            "ZeroDivisionError first. In practice callers always pass "
            "max(round(...), 1), so this path is unreachable through "
            "calc_view_geometry. Recorded so the port does not 'fix' it silently."
        ),
    },
]


# --------------------------------------------------------------------------
# environment isolation (before any gridplayer import)
# --------------------------------------------------------------------------
def _isolate_home() -> str:
    home = tempfile.mkdtemp(prefix="np-geom-home-")
    os.environ["HOME"] = home
    os.environ["XDG_CONFIG_HOME"] = os.path.join(home, ".config")
    os.environ["XDG_CACHE_HOME"] = os.path.join(home, ".cache")
    os.environ["XDG_DATA_HOME"] = os.path.join(home, ".local", "share")
    os.environ["QT_QPA_PLATFORM"] = "offscreen"
    # a scratch user-data dir, in case anything asks env.py for one
    os.environ["GP_USER_DATA_DIR"] = os.path.join(home, "gridplayer-data")
    os.makedirs(os.environ["GP_USER_DATA_DIR"], exist_ok=True)
    return home


HOME_DIR = _isolate_home()


# --------------------------------------------------------------------------
# JSON encoding
# --------------------------------------------------------------------------
def to_jsonable(obj):
    """Convert an upstream value to a JSON value.

    - None / bool / str / int / float: as is (non-finite floats rejected)
    - Enum: its `.value` string
    - Fraction: {"fraction": "num/den", "float": float(v)}
    - NamedTuple: dict of field name -> encoded value (VideoCrop, VideoShift,
      ViewParams, AxisPlace, SyncedView)
    - dataclass: dict of field name -> encoded value (ViewPlacement, SharedView)
    - dict: object of encoded values
    - tuple / list: JSON array (Rect, frame_size, geometry, steps, ...)
    - Path: str
    """
    if obj is None or isinstance(obj, (bool, str)):
        return obj
    if isinstance(obj, Enum):
        return obj.value
    if isinstance(obj, Fraction):
        return {"fraction": f"{obj.numerator}/{obj.denominator}", "float": float(obj)}
    if isinstance(obj, int):
        return obj
    if isinstance(obj, float):
        if not math.isfinite(obj):
            raise ValueError(f"non-finite float in result: {obj!r}")
        return obj
    if isinstance(obj, Path):
        return str(obj)
    if isinstance(obj, dict):
        return {str(key): to_jsonable(value) for key, value in obj.items()}
    if isinstance(obj, (tuple, list)):
        if hasattr(obj, "_asdict"):
            return {key: to_jsonable(value) for key, value in obj._asdict().items()}
        return [to_jsonable(value) for value in obj]
    if dataclasses.is_dataclass(obj) and not isinstance(obj, type):
        return {
            field.name: to_jsonable(getattr(obj, field.name))
            for field in dataclasses.fields(obj)
        }
    raise TypeError(f"cannot encode {type(obj).__name__}: {obj!r}")


# --------------------------------------------------------------------------
# upstream import
# --------------------------------------------------------------------------
def load_upstream(upstream_path: str):
    sys.path.insert(0, upstream_path)
    from gridplayer.params.static import (  # noqa: F401
        MAX_SCALE,
        NO_FILL_LIMIT,
        SHIFT_STEP,
        VideoAnchor,
        VideoCellViewMode,
        VideoCrop,
        VideoShift,
        VideoTransform,
        ViewParams,
    )
    from gridplayer.utils import aspect_calc  # noqa: F401

    return aspect_calc, {
        "MAX_SCALE": MAX_SCALE,
        "NO_FILL_LIMIT": NO_FILL_LIMIT,
        "SHIFT_STEP": SHIFT_STEP,
        "VideoAnchor": VideoAnchor,
        "VideoCellViewMode": VideoCellViewMode,
        "VideoCrop": VideoCrop,
        "VideoShift": VideoShift,
        "VideoTransform": VideoTransform,
        "ViewParams": ViewParams,
    }


# --------------------------------------------------------------------------
# pools
# --------------------------------------------------------------------------
FRAMES = [
    (1920, 1080),
    (1280, 720),
    (3840, 2160),
    (640, 480),
    (1080, 1920),
    (853, 480),
    (16, 16),
    (5120, 1440),
    (1000, 1000),
    (720, 576),
    (320, 360),
    (1440, 1080),
    (1920, 800),
    (2560, 1080),
]
PANES = [
    (1600, 900),
    (800, 600),
    (1280, 800),
    (1000, 1000),
    (600, 1000),
    (100, 60),
    (2560, 1080),
    (900, 900),
    (320, 180),
    (1920, 1080),
    (800, 500),
    (2400, 1000),
    (60, 100),
    (1366, 768),
]
PIXEL_ASPECTS = [1.0, 32 / 27, 64 / 45, 4 / 3, 2.0, 1.5, 0.75, 1.2]
TRANSFORMS = [
    "none",
    "rotate_90",
    "rotate_180",
    "rotate_270",
    "hflip",
    "vflip",
    "transpose",
    "antitranspose",
]
ANCHORS = [
    "center",
    "top",
    "bottom",
    "left",
    "right",
    "top_left",
    "top_right",
    "bottom_left",
    "bottom_right",
]
MODES = ["fill", "fit", "stretch"]
ASPECTS = ["", "16:9", "4:3", "2.35:1", "2.21:1", "1:1", "9:16", "21:9", "0.1:1", "10:1"]
CROP_RATIOS = ["", "16:9", "4:3", "2.35:1", "1:1", "5:4", "9:16", "0.1:1", "10:1"]
CROPS = [
    (0, 0, 0, 0),
    (10, 0, 10, 0),
    (0, 20, 0, 20),
    (40, 30, 40, 30),
    (100, 50, 60, 70),
    (5, 5, 5, 5),
    (0, 100, 0, 100),
    (240, 0, 240, 0),
    (0, 0, 100, 0),
    (1, 0, 0, 0),
]
SHIFTS = [
    (0, 0),
    (60, 40),
    (-60, -40),
    (500, 300),
    (-500, -300),
    (5000, 5000),
    (1, 0),
    (0, -1),
]

CASES: dict[str, list] = {}
ERRORS: list = []
RUN = {}  # resolved namespace, filled in main()


def run(func, kwargs):
    """Call one upstream function, record its JSONable input/output pair."""
    name = func.__name__
    try:
        result = func(**kwargs)
    except Exception as exc:  # recorded, never silently dropped
        ERRORS.append(
            {
                "function": name,
                "kwargs": to_jsonable(kwargs),
                "error_type": type(exc).__name__,
                "error": str(exc),
            }
        )
        return None
    CASES.setdefault(name, []).append(
        {"kwargs": to_jsonable(kwargs), "expected": to_jsonable(result)}
    )
    return result


def V(mode="fill", scale=1.0, crop=(0, 0, 0, 0), anchor="center", shift=(0, 0),
      past=False, aspect="", crop_ratio="", fill_limit=100):
    ns = RUN
    return ns["ViewParams"](
        ns["VideoCellViewMode"](mode),
        scale,
        ns["VideoCrop"](*crop),
        ns["VideoAnchor"](anchor),
        ns["VideoShift"](*shift),
        past,
        aspect,
        crop_ratio,
        False,
        False,
        fill_limit,
    )


def T(name):
    if name is None:
        return None
    return RUN["VideoTransform"](name)


# --------------------------------------------------------------------------
# shared placement-input matrix, reused by every placement-shaped function
# --------------------------------------------------------------------------
def placement_inputs():
    out = []

    def add(frame, pane, view, transform="none", pixel_aspect=1.0):
        out.append(
            {
                "frame_size": frame,
                "pane_size": pane,
                "view": view,
                "transform": T(transform),
                "pixel_aspect": pixel_aspect,
            }
        )

    # 1) frame x pane x view mode: the fit/fill/stretch backbone (48)
    for frame in [(1920, 1080), (1080, 1920), (640, 480), (3840, 2160)]:
        for pane in [(1600, 900), (800, 600), (1000, 1000), (100, 60)]:
            for mode in MODES:
                add(frame, pane, V(mode=mode))

    # 2) crops, with and without pan/zoom (20)
    for frame, pane in [((1920, 1080), (800, 600)), ((1080, 1920), (600, 1000))]:
        for crop in CROPS[:5]:
            add(frame, pane, V(crop=crop))
        add(frame, pane, V(crop=CROPS[3], scale=2.0, shift=(120, -80), past=False))
        add(frame, pane, V(crop=CROPS[4], scale=1.25, anchor="top_left", shift=(40, 30),
                           past=True))
        add(frame, pane, V(crop=CROPS[6], mode="fit", scale=1.5))
        add(frame, pane, V(crop=CROPS[2], mode="stretch"))
        add(frame, pane, V(crop=CROPS[9], scale=5.0, shift=(-1000, 400), past=True))

    # 3) every anchor, shift inside bounds and past bounds (16)
    for anchor in ANCHORS:
        add((1920, 1080), (800, 600), V(anchor=anchor, shift=(60, 40)))
    for anchor in ["top_left", "bottom_right", "center", "left"]:
        add((1920, 1080), (800, 600), V(anchor=anchor, shift=(5000, -5000), past=True))
    for anchor in ["top", "bottom", "right"]:
        add((1920, 1080), (800, 600), V(anchor=anchor, shift=(5000, -5000), past=False))

    # 4) fill_limit (Fill cutting no more than N% of the picture) (10)
    for limit, pane in [(0, (1600, 900)), (10, (1600, 900)), (30, (1600, 900)),
                        (50, (800, 600)), (100, (800, 600)), (0, (1000, 1000)),
                        (20, (600, 1000)), (75, (2400, 1000))]:
        add((1920, 1080), pane, V(mode="fill", fill_limit=limit))
    add((1080, 1920), (1000, 1000), V(mode="fill", fill_limit=10))
    add((1000, 1000), (1600, 900), V(mode="fill", fill_limit=0))

    # 5) transforms, incl. ones that turn the picture (8)
    for transform in TRANSFORMS:
        add((1920, 1080), (800, 600), V(shift=(30, 20)), transform=transform)

    # 6) anamorphic pixel aspects (9)
    for pixel_aspect in [32 / 27, 64 / 45, 4 / 3, 2.0, 1.5, 0.75, 1.2]:
        add((720, 576), (1280, 720), V(), pixel_aspect=pixel_aspect)
    add((320, 360), (1280, 720), V(), pixel_aspect=2.0)
    add((720, 576), (800, 600), V(mode="fit"), transform="rotate_90", pixel_aspect=64 / 45)

    # 6b) an aspect override folded into pixel_aspect by the caller (4)
    shown = RUN["ns"]["calc_shown_pixel_aspect"]
    for frame, aspect in [((1920, 1080), "2.35:1"), ((720, 576), "16:9"),
                          ((640, 480), "1:1"), ((1080, 1920), "21:9")]:
        add(frame, (1600, 900), V(aspect=aspect), "none",
            shown(frame, T("none"), aspect, 1.0))

    # 7) degenerate inputs -> documented None (8 + 1 error probe)
    for frame, pane, view in [
        ((0, 0), (800, 600), V()),
        ((1920, 1080), (0, 0), V()),
        ((1920, 0), (800, 600), V()),
        ((0, 1080), (800, 600), V()),
        ((1920, 1080), (800, 600), V(scale=0.0)),
        ((1920, 1080), (800, 600), V(scale=-1.0)),
        ((1920, 1080), (800, 0), V(mode="stretch")),
        ((1920, 1080), (800, 600), V()),
    ]:
        add(frame, pane, view)
    add((1920, 1080), (800, 600), V(), pixel_aspect=0.0)

    # 8) seeded random, structured pools (22)
    rng = RUN["rng"]
    for _ in range(22):
        frame = rng.choice(FRAMES)
        pane = rng.choice(PANES)
        view = V(
            mode=rng.choice(MODES),
            scale=rng.choice([1.0, 1.0, 1.25, 2.0, 3.0, 5.0, 10.0]),
            crop=rng.choice(CROPS),
            anchor=rng.choice(ANCHORS),
            shift=(rng.randint(-600, 600), rng.randint(-400, 400)),
            past=rng.random() < 0.45,
            fill_limit=rng.choice([100, 100, 50, 30, 10, 0]),
        )
        add(frame, pane, view, rng.choice(TRANSFORMS), rng.choice(PIXEL_ASPECTS))

    return out


PI: list = []


# --------------------------------------------------------------------------
# builders
# --------------------------------------------------------------------------
def build_crop_region():
    calc = RUN["ns"]["calc_crop_region"]
    Base = RUN["VideoCrop"]
    for frame in [(1920, 1080), (1080, 1920), (640, 480), (3840, 2160), (853, 480),
                  (16, 16), (1000, 1000), (720, 576), (5120, 1440), (320, 360)]:
        for crop in CROPS[:6]:
            run(calc, {"video_dimensions": frame, "crop": Base(*crop)})
    # out-of-bounds, exact-width and negative margins
    for frame in [(1920, 1080), (640, 480), (16, 16), (853, 480)]:
        for crop in [
            CROPS[6], CROPS[7], CROPS[8], CROPS[9],
            (1920, 0, 0, 0), (0, 0, 1920, 0), (0, 1080, 0, 0), (0, 0, 0, 1080),
            (2000, 1200, 5, 7), (-10, -20, -30, -40), (1920, 1080, 1920, 1080),
        ]:
            run(calc, {"video_dimensions": frame, "crop": Base(*crop)})


def build_view_placement():
    calc = RUN["ns"]["calc_view_placement"]
    for kwargs in PI:
        run(calc, dict(kwargs))


def build_picture_rect():
    calc = RUN["ns"]["calc_picture_rect"]
    for kwargs in PI[::3][:40]:
        run(calc, dict(kwargs))


def build_view_borders():
    calc = RUN["ns"]["calc_view_borders"]
    for kwargs in PI[1::3][:40]:
        run(calc, dict(kwargs))


def build_view_geometry():
    calc = RUN["ns"]["calc_view_geometry"]
    for kwargs in PI[::2][:45]:
        run(calc, dict(kwargs))


def build_view_shift():
    calc = RUN["ns"]["calc_view_shift"]
    for kwargs in PI[::3][:40]:
        run(calc, dict(kwargs))


def build_shift_range():
    calc = RUN["ns"]["calc_shift_range"]
    for kwargs in PI[2::3][:40]:
        run(calc, dict(kwargs))


def build_view_step():
    calc = RUN["ns"]["calc_view_step"]
    for kwargs in PI[::4][:32]:
        run(calc, dict(kwargs))


def build_render_size():
    calc = RUN["ns"]["calc_render_size"]
    placement_fn = RUN["ns"]["calc_view_placement"]
    count = 0
    for kwargs in PI[::5]:
        placement = placement_fn(**kwargs)
        if placement is None:
            continue
        frame = kwargs["frame_size"]
        crop = kwargs["view"].crop
        region = RUN["ns"]["calc_crop_region"](frame, crop)
        picture_sizes = [frame, (region[2], region[3])]
        variants = [
            (1.0, None),
            (2.0, None),
            (1.5, None),
            (1.0, (frame[0] * 2, frame[1] * 2)),
            (1.0, (frame[0], frame[1])),
            (3.0, (region[2] * 4, region[3] * 4)),
        ]
        for picture_size in picture_sizes:
            for device_ratio, sharp_in in variants:
                run(
                    calc,
                    {
                        "picture_size": picture_size,
                        "placement": placement,
                        "device_ratio": device_ratio,
                        "pixel_aspect": kwargs["pixel_aspect"],
                        "transform": kwargs["transform"],
                        "sharp_in": sharp_in,
                    },
                )
                count += 1
                if count >= 42:
                    return


def build_picture_shape():
    calc = RUN["ns"]["calc_picture_shape"]
    Base = RUN["VideoCrop"]
    for frame in [(1920, 1080), (720, 576), (1080, 1920), (640, 480), (853, 480),
                  (1000, 1000), (3840, 2160), (320, 360)]:
        for crop in CROPS[:4]:
            run(calc, {"frame_size": frame, "crop": Base(*crop),
                       "transform": T("none"), "pixel_aspect": 1.0})
    for transform in TRANSFORMS:
        run(calc, {"frame_size": (720, 576), "crop": Base(0, 0, 0, 0),
                   "transform": T(transform), "pixel_aspect": 64 / 45})
    for pixel_aspect in [32 / 27, 64 / 45, 2.0, 0.75]:
        run(calc, {"frame_size": (720, 576), "crop": Base(10, 0, 20, 0),
                   "transform": T("rotate_90"), "pixel_aspect": pixel_aspect})
    for frame, pixel_aspect in [((0, 1080), 1.0), ((1920, 0), 1.0), ((0, 0), 1.0),
                                ((1920, 1080), 0.0)]:
        run(calc, {"frame_size": frame, "crop": Base(0, 0, 0, 0),
                   "transform": T("none"), "pixel_aspect": pixel_aspect})


def build_frame_pixel_shape():
    calc = RUN["ns"]["calc_frame_pixel_shape"]
    for frame in [(1920, 1080), (1080, 1920), (720, 576), (320, 360), (16, 16),
                  (1000, 1000), (853, 480)]:
        for transform in TRANSFORMS:
            run(calc, {"frame_size": frame, "transform": T(transform),
                       "pixel_aspect": 1.0})
    for frame, transform, pixel_aspect in [
        ((720, 576), "none", 64 / 45),
        ((720, 576), "rotate_90", 64 / 45),
        ((320, 360), "none", 2.0),
        ((320, 360), "transpose", 2.0),
        ((1920, 1080), "none", 32 / 27),
        ((1920, 1080), None, 1.0),
    ]:
        run(calc, {"frame_size": frame, "transform": T(transform),
                   "pixel_aspect": pixel_aspect})
    for frame in [(0, 0), (0, 1080), (1920, 0)]:
        run(calc, {"frame_size": frame, "transform": T("none"), "pixel_aspect": 1.0})


def build_full_pixel_shape():
    calc = RUN["ns"]["calc_full_pixel_shape"]
    for frame in [(1920, 1080), (720, 576), (320, 360), (1080, 1920), (1000, 1000),
                  (853, 480)]:
        for transform in ["none", "rotate_90", "rotate_180", "transpose", "hflip"]:
            run(calc, {"frame_size": frame, "transform": T(transform),
                       "pixel_aspect": 1.0})
    for frame, transform, pixel_aspect in [
        ((720, 576), "none", 64 / 45),
        ((720, 576), "rotate_90", 64 / 45),
        ((320, 360), "none", 2.0),
        ((320, 360), "transpose", 2.0),
        ((1920, 1080), "rotate_270", 32 / 27),
        ((1920, 1080), "none", 0.75),
    ]:
        run(calc, {"frame_size": frame, "transform": T(transform),
                   "pixel_aspect": pixel_aspect})


def build_full_size():
    calc = RUN["ns"]["calc_full_size"]
    for frame in [(1920, 1080), (720, 576), (320, 360), (853, 480), (1080, 1920),
                  (16, 16), (0, 0)]:
        run(calc, {"picture_size": frame, "transform": T("none"), "pixel_aspect": 1.0})
    for frame, transform, pixel_aspect in [
        ((720, 576), "none", 64 / 45),
        ((720, 576), "rotate_90", 64 / 45),
        ((320, 360), "none", 2.0),
        ((320, 360), "antitranspose", 2.0),
        ((1920, 1080), "none", 32 / 27),
        ((640, 480), "rotate_90", 1.0),
        ((0, 1080), "none", 1.0),
        ((1920, 1080), "none", 0.0),
    ]:
        run(calc, {"picture_size": frame, "transform": T(transform),
                   "pixel_aspect": pixel_aspect})


def build_shown_pixel_aspect():
    calc = RUN["ns"]["calc_shown_pixel_aspect"]
    for frame in [(1920, 1080), (720, 576), (1080, 1920), (640, 480), (1000, 1000)]:
        for aspect in ASPECTS[:7]:
            run(calc, {"frame_size": frame, "transform": T("none"),
                       "aspect_ratio": aspect, "pixel_aspect": 1.0})
    for transform in TRANSFORMS:
        run(calc, {"frame_size": (720, 576), "transform": T(transform),
                   "aspect_ratio": "16:9", "pixel_aspect": 64 / 45})
    for frame, aspect, pixel_aspect in [
        ((720, 576), "16:9", 64 / 45),
        ((720, 576), "", 64 / 45),
        ((720, 576), "abc", 64 / 45),
        ((320, 360), "16:9", 2.0),
        ((1920, 1080), "0.1:1", 1.0),
        ((1920, 1080), "10:1", 1.0),
        ((1920, 1080), "11:1", 1.0),
    ]:
        run(calc, {"frame_size": frame, "transform": T("rotate_90"),
                   "aspect_ratio": aspect, "pixel_aspect": pixel_aspect})
    for frame in [(0, 1080), (1920, 0)]:
        run(calc, {"frame_size": frame, "transform": T("none"),
                   "aspect_ratio": "16:9", "pixel_aspect": 1.0})


def build_ratio_crop():
    calc = RUN["ns"]["calc_ratio_crop"]
    for frame in [(1920, 1080), (1080, 1920), (640, 480), (853, 480), (1000, 1000),
                  (720, 576), (3840, 2160), (16, 16)]:
        for ratio in CROP_RATIOS:
            run(calc, {"frame_size": frame, "transform": T("none"),
                       "crop_ratio": ratio, "pixel_aspect": 1.0})
    for transform in TRANSFORMS:
        run(calc, {"frame_size": (720, 576), "transform": T(transform),
                   "crop_ratio": "2.35:1", "pixel_aspect": 64 / 45})
    for frame, ratio, pixel_aspect in [
        ((720, 576), "5:4", 64 / 45),
        ((320, 360), "16:9", 2.0),
        ((1920, 1080), "0.1:1", 1.0),
        ((1920, 1080), "10:1", 1.0),
        ((1920, 1080), "abc", 1.0),
        ((1920, 1080), "", 1.0),
        ((1920, 1080), "2.35:1", 0.0),
    ]:
        run(calc, {"frame_size": frame, "transform": T("rotate_270"),
                   "crop_ratio": ratio, "pixel_aspect": pixel_aspect})
    for frame in [(0, 1080), (1920, 0)]:
        run(calc, {"frame_size": frame, "transform": T("none"),
                   "crop_ratio": "16:9", "pixel_aspect": 1.0})


def build_parse_aspect_ratio():
    calc = RUN["ns"]["parse_aspect_ratio"]
    strings = [
        "16:9", "4:3", "2.35:1", "2.21:1", "2.39:1", "1:1", "9:16", "21:9",
        "5:4", "16:10", "1.85:1", "0.1:1", "10:1", "0.10001:1", "9.999:1",
        "1.7777777777777777:1", "16.0:9.0", "1e1:1", "1.5e0:1", "16:9.5",
        # invalid / edge strings (all expected None)
        "", "abc", "16", "16:", ":9", "16:9:1", "0:9", "9:0", "0:0", "-16:9",
        "16:-9", " 16:9", "16:9 ", " 16:9 ", "16 : 9", "1:0.05", "0.05:1",
        "1:0.1", "10.0001:1", "100:1", "1:100", "inf:1", "nan:1", "1e400:1",
        "0.1", "16,9", "16/9", "16\\9", "＋16:9", "16:9\n", "\t16:9",
        "1:1:1", "--1:2", "0.0:1",
    ]
    for text in strings:
        run(calc, {"text": text})


def build_whole_placement():
    calc = RUN["ns"]["calc_whole_placement"]
    for frame, pane in [((1920, 1080), (1600, 900)), ((1080, 1920), (600, 1000)),
                        ((3840, 2160), (1920, 1080)), ((640, 480), (800, 600)),
                        ((853, 480), (1280, 720))]:
        for transform in ["none", "rotate_90", "hflip"]:
            for crop in [(0, 0, 0, 0), (100, 50, 60, 70)]:
                run(calc, {"frame_size": frame, "pane_size": pane,
                           "view": V(crop=crop, shift=(40, 20)),
                           "transform": T(transform), "pixel_aspect": 1.0})
    # anamorphic and zoomed
    for pixel_aspect in [32 / 27, 64 / 45, 2.0]:
        run(calc, {"frame_size": (720, 576), "pane_size": (1280, 720),
                   "view": V(), "transform": T("none"),
                   "pixel_aspect": pixel_aspect})
    for scale in [2.0, 5.0, 10.0]:
        run(calc, {"frame_size": (1920, 1080), "pane_size": (800, 600),
                   "view": V(scale=scale), "transform": T("none"),
                   "pixel_aspect": 1.0})
        # clamps: side past _WHOLE_MAX_SIDE / pixels past _WHOLE_MAX_PIXELS
        run(calc, {"frame_size": (1920, 1080), "pane_size": (2560, 1080),
                   "view": V(scale=scale), "transform": T("none"),
                   "pixel_aspect": 1.0})
        run(calc, {"frame_size": (3840, 2160), "pane_size": (1600, 900),
                   "view": V(scale=scale), "transform": T("rotate_90"),
                   "pixel_aspect": 1.0})
        run(calc, {"frame_size": (1920, 1080), "pane_size": (4000, 2000),
                   "view": V(scale=scale, past=True), "transform": T("none"),
                   "pixel_aspect": 1.0})
    for frame, pane in [((0, 0), (800, 600)), ((1920, 1080), (0, 0))]:
        run(calc, {"frame_size": frame, "pane_size": pane, "view": V(),
                   "transform": T("none"), "pixel_aspect": 1.0})


def build_whole_geometry():
    calc = RUN["ns"]["calc_whole_geometry"]
    for frame, pane in [((1920, 1080), (1600, 900)), ((1080, 1920), (600, 1000)),
                        ((3840, 2160), (1920, 1080)), ((853, 480), (1280, 720))]:
        for is_turned in [False, True]:
            for transform in ["none", "rotate_90", "transpose"]:
                run(calc, {"frame_size": frame, "pane_size": pane,
                           "view": V(crop=(40, 30, 40, 30), shift=(30, -20)),
                           "transform": T(transform), "is_turned": is_turned,
                           "pixel_aspect": 1.0})
    for pixel_aspect in [32 / 27, 64 / 45, 2.0]:
        run(calc, {"frame_size": (720, 576), "pane_size": (1280, 720),
                   "view": V(), "transform": T("none"), "is_turned": False,
                   "pixel_aspect": pixel_aspect})
        run(calc, {"frame_size": (720, 576), "pane_size": (1280, 720),
                   "view": V(), "transform": T("rotate_90"), "is_turned": True,
                   "pixel_aspect": pixel_aspect})
    for scale in [2.0, 5.0, 10.0]:
        run(calc, {"frame_size": (1920, 1080), "pane_size": (2560, 1080),
                   "view": V(scale=scale), "transform": T("none"),
                   "is_turned": False, "pixel_aspect": 1.0})
    for frame, pane in [((0, 0), (800, 600)), ((1920, 1080), (0, 0))]:
        run(calc, {"frame_size": frame, "pane_size": pane, "view": V(),
                   "transform": T("none"), "is_turned": False, "pixel_aspect": 1.0})


def build_moved_shift():
    calc = RUN["ns"]["calc_moved_shift"]
    for index, kwargs in enumerate(PI[::4][:30]):
        for steps in [(0, 0), (1, 1), (-1, -1), (3, -2), (100, 100), (-1000, 500)]:
            run(calc, dict(kwargs, steps=steps))
            if index > 8:
                break
    for kwargs in PI[:6]:
        for steps in [(2, 2), (-2, -2)]:
            run(calc, dict(kwargs, steps=steps))


def build_dragged_shift():
    calc = RUN["ns"]["calc_dragged_shift"]
    moves = [(0.0, 0.0), (10.0, -10.0), (0.001, 0.002), (500.0, 300.0),
             (-1000.0, 800.0), (2500.0, -1600.0), (1.0, 1.0), (-7.5, 3.25)]
    for kwargs in PI[::4][:28]:
        for moved in moves:
            run(calc, dict(kwargs, moved=moved))


def build_zoomed_shift():
    calc = RUN["ns"]["calc_zoomed_shift"]
    focuses = [(400, 300), (0, 0), (800, 600), (250, 900), (-100, -50), (1600, 900)]
    scales = [1.0, 1.25, 2.0, 5.0, 10.0]
    index = 0
    for kwargs in PI[::4][:30]:
        scale = scales[index % len(scales)]
        focus = focuses[index % len(focuses)]
        kept_variants = [(None, None), (10.0, 20.0), (0.0, None), (None, 0.0)]
        kept = kept_variants[index % len(kept_variants)]
        run(calc, dict(kwargs, scale=scale, focus=focus, kept=kept))
        run(calc, dict(kwargs, scale=scale, focus=focus, kept=kept))
        index += 1
    # zoom-out and zoom-in on a panned picture, kept point carried
    base = dict(PI[0])
    for scale, focus, kept in [
        (0.5, (400, 300), (12.0, 8.0)),
        (2.0, (400, 300), (12.0, 8.0)),
        (10.0, (799, 599), (5.5, 6.5)),
    ]:
        run(calc, dict(base, scale=scale, focus=focus, kept=kept))
    # degenerate -> documented early return
    for frame, pane in [((0, 0), (800, 600)), ((1920, 1080), (0, 0))]:
        run(calc, {"frame_size": frame, "pane_size": pane, "view": V(scale=2.0),
                   "scale": 2.0, "focus": (400, 300), "transform": T("none"),
                   "kept": (None, None), "pixel_aspect": 1.0})


def build_selection_zoom():
    calc = RUN["ns"]["calc_selection_zoom"]
    selections = [
        (100, 100, 400, 300), (0, 0, 200, 200), (700, 500, 200, 150),
        (350, 250, 100, 100), (0, 0, 800, 600), (-50, -50, 200, 200),
        (750, 550, 200, 200), (0, 0, 1, 1), (400, 300, 400, 300),
        (100, 100, 50, 400), (-400, -300, 400, 300), (900, 700, 100, 100),
        (0, 0, 0, 0), (300, 200, 10, 10),
    ]
    rooms = [None, (800, 600), (600, 450), (1600, 900)]
    max_scales = [10.0, 2.0, 1.0]
    index = 0
    for kwargs in PI[::3][:26]:
        selection = selections[index % len(selections)]
        room = rooms[index % len(rooms)]
        max_scale = max_scales[index % len(max_scales)]
        run(calc, dict(kwargs, selection=selection, max_scale=max_scale, room=room))
        index += 1
    for selection in selections:
        run(calc, dict(PI[0], selection=selection, max_scale=10.0, room=None))
    # nothing over the picture / nothing to work from
    for selection in [(2000, 2000, 100, 100), (-500, -500, 100, 100)]:
        run(calc, dict(PI[0], selection=selection, max_scale=10.0, room=None))
    for frame, pane in [((0, 0), (800, 600)), ((1920, 1080), (0, 0))]:
        run(calc, {"frame_size": frame, "pane_size": pane, "view": V(),
                   "selection": (100, 100, 200, 200), "transform": T("none"),
                   "max_scale": 10.0, "room": None, "pixel_aspect": 1.0})


def build_shared_view():
    calc = RUN["ns"]["calc_shared_view"]
    for kwargs in PI[::4][:30]:
        run(calc, dict(kwargs))
    for kwargs in PI[:4]:
        run(calc, dict(kwargs))
    # mismatched aspects: the point at the middle / the room share differs
    for frame, pane, view in [
        ((640, 480), (1600, 900), V(mode="fit")),
        ((1000, 1000), (800, 600), V()),
        ((1920, 1080), (600, 1000), V(mode="fit")),
        ((853, 480), (800, 500), V(scale=2.0, shift=(50, -30))),
        ((1080, 1920), (1000, 1000), V(anchor="bottom_right", shift=(-40, 40))),
        ((3840, 2160), (100, 60), V(mode="stretch")),
    ]:
        run(calc, {"frame_size": frame, "pane_size": pane, "view": view,
                   "transform": T("none"), "pixel_aspect": 1.0})


def build_followed_view():
    calc = RUN["ns"]["calc_followed_view"]
    shared_fn = RUN["ns"]["calc_shared_view"]
    source_configs = [
        ((1920, 1080), (800, 600), V(shift=(100, 50), scale=2.0)),
        ((1920, 1080), (800, 600), V(mode="fit", crop=(40, 30, 40, 30))),
        ((1080, 1920), (600, 1000), V(scale=1.25, anchor="top_left", shift=(40, 30))),
        ((3840, 2160), (1600, 900), V(mode="fill", fill_limit=30)),
        ((640, 480), (100, 60), V(scale=5.0, shift=(-100, 80), past=True)),
        ((720, 576), (1280, 720), V(mode="fit")),
    ]
    count = 0
    for frame, pane, view in source_configs:
        shared = shared_fn(frame, pane, view, T("none"), pixel_aspect=1.0)
        if shared is None:
            continue
        targets = [
            # same video, same pane: shift taken as it is
            (frame, pane, V(shift=(0, 0)), "none"),
            # other frame, other pane: picture put where the other's stands
            ((1280, 720), (640, 480), V(), "none"),
            ((1080, 1920), (600, 1000), V(), "none"),
            ((1920, 1080), (800, 600), V(), "rotate_270"),
            ((853, 480), (800, 500), V(scale=1.0, anchor="bottom_right"), "none"),
            ((1920, 1080), (800, 600), V(), "none"),
        ]
        for target_frame, target_pane, target_view, transform in targets:
            run(calc, {"frame_size": target_frame, "pane_size": target_pane,
                       "view": target_view, "shared": shared,
                       "transform": T(transform), "pixel_aspect": 1.0})
            count += 1
        if count > 34:
            break


def build_vlc_picture():
    calc = RUN["ns"]["calc_vlc_picture"]
    geometry_fn = RUN["ns"]["calc_view_geometry"]
    for kwargs in PI[::6][:14]:
        geometry = geometry_fn(**kwargs)
        for window in [kwargs["pane_size"], (1920, 1080), (800, 600), (640, 480)]:
            run(calc, {"frame_size": kwargs["frame_size"], "geometry": geometry,
                       "window_size": window})
    handcrafted = [
        ((1920, 1080), ("16:9", "+0+0+0+0"), (1920, 1080)),
        ((1920, 1080), ("16:9", "+0+0+0+0"), (1600, 900)),
        ((1920, 1080), ("4:3", "+0+0+0+0"), (1600, 900)),
        ((1920, 1080), ("32:27", "+10+20+30+40"), (1280, 720)),
        ((720, 576), ("16:9", "+0+0+0+0"), (1280, 720)),
        ((1920, 1080), ("0:0", "+0+0+0+0"), (800, 600)),
        ((1920, 1080), ("16:9", "+2000+0+0+0"), (800, 600)),
        ((0, 1080), ("16:9", "+0+0+0+0"), (800, 600)),
        ((1920, 1080), ("16:9", "+0+0+0+0"), (0, 600)),
    ]
    for frame, geometry, window in handcrafted:
        run(calc, {"frame_size": frame, "geometry": geometry, "window_size": window})


def build_shape_override():
    calc = RUN["ns"]["_shape_override"]
    frames = [(1920, 1080), (720, 576), (3840, 2160), (1080, 1920)]
    shapes = [(1600, 900), (800, 600), (393, 189), (1000, 1000), (1, 1),
              (2560, 1080), (7, 13), (1920, 803)]
    regions = [(1920, 1080), (720, 576), (1000, 500), (1, 1), (1919, 1079)]
    index = 0
    for shape in shapes:
        for region in regions:
            frame = frames[index % len(frames)]
            run(calc, {"shape_w": shape[0], "shape_h": shape[1],
                       "frame_size": frame, "region_size": region})
            index += 1
    # degenerate shapes -> upstream raises (see errors.json)
    for shape in [(0, 900), (1600, 0), (0, 0)]:
        run(calc, {"shape_w": shape[0], "shape_h": shape[1],
                   "frame_size": (1920, 1080), "region_size": (1920, 1080)})


# --------------------------------------------------------------------------
# non-vacuity checks
# --------------------------------------------------------------------------
def build_non_vacuity():
    placement_fn = RUN["ns"]["calc_view_placement"]
    targets, sources = set(), set()
    for case in CASES["calc_view_placement"]:
        expected = case["expected"]
        if expected is None:
            continue
        targets.add(tuple(expected["target"]))
        sources.add(tuple(expected["source"]))

    differing = 0
    compared = 0
    for frame in [(1920, 1080), (1080, 1920), (640, 480), (3840, 2160)]:
        for pane in [(1600, 900), (800, 600), (1000, 1000), (100, 60)]:
            fill = placement_fn(frame, pane, V(mode="fill"))
            fit = placement_fn(frame, pane, V(mode="fit"))
            compared += 1
            if fill is not None and fit is not None and (
                fill.target != fit.target or fill.source != fit.source
            ):
                differing += 1

    crop_cases = 0
    zoom_cases = 0
    pan_cases = 0
    for case in CASES["calc_view_placement"]:
        kwargs = case["kwargs"]
        view = kwargs["view"]
        if any(view["crop"].values()):
            crop_cases += 1
        if view["scale"] != 1.0:
            zoom_cases += 1
        if view["shift"]["X"] or view["shift"]["Y"]:
            pan_cases += 1

    report = {
        "distinct_target_rects": len(targets),
        "distinct_source_rects": len(sources),
        "fit_vs_fill_pairs_compared": compared,
        "fit_vs_fill_pairs_differing": differing,
        "fit_vs_fill_differing_share": differing / compared,
        "cases_with_non_zero_crop": crop_cases,
        "cases_with_scale_not_1": zoom_cases,
        "cases_with_non_zero_shift": pan_cases,
    }
    thresholds = [
        (report["distinct_target_rects"] >= 20, "distinct target rects"),
        (report["distinct_source_rects"] >= 20, "distinct source rects"),
        (report["fit_vs_fill_differing_share"] >= 0.1, "fit/fill differ share"),
        (report["cases_with_non_zero_crop"] >= 20, "non-zero crop cases"),
        (report["cases_with_scale_not_1"] >= 20, "zoom cases"),
        (report["cases_with_non_zero_shift"] >= 20, "pan cases"),
    ]
    for ok, what in thresholds:
        if not ok:
            raise SystemExit(f"non-vacuity check failed: {what}")
    return report


# --------------------------------------------------------------------------
# manifest / README
# --------------------------------------------------------------------------
FUNCTIONS = [
    # (name, priority group, output shape note, units note)
    ("calc_crop_region", "core", "[x, y, width, height] ints, frame pixels",
     "crop margins are frame pixels per side; the result is clamped to the frame, at least 1px each way"),
    ("calc_view_placement", "core", "ViewPlacement dict {source:[x,y,w,h], target:[x,y,w,h]} or null",
     "source rect = frame pixels (crop + shift coordinates), target rect = pane pixels, clipped to the pane"),
    ("calc_view_geometry", "core", "[aspect_override, crop_geometry] strings (never null)",
     "libvlc strings: override 'A:B', crop '+left+top+right+bottom' in frame pixels"),
    ("calc_picture_rect", "core", "[x, y, width, height] floats, or null",
     "unclipped picture rect in pane pixels (may extend past the pane)"),
    ("calc_picture_shape", "core", "float (width/height) or null",
     "shown picture aspect after crop, transform and pixel_aspect"),
    ("parse_aspect_ratio", "core", "float or null",
     "no units; accepted range is [_MIN_ASPECT_RATIO, _MAX_ASPECT_RATIO] = [0.1, 10.0]"),
    ("calc_shown_pixel_aspect", "core", "float",
     "sample aspect ratio of a frame pixel that shows a chosen aspect ratio"),
    ("calc_ratio_crop", "core", "VideoCrop dict {Left,Top,Right,Bottom}, frame pixels",
     "crop margins in frame pixels, split evenly between the two sides the picture is too long between"),
    ("calc_view_borders", "core", "VideoCrop dict {Left,Top,Right,Bottom}, frame pixels",
     "whole-pixel borders of the source rect, zoom included, at least 1px each way"),
    ("calc_frame_pixel_shape", "core", "[unit_x, unit_y] floats",
     "relative size of a frame pixel on screen (a rotation squeezes the turned picture)"),
    ("calc_full_pixel_shape", "core", "[unit_x, unit_y] floats",
     "frame pixel size that keeps the whole picture, grown so no side shrinks"),
    ("calc_full_size", "core", "[width, height] ints >= 1 (or [0,0] for an empty picture)",
     "whole frame pixels of square ones"),
    ("calc_render_size", "core", "[width, height] ints >= 2",
     "device pixels to draw; placement.source is in frame pixels, placement.target in pane pixels"),
    ("calc_whole_placement", "core", "ViewPlacement dict or null",
     "source is always the whole frame; target in pane pixels, may extend past the pane; null past _WHOLE_MAX_SIDE/_WHOLE_MAX_PIXELS"),
    ("calc_whole_geometry", "core", "[aspect_override, crop_geometry] strings or null",
     "stored orientation; is_turned transposes the frame for placement and inverts pixel_aspect"),
    ("calc_view_shift", "pan/zoom", "VideoShift dict {X,Y}, ints",
     "whole frame pixels; the clamped effective shift"),
    ("calc_shift_range", "pan/zoom", "[lowest, highest], each a VideoShift dict, ints",
     "whole frame pixels; 0 is always inside"),
    ("calc_view_step", "pan/zoom", "[step_x, step_y] ints",
     "whole frame pixels per move, SHIFT_STEP=0.05 of the shown part"),
    ("calc_moved_shift", "pan/zoom", "VideoShift dict {X,Y}",
     "steps are counts of moves; the shift is whole frame pixels"),
    ("calc_dragged_shift", "pan/zoom", "[VideoShift, [left_x, left_y]]",
     "moved in pane pixels; the leftover is in pane pixels too"),
    ("calc_zoomed_shift", "pan/zoom", "[VideoShift, [kept_x, kept_y]]",
     "focus in pane pixels; kept in frame pixels from the picture's near edge, null where none kept"),
    ("calc_selection_zoom", "pan/zoom", "[scale, VideoShift] or null",
     "selection in pane pixels; scale in hundredths, capped by max_scale"),
    ("calc_shared_view", "view sync", "SharedView dict {view, frame_size, pane_size, transform, place_x, place_y, pixel_aspect} or null",
     "AxisPlace.share is a share of the picture when is_middle, else of the room beside it"),
    ("calc_followed_view", "view sync", "ViewParams dict or null",
     "scale and anchor come from the shared view; shift in whole frame pixels"),
    ("calc_vlc_picture", "bonus", "[x, y, width, height] ints or null",
     "VLC 3 vout_display_PlacePicture emulation, window pixels"),
    ("_shape_override", "private helper", "[override_num, override_den] ints",
     "VLC aspect override; terms bounded by _VLC_UINT_LIMIT; [0,0] resets to native aspect"),
]

GROUP_NOTES = {
    "core": "Needed for MVP #11: cropping, fit/fill/stretch placement, libvlc geometry strings.",
    "pan/zoom": "Needed for pan/zoom bounds and zoom-to-cursor.",
    "view sync": "Needed for P2.4 view_sync.",
    "bonus": "Extra coverage the Rust port can also pin.",
    "private helper": "Private upstream helper, included because its Fraction limiting is the subtlest part of the geometry.",
}

# documented per-function quirks, surfaced in manifest.json
QUIRKS = {
    "calc_crop_region": "x/y clamp to [0, side-1]; width/height clamp to >= 1, so over-cropping yields a 1px region, never 0 or negative.",
    "calc_view_placement": "view.aspect_ratio and view.crop_ratio are NOT read here; the caller folds the aspect override into pixel_aspect via calc_shown_aspect (calc_shown_pixel_aspect). Returns None when frame, pane, scale or pixel_aspect is <= 0, or when the clipped target has a 0 side.",
    "calc_view_geometry": "never None: with nothing placeable it falls back to the whole-frame override plus the user's crop.",
    "calc_render_size": "each side is max(round(x), 2), so never below 2px; sharp_in only raises the cap, never lowers it (has_room >= 1).",
    "calc_full_size": "returns (0, 0) if any picture side is 0; otherwise max(round(x), 1) per side.",
    "parse_aspect_ratio": "splits on the FIRST ':' only; returns None (no exception) for malformed, zero-divisor, empty, negative, inf and nan text, and for ratios outside [0.1, 10.0].",
    "calc_view_shift": "returns the clamped shift; the stored view.shift may be outside the range.",
    "calc_shift_range": "_ROUNDING_SLACK=1e-6 is subtracted before ceil (low) and added before floor (high), so 0 is always in range.",
    "calc_view_step": "step = max(round(shown * 0.05), 1), negated when the picture is bigger than the pane on that axis.",
    "calc_moved_shift": "moves land on whole multiples of the step measured from the anchor (via _on_steps), then get clamped.",
    "calc_dragged_shift": "leftover is only reported where the picture was NOT held; a held move reports 0.0 leftover.",
    "calc_zoomed_shift": "on an axis where the zoomed picture fits the pane, the shift is 0 and kept is None unless is_shift_past_edges; kept is dropped (None) on any axis that was clamped.",
    "calc_selection_zoom": "scale = max(floor(scale*100 + 1e-6)/100, view.scale), capped by max_scale; None when under _ROUNDING_SLACK of the selection is over the picture, or nothing can be worked out.",
    "calc_shared_view": "share is a share of the picture when is_middle is true, else a share of the room (pane - picture); a picture that fits exactly reports share = anchor.",
    "calc_whole_placement": "None when max(whole_w, whole_h) > 16000 (_WHOLE_MAX_SIDE) or whole_w*whole_h > 32_000_000 (_WHOLE_MAX_PIXELS); both tests are strict '>'.",
    "calc_whole_geometry": "when is_turned, the frame size is transposed AND pixel_aspect inverted for placement, and the resulting shape is transposed back.",
    "calc_vlc_picture": "returns None when any of override terms, frame sides or window sides is <= 0; uses integer (floor) division like VLC's 32-bit sums.",
    "_shape_override": "sar bounded by Fraction.limit_denominator on the inverse when sar >= 1; a degenerate shape raises ZeroDivisionError upstream (see errors.json) even though the docstring says (0,0).",
}


def signature_record(func):
    signature = inspect.signature(func)
    parameters = []
    for parameter in signature.parameters.values():
        parameters.append(
            {
                "name": parameter.name,
                "kind": parameter.kind.name,
                "default": None
                if parameter.default is inspect.Parameter.empty
                else repr(parameter.default),
                "annotation": None
                if parameter.annotation is inspect.Parameter.empty
                else str(parameter.annotation)
                .replace("gridplayer.params.static.", "")
                .replace("gridplayer.utils.aspect_calc.", ""),
            }
        )
    return {
        "signature": f"{func.__name__}{signature}",
        "parameters": parameters,
        "returns": None
        if signature.return_annotation is inspect.Signature.empty
        else str(signature.return_annotation)
        .replace("gridplayer.params.static.", "")
        .replace("gridplayer.utils.aspect_calc.", ""),
    }


COMMON_INPUT_FIELDS = {
    "frame_size": "[width, height] ints, frame (video output) pixels",
    "pane_size": "[width, height] ints, pane (cell/view widget) pixels",
    "picture_size": "[width, height] ints, picture pixels",
    "video_dimensions": "[width, height] ints, video pixels",
    "window_size": "[width, height] ints, window pixels for calc_vlc_picture",
    "crop": "VideoCrop dict {Left,Top,Right,Bottom}, ints, FRAME PIXELS (never percent)",
    "shift": "VideoShift dict {X,Y}, ints, WHOLE FRAME PIXELS (positive = right/down)",
    "view": "ViewParams dict {cell_view_mode, scale, crop, anchor, shift, is_shift_past_edges, aspect_ratio, crop_ratio, is_aspect_ratio_listed, is_crop_ratio_listed, fill_limit}",
    "cell_view_mode": '"fill" | "fit" | "stretch" (VideoCellViewMode)',
    "anchor": '"center" | "top" | "bottom" | "left" | "right" | "top_left" | "top_right" | "bottom_left" | "bottom_right" (VideoAnchor)',
    "transform": '"none" | "rotate_90" | "rotate_180" | "rotate_270" | "hflip" | "vflip" | "transpose" | "antitranspose" | null (VideoTransform)',
    "pixel_aspect": "float sample aspect ratio: width of a frame pixel for its height, before the transform",
    "placement": "ViewPlacement dict {source:[x,y,w,h], target:[x,y,w,h]}; source in frame pixels, target in pane pixels",
    "selection": "[x, y, width, height] floats, PANE pixels",
    "focus": "[x, y] floats, PANE pixels",
    "moved": "[dx, dy] floats, PANE pixels",
    "kept": "[x, y] with nullable floats, FRAME pixels from the picture's near edge",
    "room": "[width, height] floats, PANE pixels, or null",
    "sharp_in": "[width, height] ints, device pixels, or null",
    "steps": "[right_steps, down_steps] ints, counts of moves",
    "geometry": "[aspect_override, crop_geometry] strings as produced by calc_view_geometry",
    "shared": "SharedView dict as produced by calc_shared_view",
    "place_x / place_y": "AxisPlace dict {is_middle: bool, share: float}",
    "aspect_ratio / crop_ratio": 'strings like "16:9"; "" means none. The "own"/"none" sentinels are resolved BEFORE aspect_calc and are not used here',
    "fill_limit": "int percent of the picture Fill may cut, NO_FILL_LIMIT=100 for any",
}


def build_readme(manifest, non_vacuity, upstream_sha):
    rows = []
    for name in manifest["function_order"]:
        record = manifest["functions"][name]
        rows.append(f"| `{name}` | {record['count']} | {record['units_note']} |")
    total = manifest["total_cases"]
    return f"""# Picture Geometry Golden Oracle (upstream `aspect_calc.py`)

Deterministic input -> expected-output bundle for porting
`gridplayer/utils/aspect_calc.py` (upstream `{upstream_sha}`) to Rust
(Issue #11 / P1.5). Every expected value was produced by calling the **real
upstream Python function**, never by hand.

- Generated by `generate_geometry_oracle.py` (seed `{SEED}`, Python pinned to 3.12).
- Case payloads: `cases/<function>.json` — `{{"kwargs": {{...}}, "expected": <json>}}`.
- Signatures: `signatures.json`; function index: `manifest.json`.
- Provenance and re-check: `replay_oracle.py` decodes every `kwargs` dict,
  calls upstream again and asserts the recorded `expected` matches (exactly
  for ints/strings/None, bit-identically for floats on the same Python).
- Inputs that make upstream raise live in `errors.json` with a note.

## Summary

| function | cases | units |
|---|---|---|
{chr(10).join(rows)}

**Total: {total} cases** across {len(manifest['function_order'])} functions.

Non-vacuity (checked by the generator, see `non_vacuity.json`):

```json
{json.dumps(non_vacuity, indent=2)}
```

## Reproduce / verify

This bundle is committed at `tests/fixtures/geometry/`; the Rust port is checked
against it by `ext/player-core/tests/geometry_parity.rs`. The generator lives in
the repository as `scripts/parity/export_geometry_oracle.py` (upstream pin:
`scripts/parity/baseline.json`). `--out` defaults to a scratch directory, so a
plain run never rewrites the committed fixtures.

```bash
upstream=.cache/gridplayer-upstream
uv run --isolated --python 3.12 python scripts/parity/export_geometry_oracle.py \\
    --out /tmp/np-geometry-oracle --upstream "$upstream"

# the committed data must be exactly what the generator produces
diff -r /tmp/np-geometry-oracle tests/fixtures/geometry \\
    --exclude=export_geometry_oracle.py --exclude=replay_oracle.py

# determinism: generate twice into scratch dirs and diff
uv run --isolated --python 3.12 python scripts/parity/export_geometry_oracle.py --out /tmp/a --upstream "$upstream"
uv run --isolated --python 3.12 python scripts/parity/export_geometry_oracle.py --out /tmp/b --upstream "$upstream"
diff -r /tmp/a /tmp/b          # only the bundle name differs, not the data

# encoding round-trip: replay every case against upstream
uv run --isolated --python 3.12 python tests/fixtures/geometry/replay_oracle.py \\
    --bundle /tmp/np-geometry-oracle --upstream "$upstream"
```

## JSON encoding (`to_jsonable` rules)

| Python value | JSON |
|---|---|
| `None` | `null` |
| `bool` / `str` | `true` / `"..."` |
| `int` | integer |
| `float` | number, full `repr` precision, always finite (non-finite raises) |
| `Enum` (`VideoCellViewMode`, `VideoAnchor`, `VideoTransform`) | its `.value` string (`"fill"`, `"top_left"`, `"rotate_90"`) |
| `Fraction` | `{{"fraction": "num/den", "float": <number>}}` |
| `NamedTuple` (`VideoCrop`, `VideoShift`, `ViewParams`, `AxisPlace`) | object keyed by field name |
| dataclass (`ViewPlacement`, `SharedView`) | object keyed by field name |
| dict | object |
| plain `tuple` / `list` (`Rect`, sizes, geometry strings, steps) | array |

`ViewParams` is always the full 10-field object, so a Rust test can build the
struct directly:

```json
{{"cell_view_mode": "fill", "scale": 1.0,
 "crop": {{"Left": 0, "Top": 0, "Right": 0, "Bottom": 0}},
 "anchor": "center", "shift": {{"X": 0, "Y": 0}},
 "is_shift_past_edges": false, "aspect_ratio": "", "crop_ratio": "",
 "is_aspect_ratio_listed": false, "is_crop_ratio_listed": false,
 "fill_limit": 100}}
```

To call upstream from Python, reconstruct the objects (see
`replay_oracle.py::decode_kwargs`), then `func(**kwargs)`: every case stores
the argument **names from the Python signature**, never positional order.

## Parameter meanings and units (read from the upstream docstrings)

- **`crop` (`VideoCrop`) is FRAME PIXELS per side** (`Left`, `Top`, `Right`,
  `Bottom`), *not* percent, *not* pane pixels. `calc_view_placement` says
  "the crop and the shift are in its pixels, the ones VLC crops in".
  `calc_crop_region` turns it into `(x, y, width, height)` and clamps:
  `x = min(Left, max(w - 1, 0))`, `width = max(w - Left - Right, 1)` — so
  over-cropping yields a 1-pixel region, never a negative one.
- **`crop_ratio` (`str`) is only a recipe for cropping**: `calc_ratio_crop`
  turns `"2.35:1"` into `VideoCrop` frame-pixel margins, taken evenly off the
  two sides the picture is too long between. `""` (or any invalid string)
  means "no ratio crop" and returns `VideoCrop(0, 0, 0, 0)`.
- **`shift` (`VideoShift`) is WHOLE FRAME PIXELS**, positive right/down,
  measured from the anchor's place. `calc_view_shift` returns the *effective*
  shift clamped into `calc_shift_range`; the stored `view.shift` may lie
  outside those bounds. `calc_moved_shift` takes `steps` in *moves*, not pixels.
- **`moved` in `calc_dragged_shift` is PANE PIXELS** (pointer travel);
  `calc_view_step` converts `SHIFT_STEP = 0.05` of the shown part into frame
  pixels.
- **`focus` in `calc_zoomed_shift` and `selection` in `calc_selection_zoom`
  are PANE PIXELS.** `kept` is *frame pixels from the picture's near edge*.
- **`pixel_aspect` is the sample aspect ratio (SAR)**, how wide a frame pixel
  is for its height, *before* the transform. The `aspect_ratio` string field
  of `ViewParams` is **not read by `calc_view_placement`**: the caller turns it
  into a SAR with `calc_shown_pixel_aspect` and passes that. The oracle cases
  follow the same rule, so `view.aspect_ratio` is inert in these inputs.
- **`scale` is a multiplier on the fit** (`1.0` = at the fit), upstream range
  `MIN_SCALE..MAX_SCALE = 1.0..10.0`; `calc_selection_zoom` returns a scale
  **in hundredths**, floored, never below `view.scale`.
- `placement.source` is in **frame pixels**, `placement.target` in **pane
  pixels** (`ViewPlacement` docstring): the source is exactly the part of the
  frame that lands in the target.
- `calc_whole_placement`'s target may extend **past** the pane (it is the
  window to put over the frame); `calc_view_placement`'s target is always
  clipped inside it.

## Upstream quirks the Rust port must replicate

1. `_MAX_ASPECT_RATIO = 10.0`, `_MIN_ASPECT_RATIO = 0.1`: `parse_aspect_ratio`
   returns `None` outside `[0.1, 10.0]`, so `"0.1:1"` and `"10:1"` pass but
   `"0.09:1"` / `"11:1"` do not. It splits on the first `:` only
   (`"16:9:1"` -> `None`) and returns `None` (never raises) for every
   malformed string, including `""`, `"0:0"`, negatives, `"inf:1"`, `"nan:1"`.
2. `_WHOLE_MAX_SIDE = 16000` **and** `_WHOLE_MAX_PIXELS = 32_000_000` clamp
   `calc_whole_placement` to `None`. Both tests are strict (`>`), and they are
   applied to the *pane scaled by the zoom*, not to the frame size.
3. `_VLC_UINT_LIMIT = (1 << 31) - 1` bounds the aspect-override terms in
   `_shape_override`, via `Fraction.limit_denominator` on the *inverse* when
   the value is `>= 1`, so VLC's 32-bit sums never overflow. A degenerate
   shape is *documented* to return `(0, 0)` — but upstream actually raises
   `ZeroDivisionError` first (recorded in `errors.json`); through
   `calc_view_geometry` the inputs are pre-clamped to `>= 1`, so it is
   unreachable there.
4. `_ROUNDING_SLACK = 1e-6` guards every "lands on a whole pixel" decision:
   subtracted before `ceil` for a low bound, added before `floor` for a high
   one, added before `math.floor(x + 0.5)`-style rounding.
5. Filling is *conditional*: `_is_fill_too_much` compares
   `(1 - min/max) * 100 > fill_limit + 1e-9`; when over the limit the fit
   becomes `min(fit_x, fit_y)` (i.e. Fit). The zoom is applied *after* that
   decision, so zooming never flips Fill into Fit.
6. `_source_borders` clamps to `[0, frame_side - 1]` and keeps **at least one
   pixel** each way, so a wildly mismatched pane can never send VLC a 0-size
   crop. `left + right <= frame_w - 1` always holds.
7. `calc_render_size` returns `max(round(x), 2)` — never under 2px each way;
   `calc_full_size` returns `(0, 0)` when *any* side is 0, else
   `max(round(...), 1)` per side. `calc_full_size` does **not** guard
   `pixel_aspect = 0` and raises (recorded in `errors.json`); guard it in Rust.
8. `calc_zoomed_shift`: on an axis where the zoomed picture fits the pane
   (`zoomed_picture <= pane + slack`) the shift is 0 and `kept` is `None`,
   *unless* `is_shift_past_edges`; `kept` is also dropped on any axis whose
   shift had to be clamped.
9. `calc_selection_zoom` floors the scale to hundredths and clamps to
   `[view.scale, max_scale]`; it returns `None` when less than
   `_ROUNDING_SLACK` of the selection is over the picture.
10. `calc_view_geometry` never returns `None`: with nothing placeable it falls
    back to `_whole_override` (whole-frame shape) plus the user's crop.
11. Rotations (`ROTATION_TRANSFORMS` = rotate_90/270, transpose,
    antitranspose) make `calc_frame_pixel_shape` return
    `(frame_h / frame_w, frame_w * pixel_aspect / frame_h)`; `calc_whole_geometry`
    additionally transposes the *frame size* and inverts `pixel_aspect` when
    `is_turned`, while keeping the override in stored orientation.
"""


# --------------------------------------------------------------------------
# main
# --------------------------------------------------------------------------
def upstream_sha(path: Path) -> str:
    try:
        result = subprocess.run(
            ["git", "-C", str(path), "rev-parse", "HEAD"],
            capture_output=True,
            text=True,
            check=False,
        )
        return result.stdout.strip() or "unknown"
    except Exception:
        return "unknown"


GENERATED = (
    "manifest.json",
    "signatures.json",
    "non_vacuity.json",
    "errors.json",
    "README.md",
)


def clean_output(out: Path):
    """Remove only what this generator writes; never the script itself."""
    cases = out / "cases"
    if cases.exists():
        shutil.rmtree(cases)
    for name in GENERATED:
        path = out / name
        if path.exists():
            path.unlink()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="/tmp/np-geometry-oracle")
    parser.add_argument("--upstream", default=DEFAULT_UPSTREAM)
    args = parser.parse_args(argv)

    out = Path(args.out).resolve()
    upstream = Path(args.upstream).resolve()
    source = upstream / "gridplayer" / "utils" / "aspect_calc.py"
    if not source.is_file():
        raise SystemExit(f"upstream aspect_calc.py not found at {source}")

    ns, statics = load_upstream(str(upstream))
    RUN.update(statics)
    RUN["ns"] = {name: getattr(ns, name) for name in dir(ns)}
    RUN["rng"] = __import__("random").Random(SEED)

    global PI
    PI = placement_inputs()

    builders = [
        build_crop_region,
        build_view_placement,
        build_picture_rect,
        build_view_borders,
        build_view_geometry,
        build_view_shift,
        build_shift_range,
        build_view_step,
        build_shared_view,
        build_followed_view,
        build_render_size,
        build_picture_shape,
        build_frame_pixel_shape,
        build_full_pixel_shape,
        build_full_size,
        build_shown_pixel_aspect,
        build_ratio_crop,
        build_parse_aspect_ratio,
        build_whole_placement,
        build_whole_geometry,
        build_moved_shift,
        build_dragged_shift,
        build_zoomed_shift,
        build_selection_zoom,
        build_vlc_picture,
        build_shape_override,
    ]
    for builder in builders:
        builder()

    # every function in the brief must have cases
    for name, _group, _shape, _units in FUNCTIONS:
        if name not in CASES or not CASES[name]:
            raise SystemExit(f"no cases generated for {name}")

    non_vacuity = build_non_vacuity()

    sha = upstream_sha(upstream)
    manifest = {
        "bundle": "np-geometry-oracle",
        "purpose": "Golden picture-geometry oracle for porting gridplayer/utils/aspect_calc.py to Rust (Issue #11 / P1.5)",
        "upstream_path": str(upstream),
        "upstream_sha": sha,
        "upstream_file": "gridplayer/utils/aspect_calc.py",
        "python_version": f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}",
        "seed": SEED,
        "float_tolerance": "compare floats with abs tolerance 1e-6 (upstream itself uses _ROUNDING_SLACK = 1e-6); ints, strings and None must match exactly",
        "encoding": {
            "namedtuple": "object keyed by field name",
            "dataclass": "object keyed by field name",
            "tuple_list": "JSON array",
            "dict": "object",
            "enum": "its .value string",
            "fraction": '{"fraction": "num/den", "float": <number>}',
        },
        "common_input_fields": COMMON_INPUT_FIELDS,
        "constants": {
            "MAX_SCALE": 10.0,
            "MIN_SCALE": 1.0,
            "SHIFT_STEP": 0.05,
            "NO_FILL_LIMIT": 100,
            "MAX_ASPECT_RATIO": 10.0,
            "MIN_ASPECT_RATIO": 0.1,
            "WHOLE_MAX_SIDE": 16000,
            "WHOLE_MAX_PIXELS": 32000000,
            "VLC_UINT_LIMIT": (1 << 31) - 1,
            "ROUNDING_SLACK": 1e-6,
        },
        "total_cases": sum(len(cases) for cases in CASES.values()),
        "total_errors": len(ERRORS),
        "error_notes": ERROR_NOTES,
        "function_order": [],
        "functions": {},
    }

    clean_output(out)
    functions_dir = out / "cases"
    functions_dir.mkdir(parents=True, exist_ok=True)

    for name, group, shape_note, units_note in FUNCTIONS:
        func = getattr(ns, name)
        record = signature_record(func)
        record.update(
            {
                "group": group,
                "group_note": GROUP_NOTES[group],
                "count": len(CASES[name]),
                "output_shape_note": shape_note,
                "units_note": units_note,
                "quirks": QUIRKS.get(name),
                "file": f"cases/{name}.json",
                "result_type": str(inspect.signature(func).return_annotation)
                .replace("gridplayer.utils.aspect_calc.", "")
                .replace("gridplayer.params.static.", ""),
            }
        )
        manifest["functions"][name] = record
        manifest["function_order"].append(name)
        with (functions_dir / f"{name}.json").open("w", encoding="utf-8") as handle:
            json.dump(CASES[name], handle, ensure_ascii=False, indent=1)
            handle.write("\n")

    with (out / "signatures.json").open("w", encoding="utf-8") as handle:
        json.dump(
            {
                "upstream_sha": sha,
                "functions": {
                    name: {
                        "signature": manifest["functions"][name]["signature"],
                        "parameters": manifest["functions"][name]["parameters"],
                        "returns": manifest["functions"][name]["returns"],
                    }
                    for name in manifest["function_order"]
                },
            },
            handle,
            ensure_ascii=False,
            indent=1,
        )
        handle.write("\n")

    with (out / "non_vacuity.json").open("w", encoding="utf-8") as handle:
        json.dump(non_vacuity, handle, ensure_ascii=False, indent=1)
        handle.write("\n")

    with (out / "errors.json").open("w", encoding="utf-8") as handle:
        json.dump(
            {
                "count": len(ERRORS),
                "notes": ERROR_NOTES,
                "errors": ERRORS,
            },
            handle,
            ensure_ascii=False,
            indent=1,
        )
        handle.write("\n")

    with (out / "manifest.json").open("w", encoding="utf-8") as handle:
        json.dump(manifest, handle, ensure_ascii=False, indent=1)
        handle.write("\n")

    (out / "README.md").write_text(
        build_readme(manifest, non_vacuity, sha), encoding="utf-8"
    )

    print(f"bundle: {out}")
    print(f"upstream sha: {sha}")
    print(f"python: {manifest['python_version']}")
    print(f"total cases: {manifest['total_cases']}  errors: {len(ERRORS)}")
    for name in manifest["function_order"]:
        print(f"  {name:26s} {manifest['functions'][name]['count']:4d}")
    if ERRORS:
        print("ERRORS (see errors.json):")
        for error in ERRORS:
            print(f"  {error['function']}: {error['error_type']}: {error['error']}")


if __name__ == "__main__":
    try:
        main()
    finally:
        shutil.rmtree(HOME_DIR, ignore_errors=True)
