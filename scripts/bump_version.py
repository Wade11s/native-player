#!/usr/bin/env python3
"""Bump or verify the NativePlayer version across manifests and Cargo.lock.

Synchronizes:
- `nsh.json`
- `ext/player-core/Cargo.toml`
- `ext/player-core/Cargo.lock` (when present)
- `src/features/shell/appInfo.ts`

Usage:
    python3 scripts/bump_version.py 0.1.0-rc.1      # update all files
    python3 scripts/bump_version.py --check         # verify all files agree
    python3 scripts/bump_version.py --check --tag v0.1.0-rc.1
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SEMVER = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:[0-9A-Za-z-]+)(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+((?:[0-9A-Za-z-]+)(?:\.[0-9A-Za-z-]+)*))?$"
)
APP_INFO_RE = re.compile(r'(export const APP_VERSION = ")([^"]+)(";)')
CARGO_VERSION_RE = re.compile(r'(?m)^(\[package\]\s*\n(?:[^\[]*\n)*?version\s*=\s*")([^"]+)(")')
CARGO_LOCK_RE = re.compile(
    r'(?m)^(\[\[package\]\]\s*\nname\s*=\s*"player-core"\s*\nversion\s*=\s*")([^"]+)(")'
)


def validate_strict_semver(version: str) -> None:
    match = SEMVER.match(version)
    if not match:
        raise ValueError(f"not a strict SemVer version: {version!r}")
    prerelease = match.group(4)
    if prerelease is not None:
        for ident in prerelease.split("."):
            if ident.isdigit() and len(ident) > 1 and ident.startswith("0"):
                raise ValueError(
                    f"prerelease identifier must not have a leading zero: {version!r}"
                )


def read_versions(repo_root: Path = REPO_ROOT) -> dict[str, str]:
    nsh_json = json.loads((repo_root / "nsh.json").read_text(encoding="utf-8"))
    cargo = tomllib.loads((repo_root / "ext/player-core/Cargo.toml").read_text(encoding="utf-8"))
    app_info_text = (repo_root / "src/features/shell/appInfo.ts").read_text(encoding="utf-8")
    match = APP_INFO_RE.search(app_info_text)
    if match is None:
        raise ValueError("APP_VERSION not found in src/features/shell/appInfo.ts")

    versions = {
        "nsh.json": str(nsh_json["version"]),
        "ext/player-core/Cargo.toml": str(cargo["package"]["version"]),
        "src/features/shell/appInfo.ts": match.group(2),
    }

    cargo_lock_path = repo_root / "ext/player-core/Cargo.lock"
    if cargo_lock_path.is_file():
        lock = tomllib.loads(cargo_lock_path.read_text(encoding="utf-8"))
        entries = [
            pkg["version"]
            for pkg in lock.get("package", [])
            if isinstance(pkg, dict) and pkg.get("name") == "player-core"
        ]
        if len(entries) != 1:
            raise ValueError(
                f"expected exactly 1 player-core entry in Cargo.lock, found {len(entries)}"
            )
        versions["ext/player-core/Cargo.lock"] = str(entries[0])

    return versions


def check_versions(repo_root: Path = REPO_ROOT, tag: str | None = None) -> str:
    versions = read_versions(repo_root)
    unique = set(versions.values())
    if len(unique) != 1:
        detail = ", ".join(f"{k}={v!r}" for k, v in versions.items())
        raise ValueError(f"version mismatch across manifests: {detail}")
    version = next(iter(unique))
    validate_strict_semver(version)
    if tag is not None and tag != f"v{version}":
        raise ValueError(f"release tag {tag!r} does not match manifest version {version!r}")
    return version


def set_version(version: str, repo_root: Path = REPO_ROOT) -> None:
    validate_strict_semver(version)

    nsh_path = repo_root / "nsh.json"
    nsh_text = nsh_path.read_text(encoding="utf-8")
    nsh_updated, count = re.subn(
        r'("version"\s*:\s*")([^"]+)(")', rf"\g<1>{version}\g<3>", nsh_text, count=1
    )
    if count != 1:
        raise ValueError("could not update version in nsh.json")
    nsh_path.write_text(nsh_updated, encoding="utf-8")

    cargo_path = repo_root / "ext/player-core/Cargo.toml"
    cargo_text = cargo_path.read_text(encoding="utf-8")
    cargo_updated, count = CARGO_VERSION_RE.subn(rf"\g<1>{version}\g<3>", cargo_text, count=1)
    if count != 1:
        raise ValueError("could not update [package].version in ext/player-core/Cargo.toml")
    cargo_path.write_text(cargo_updated, encoding="utf-8")

    cargo_lock_path = repo_root / "ext/player-core/Cargo.lock"
    if cargo_lock_path.is_file():
        lock_text = cargo_lock_path.read_text(encoding="utf-8")
        lock_updated, count = CARGO_LOCK_RE.subn(rf"\g<1>{version}\g<3>", lock_text, count=1)
        if count != 1:
            raise ValueError("could not update player-core version in ext/player-core/Cargo.lock")
        cargo_lock_path.write_text(lock_updated, encoding="utf-8")

    app_info_path = repo_root / "src/features/shell/appInfo.ts"
    app_info_text = app_info_path.read_text(encoding="utf-8")
    app_info_updated, count = APP_INFO_RE.subn(rf"\g<1>{version}\g<3>", app_info_text, count=1)
    if count != 1:
        raise ValueError("could not update APP_VERSION in src/features/shell/appInfo.ts")
    app_info_path.write_text(app_info_updated, encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Bump or verify NativePlayer version files.")
    parser.add_argument("version", nargs="?", help="new SemVer version (e.g. 0.1.0-rc.1)")
    parser.add_argument("--check", action="store_true", help="verify all version files match")
    parser.add_argument("--tag", default=None, help="also require tag == v<version> with --check")
    args = parser.parse_args(argv)

    try:
        if args.check:
            ver = check_versions(REPO_ROOT, tag=args.tag)
            print(f"OK version: {ver}")
            return 0
        if not args.version:
            parser.error("provide a version or pass --check")
        set_version(args.version, REPO_ROOT)
        ver = check_versions(REPO_ROOT)
        print(f"OK bumped version to {ver}")
        return 0
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
