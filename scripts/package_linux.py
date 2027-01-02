#!/usr/bin/env python3
"""Package NativePlayer for Linux x86_64 as .tar.gz, .deb, and .AppImage.

Runs NSH 0.12's native Linux packager (`nsh package --target linux --format deb`
and `--format appimage`) and collects standardized release artifacts into
`--out-dir`:

- `NativePlayer-<version>-linux-x86_64.tar.gz`
- `NativePlayer-<version>-linux-x86_64.deb`
- `NativePlayer-<version>-linux-x86_64.AppImage`

Standard library only; invokes `nsh` via argv lists (never a shell string).
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent


class LinuxPackagingError(RuntimeError):
    """Raised when a Linux packaging step or artifact check fails."""


def _find_single(directory: Path, pattern: str, label: str) -> Path:
    matches = sorted(p for p in directory.glob(pattern) if p.is_file())
    if not matches:
        raise LinuxPackagingError(f"expected {label} ({pattern}) not found in {directory}")
    return matches[0]


def collect_linux_artifacts(
    nsh_out: Path,
    out_dir: Path,
    app_name: str,
    version: str,
    license_file: Path | None = None,
) -> dict[str, Path]:
    """Normalize NSH's Linux outputs into standardized versioned filenames."""
    out_dir.mkdir(parents=True, exist_ok=True)

    app_dir = nsh_out / app_name
    if not app_dir.is_dir():
        raise LinuxPackagingError(f"expected packaged directory {app_dir} not found")

    if license_file is not None and license_file.is_file():
        shutil.copy2(license_file, app_dir / "LICENSE")

    tar_dest = out_dir / f"{app_name}-{version}-linux-x86_64.tar.gz"
    with tarfile.open(tar_dest, "w:gz") as tf:
        tf.add(app_dir, arcname=app_name)

    deb_src = _find_single(nsh_out, "*.deb", ".deb package")
    deb_dest = out_dir / f"{app_name}-{version}-linux-x86_64.deb"
    shutil.copy2(deb_src, deb_dest)

    appimage_src = _find_single(nsh_out, "*.AppImage", "AppImage")
    appimage_dest = out_dir / f"{app_name}-{version}-linux-x86_64.AppImage"
    shutil.copy2(appimage_src, appimage_dest)
    appimage_dest.chmod(0o755)

    return {
        "tar_gz": tar_dest,
        "deb": deb_dest,
        "appimage": appimage_dest,
    }


def package_linux(
    repo_root: Path,
    out_dir: Path,
    prebuilt_nsh_out: Path | None = None,
) -> dict[str, Path]:
    manifest = json.loads((repo_root / "nsh.json").read_text(encoding="utf-8"))
    app_name = manifest["name"]
    version = manifest["version"]

    work_dir = out_dir / ".linux-work"
    if prebuilt_nsh_out is not None:
        nsh_out = prebuilt_nsh_out
    else:
        nsh_out = work_dir / "nsh-out"
        if nsh_out.exists():
            shutil.rmtree(nsh_out)
        nsh_out.mkdir(parents=True, exist_ok=True)

        env = os.environ.copy()
        env.setdefault("APPIMAGE_EXTRACT_AND_RUN", "1")

        for fmt in ("deb", "appimage"):
            proc = subprocess.run(
                ["nsh", "package", "--target", "linux", "--format", fmt, "-o", str(nsh_out)],
                cwd=repo_root,
                env=env,
                check=False,
            )
            if proc.returncode != 0:
                raise LinuxPackagingError(
                    f"nsh package --target linux --format {fmt} failed ({proc.returncode})"
                )

    artifacts = collect_linux_artifacts(
        nsh_out=nsh_out,
        out_dir=out_dir,
        app_name=app_name,
        version=version,
        license_file=repo_root / "LICENSE",
    )
    if prebuilt_nsh_out is None:
        shutil.rmtree(work_dir, ignore_errors=True)
    return artifacts


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Package NativePlayer for Linux x86_64 (.tar.gz, .deb, .AppImage)."
    )
    parser.add_argument("--out-dir", default="dist", help="output directory for release files")
    parser.add_argument(
        "--prebuilt-nsh-out",
        default=None,
        help="skip `nsh package` and collect from an existing output dir (testing)",
    )
    args = parser.parse_args(argv)

    try:
        artifacts = package_linux(
            repo_root=REPO_ROOT,
            out_dir=Path(args.out_dir),
            prebuilt_nsh_out=Path(args.prebuilt_nsh_out) if args.prebuilt_nsh_out else None,
        )
    except LinuxPackagingError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    for kind, path in artifacts.items():
        print(f"OK linux {kind}: {path} ({path.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
