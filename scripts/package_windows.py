#!/usr/bin/env python3
"""Package NativePlayer for Windows x86_64 with a pinned, SHA-256 verified libmpv-2.dll.

Runs `nsh package --target windows`, fetches and verifies the pinned
`shinchiro/mpv-winbuild-cmake` release archive (`packaging/mpv-windows.lock.json`),
extracts `libmpv-2.dll` beside `NativePlayer.exe` (with `LICENSE`), and writes
`dist/NativePlayer-<version>-windows-x86_64.zip`.

Standard library only (invoking `nsh` and `7z` via argv lists, never a shell string).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_LOCK = REPO_ROOT / "packaging" / "mpv-windows.lock.json"
SHA256_HEX = re.compile(r"^[0-9a-f]{64}$")


class WindowsPackagingError(RuntimeError):
    """Raised when a packaging gate fails."""


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def validate_download_url(url: str, allow_loopback_http: bool = False) -> None:
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme == "https" and parsed.netloc:
        return
    if (
        allow_loopback_http
        and parsed.scheme == "http"
        and parsed.hostname in ("127.0.0.1", "localhost", "::1")
    ):
        return
    raise WindowsPackagingError(f"refusing non-HTTPS download URL: {url!r}")


def _validate_bare_filename(name: str, field: str) -> None:
    if not name or "/" in name or "\\" in name or name in (".", "..") or ".." in name:
        raise WindowsPackagingError(f"mpv-windows.lock.json invalid bare filename for {field}: {name!r}")


def load_lock(lock_path: Path) -> dict:
    data = json.loads(lock_path.read_text(encoding="utf-8"))
    asset = data.get("asset")
    if not isinstance(asset, dict):
        raise WindowsPackagingError("mpv-windows.lock.json missing asset object")
    for field in ("name", "url", "sha256", "dll_name"):
        if not isinstance(asset.get(field), str) or not asset[field]:
            raise WindowsPackagingError(f"mpv-windows.lock.json missing asset.{field}")
    _validate_bare_filename(asset["name"], "asset.name")
    _validate_bare_filename(asset["dll_name"], "asset.dll_name")
    if not SHA256_HEX.match(asset["sha256"].lower()):
        raise WindowsPackagingError(
            f"mpv-windows.lock.json asset.sha256 must be 64 hex chars: {asset['sha256']!r}"
        )
    return data


def fetch_verified_archive(
    lock: dict,
    cache_dir: Path,
    allow_loopback_http: bool = False,
) -> Path:
    asset = lock["asset"]
    url = asset["url"]
    expected_sha = asset["sha256"].lower()
    validate_download_url(url, allow_loopback_http=allow_loopback_http)

    cache_dir.mkdir(parents=True, exist_ok=True)
    archive = cache_dir / asset["name"]
    if archive.is_file():
        actual = sha256_file(archive)
        if actual == expected_sha:
            return archive
        archive.unlink()

    tmp = cache_dir / f".{asset['name']}.tmp"
    req = urllib.request.Request(url, headers={"User-Agent": "NativePlayer-Packaging/1.0"})
    try:
        with urllib.request.urlopen(req, timeout=120) as resp, open(tmp, "wb") as out:
            shutil.copyfileobj(resp, out, length=1 << 20)
        actual = sha256_file(tmp)
        if actual != expected_sha:
            tmp.unlink(missing_ok=True)
            raise WindowsPackagingError(
                f"SHA-256 mismatch for {asset['name']}: expected {expected_sha}, got {actual}"
            )
        tmp.replace(archive)
        return archive
    except Exception:
        tmp.unlink(missing_ok=True)
        raise


def extract_dll(archive: Path, dll_name: str, work_dir: Path) -> Path:
    extract_dir = work_dir / "mpv-extract"
    if extract_dir.exists():
        shutil.rmtree(extract_dir)
    extract_dir.mkdir(parents=True, exist_ok=True)

    seven_z = shutil.which("7z") or shutil.which("7za") or r"C:\Program Files\7-Zip\7z.exe"
    if not Path(seven_z).exists() and shutil.which(seven_z) is None:
        raise WindowsPackagingError("7z executable not found on PATH")

    proc = subprocess.run(
        [seven_z, "x", "-y", "-r", f"-o{extract_dir}", str(archive), dll_name],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise WindowsPackagingError(f"7z failed extracting {dll_name}: {proc.stderr or proc.stdout}")

    matches = [p for p in extract_dir.rglob(dll_name) if p.is_file()]
    if not matches:
        raise WindowsPackagingError(f"{dll_name} not found inside {archive.name}")
    return matches[0]


def zip_app_dir(app_dir: Path, zip_path: Path) -> Path:
    zip_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        for item in sorted(app_dir.rglob("*")):
            if item.is_file():
                arcname = Path(app_dir.name) / item.relative_to(app_dir)
                zf.write(item, arcname.as_posix())
    return zip_path


def package_windows(
    repo_root: Path,
    out_dir: Path,
    cache_dir: Path,
    lock_path: Path = DEFAULT_LOCK,
    prebuilt_app_dir: Path | None = None,
    dll_override: Path | None = None,
    allow_loopback_http: bool = False,
) -> Path:
    manifest = json.loads((repo_root / "nsh.json").read_text(encoding="utf-8"))
    app_name = manifest["name"]
    version = manifest["version"]

    work_dir = out_dir / ".windows-work"
    work_dir.mkdir(parents=True, exist_ok=True)

    if prebuilt_app_dir is not None:
        staged_dir = work_dir / app_name
        if staged_dir.exists():
            shutil.rmtree(staged_dir)
        shutil.copytree(prebuilt_app_dir, staged_dir)
    else:
        nsh_out = work_dir / "nsh-out"
        if nsh_out.exists():
            shutil.rmtree(nsh_out)
        proc = subprocess.run(
            ["nsh", "package", "--target", "windows", "-o", str(nsh_out)],
            cwd=repo_root,
            check=False,
        )
        if proc.returncode != 0:
            raise WindowsPackagingError(f"nsh package --target windows failed ({proc.returncode})")
        staged_dir = nsh_out / app_name
        if not staged_dir.is_dir():
            raise WindowsPackagingError(f"expected packaged directory {staged_dir} not found")

    if dll_override is not None:
        dll_src = dll_override
        dll_name = dll_src.name
    else:
        lock = load_lock(lock_path)
        archive = fetch_verified_archive(
            lock, cache_dir=cache_dir, allow_loopback_http=allow_loopback_http
        )
        dll_name = lock["asset"]["dll_name"]
        dll_src = extract_dll(archive, dll_name, work_dir)

    exe_path = staged_dir / f"{app_name}.exe"
    if not exe_path.is_file():
        raise WindowsPackagingError(f"expected executable {exe_path} not found")

    shutil.copy2(dll_src, staged_dir / dll_name)
    license_file = repo_root / "LICENSE"
    if license_file.is_file():
        shutil.copy2(license_file, staged_dir / "LICENSE")

    if not (staged_dir / dll_name).is_file():
        raise WindowsPackagingError(f"failed to bundle {dll_name} into {staged_dir}")

    zip_path = out_dir / f"{app_name}-{version}-windows-x86_64.zip"
    zip_app_dir(staged_dir, zip_path)
    shutil.rmtree(work_dir, ignore_errors=True)
    return zip_path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Package NativePlayer for Windows x86_64.")
    parser.add_argument("--out-dir", default="dist", help="output directory for the .zip")
    parser.add_argument(
        "--cache-dir",
        default=os.environ.get("MPV_WIN_CACHE_DIR", "packaging/vendor/mpv-windows"),
        help="cache directory for the locked mpv-winbuild-cmake archive",
    )
    parser.add_argument("--lock", default=str(DEFAULT_LOCK), help="path to mpv-windows.lock.json")
    parser.add_argument("--dll", default=None, help="use an already-extracted libmpv-2.dll")
    parser.add_argument(
        "--prebuilt-app-dir",
        default=None,
        help="skip `nsh package` and wrap an existing app directory (testing)",
    )
    parser.add_argument(
        "--allow-loopback-http",
        action="store_true",
        help="allow http://127.0.0.1 for local unit tests",
    )
    args = parser.parse_args(argv)

    try:
        zip_path = package_windows(
            repo_root=REPO_ROOT,
            out_dir=Path(args.out_dir),
            cache_dir=Path(args.cache_dir),
            lock_path=Path(args.lock),
            prebuilt_app_dir=Path(args.prebuilt_app_dir) if args.prebuilt_app_dir else None,
            dll_override=Path(args.dll) if args.dll else None,
            allow_loopback_http=args.allow_loopback_http,
        )
    except WindowsPackagingError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    print(f"OK windows package: {zip_path} ({zip_path.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
