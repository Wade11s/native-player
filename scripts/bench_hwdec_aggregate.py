#!/usr/bin/env python3
"""Aggregate hardware-decoding benchmark samples into the report's table.

P2.8 / issue #23. Pure functions plus a small CLI, standard library only.

Two inputs are understood:

* **Test-log mode** (`--from-test-log FILE`): the `--nocapture` output of
  `cargo test --release --test hwdec_real_session`, i.e. the lines the real
  libmpv probes print:

      CPU TABLE streams=4 hwdec=no frames=2070 cpu_pct_of_one_core=1352.0 \
        wall_s=2.50 mean_rate=0.942 rss_mb=327.5
      CHURN RSS baseline_mb=69.8 final_mb=78.1 delta_mb=8.3 cycles=100
      CHURN checkpoint cycle=25 rss_mb=73.2

* **JSON mode** (`--input FILE`): a list of runs with explicit deltas:

      {"runs": [{"label": "9x1080p30", "decode_mode": "software",
                 "cpu_seconds_delta": 41.2, "wall_seconds_delta": 60.0,
                 "rss_mb_samples": [1200, 1300, 1290],
                 "delta_time_pos_s": 59.4, "delta_wall_s": 60.0,
                 "expected_fps": 30, "dropped_frames": 3}],
       "churn": {"baseline_mb": 69.8, "final_mb": 78.1,
                 "checkpoints": [[25, 73.2], [50, 77.8]]}}

Every derived number is guarded: a zero denominator answers `0.0` (or `None`
where a ratio is meaningless), never `NaN`, `inf` or a crash, because the
Markdown table must never contain one (the `--self-test` asserts that).

    python3 scripts/bench_hwdec_aggregate.py --self-test
    python3 scripts/bench_hwdec_aggregate.py --from-test-log LOG --format md
    python3 scripts/bench_hwdec_aggregate.py --input samples.json --format json
"""

from __future__ import annotations

import argparse
import json
import math
import re
import sys
from typing import Any, Iterable

# --------------------------------------------------------------------------
# pure math


def cpu_percent(cpu_seconds_delta: float | None, wall_seconds_delta: float | None) -> float:
    """Process CPU as a percentage of one core."""
    if cpu_seconds_delta is None or wall_seconds_delta is None:
        return 0.0
    if not (math.isfinite(cpu_seconds_delta) and math.isfinite(wall_seconds_delta)):
        return 0.0
    if wall_seconds_delta <= 0:
        return 0.0
    return cpu_seconds_delta / wall_seconds_delta * 100.0


def playback_rate(delta_time_pos_s: float | None, delta_wall_s: float | None) -> float:
    """Measured playback rate (1.0 = real time)."""
    if delta_time_pos_s is None or delta_wall_s is None:
        return 0.0
    if not (math.isfinite(delta_time_pos_s) and math.isfinite(delta_wall_s)):
        return 0.0
    if delta_wall_s <= 0:
        return 0.0
    return delta_time_pos_s / delta_wall_s


def measured_fps(rate: float | None, expected_fps: float | None) -> float:
    """Frames per second the run actually showed."""
    if rate is None or expected_fps is None:
        return 0.0
    if not (math.isfinite(rate) and math.isfinite(expected_fps)):
        return 0.0
    return rate * expected_fps


def relative_reduction(software: float | None, hardware: float | None) -> float | None:
    """How much lower the hardware run's CPU is, in percent."""
    if software is None or hardware is None:
        return None
    if not (math.isfinite(software) and math.isfinite(hardware)):
        return None
    if software <= 0:
        return None
    return (software - hardware) / software * 100.0


def rss_summary(samples: Iterable[float] | None) -> dict[str, float | None]:
    """Mean, peak, first, last and net growth of an RSS series (MB)."""
    values = [float(value) for value in (samples or []) if math.isfinite(float(value))]
    if not values:
        return {"mean": None, "peak": None, "first": None, "last": None, "delta": None}
    first, last = values[0], values[-1]
    return {
        "mean": sum(values) / len(values),
        "peak": max(values),
        "first": first,
        "last": last,
        "delta": last - first,
    }


def churn_summary(churn: dict[str, Any] | None) -> dict[str, Any] | None:
    """The open/close churn curve: baseline, final, delta and checkpoints."""
    if not churn:
        return None
    baseline = _number(churn.get("baseline_mb"))
    final = _number(churn.get("final_mb"))
    delta = _number(churn.get("delta_mb"))
    if delta is None and baseline is not None and final is not None:
        delta = final - baseline
    checkpoints = [
        (int(point[0]), float(point[1]))
        for point in (churn.get("checkpoints") or [])
        if isinstance(point, (list, tuple)) and len(point) == 2
    ]
    return {
        "baseline_mb": baseline,
        "final_mb": final,
        "delta_mb": delta,
        "cycles": churn.get("cycles"),
        "checkpoints": checkpoints,
    }


def _number(value: Any) -> float | None:
    if isinstance(value, bool) or value is None:
        return None
    if isinstance(value, (int, float)) and math.isfinite(float(value)):
        return float(value)
    return None


def format_number(value: float | None, digits: int = 1, suffix: str = "") -> str:
    """A table cell: a rounded number, or `TBD (native-cloud)` when missing."""
    if value is None or not math.isfinite(float(value)):
        return "TBD (native-cloud)"
    return f"{value:.{digits}f}{suffix}"


def markdown_table(rows: list[dict[str, Any]], churn: dict[str, Any] | None) -> str:
    """The report's table, rendered from measured rows only."""
    lines = [
        "| grid | streams | resolution | decode_mode | hwdec | CPU % (one core) | RSS MB | rate | fps | dropped |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for row in rows:
        rss = rss_summary(row.get("rss_mb_samples"))
        rate = playback_rate(row.get("delta_time_pos_s"), row.get("delta_wall_s"))
        fps = measured_fps(rate, row.get("expected_fps"))
        cpu = row.get("cpu_percent")
        if cpu is None:
            cpu = cpu_percent(row.get("cpu_seconds_delta"), row.get("wall_seconds_delta"))
        lines.append(
            "| {grid} | {streams} | {resolution} | {mode} | {hwdec} | {cpu} | {rss} | {rate} | {fps} | {dropped} |".format(
                grid=row.get("label", "?"),
                streams=row.get("streams", "?"),
                resolution=row.get("resolution", "?"),
                mode=row.get("decode_mode", "?"),
                hwdec=row.get("hwdec", "?"),
                cpu=format_number(cpu, 1, " %"),
                rss=format_number(rss["mean"] if rss["mean"] is not None else _number(row.get("rss_mb")), 0),
                rate=format_number(rate, 3),
                fps=format_number(fps, 1),
                dropped=row.get("dropped_frames", "TBD (native-cloud)"),
            )
        )
    if churn is not None:
        lines.append("")
        lines.append(
            "Memory churn over {cycles} open/close cycles: baseline {baseline} MB, final {final} MB, "
            "delta {delta} MB.".format(
                cycles=churn.get("cycles", "100"),
                baseline=format_number(churn.get("baseline_mb"), 1),
                final=format_number(churn.get("final_mb"), 1),
                delta=format_number(churn.get("delta_mb"), 1),
            )
        )
        if churn.get("checkpoints"):
            points = ", ".join(f"cycle {cycle}: {value:.1f} MB" for cycle, value in churn["checkpoints"])
            lines.append(f"Checkpoints: {points}.")
    return "\n".join(lines)


def comparisons(rows: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Pair software and auto runs of the same grid and report the reduction."""
    pairs: dict[str, dict[str, Any]] = {}
    for row in rows:
        key = f"{row.get('streams')}x{row.get('resolution')}"
        pairs.setdefault(key, {})[row.get("decode_mode", "?")] = row
    results = []
    for key, pair in pairs.items():
        software = pair.get("software")
        hardware = pair.get("auto") or pair.get("hardware")
        if software is None or hardware is None:
            continue
        sw_cpu = cpu_percent(software.get("cpu_seconds_delta"), software.get("wall_seconds_delta"))
        hw_cpu = cpu_percent(hardware.get("cpu_seconds_delta"), hardware.get("wall_seconds_delta"))
        results.append(
            {
                "grid": key,
                "software_cpu_percent": sw_cpu,
                "hardware_cpu_percent": hw_cpu,
                "reduction_percent": relative_reduction(sw_cpu, hw_cpu),
            }
        )
    return results


# --------------------------------------------------------------------------
# the test log

_CPU_TABLE = re.compile(
    r"CPU TABLE streams=(?P<streams>\d+) hwdec=(?P<hwdec>\S+) frames=(?P<frames>\d+) "
    r"cpu_pct_of_one_core=(?P<cpu>[-0-9.]+) wall_s=(?P<wall>[-0-9.]+) "
    r"mean_rate=(?P<rate>[-0-9.]+) rss_mb=(?P<rss>[-0-9.]+)"
)
_CHURN_RSS = re.compile(
    r"CHURN RSS baseline_mb=(?P<baseline>[-0-9.]+) final_mb=(?P<final>[-0-9.]+) "
    r"delta_mb=(?P<delta>[-0-9.]+) cycles=(?P<cycles>\d+)"
)
_CHURN_POINT = re.compile(r"CHURN checkpoint cycle=(?P<cycle>\d+) rss_mb=(?P<rss>[-0-9.]+)")


def parse_test_log(text: str) -> dict[str, Any]:
    """Turn the probes' stdout into the same shape as the JSON input."""
    rows: list[dict[str, Any]] = []
    churn: dict[str, Any] = {}
    for line in text.splitlines():
        table = _CPU_TABLE.search(line)
        if table:
            cpu = float(table.group("cpu"))
            wall = float(table.group("wall"))
            rows.append(
                {
                    "label": f"{table.group('streams')} streams",
                    "streams": int(table.group("streams")),
                    "resolution": "1920x1080",
                    "decode_mode": "software" if table.group("hwdec") == "no" else "auto",
                    "hwdec": table.group("hwdec"),
                    "frames": int(table.group("frames")),
                    "wall_seconds_delta": wall,
                    # The probe printed the percentage of one core already; the
                    # delta is reconstructed so both inputs share one formula.
                    "cpu_seconds_delta": cpu / 100.0 * wall,
                    "rss_mb_samples": [float(table.group("rss"))],
                    "delta_time_pos_s": float(table.group("rate")) * wall,
                    "expected_fps": 30,
                }
            )
            continue
        rss = _CHURN_RSS.search(line)
        if rss:
            churn.update(
                {
                    "baseline_mb": float(rss.group("baseline")),
                    "final_mb": float(rss.group("final")),
                    "delta_mb": float(rss.group("delta")),
                    "cycles": int(rss.group("cycles")),
                }
            )
            continue
        point = _CHURN_POINT.search(line)
        if point:
            churn.setdefault("checkpoints", []).append(
                [int(point.group("cycle")), float(point.group("rss"))]
            )
    return {"runs": rows, "churn": churn or None}


def load_input(path: str) -> dict[str, Any]:
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


# --------------------------------------------------------------------------
# self test


def self_test() -> None:
    """Deterministic assertions: the math, the guards and the formatting."""
    assert cpu_percent(30.0, 60.0) == 50.0
    assert cpu_percent(30.0, 0.0) == 0.0
    assert cpu_percent(None, 60.0) == 0.0
    assert cpu_percent(float("nan"), 60.0) == 0.0

    assert playback_rate(59.4, 60.0) == 59.4 / 60.0
    assert playback_rate(10.0, 0.0) == 0.0, "a zero wall delta is guarded"
    assert measured_fps(0.99, 30) == 29.7
    assert measured_fps(None, 30) == 0.0

    assert relative_reduction(50.0, 30.0) == 40.0
    assert relative_reduction(0.0, 30.0) is None, "no division by a zero baseline"
    assert relative_reduction(None, 30.0) is None

    summary = rss_summary([100.0, 120.0, 110.0])
    assert summary == {
        "mean": 110.0,
        "peak": 120.0,
        "first": 100.0,
        "last": 110.0,
        "delta": 10.0,
    }
    assert rss_summary([])["mean"] is None
    assert rss_summary(None)["peak"] is None

    churn = churn_summary({"baseline_mb": 69.8, "final_mb": 78.1, "checkpoints": [[25, 73.2]]})
    assert churn is not None
    assert churn["delta_mb"] == 78.1 - 69.8
    assert churn["checkpoints"] == [(25, 73.2)]
    assert churn_summary(None) is None

    assert format_number(None) == "TBD (native-cloud)"
    assert format_number(float("inf")) == "TBD (native-cloud)"
    assert format_number(12.345, 1) == "12.3"
    assert format_number(12.345, 1, " %") == "12.3 %"

    rows = [
        {
            "label": "1 streams",
            "streams": 1,
            "resolution": "1920x1080",
            "decode_mode": "software",
            "hwdec": "no",
            "cpu_seconds_delta": 30.0,
            "wall_seconds_delta": 60.0,
            "rss_mb_samples": [200.0, 210.0],
            "delta_time_pos_s": 59.4,
            "delta_wall_s": 60.0,
            "expected_fps": 30,
            "dropped_frames": 2,
        },
        {
            "label": "1 streams",
            "streams": 1,
            "resolution": "1920x1080",
            "decode_mode": "auto",
            "hwdec": "videotoolbox-copy",
            "cpu_seconds_delta": 18.0,
            "wall_seconds_delta": 60.0,
            "rss_mb_samples": [220.0],
            "delta_time_pos_s": 60.0,
            "delta_wall_s": 60.0,
            "expected_fps": 30,
            "dropped_frames": 0,
        },
    ]
    table = markdown_table(rows, {"baseline_mb": 70.0, "final_mb": 75.0, "delta_mb": 5.0, "cycles": 100})
    assert "| 1 streams | 1 | 1920x1080 | software | no | 50.0 % | 205 | 0.990 | 29.7 | 2 |" in table
    assert "Memory churn over 100 open/close cycles" in table
    assert "nan" not in table.lower() and "inf" not in table.lower()

    pair = comparisons(rows)
    assert len(pair) == 1
    assert pair[0]["reduction_percent"] == 40.0

    log = (
        "CPU TABLE streams=4 hwdec=videotoolbox-copy frames=2027 cpu_pct_of_one_core=1302.0 "
        "wall_s=2.50 mean_rate=0.926 rss_mb=380.4\n"
        "CHURN checkpoint cycle=25 rss_mb=73.2\n"
        "CHURN RSS baseline_mb=69.8 final_mb=78.1 delta_mb=8.3 cycles=100\n"
    )
    parsed = parse_test_log(log)
    assert len(parsed["runs"]) == 1
    assert parsed["runs"][0]["streams"] == 4
    assert parsed["runs"][0]["hwdec"] == "videotoolbox-copy"
    assert abs(parsed["runs"][0]["cpu_seconds_delta"] - 32.55) < 1e-9
    assert parsed["churn"]["checkpoints"] == [[25, 73.2]]
    parsed_table = markdown_table(parsed["runs"], churn_summary(parsed["churn"]))
    assert "nan" not in parsed_table.lower()
    assert "inf" not in parsed_table.lower()

    # The JSON round trip must never print NaN/inf either.
    encoded = json.dumps({"rows": rows, "pair": pair}, allow_nan=False)
    assert "NaN" not in encoded and "Infinity" not in encoded

    print("self-test: OK (math, zero-denominator guards, formatting, log parsing)")


# --------------------------------------------------------------------------


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Aggregate P2.8 benchmark samples.")
    parser.add_argument("--self-test", action="store_true", help="run the deterministic assertions")
    parser.add_argument("--input", help="a JSON samples file")
    parser.add_argument("--from-test-log", help="a cargo test --nocapture log to parse")
    parser.add_argument("--format", choices=("md", "json"), default="md")
    parser.add_argument("--json-out", help="also write the aggregated JSON here")
    args = parser.parse_args(argv)

    if args.self_test:
        self_test()
        return 0

    if not args.input and not args.from_test_log:
        parser.error("one of --input, --from-test-log or --self-test is required")

    if args.input:
        payload = load_input(args.input)
    else:
        with open(args.from_test_log, "r", encoding="utf-8") as handle:
            payload = parse_test_log(handle.read())

    rows = payload.get("runs") or []
    churn = churn_summary(payload.get("churn"))
    aggregate = {
        "rows": rows,
        "churn": churn,
        "comparisons": comparisons(rows),
    }

    if args.format == "md":
        print(markdown_table(rows, churn))
        for pair in aggregate["comparisons"]:
            print(
                "{grid}: software {sw:.1f} % -> hardware {hw:.1f} % ({reduction})".format(
                    grid=pair["grid"],
                    sw=pair["software_cpu_percent"],
                    hw=pair["hardware_cpu_percent"],
                    reduction=(
                        f"-{pair['reduction_percent']:.1f} %"
                        if pair["reduction_percent"] is not None
                        else "no comparable pair"
                    ),
                )
            )
    else:
        print(json.dumps(aggregate, indent=2, allow_nan=False))

    if args.json_out:
        with open(args.json_out, "w", encoding="utf-8") as handle:
            json.dump(aggregate, handle, indent=2, allow_nan=False)
            handle.write("\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
