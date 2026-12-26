#!/usr/bin/env python3
"""Print one version's section of `CHANGELOG.md`, for the release workflow.

The release job writes a GitHub Release whose body is the matching Keep a
Changelog section; when the section is missing or empty it falls back to
`gh release create --generate-notes`. So this script is deliberately quiet:
a missing version prints **nothing** (zero bytes, exit 0), which lets the
workflow test `[ -s notes.md ]` instead of parsing an error message.

    python3 scripts/extract_changelog.py 0.2.0
    python3 scripts/extract_changelog.py v0.2.0 --changelog CHANGELOG.md
    python3 scripts/extract_changelog.py --self-test

Rules (unit-tested by `scripts/test_release_scripts.py` and `--self-test`):

* a version matches a level-2 heading exactly: `## [0.2.0] - 2025-12-26`,
  `## 0.2.0`, and the CLI accepts `v0.2.0` as the version argument;
* `0.2.0` never matches `0.2.0-rc.1` or `0.20.0` (exact string match);
* everything up to the next level-2 heading is the body, `### Added`
  subsections included;
* outer blank lines are stripped, inner formatting is preserved;
* a missing `CHANGELOG.md` also prints nothing and exits 0, so the workflow's
  fallback works on a branch without one.

Only the Python standard library is used, nothing is written anywhere, and the
script never touches the network.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CHANGELOG = REPO_ROOT / "CHANGELOG.md"

# `## [0.2.0] - 2025-12-26`, `## 0.2.0`, `## [Unreleased]`.
HEADING = re.compile(r"^##\s+\[?([^\]\s]+)\]?(?:\s+-\s+.*)?\s*$")
LEVEL_TWO = re.compile(r"^##\s")
VERSION = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$")


def normalize_version(version: str) -> str:
    """The version a heading must name: a leading `v` is accepted and dropped."""
    version = version.strip()
    if version.startswith("v") and len(version) > 1 and version[1].isdigit():
        return version[1:]
    return version


def extract_changelog(text: str, version: str) -> str:
    """The body of `version`'s level-2 section, `""` when it has none.

    `text` is the whole changelog; `version` may carry a leading `v`. The
    match is exact (a prerelease is another section), and the body stops at the
    next level-2 heading of any name.
    """
    wanted = normalize_version(version)
    body: list[str] = []
    inside = False
    for line in text.splitlines():
        if LEVEL_TWO.match(line):
            if inside:
                break
            heading = HEADING.match(line)
            if heading is not None and heading.group(1) == wanted:
                inside = True
            continue
        if inside:
            body.append(line)
    return "\n".join(body).strip()


def read_changelog(path: Path) -> str:
    """The changelog's text, or `""` when the file does not exist."""
    try:
        return path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return ""


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="extract_changelog.py",
        description="Print one version's section of CHANGELOG.md (nothing when absent).",
    )
    parser.add_argument("version", nargs="?", help="version to print, e.g. 0.2.0 or v0.2.0")
    parser.add_argument(
        "--changelog",
        default=None,
        help="changelog path (default: the repository's CHANGELOG.md)",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="run the built-in checks in temporary directories and exit",
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    if not args.version:
        parser.error("a version is required (or pass --self-test)")
    if not VERSION.match(normalize_version(args.version)):
        parser.error(f"not a version: {args.version!r}")

    path = Path(args.changelog) if args.changelog else DEFAULT_CHANGELOG
    body = extract_changelog(read_changelog(path), args.version)
    if body:
        sys.stdout.write(body + "\n")
    return 0


def self_test() -> int:
    """Pure checks, including the CLI's zero-byte contract, in temp dirs."""
    sample = """# Changelog

## [Unreleased]

### Added

- Something new.

## [0.10.0] - 2025-01-01

- Ten.

## [0.2.0] - 2025-12-26

### Added

- A feature.
- Another feature.

### Fixed

- A bug.

## [0.2.0-rc.1] - 2025-12-20

- Release candidate.

## [0.1.0] - 2025-12-01

- First.
"""
    checks: list[tuple[str, bool]] = [
        ("section body", extract_changelog(sample, "0.2.0") == "### Added\n\n- A feature.\n- Another feature.\n\n### Fixed\n\n- A bug."),
        ("leading v", extract_changelog(sample, "v0.2.0") == extract_changelog(sample, "0.2.0")),
        ("prerelease is distinct", extract_changelog(sample, "0.2.0") != extract_changelog(sample, "0.2.0-rc.1")),
        ("no prefix match", extract_changelog(sample, "0.20.0") == ""),
        ("bracket-less heading", extract_changelog("## 0.3.0 - 2025-01-01\n\n- x\n", "0.3.0") == "- x"),
        ("empty section", extract_changelog("## [0.4.0]\n\n## [0.3.0]\n\n- y\n", "0.4.0") == ""),
        ("crlf", extract_changelog("## [0.5.0]\r\n\r\n- z\r\n", "0.5.0") == "- z"),
        ("keeps deeper headings", extract_changelog(sample, "0.10.0") == "- Ten."),
        ("missing version", extract_changelog(sample, "9.9.9") == ""),
    ]

    with tempfile.TemporaryDirectory(prefix="np-extract-changelog-") as temporary:
        path = Path(temporary) / "CHANGELOG.md"
        path.write_text(sample, encoding="utf-8")
        command = [sys.executable, str(Path(__file__).resolve()), "0.2.0", "--changelog", str(path)]
        found = subprocess.run(command, capture_output=True, timeout=30, check=False)
        checks.append(("cli body", found.returncode == 0 and found.stdout.endswith(b"\n") and b"A feature" in found.stdout))

        missing = subprocess.run(
            [sys.executable, str(Path(__file__).resolve()), "9.9.9", "--changelog", str(path)],
            capture_output=True,
            timeout=30,
            check=False,
        )
        checks.append(("cli empty is zero bytes", missing.returncode == 0 and missing.stdout == b""))

        absent = subprocess.run(
            [
                sys.executable,
                str(Path(__file__).resolve()),
                "0.2.0",
                "--changelog",
                str(Path(temporary) / "absent.md"),
            ],
            capture_output=True,
            timeout=30,
            check=False,
        )
        checks.append(("missing file is zero bytes", absent.returncode == 0 and absent.stdout == b""))

    real = extract_changelog(read_changelog(DEFAULT_CHANGELOG), "0.1.0")
    checks.append(("repository changelog 0.1.0", real != ""))

    failed = [name for name, passed in checks if not passed]
    for name, passed in checks:
        print(f"{'ok' if passed else 'FAIL'} {name}")
    if failed:
        print(f"extract_changelog self-test FAILED: {', '.join(failed)}", file=sys.stderr)
        return 1
    print(f"extract_changelog self-test OK ({len(checks)} checks)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
