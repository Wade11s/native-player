#!/usr/bin/env python3
"""Write a release's `SHA256SUMS.txt` and (stable only) `latest.json`.

The release workflow runs this once per build, after
`scripts/package_macos.sh` produced `NativePlayer-<version>-arm64.dmg`:

    python3 scripts/generate_update_manifest.py \
      --tag "$TAG" --repo "Wade11s/native-player" \
      --dmg "dist/NativePlayer-0.2.0-arm64.dmg" --out-dir dist \
      --notes-file dist/release-notes.md

What it writes:

* ``SHA256SUMS.txt`` — `<sha256>  <file name>` lines, the format
  `shasum -a 256 -c SHA256SUMS.txt` verifies (the workflow verifies it again
  from inside ``dist``);
* ``latest.json`` — only for a **stable** tag. A prerelease tag
  (``v0.2.0-rc.1``) writes the sums and **skips** the manifest with an explicit
  log line, so a prerelease can never replace the stable channel. The update
  check (issue #32) reads exactly this schema:

  ```json
  {
    "version": "0.2.0",
    "tag": "v0.2.0",
    "notes_url": "https://github.com/<owner>/<repo>/releases/tag/v0.2.0",
    "notes": "optional release notes excerpt",
    "macos_arm64": {
      "url": "https://github.com/<owner>/<repo>/releases/download/v0.2.0/NativePlayer-0.2.0-arm64.dmg",
      "sha256": "<64 lowercase hex>"
    }
  }
  ```

``notes_url`` is the GitHub **release page**, which is what "Open Download
Page" opens in the browser: the normal Gatekeeper download flow, not an
in-app installer. ``notes`` is optional and omitted when empty.

``--no-latest-json`` writes only the sums (the `workflow_dispatch` dry run's
ad-hoc build must never publish a manifest for an ad-hoc binary).
``--print-is-prerelease TAG`` prints ``1``/``0`` for the workflow's publish
step; ``--self-test`` runs the built-in checks in temporary directories.

Standard library only, no network, no writes outside ``--out-dir``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
ORACLE_FIXTURE = REPO_ROOT / "ext" / "player-core" / "tests" / "fixtures" / "update" / "update_oracle.json"

SEMVER = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:[0-9A-Za-z-]+)(?:\.[0-9A-Za-z-]+)*))?"
    r"(?:\+((?:[0-9A-Za-z-]+)(?:\.[0-9A-Za-z-]+)*))?$"
)
SHA256_HEX = re.compile(r"^[0-9a-f]{64}$")
REPO_NAME = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")


def strip_v_tag(tag: str) -> str:
    """Drop a leading `v` only when a digit follows it (`v0.2.0` → `0.2.0`)."""
    if len(tag) >= 2 and tag[0] == "v" and tag[1].isdigit():
        return tag[1:]
    return tag


def parse_semver(text: str) -> tuple[str | None, str | None]:
    """Strict SemVer: `(prerelease, build)`, and a `ValueError` when invalid.

    Mirrors the Rust `semver` crate's strict parse: three numeric components
    without leading zeroes, optional prerelease (numeric identifiers without
    leading zeroes) and build metadata.
    """
    match = SEMVER.match(text)
    if match is None:
        raise ValueError(f"not a strict SemVer version: {text!r}")
    prerelease, build = match.group(4), match.group(5)
    if prerelease is not None:
        for identifier in prerelease.split("."):
            if identifier.isdigit() and len(identifier) > 1 and identifier[0] == "0":
                raise ValueError(f"not a strict SemVer version: {text!r} (numeric prerelease with a leading zero)")
    return prerelease, build


def version_from_tag(tag: str) -> str:
    """The bare version a tag names; raises `ValueError` when it is not SemVer."""
    version = strip_v_tag(tag)
    parse_semver(version)
    return version


def is_prerelease_tag(tag: str) -> bool:
    """Whether the tag's version has a prerelease part (`v0.2.0-rc.1` → true)."""
    prerelease, _build = parse_semver(version_from_tag(tag))
    return prerelease is not None


def should_publish_stable_latest_json(tag: str) -> bool:
    """Only a stable tag updates `latest.json`."""
    return not is_prerelease_tag(tag)


def sha256_file(path: Path) -> str:
    """A file's SHA-256, lowercase hex, streamed in 1 MiB chunks."""
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_sha256sums(paths, out_path: Path) -> str:
    """Write `shasum -a 256 -c` compatible lines for every path, and return the text."""
    lines = []
    for path in paths:
        path = Path(path)
        lines.append(f"{sha256_file(path)}  {path.name}\n")
    text = "".join(lines)
    Path(out_path).write_text(text, encoding="utf-8")
    return text


def build_latest_manifest(
    tag: str,
    repo: str,
    dmg_filename: str,
    dmg_sha256: str,
    notes: str = "",
    extra_assets: dict[str, tuple[str, str]] | None = None,
) -> dict:
    """The exact `latest.json` document for one release."""
    version = version_from_tag(tag)
    if not REPO_NAME.match(repo):
        raise ValueError(f"repo must be 'owner/name': {repo!r}")
    if not dmg_filename or "/" in dmg_filename or "\\" in dmg_filename:
        raise ValueError(f"dmg_filename must be a bare file name: {dmg_filename!r}")
    if f"-{version}-" not in dmg_filename:
        raise ValueError(
            f"dmg_filename {dmg_filename!r} does not match tag version {version!r}"
        )
    if not SHA256_HEX.match(dmg_sha256):
        raise ValueError("dmg_sha256 must be 64 lowercase hex characters")
    manifest = {
        "version": version,
        "tag": tag,
        "notes_url": f"https://github.com/{repo}/releases/tag/{tag}",
        "macos_arm64": {
            "url": f"https://github.com/{repo}/releases/download/{tag}/{dmg_filename}",
            "sha256": dmg_sha256,
        },
    }
    if extra_assets:
        allowed_keys = frozenset({"linux_x86_64", "windows_x86_64"})
        for key, (filename, digest) in sorted(extra_assets.items()):
            if key not in allowed_keys:
                raise ValueError(
                    f"unsupported platform asset key {key!r} (allowed: {', '.join(sorted(allowed_keys))})"
                )
            if not filename or "/" in filename or "\\" in filename:
                raise ValueError(f"{key} filename must be a bare file name: {filename!r}")
            if f"-{version}-" not in filename:
                raise ValueError(
                    f"{key} filename {filename!r} does not match tag version {version!r}"
                )
            if not SHA256_HEX.match(digest):
                raise ValueError(f"{key} sha256 must be 64 lowercase hex characters")
            manifest[key] = {
                "url": f"https://github.com/{repo}/releases/download/{tag}/{filename}",
                "sha256": digest,
            }
    notes = notes.strip()
    if notes:
        manifest["notes"] = notes
    return manifest


def validate_manifest(value) -> tuple[bool, str]:
    """The production rules from the Rust `parse_latest_manifest`, in Python.

    Kept as a mirror so the committed tests can cross-check every oracle
    `latest_manifest_cases` case without a Rust build.
    """
    if not isinstance(value, dict):
        return False, "latest.json must be a JSON object"
    version = value.get("version")
    if not isinstance(version, str):
        return False, "latest.json.version must be a string"
    if version.startswith("v"):
        return False, "version must be bare"
    try:
        parse_semver(version)
    except ValueError as error:
        return False, str(error)
    tag = value.get("tag")
    if not isinstance(tag, str):
        return False, "latest.json.tag must be a string"
    if strip_v_tag(tag) != version:
        return False, "tag must be the version with an optional leading 'v'"
    notes_url = value.get("notes_url")
    if (
        not isinstance(notes_url, str)
        or not notes_url.startswith("https://")
        or any(ch.isspace() or ord(ch) < 0x20 or ord(ch) == 0x7F for ch in notes_url)
    ):
        return False, "latest.json.notes_url must be a valid https:// URL"
    if "notes" in value and value["notes"] is not None and not isinstance(value["notes"], str):
        return False, "latest.json.notes must be a string"
    asset = value.get("macos_arm64")
    if not isinstance(asset, dict):
        return False, "latest.json.macos_arm64 must be an object"
    url = asset.get("url")
    if not isinstance(url, str) or not url.startswith("https://"):
        return False, "macos_arm64.url must be an https URL"
    sha256 = asset.get("sha256")
    if not isinstance(sha256, str) or not SHA256_HEX.match(sha256):
        return False, "macos_arm64.sha256 must be 64 lowercase hex characters"
    for key in ("linux_x86_64", "windows_x86_64"):
        if key in value and value[key] is not None:
            extra = value[key]
            if not isinstance(extra, dict):
                return False, f"latest.json.{key} must be an object"
            eurl = extra.get("url")
            if not isinstance(eurl, str) or not eurl.startswith("https://"):
                return False, f"{key}.url must be an https URL"
            esha = extra.get("sha256")
            if not isinstance(esha, str) or not SHA256_HEX.match(esha):
                return False, f"{key}.sha256 must be 64 lowercase hex characters"
    return True, ""


def manifest_is_prerelease(manifest: dict) -> bool:
    prerelease, _build = parse_semver(manifest["version"])
    return prerelease is not None


def write_release_files(
    tag: str,
    repo: str,
    dmg: Path,
    out_dir: Path,
    notes: str = "",
    write_latest_json: bool = True,
    extra_files: list[Path] | None = None,
    platform_assets: dict[str, Path] | None = None,
) -> dict:
    """Write the sums and (when eligible) the manifest; return what was written.

    The result has `version`, `sums`, `manifest` (a dict or `None`), `skipped`
    (the reason `latest.json` was not written, or `""`).
    """
    dmg = Path(dmg)
    if not dmg.is_file():
        raise ValueError(f"dmg not found: {dmg}")
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    all_files: dict[str, Path] = {dmg.name: dmg}
    for path in extra_files or []:
        p = Path(path)
        if not p.is_file():
            raise ValueError(f"release file not found: {p}")
        all_files[p.name] = p

    extra_manifest_assets: dict[str, tuple[str, str]] = {}
    for key, path in (platform_assets or {}).items():
        p = Path(path)
        if not p.is_file():
            raise ValueError(f"platform asset {key} not found: {p}")
        all_files[p.name] = p
        extra_manifest_assets[key] = (p.name, sha256_file(p))

    version = version_from_tag(tag)
    sums = out_dir / "SHA256SUMS.txt"
    write_sha256sums([all_files[name] for name in sorted(all_files)], sums)

    latest = out_dir / "latest.json"
    skipped = ""
    manifest = None
    if not write_latest_json:
        skipped = "--no-latest-json"
        if latest.exists():
            latest.unlink()
    elif not should_publish_stable_latest_json(tag):
        skipped = f"prerelease tag {tag}"
        if latest.exists():
            latest.unlink()
    else:
        manifest = build_latest_manifest(
            tag,
            repo,
            dmg.name,
            sha256_file(dmg),
            notes,
            extra_assets=extra_manifest_assets or None,
        )
        latest.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    return {"version": version, "sums": sums, "manifest": manifest, "skipped": skipped}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="generate_update_manifest.py",
        description="Write SHA256SUMS.txt and (stable only) latest.json for a release.",
    )
    parser.add_argument("--tag", help="release tag, e.g. v0.2.0 or v0.2.0-rc.1")
    parser.add_argument("--repo", help="GitHub repository, owner/name")
    parser.add_argument("--dmg", help="the built macOS DMG")
    parser.add_argument(
        "--extra-file",
        action="append",
        default=[],
        help="additional release file to include in SHA256SUMS.txt (repeatable)",
    )
    parser.add_argument(
        "--asset",
        action="append",
        default=[],
        metavar="KEY=PATH",
        help="additional platform asset for latest.json and SHA256SUMS.txt (e.g. linux_x86_64=path)",
    )
    parser.add_argument("--out-dir", help="directory for SHA256SUMS.txt and latest.json")
    parser.add_argument("--notes-file", default=None, help="release notes excerpt (optional)")
    parser.add_argument(
        "--no-latest-json",
        action="store_true",
        help="write only SHA256SUMS.txt (the ad-hoc dry run)",
    )
    parser.add_argument(
        "--print-is-prerelease",
        metavar="TAG",
        default=None,
        help="print 1 for a prerelease tag, 0 for a stable one",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="run the built-in checks in temporary directories and exit",
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    if args.print_is_prerelease is not None:
        try:
            print("1" if is_prerelease_tag(args.print_is_prerelease) else "0")
        except ValueError as error:
            print(f"error: {error}", file=sys.stderr)
            return 2
        return 0

    missing = [name for name in ("tag", "repo", "dmg", "out_dir") if not getattr(args, name)]
    if missing:
        parser.error("missing required argument(s): " + ", ".join(f"--{name.replace('_', '-')}" for name in missing))

    notes = ""
    if args.notes_file:
        try:
            notes = Path(args.notes_file).read_text(encoding="utf-8")
        except OSError:
            notes = ""
    platform_assets: dict[str, Path] = {}
    for entry in args.asset:
        if "=" not in entry:
            parser.error(f"--asset must be KEY=PATH, got: {entry!r}")
        key, raw_path = entry.split("=", 1)
        platform_assets[key.strip()] = Path(raw_path.strip())

    try:
        written = write_release_files(
            tag=args.tag,
            repo=args.repo,
            dmg=Path(args.dmg),
            out_dir=Path(args.out_dir),
            notes=notes,
            write_latest_json=not args.no_latest_json,
            extra_files=[Path(p) for p in args.extra_file],
            platform_assets=platform_assets,
        )
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    print(f"OK release files: dmg={Path(args.dmg).name} sums={written['sums'].name}")
    if written["manifest"] is None:
        print(f"SKIP latest.json for {written['skipped']}")
    else:
        print(f"wrote latest.json (version {written['version']})")
    return 0


# ---------------------------------------------------------------------------
# Self test
# ---------------------------------------------------------------------------


def _oracle_tags() -> list[dict]:
    text = ORACLE_FIXTURE.read_text(encoding="utf-8")
    return json.loads(text)["buckets"]["tag_and_release_rules_cases"]


def self_test() -> int:
    checks: list[tuple[str, bool]] = []

    for tag, expected_version, expected_pre in [
        ("v0.2.0", "0.2.0", False),
        ("0.2.0", "0.2.0", False),
        ("v0.2.0-rc.1", "0.2.0-rc.1", True),
        ("v0.3.0+build.5", "0.3.0+build.5", False),
    ]:
        checks.append((f"tag {tag}", version_from_tag(tag) == expected_version and is_prerelease_tag(tag) == expected_pre))

    for tag in ("vv0.2.0", "v", "latest", "v01.2.3"):
        try:
            version_from_tag(tag)
            checks.append((f"invalid tag {tag} rejected", False))
        except ValueError:
            checks.append((f"invalid tag {tag} rejected", True))

    checks.append(("only stable publishes latest.json", should_publish_stable_latest_json("v0.2.0") and not should_publish_stable_latest_json("v0.2.0-rc.1")))

    with tempfile.TemporaryDirectory(prefix="np-update-manifest-") as temporary:
        root = Path(temporary)
        dmg = root / "NativePlayer-0.2.0-arm64.dmg"
        dmg.write_bytes(b"fake dmg bytes" * 64)
        digest = sha256_file(dmg)
        checks.append(("sha256 lowercase hex", bool(SHA256_HEX.match(digest))))

        manifest = build_latest_manifest(
            "v0.2.0", "Wade11s/native-player", dmg.name, digest, notes="Initial release.\n"
        )
        checks.append(("manifest version", manifest["version"] == "0.2.0"))
        checks.append(("manifest notes_url", manifest["notes_url"] == "https://github.com/Wade11s/native-player/releases/tag/v0.2.0"))
        checks.append(("manifest asset url", manifest["macos_arm64"]["url"] == f"https://github.com/Wade11s/native-player/releases/download/v0.2.0/{dmg.name}"))
        checks.append(("manifest notes", manifest.get("notes") == "Initial release."))
        ok, reason = validate_manifest(manifest)
        checks.append((f"manifest validated: {reason}", ok))

        out = root / "out"
        out.mkdir()
        artifact = out / dmg.name
        artifact.write_bytes(dmg.read_bytes())
        written = write_release_files("v0.2.0", "Wade11s/native-player", artifact, out)
        checks.append(("stable writes latest.json", written["manifest"] is not None and (out / "latest.json").is_file()))
        verified = subprocess.run(
            ["/usr/bin/shasum", "-a", "256", "-c", "SHA256SUMS.txt"],
            cwd=out,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        checks.append(("shasum -c verifies", verified.returncode == 0))

        corrupt = root / "corrupt"
        corrupt.mkdir()
        copy = corrupt / dmg.name
        copy.write_bytes(dmg.read_bytes())
        write_sha256sums([copy], corrupt / "SHA256SUMS.txt")
        data = bytearray(copy.read_bytes())
        data[0] ^= 0xFF
        copy.write_bytes(bytes(data))
        failed = subprocess.run(
            ["/usr/bin/shasum", "-a", "256", "-c", "SHA256SUMS.txt"],
            cwd=corrupt,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        checks.append(("corruption fails shasum -c", failed.returncode != 0))

        rc = root / "rc"
        rc.mkdir()
        rc_artifact = rc / dmg.name
        rc_artifact.write_bytes(dmg.read_bytes())
        written = write_release_files("v1.0.0-rc.1", "Wade11s/native-player", rc_artifact, rc)
        checks.append(
            (
                "prerelease skips latest.json",
                written["manifest"] is None and written["skipped"].startswith("prerelease") and not (rc / "latest.json").exists() and (rc / "SHA256SUMS.txt").is_file(),
            )
        )

        dry = root / "dry"
        dry.mkdir()
        dry_artifact = dry / dmg.name
        dry_artifact.write_bytes(dmg.read_bytes())
        written = write_release_files("v0.2.0", "Wade11s/native-player", dry_artifact, dry, write_latest_json=False)
        checks.append(("--no-latest-json writes sums only", written["manifest"] is None and not (dry / "latest.json").exists() and (dry / "SHA256SUMS.txt").is_file()))

    # The Python mirror agrees with every oracle tag case.
    for case in _oracle_tags():
        tag = case["tag"]
        try:
            version = version_from_tag(tag)
            valid = True
        except ValueError:
            version = None
            valid = False
        if valid != case["expected_valid"]:
            checks.append((f"oracle tag {tag}", False))
            continue
        if valid:
            checks.append(
                (
                    f"oracle tag {tag}",
                    version == case["expected_version"]
                    and is_prerelease_tag(tag) == case["expected_is_prerelease"]
                    and should_publish_stable_latest_json(tag) == case["expected_updates_latest_json"],
                )
            )
        else:
            checks.append((f"oracle tag {tag}", case["expected_is_prerelease"] is None and case["expected_updates_latest_json"] is False))

    failed = [name for name, passed in checks if not passed]
    for name, passed in checks:
        print(f"{'ok' if passed else 'FAIL'} {name}")
    if failed:
        print(f"generate_update_manifest self-test FAILED: {', '.join(failed)}", file=sys.stderr)
        return 1
    print(f"generate_update_manifest self-test OK ({len(checks)} checks)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
