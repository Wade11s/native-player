#!/usr/bin/env python3
"""Replay every golden case against real upstream and assert it still matches.

This proves the JSON encoding is lossless in both directions: it decodes each
recorded `kwargs` object back into upstream types, calls the upstream
function, and compares the result with the recorded `expected` value.

    uv run --isolated --python 3.12 python replay_oracle.py \
        --bundle /tmp/np-geometry-oracle \
        --upstream /Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream
"""
import argparse
import dataclasses
import json
import math
import os
import shutil
import sys
import tempfile
from enum import Enum
from fractions import Fraction
from pathlib import Path


def isolate() -> str:
    home = tempfile.mkdtemp(prefix="np-geom-replay-home-")
    os.environ["HOME"] = home
    os.environ["XDG_CONFIG_HOME"] = os.path.join(home, ".config")
    os.environ["QT_QPA_PLATFORM"] = "offscreen"
    os.environ["GP_USER_DATA_DIR"] = os.path.join(home, "gridplayer-data")
    os.makedirs(os.environ["GP_USER_DATA_DIR"], exist_ok=True)
    return home


HOME_DIR = isolate()

# never write .pyc into the read-only upstream checkout
sys.dont_write_bytecode = True

DEFAULT_UPSTREAM = "/Users/hwj/Desktop/SI/NativePlayer/.cache/gridplayer-upstream"
TOLERANCE = 1e-6


def to_jsonable(obj):
    """Same rules as generate_geometry_oracle.py::to_jsonable."""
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


def make_decoders(static, aspect_calc):
    VideoCrop = static["VideoCrop"]
    VideoShift = static["VideoShift"]
    VideoAnchor = static["VideoAnchor"]
    VideoCellViewMode = static["VideoCellViewMode"]
    VideoTransform = static["VideoTransform"]
    ViewParams = static["ViewParams"]
    AxisPlace = aspect_calc.AxisPlace
    ViewPlacement = aspect_calc.ViewPlacement
    SharedView = aspect_calc.SharedView

    def dec_transform(value):
        return None if value is None else VideoTransform(value)

    def dec_crop(value):
        if value is None:
            return None
        return VideoCrop(value["Left"], value["Top"], value["Right"], value["Bottom"])

    def dec_shift(value):
        if value is None:
            return None
        return VideoShift(value["X"], value["Y"])

    def dec_view(value):
        if value is None:
            return None
        return ViewParams(
            VideoCellViewMode(value["cell_view_mode"]),
            value["scale"],
            dec_crop(value["crop"]),
            VideoAnchor(value["anchor"]),
            dec_shift(value["shift"]),
            value["is_shift_past_edges"],
            value["aspect_ratio"],
            value["crop_ratio"],
            value["is_aspect_ratio_listed"],
            value["is_crop_ratio_listed"],
            value["fill_limit"],
        )

    def dec_placement(value):
        if value is None:
            return None
        return ViewPlacement(tuple(value["source"]), tuple(value["target"]))

    def dec_axis_place(value):
        return AxisPlace(value["is_middle"], value["share"])

    def dec_shared(value):
        if value is None:
            return None
        return SharedView(
            dec_view(value["view"]),
            tuple(value["frame_size"]),
            tuple(value["pane_size"]),
            dec_transform(value["transform"]),
            dec_axis_place(value["place_x"]),
            dec_axis_place(value["place_y"]),
            value["pixel_aspect"],
        )

    decoders = {
        "frame_size": tuple,
        "pane_size": tuple,
        "picture_size": tuple,
        "video_dimensions": tuple,
        "window_size": tuple,
        "focus": tuple,
        "moved": tuple,
        "kept": tuple,
        "steps": tuple,
        "selection": tuple,
        "room": lambda v: None if v is None else tuple(v),
        "sharp_in": lambda v: None if v is None else tuple(v),
        "geometry": tuple,
        "crop": dec_crop,
        "shift": dec_shift,
        "view": dec_view,
        "transform": dec_transform,
        "placement": dec_placement,
        "shared": dec_shared,
    }
    return decoders, ViewParams


def decode_kwargs(kwargs, decoders):
    return {
        key: decoders[key](value) if key in decoders else value
        for key, value in kwargs.items()
    }


def compare(expected, actual, path="") -> list:
    """Exact compare for ints/strings/None/bools, 1e-6 for floats."""
    problems = []
    if isinstance(expected, dict) and isinstance(actual, dict):
        if set(expected) != set(actual):
            problems.append(f"{path}: keys {sorted(expected)} != {sorted(actual)}")
            return problems
        for key in expected:
            problems.extend(compare(expected[key], actual[key], f"{path}.{key}"))
        return problems
    if isinstance(expected, list) and isinstance(actual, list):
        if len(expected) != len(actual):
            problems.append(f"{path}: length {len(expected)} != {len(actual)}")
            return problems
        for index, (left, right) in enumerate(zip(expected, actual)):
            problems.extend(compare(left, right, f"{path}[{index}]"))
        return problems
    if isinstance(expected, bool) or isinstance(actual, bool):
        if expected != actual:
            problems.append(f"{path}: {expected!r} != {actual!r}")
        return problems
    if isinstance(expected, float) and isinstance(actual, float):
        if not math.isclose(expected, actual, rel_tol=0.0, abs_tol=TOLERANCE):
            problems.append(f"{path}: {expected!r} != {actual!r}")
        return problems
    if expected != actual:
        problems.append(f"{path}: {expected!r} != {actual!r}")
    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", default="/tmp/np-geometry-oracle")
    parser.add_argument("--upstream", default=DEFAULT_UPSTREAM)
    args = parser.parse_args(argv)

    bundle = Path(args.bundle).resolve()
    upstream = Path(args.upstream).resolve()
    manifest = json.loads((bundle / "manifest.json").read_text(encoding="utf-8"))

    sys.path.insert(0, str(upstream))
    from gridplayer.params import static as static_module
    from gridplayer.utils import aspect_calc

    statics = {
        name: getattr(static_module, name)
        for name in (
            "MAX_SCALE",
            "NO_FILL_LIMIT",
            "SHIFT_STEP",
            "VideoAnchor",
            "VideoCellViewMode",
            "VideoCrop",
            "VideoShift",
            "VideoTransform",
            "ViewParams",
        )
    }
    decoders, _ = make_decoders(statics, aspect_calc)

    failures = 0
    total = 0
    summary = []
    for name in manifest["function_order"]:
        func = getattr(aspect_calc, name)
        cases = json.loads((bundle / manifest["functions"][name]["file"]).read_text())
        failed = 0
        for index, case in enumerate(cases):
            total += 1
            kwargs = decode_kwargs(case["kwargs"], decoders)
            try:
                actual = to_jsonable(func(**kwargs))
            except Exception as exc:  # noqa: BLE001
                failed += 1
                failures += 1
                print(f"FAIL {name}[{index}]: raised {type(exc).__name__}: {exc}")
                continue
            problems = compare(case["expected"], actual)
            if problems:
                failed += 1
                failures += 1
                print(f"FAIL {name}[{index}]: {problems[:3]}")
        summary.append((name, len(cases), failed))

    print()
    print(f"{'function':28s} {'cases':>6s} {'failed':>7s}")
    for name, count, failed in summary:
        print(f"{name:28s} {count:6d} {failed:7d}")
    print(f"{'TOTAL':28s} {total:6d} {failures:7d}")
    if failures:
        raise SystemExit(1)
    print("\nreplay OK: every recorded case reproduces exactly (floats within 1e-6)")


if __name__ == "__main__":
    try:
        main()
    finally:
        shutil.rmtree(HOME_DIR, ignore_errors=True)
