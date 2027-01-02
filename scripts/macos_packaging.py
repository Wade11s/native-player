#!/usr/bin/env python3
"""NativePlayer macOS packaging helpers (MPVKit fetch, audit, bundle, sign, DMG).

The three shell entry points are thin wrappers around this module so that every
argument list, JSON document, plist and `otool` parse is ordinary Python and
unit-testable:

* ``scripts/fetch_libmpv.sh``   -> ``fetch-libmpv``
* ``scripts/audit_dylib_deps.sh`` -> ``audit-dylib``
* ``scripts/package_macos.sh``  -> ``package``

Extra subcommands exist for verification: ``verify-lock`` checks the committed
lock against the SwiftPM/GitHub metadata, and ``dlopen-probe`` loads a dylib
with ``RTLD_NOW`` in a throwaway process to prove no symbol is missing.

Rules this module keeps, because they are cheap to break and expensive to
notice in a shipped bundle:

* argv lists only (never a shell string), so a path with spaces or a profile
  name with shell metacharacters is just data;
* downloads use Python's stdlib over HTTPS (plain HTTP only for a loopback test
  server), write a ``.part`` file and verify SHA-256 before an atomic rename;
* zip extraction refuses members that escape the destination (zip-slip);
* signing is inside-out with no ``--deep`` on signing calls;
* a failed build never leaves a half-written dylib or DMG at the final path.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_LOCK = REPO_ROOT / "packaging" / "mpvkit.lock.json"
DEFAULT_NSH_JSON = REPO_ROOT / "nsh.json"
DEFAULT_ENTITLEMENTS = REPO_ROOT / "packaging" / "entitlements.plist"
DEFAULT_ICON_PNG = REPO_ROOT / "packaging" / "icon.png"

INSTALL_NAME = "@rpath/libmpv.2.dylib"
EXECUTABLE_RPATH = "@executable_path/../Frameworks"
MAIN_COMPONENT = "Libmpv-GPL"
EXPORTS_PREFIX = "_mpv_"
ALLOWED_DEP_PREFIXES = ("/usr/lib/", "/System/Library/")
FORBIDDEN_RPATH_PREFIXES = ("/opt/homebrew", "/usr/local", "/opt/local")
# GPL-3.0 requires the derivative work to state its licence; GridPlayer is the
# upstream this player is derived from (see SPEC §12.6).
GPL_COPYRIGHT = (
    "Copyright © NativePlayer contributors. Derived from GridPlayer "
    "(GPL-3.0-or-later). Licensed under GPL-3.0-or-later."
)
APP_CATEGORY = "public.app-category.video"
LOOPBACK_HOSTS = {"127.0.0.1", "localhost", "::1", "[::1]"}
TRUTHY_ENV_VALUES = {"1", "true", "yes", "on"}
USER_AGENT = "NativePlayer-packaging/1 (+https://github.com/Wade11s/native-player)"


class PackagingError(RuntimeError):
    """A packaging step failed for a reason the caller should see verbatim."""


class ZipSlipError(PackagingError):
    """A zip member would have been written outside the destination."""


def log(message: str) -> None:
    print(message, flush=True)


def default_arch() -> str:
    machine = platform.machine().lower()
    return "arm64" if machine in ("arm64", "aarch64") else "x86_64"


def env_flag(name: str) -> bool:
    """True when environment variable ``name`` holds a recognised truthy value."""
    return (os.environ.get(name) or "").strip().lower() in TRUTHY_ENV_VALUES


def which(tool: str):
    return shutil.which(tool)


def require_tools(tools):
    missing = [tool for tool in tools if which(tool) is None]
    if missing:
        raise PackagingError("missing required tool(s): " + ", ".join(missing))


def run(argv, *, cwd=None, timeout=120, check=True, env=None, quiet=False):
    """Run one command from an argv list, capturing text output."""
    argv = [str(part) for part in argv]
    if not quiet:
        log("+ " + " ".join(argv))
    try:
        result = subprocess.run(
            argv,
            cwd=str(cwd) if cwd is not None else None,
            env=env,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except FileNotFoundError as exc:
        raise PackagingError(f"command not found: {argv[0]}") from exc
    except subprocess.TimeoutExpired as exc:
        raise PackagingError(
            f"command timed out after {timeout}s: {' '.join(argv)}"
        ) from exc
    if check and result.returncode != 0:
        raise PackagingError(
            "command failed ({}): {}\nstdout:\n{}\nstderr:\n{}".format(
                result.returncode, " ".join(argv), result.stdout, result.stderr
            )
        )
    return result


# ---------------------------------------------------------------------------
# Lock file and integrity
# ---------------------------------------------------------------------------


def sha256_file(path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_lock(path=None, *, allow_loopback_http=False):
    lock_path = Path(path) if path else DEFAULT_LOCK
    try:
        with open(lock_path, "r", encoding="utf-8") as handle:
            data = json.load(handle)
    except FileNotFoundError as exc:
        raise PackagingError(f"lock file not found: {lock_path}") from exc
    except json.JSONDecodeError as exc:
        raise PackagingError(f"lock file is not valid JSON: {lock_path}: {exc}") from exc
    return validate_lock(
        data, source=str(lock_path), allow_loopback_http=allow_loopback_http
    )


def validate_lock(lock, *, source="lock", allow_loopback_http=False):
    """Validate the MPVKit lock document's shape and every component entry."""
    if not isinstance(lock, dict):
        raise PackagingError(f"{source}: lock must be a JSON object")
    if lock.get("schema_version") != 1:
        raise PackagingError(f"{source}: unsupported schema_version {lock.get('schema_version')!r}")
    for key in (
        "tag",
        "mpv_version",
        "ffmpeg_version",
        "min_macos",
        "install_name",
        "exports_prefix",
        "components",
        "link_flags",
    ):
        if key not in lock:
            raise PackagingError(f"{source}: missing required key {key!r}")
    if lock["install_name"] != INSTALL_NAME:
        raise PackagingError(
            f"{source}: install_name must be {INSTALL_NAME!r}, got {lock['install_name']!r}"
        )
    if lock["exports_prefix"] != EXPORTS_PREFIX:
        raise PackagingError(
            f"{source}: exports_prefix must be {EXPORTS_PREFIX!r}, got {lock['exports_prefix']!r}"
        )
    if not re.fullmatch(r"\d+\.\d+", str(lock["min_macos"])):
        raise PackagingError(f"{source}: min_macos must look like '12.0'")

    flags = lock["link_flags"]
    if not isinstance(flags, dict):
        raise PackagingError(f"{source}: link_flags must be an object")
    frameworks = flags.get("frameworks")
    libraries = flags.get("libraries")
    if not isinstance(frameworks, list) or not frameworks or not all(
        isinstance(item, str) and item for item in frameworks
    ):
        raise PackagingError(f"{source}: link_flags.frameworks must be a non-empty string list")
    if not isinstance(libraries, list) or not libraries or not all(
        isinstance(item, str) and item for item in libraries
    ):
        raise PackagingError(f"{source}: link_flags.libraries must be a non-empty string list")
    if len(set(frameworks)) != len(frameworks):
        raise PackagingError(f"{source}: duplicate framework in link_flags.frameworks")
    if len(set(libraries)) != len(libraries):
        raise PackagingError(f"{source}: duplicate library in link_flags.libraries")
    if "Libmpv-GPL" not in [component.get("name") for component in lock["components"]]:
        raise PackagingError(f"{source}: components must include {MAIN_COMPONENT!r}")

    components = lock["components"]
    if not isinstance(components, list) or not components:
        raise PackagingError(f"{source}: components must be a non-empty list")
    names = set()
    urls = set()
    for index, component in enumerate(components):
        if not isinstance(component, dict):
            raise PackagingError(f"{source}: components[{index}] must be an object")
        name = component.get("name")
        url = component.get("url")
        sha256 = component.get("sha256")
        if not isinstance(name, str) or not name:
            raise PackagingError(f"{source}: components[{index}].name must be a non-empty string")
        if name in names:
            raise PackagingError(f"{source}: duplicate component name {name!r}")
        names.add(name)
        if not isinstance(url, str) or not url:
            raise PackagingError(f"{source}: components[{index}].url must be a non-empty string")
        if url in urls:
            raise PackagingError(f"{source}: duplicate component url {url!r}")
        urls.add(url)
        validate_download_url(url, allow_loopback_http=allow_loopback_http)
        if not isinstance(sha256, str) or not re.fullmatch(r"[0-9a-f]{64}", sha256):
            raise PackagingError(
                f"{source}: components[{index}].sha256 must be 64 lowercase hex characters"
            )
    return lock


def validate_download_url(url, *, allow_loopback_http=False):
    """HTTPS everywhere, except an explicit loopback HTTP test server."""
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme == "https":
        if not parsed.hostname:
            raise PackagingError(f"download URL has no host: {url}")
        return url
    hostname = (parsed.hostname or "").lower()
    if (
        allow_loopback_http
        and parsed.scheme == "http"
        and (hostname in LOOPBACK_HOSTS or hostname in ("127.0.0.1", "::1"))
    ):
        return url
    if parsed.scheme == "http":
        raise PackagingError(
            f"refusing plain HTTP download from a non-loopback host: {url} "
            "(HTTPS is required; loopback HTTP is only allowed for tests)"
        )
    raise PackagingError(f"unsupported download URL scheme {parsed.scheme!r}: {url}")


# ---------------------------------------------------------------------------
# Download and safe extraction
# ---------------------------------------------------------------------------


def download_file(url, destination, *, timeout=180, retries=2, allow_loopback_http=False):
    """Stream a URL into ``destination``; the caller verifies the checksum."""
    validate_download_url(url, allow_loopback_http=allow_loopback_http)
    destination = Path(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    last_error = None
    for attempt in range(1, retries + 1):
        try:
            request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
            with urllib.request.urlopen(request, timeout=timeout) as response:
                with open(destination, "wb") as handle:
                    shutil.copyfileobj(response, handle, 1 << 20)
            return destination
        except (urllib.error.URLError, OSError, TimeoutError) as exc:
            last_error = exc
            if destination.exists():
                destination.unlink()
            if attempt < retries:
                time.sleep(min(2 * attempt, 5))
    raise PackagingError(f"download failed after {retries} attempts: {url}: {last_error}")


def safe_extract_zip(zip_path, destination):
    """Extract regular files only, refusing members that escape ``destination``."""
    destination = Path(destination)
    destination.mkdir(parents=True, exist_ok=True)
    root = os.path.realpath(destination)
    with zipfile.ZipFile(zip_path) as archive:
        for info in archive.infolist():
            member = info.filename
            target = os.path.realpath(os.path.join(root, member))
            if target != root and not target.startswith(root + os.sep):
                raise ZipSlipError(
                    f"zip member would escape the destination: {member!r} in {zip_path}"
                )
            mode = info.external_attr >> 16
            if stat.S_ISLNK(mode):
                # Framework zips use symlinks for Versions/Current; the real
                # slice is a regular file, so symlinks are simply skipped.
                continue
            if member.endswith("/"):
                os.makedirs(target, exist_ok=True)
                continue
            os.makedirs(os.path.dirname(target) or root, exist_ok=True)
            with archive.open(info) as source, open(target, "wb") as handle:
                shutil.copyfileobj(source, handle, 1 << 20)
    return destination


def ensure_component_zip(component, zip_path, *, timeout=180, allow_loopback_http=False):
    """Make ``zip_path`` hold a SHA-256-verified copy of one component zip."""
    name = component["name"]
    expected = component["sha256"]
    zip_path = Path(zip_path)
    if zip_path.exists():
        if sha256_file(zip_path) == expected:
            log(f"  {name}: cached zip sha256 OK")
            return zip_path
        log(f"  {name}: cached zip sha256 mismatch, discarding it")
        zip_path.unlink()

    part = zip_path.with_name(zip_path.name + ".part")
    if part.exists():
        part.unlink()
    mismatch = None
    for attempt in (1, 2):
        if part.exists():
            part.unlink()
        download_file(
            component["url"],
            part,
            timeout=timeout,
            allow_loopback_http=allow_loopback_http,
        )
        actual = sha256_file(part)
        if actual == expected:
            os.replace(part, zip_path)
            log(f"  {name}: downloaded, sha256 OK ({zip_path.stat().st_size} bytes)")
            return zip_path
        mismatch = actual
        part.unlink()
        log(f"  {name}: SHA-256 mismatch (expected {expected}, got {actual})")

    # Never leave a corrupt archive behind under the trusted name.
    if zip_path.exists():
        zip_path.unlink()
    raise PackagingError(
        f"SHA-256 mismatch for component {name}: expected {expected}, got {mismatch}; "
        f"nothing was extracted and {zip_path} was not left behind"
    )


def extraction_marker_text(tag, component):
    """The exact ``.np-extracted`` content for one component of one lock.

    The marker binds the lock ``tag`` **and** the component archive digest, so
    both a tag bump and a same-tag re-pin (changed ``sha256``) invalidate the
    cached extraction tree. Linking archives that belong to a previous pin
    while logging the new tag is exactly what this prevents.
    """
    return f"{tag}:{component['sha256']}\n"


def write_extraction_marker(component_dir, text):
    """Write ``<component_dir>/.np-extracted`` atomically (tmp file + rename)."""
    marker = Path(component_dir) / ".np-extracted"
    temporary = marker.with_name(marker.name + ".tmp")
    temporary.write_text(text, encoding="utf-8")
    os.replace(temporary, marker)
    return marker


def cached_extraction_is_valid(component_dir, marker, expected, arch):
    """True only when the cached tree is complete and belongs to this lock entry."""
    try:
        if not marker.is_file() or marker.read_text(encoding="utf-8") != expected:
            return False
    except OSError:
        return False
    if not component_dir.is_dir():
        return False
    try:
        next(component_dir.iterdir())
    except StopIteration:
        return False
    try:
        find_macos_static_archive(component_dir, arch)
    except PackagingError:
        return False
    return True


def replace_extraction_dir(staging, component_dir, *, extract_root):
    """Replace ``<extract_root>/<name>`` with ``staging``; never outside it."""
    staging = Path(staging)
    component_dir = Path(component_dir)
    root = Path(extract_root).resolve()
    resolved = component_dir.resolve()
    if resolved.parent != root or resolved == root:
        raise PackagingError(
            f"refusing to replace {component_dir}: it is not a direct child of {root}"
        )
    if resolved.exists():
        shutil.rmtree(resolved)
    os.replace(staging, resolved)
    return resolved


def ensure_component_extraction(component, lock, zip_path, component_dir, arch, *, extract_root):
    """Return ``(archive, reused)`` for one component, re-extracting when stale.

    Reuse requires the marker to equal :func:`extraction_marker_text` for the
    current lock entry *and* the cached tree to still hold a macOS archive for
    ``arch``. Anything else (missing marker, a bare-tag marker from the older
    format, a tag or SHA change, a truncated tree) is extracted fresh into a
    staging sibling of the owned ``<cache>/x`` directory, checked for the
    expected static archive, swapped in atomically, and marked last, so no
    half-extracted tree can ever carry a fresh marker and no archive from a
    previous pin survives.
    """
    component_dir = Path(component_dir)
    expected = extraction_marker_text(lock["tag"], component)
    marker = component_dir / ".np-extracted"
    if cached_extraction_is_valid(component_dir, marker, expected, arch):
        return find_macos_static_archive(component_dir, arch), True

    staging = Path(
        tempfile.mkdtemp(dir=str(extract_root), prefix=f".{component_dir.name}.extract-")
    )
    moved = False
    try:
        safe_extract_zip(zip_path, staging)
        try:
            find_macos_static_archive(staging, arch)
        except PackagingError as exc:
            raise PackagingError(
                f"{component['name']}: {zip_path.name} holds no usable macOS {arch} "
                f"archive ({exc}); the cached extraction was left untouched"
            ) from exc
        replace_extraction_dir(staging, component_dir, extract_root=extract_root)
        moved = True
    finally:
        if not moved and staging.exists():
            shutil.rmtree(staging, ignore_errors=True)

    write_extraction_marker(component_dir, expected)
    return find_macos_static_archive(component_dir, arch), False


# ---------------------------------------------------------------------------
# Mach-O helpers
# ---------------------------------------------------------------------------


def lipo_archs(path):
    """Architectures of a Mach-O file, or None when it is not Mach-O."""
    result = run(["lipo", "-archs", str(path)], check=False, quiet=True, timeout=60)
    if result.returncode != 0:
        return None
    archs = result.stdout.split()
    return archs or None


def lipo_info(path):
    result = run(["lipo", "-info", str(path)], check=False, quiet=True, timeout=60)
    return (result.stdout or "").strip()


def otool_deps(path):
    """Dependency paths from ``otool -L`` (each path line, with spaces kept).

    For a dylib ``otool -L`` also prints its own ``LC_ID_DYLIB`` first; that is
    an identity, not a dependency, so it is dropped when it equals an install
    name reported by ``otool -D``.
    """
    result = run(["otool", "-L", str(path)], timeout=60)
    deps = []
    for line in result.stdout.splitlines():
        match = re.match(r"^\s+(.+?)\s+\(compatibility version", line)
        if match:
            deps.append(match.group(1))
    identities = otool_install_name(path)
    while deps and deps[0] in identities:
        deps.pop(0)
    return deps


def otool_install_name(path):
    """The ``LC_ID_DYLIB`` names reported by ``otool -D``."""
    result = run(["otool", "-D", str(path)], timeout=60)
    names = []
    for line in result.stdout.splitlines()[1:]:
        line = line.strip()
        if line:
            names.append(line)
    return names


def otool_rpaths(path):
    """``LC_RPATH`` values from ``otool -l``."""
    result = run(["otool", "-l", str(path)], timeout=60)
    rpaths = []
    want_path = False
    for line in result.stdout.splitlines():
        stripped = line.strip()
        if stripped == "cmd LC_RPATH":
            want_path = True
            continue
        if want_path:
            match = re.match(r"^path (.+?) \(offset \d+\)$", stripped)
            if match:
                rpaths.append(match.group(1))
                want_path = False
            elif stripped.startswith("cmd ") or stripped.startswith("Load command"):
                want_path = False
    return rpaths


def otool_min_macos(path):
    """Minimum macOS deployment target from ``otool -l`` (e.g. ``'12.0'``)."""
    result = run(["otool", "-l", str(path)], timeout=60)
    lines = result.stdout.splitlines()
    for index, line in enumerate(lines):
        stripped = line.strip()
        if stripped == "cmd LC_BUILD_VERSION":
            for inner in lines[index + 1 : index + 8]:
                inner_stripped = inner.strip()
                if inner_stripped.startswith("minos "):
                    return inner_stripped.split(None, 1)[1].strip()
                if inner_stripped.startswith("cmd "):
                    break
        elif stripped == "cmd LC_VERSION_MIN_MACOSX":
            for inner in lines[index + 1 : index + 6]:
                inner_stripped = inner.strip()
                if inner_stripped.startswith("version "):
                    return inner_stripped.split(None, 1)[1].strip()
                if inner_stripped.startswith("cmd "):
                    break
    return None


def _version_tuple(raw):
    parts = re.findall(r"\d+", str(raw))
    if not parts:
        return ()
    values = [int(p) for p in parts[:3]]
    while len(values) < 3:
        values.append(0)
    return tuple(values)


def nm_exported_symbols(path):
    result = run(["nm", "-gU", str(path)], timeout=120)
    symbols = []
    for line in result.stdout.splitlines():
        parts = line.split()
        if len(parts) >= 2:
            symbols.append(parts[-1])
    return symbols


def is_homebrewish_rpath(rpath):
    normalised = rpath.rstrip("/")
    for prefix in FORBIDDEN_RPATH_PREFIXES:
        if normalised == prefix or normalised.startswith(prefix + "/"):
            return True
    return False


def plan_rpath_cleanup(rpaths, *, desired=EXECUTABLE_RPATH):
    """Return ``(delete, add)`` for the executable's ``LC_RPATH`` entries."""
    delete = []
    seen = set()
    for rpath in rpaths:
        if rpath in seen:
            continue
        seen.add(rpath)
        if rpath == desired:
            continue
        if is_homebrewish_rpath(rpath):
            delete.append(rpath)
    add = [] if desired in rpaths else [desired]
    return delete, add


def apply_rpath_cleanup(binary, *, desired=EXECUTABLE_RPATH):
    """Delete developer rpaths and add the bundle rpath if it is missing."""
    current = otool_rpaths(binary)
    delete, add = plan_rpath_cleanup(current, desired=desired)
    for rpath in delete:
        run(["install_name_tool", "-delete_rpath", rpath, str(binary)])
    for rpath in add:
        run(["install_name_tool", "-add_rpath", rpath, str(binary)])
    after = otool_rpaths(binary)
    if desired not in after:
        raise PackagingError(f"{binary}: rpath {desired} is missing after cleanup")
    leftover = [rpath for rpath in after if is_homebrewish_rpath(rpath)]
    if leftover:
        raise PackagingError(f"{binary}: developer rpath(s) still present: {leftover}")
    return {"deleted": delete, "added": add, "rpaths": after}


def audit_dylib(
    path,
    *,
    arch=None,
    forbid_homebrew_rpath=False,
    allow_rpath=(),
    bundle_dir=None,
    _visited=None,
):
    """Audit one Mach-O file's architecture and non-system dependencies.

    ``allow_rpath`` names ``@rpath`` dependencies that live in ``bundle_dir``;
    each of those is audited recursively, and cycles are not followed twice.
    """
    path = Path(path)
    if not path.is_file():
        raise PackagingError(f"audit: no such file: {path}")
    archs = lipo_archs(path)
    if archs is None:
        raise PackagingError(f"audit: {path} is not a Mach-O binary")
    if arch:
        required = ["arm64", "x86_64"] if arch == "universal" else [arch]
        missing = [wanted for wanted in required if wanted not in archs]
        if missing:
            raise PackagingError(
                f"audit: {path} is missing required architecture {missing}; "
                f"the file contains {archs}"
            )

    visited = set() if _visited is None else _visited
    resolved = str(path.resolve())
    if resolved in visited:
        return {"path": str(path), "archs": archs, "dependencies": [], "rpaths": []}
    visited.add(resolved)

    dependencies = otool_deps(path)
    allow = set(allow_rpath)
    for dependency in dependencies:
        if dependency.startswith(ALLOWED_DEP_PREFIXES):
            continue
        if dependency.startswith("@rpath/"):
            name = dependency[len("@rpath/") :]
            if name in allow:
                if bundle_dir is None:
                    continue
                bundled = Path(bundle_dir) / name
                if not bundled.is_file():
                    raise PackagingError(
                        f"audit: {path} references {dependency} but {bundled} is not bundled"
                    )
                audit_dylib(
                    bundled,
                    arch=arch,
                    forbid_homebrew_rpath=forbid_homebrew_rpath,
                    allow_rpath=allow,
                    bundle_dir=bundle_dir,
                    _visited=visited,
                )
                continue
            raise PackagingError(
                f"audit: {path} has unresolved @rpath dependency {dependency} "
                "(not an allowed bundled dylib)"
            )
        raise PackagingError(
            f"audit: {path} has a non-system dylib dependency: {dependency} "
            "(only /usr/lib/ and /System/Library/ are allowed, or a bundled @rpath dylib)"
        )

    rpaths = otool_rpaths(path)
    if forbid_homebrew_rpath:
        offenders = [rpath for rpath in rpaths if is_homebrewish_rpath(rpath)]
        if offenders:
            raise PackagingError(
                f"audit: {path} keeps developer rpath(s): {offenders}"
            )
    return {"path": str(path), "archs": archs, "dependencies": dependencies, "rpaths": rpaths}


# ---------------------------------------------------------------------------
# MPVKit static slices and the one-dylib link
# ---------------------------------------------------------------------------


def _is_framework_binary(path: Path) -> bool:
    parts = path.parts
    framework = next(
        (part for part in parts if part.endswith(".framework")), None
    )
    if framework is None:
        return False
    stem = framework[: -len(".framework")]
    return path.name == stem and "Versions" in parts


def find_macos_static_archive(component_dir, arch):
    """Find the one macOS static archive of a component for ``arch``.

    MPVKit 1.1.1 ships ``<Name>.xcframework/macos-<archs>/<Name>.framework/
    Versions/A/<Name>`` as a universal static archive; older releases used bare
    ``.a`` files under the same slice directory. Both layouts are searched, and
    an ambiguous match fails loudly instead of guessing.
    """
    root = Path(component_dir)
    slice_dirs = [
        path
        for path in root.rglob("*")
        if path.is_dir() and path.name.lower().startswith("macos")
    ]
    if not slice_dirs:
        slice_dirs = [
            path
            for path in root.rglob("*")
            if path.is_dir() and "macos" in path.name.lower()
        ]
    if not slice_dirs:
        raise PackagingError(f"{root}: no macOS slice directory found")

    candidates = []
    for slice_dir in sorted(slice_dirs):
        for candidate in sorted(slice_dir.rglob("*")):
            if candidate.is_symlink() or not candidate.is_file():
                continue
            archs = lipo_archs(candidate)
            if archs and arch in archs:
                candidates.append(candidate)
    if not candidates:
        raise PackagingError(
            f"{root}: no macOS {arch} static library found under {[str(d) for d in slice_dirs]}"
        )

    framework_binaries = [path for path in candidates if _is_framework_binary(path)]
    if len(framework_binaries) == 1:
        return framework_binaries[0]
    archives = [path for path in candidates if path.suffix == ".a"]
    pool = framework_binaries or archives or candidates
    if len(pool) == 1:
        return pool[0]
    raise PackagingError(
        f"{root}: ambiguous macOS {arch} libraries: "
        + ", ".join(str(path.relative_to(root)) for path in pool)
    )


def thin_archive(source, arch, destination):
    """Copy a single-arch archive or ``lipo -thin`` a universal one."""
    source = Path(source)
    destination = Path(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    archs = lipo_archs(source)
    if archs is None:
        raise PackagingError(f"{source}: not a Mach-O static archive")
    if archs == [arch]:
        shutil.copy2(source, destination)
    else:
        run(["lipo", str(source), "-thin", arch, "-output", str(destination)])
    final = lipo_archs(destination)
    if final != [arch]:
        raise PackagingError(
            f"{destination}: expected a thin {arch} archive, got {final}"
        )
    return destination


def build_link_command(
    libs_dir,
    exports_file,
    out_path,
    *,
    arch,
    min_macos,
    frameworks,
    libraries,
    sdk_swift_dir,
    toolchain_swift_dir,
):
    libs_dir = Path(libs_dir)
    main_lib = libs_dir / f"{MAIN_COMPONENT}.a"
    if not main_lib.is_file():
        raise PackagingError(f"missing {main_lib}")
    command = [
        "xcrun",
        "clang",
        "-dynamiclib",
        "-arch",
        arch,
        f"-mmacosx-version-min={min_macos}",
        "-o",
        str(out_path),
        "-install_name",
        INSTALL_NAME,
        f"-Wl,-force_load,{main_lib}",
    ]
    for archive in sorted(libs_dir.glob("*.a")):
        if archive.name != main_lib.name:
            command.append(str(archive))
    command += [
        f"-Wl,-exported_symbols_list,{exports_file}",
        "-Wl,-dead_strip_dylibs",
    ]
    if sdk_swift_dir:
        command.append(f"-L{sdk_swift_dir}")
    if toolchain_swift_dir:
        command.append(f"-L{toolchain_swift_dir}")
    command.append("-Wl,-rpath,/usr/lib/swift")
    for framework in frameworks:
        command += ["-framework", framework]
    for library in libraries:
        command += ["-l", library]
    return command


def compile_swift_search_paths():
    sdk = run(["xcrun", "--show-sdk-path"], quiet=True, timeout=120).stdout.strip()
    sdk_swift = Path(sdk) / "usr" / "lib" / "swift"
    swiftc = run(["xcrun", "--find", "swiftc"], quiet=True, timeout=120).stdout.strip()
    toolchain_swift = Path(swiftc).resolve().parent.parent / "lib" / "swift" / "macosx"
    return (
        sdk_swift if sdk_swift.is_dir() else None,
        toolchain_swift if toolchain_swift.is_dir() else None,
    )


def verify_linked_dylib(path, *, arch, min_macos=None):
    """Post-link gates: install name, arch, mpv_create export, min macOS, system-only deps."""
    path = Path(path)
    if not path.is_file() or path.stat().st_size == 0:
        raise PackagingError(f"link produced no dylib at {path}")
    names = otool_install_name(path)
    if INSTALL_NAME not in names:
        raise PackagingError(f"{path}: install name {names} is not {INSTALL_NAME}")
    archs = lipo_archs(path)
    if archs != [arch]:
        raise PackagingError(f"{path}: expected a thin {arch} dylib, got {archs}")
    symbols = nm_exported_symbols(path)
    if "_mpv_create" not in symbols:
        raise PackagingError(f"{path}: mpv_create is not exported")
    result = audit_dylib(path, arch=arch, forbid_homebrew_rpath=True)
    detected_min = None
    if min_macos is not None:
        detected_min = otool_min_macos(path)
        if not detected_min:
            raise PackagingError(
                f"{path}: could not determine minimum macOS version from otool -l (expected <= {min_macos})"
            )
        if _version_tuple(detected_min) > _version_tuple(min_macos):
            raise PackagingError(
                f"{path}: minimum macOS version {detected_min} exceeds lock min_macos {min_macos}"
            )
    return {
        "install_name": names,
        "archs": archs,
        "symbols": len(symbols),
        "min_macos": detected_min,
        "dependencies": result["dependencies"],
    }


# ---------------------------------------------------------------------------
# Info.plist, icon, entitlements
# ---------------------------------------------------------------------------


def update_info_plist(info, nsh_metadata):
    """Return ``(updated, changes)`` with the packaging keys, idempotently."""
    import copy

    updated = copy.deepcopy(info)
    changes = []

    version = str(nsh_metadata.get("version", "")).strip()
    build = str(nsh_metadata.get("build", "")).strip()
    if version:
        current = updated.get("CFBundleShortVersionString")
        if not current:
            updated["CFBundleShortVersionString"] = version
            changes.append("CFBundleShortVersionString")
        elif str(current) != version:
            raise PackagingError(
                "Info.plist CFBundleShortVersionString "
                f"{current!r} does not match nsh.json version {version!r}"
            )
    if build:
        current = updated.get("CFBundleVersion")
        if not current:
            updated["CFBundleVersion"] = build
            changes.append("CFBundleVersion")
        elif str(current) != build:
            raise PackagingError(
                f"Info.plist CFBundleVersion {current!r} does not match nsh.json build {build!r}"
            )

    if not updated.get("CFBundleIconFile"):
        updated["CFBundleIconFile"] = "AppIcon"
        changes.append("CFBundleIconFile")

    if GPL_COPYRIGHT not in str(updated.get("NSHumanReadableCopyright", "")):
        updated["NSHumanReadableCopyright"] = GPL_COPYRIGHT
        changes.append("NSHumanReadableCopyright")

    if updated.get("LSApplicationCategoryType") != APP_CATEGORY:
        updated["LSApplicationCategoryType"] = APP_CATEGORY
        changes.append("LSApplicationCategoryType")

    existing = updated.get("CFBundleDocumentTypes")
    if not isinstance(existing, list):
        existing = []
        changes.append("CFBundleDocumentTypes")
    covered = set()
    for entry in existing:
        for extension in entry.get("CFBundleTypeExtensions") or []:
            covered.add(str(extension).lower())
    for file_type in nsh_metadata.get("fileTypes") or []:
        wanted = [str(item).lower() for item in file_type.get("extensions") or []]
        missing = [item for item in wanted if item not in covered]
        if not missing:
            continue
        existing.append(
            {
                "CFBundleTypeName": str(file_type.get("name") or "Document"),
                "CFBundleTypeRole": "Viewer",
                "LSHandlerRank": "Alternate",
                "CFBundleTypeExtensions": sorted(missing),
            }
        )
        covered.update(missing)
        changes.append(f"CFBundleDocumentTypes[{file_type.get('name') or 'Document'}]")
    updated["CFBundleDocumentTypes"] = existing

    return updated, changes


def document_type_extensions(info):
    covered = set()
    for entry in info.get("CFBundleDocumentTypes") or []:
        for extension in entry.get("CFBundleTypeExtensions") or []:
            covered.add(str(extension).lower())
    return covered


def write_info_plist(path, info):
    path = Path(path)
    pending = path.with_name(path.name + ".tmp")
    with open(pending, "wb") as handle:
        plistlib.dump(info, handle, fmt=plistlib.FMT_XML, sort_keys=True)
    os.replace(pending, path)
    result = run(["plutil", "-lint", str(path)], check=False, quiet=True, timeout=60)
    if result.returncode != 0:
        raise PackagingError(
            f"plutil -lint rejected {path}:\n{result.stdout}\n{result.stderr}"
        )
    return path


ICONSET_SIZES = {
    "icon_16x16.png": 16,
    "icon_16x16@2x.png": 32,
    "icon_32x32.png": 32,
    "icon_32x32@2x.png": 64,
    "icon_128x128.png": 128,
    "icon_128x128@2x.png": 256,
    "icon_256x256.png": 256,
    "icon_256x256@2x.png": 512,
    "icon_512x512.png": 512,
    "icon_512x512@2x.png": 1024,
}


def render_icns(icon_png, out_icns, work_dir):
    """Build an ``.icns`` from a square PNG through an iconset and iconutil."""
    icon_png = Path(icon_png)
    out_icns = Path(out_icns)
    if not icon_png.is_file():
        raise PackagingError(f"icon source not found: {icon_png}")
    work_dir = Path(work_dir)
    iconset = work_dir / (out_icns.stem + ".iconset")
    if iconset.exists():
        shutil.rmtree(iconset)
    iconset.mkdir(parents=True)
    for name, pixels in ICONSET_SIZES.items():
        run(
            ["sips", "-z", str(pixels), str(pixels), str(icon_png), "--out", str(iconset / name)],
            quiet=True,
            timeout=120,
        )
    out_icns.parent.mkdir(parents=True, exist_ok=True)
    run(["iconutil", "-c", "icns", str(iconset), "-o", str(out_icns)], timeout=180)
    if not out_icns.is_file() or out_icns.stat().st_size == 0:
        raise PackagingError(f"iconutil produced no .icns at {out_icns}")
    return out_icns


def read_entitlements(path):
    with open(path, "rb") as handle:
        return plistlib.load(handle)


def assert_minimal_entitlements(entitlements):
    if entitlements.get("com.apple.security.app-sandbox") is True:
        raise PackagingError(
            "packaging/entitlements.plist enables App Sandbox; this distribution is "
            "non-sandboxed (SPEC §12.5)"
        )
    if entitlements.get("com.apple.security.cs.disable-library-validation") is True:
        log(
            "  note: disable-library-validation is enabled; document the runtime proof "
            "that requires it"
        )
    return entitlements


# ---------------------------------------------------------------------------
# Code signing, notarization output parsing
# ---------------------------------------------------------------------------


def build_codesign_dylib_command(dylib, identity, hardened):
    command = ["codesign", "--force"]
    if hardened:
        command += ["--options", "runtime", "--timestamp"]
    command += ["--sign", identity, str(dylib)]
    return command


def build_codesign_app_command(app, identity, hardened, entitlements):
    command = ["codesign", "--force"]
    if hardened:
        command += ["--options", "runtime", "--timestamp"]
    command += [
        "--sign",
        identity,
        "--entitlements",
        str(entitlements),
        str(app),
    ]
    return command


def build_codesign_dmg_command(dmg, identity, hardened):
    command = ["codesign", "--force"]
    if hardened:
        command += ["--timestamp"]
    command += ["--sign", identity, str(dmg)]
    return command


def build_codesign_verify_command(path):
    return ["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(path)]


def build_codesign_verify_deep_command(path):
    return ["codesign", "--verify", "--deep", "--verbose=2", str(path)]


def build_codesign_display_command(path):
    return ["codesign", "-dvv", str(path)]


def build_codesign_entitlements_command(path):
    return ["codesign", "-d", "--entitlements", ":-", str(path)]


def build_notary_submit_command(dmg, profile):
    return ["xcrun", "notarytool", "submit", str(dmg), "--keychain-profile", profile, "--wait"]


def build_stapler_staple_command(dmg):
    return ["xcrun", "stapler", "staple", str(dmg)]


def build_stapler_validate_command(dmg):
    return ["xcrun", "stapler", "validate", str(dmg)]


def build_spctl_app_command(app):
    return ["spctl", "-a", "-vv", "-t", "exec", str(app)]


def build_spctl_dmg_command(dmg):
    return [
        "spctl",
        "-a",
        "-vv",
        "-t",
        "open",
        "--context",
        "context:primary-signature",
        str(dmg),
    ]


def parse_notary_status(output):
    """Status from ``notarytool submit`` text or JSON output."""
    text = (output or "").strip()
    if not text:
        raise PackagingError("notarytool produced no output to parse")
    candidates = [text]
    candidates += [
        line
        for line in reversed(text.splitlines())
        if line.strip().startswith("{") and line.strip().endswith("}")
    ]
    for candidate in candidates:
        try:
            data = json.loads(candidate)
        except json.JSONDecodeError:
            continue
        if isinstance(data, dict) and "status" in data:
            return str(data["status"])
    match = re.search(r'status:\s*"?([A-Za-z]+)"?', text)
    if match:
        return match.group(1)
    raise PackagingError(f"could not parse a notarization status from:\n{text}")


def parse_spctl_assessment(output):
    """Gatekeeper assessment from ``spctl -a -vv`` output."""
    text = (output or "").lower()
    accepted = bool(re.search(r":\s*accepted\b", text)) and "rejected" not in text
    # "Unnotarized Developer ID" must not count: match the exact source value.
    notarized = bool(re.search(r"source\s*=\s*notarized developer id", text))
    return {"accepted": accepted, "notarized": notarized}


# ---------------------------------------------------------------------------
# Bundle assembly
# ---------------------------------------------------------------------------


def load_nsh_json(path=None):
    path = Path(path) if path else DEFAULT_NSH_JSON
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


def verify_app_bundle(app_path, expected_name=None):
    app_path = Path(app_path)
    info_path = app_path / "Contents" / "Info.plist"
    if not info_path.is_file():
        raise PackagingError(f"{app_path}: no Contents/Info.plist (not an app bundle)")
    with open(info_path, "rb") as handle:
        info = plistlib.load(handle)
    executable = info.get("CFBundleExecutable")
    if not executable:
        raise PackagingError(f"{info_path}: missing CFBundleExecutable")
    executable_path = app_path / "Contents" / "MacOS" / executable
    if not executable_path.is_file():
        raise PackagingError(f"{app_path}: missing executable {executable_path}")
    if expected_name and info.get("CFBundleName") not in (None, expected_name):
        log(
            f"  note: bundle CFBundleName is {info.get('CFBundleName')!r}, "
            f"expected {expected_name!r}"
        )
    return info


def stage_nsh_package(repo_root, name, arch, work_dir):
    """Run ``nsh package`` (never with the launch flag) and locate the bundle."""
    build_out = Path(work_dir) / "nsh-out"
    build_out.mkdir(parents=True, exist_ok=True)
    run(
        [
            "nsh",
            "package",
            "--target",
            "macos",
            "--sign",
            "-",
            "--arch",
            arch,
            "-o",
            str(build_out),
        ],
        cwd=repo_root,
        timeout=1800,
    )
    app = build_out / f"{name}.app"
    if not app.is_dir():
        raise PackagingError(
            f"nsh package did not produce the expected bundle {app} "
            f"(contents: {sorted(p.name for p in build_out.iterdir())})"
        )
    verify_app_bundle(app, expected_name=name)
    return app


def sign_nested_and_app(built, *, dylib, identity, hardened, entitlements):
    """Sign the dylib first, then the app — never with ``--deep``."""
    run(build_codesign_dylib_command(dylib, identity, hardened), timeout=300)
    run(build_codesign_app_command(built, identity, hardened, entitlements), timeout=600)


def verify_signed_app(app, *, adhoc):
    """Strict verification; ad-hoc signatures have no designated requirement."""
    strict = run(build_codesign_verify_command(app), check=False, quiet=True, timeout=300)
    if strict.returncode == 0:
        log("OK codesign --verify --deep --strict")
        mode = "strict"
    else:
        combined = (strict.stdout or "") + (strict.stderr or "")
        if adhoc and "does not satisfy its designated Requirement" in combined:
            log(
                "  note: ad-hoc signatures carry no designated requirement, so "
                "`codesign --verify --deep --strict` reports that (exit "
                f"{strict.returncode}); verifying deeply without --strict"
            )
            run(build_codesign_verify_deep_command(app), timeout=300)
            log("OK codesign --verify --deep (ad-hoc)")
            mode = "deep"
        else:
            raise PackagingError(
                "codesign --verify --deep --strict failed for "
                f"{app} (exit {strict.returncode}):\n{combined}"
            )

    display = run(build_codesign_display_command(app), check=False, quiet=True, timeout=120)
    display_text = (display.stdout or "") + (display.stderr or "")
    if adhoc:
        if "Signature=adhoc" not in display_text and "flags=0x2(adhoc)" not in display_text:
            raise PackagingError(f"{app}: expected an ad-hoc signature:\n{display_text}")
        log("  signature: ad-hoc")
    else:
        if "runtime" not in display_text:
            raise PackagingError(
                f"{app}: hardened runtime flag not visible in codesign -dvv:\n{display_text}"
            )
        log("  signature: Developer ID with hardened runtime")

    entitlements = run(
        build_codesign_entitlements_command(app), check=False, quiet=True, timeout=120
    )
    text = (entitlements.stdout or "").strip()
    if text:
        try:
            data = plistlib.loads(text.encode("utf-8"))
        except Exception:  # noqa: BLE001 - codesign can print non-plist text
            log("  note: could not parse the app's entitlements output")
            data = {}
        assert_minimal_entitlements(data)
    return mode


def verify_dmg_mount(dmg, app_name, *, arch, adhoc, work_dir):
    """Attach the DMG read-only, verify its contents, and always detach."""
    mount = Path(work_dir)
    if mount.exists():
        shutil.rmtree(mount)
    mount.mkdir(parents=True)
    attached = False
    try:
        attach_argv = [
            "hdiutil",
            "attach",
            "-nobrowse",
            "-readonly",
            "-mountpoint",
            str(mount),
            str(dmg),
        ]
        # macOS DiskImages occasionally reports a transient "Resource
        # temporarily unavailable" / "Resource busy" right after hdiutil
        # create when the diskimages daemon is still settling (observed on
        # GitHub macos-15 run 51944402947). Retry only those exact transient
        # messages with bounded backoff; any other failure aborts at once.
        transient_markers = ("Resource temporarily unavailable", "Resource busy")
        max_attempts = 10
        for attempt in range(max_attempts):
            res = run(attach_argv, check=False, timeout=180)
            if res.returncode == 0:
                attached = True
                break
            detail = (res.stderr or "") + "\n" + (res.stdout or "")
            transient = any(marker in detail for marker in transient_markers)
            if not transient or attempt == max_attempts - 1:
                raise PackagingError(
                    "command failed ({}): {}\nstdout:\n{}\nstderr:\n{}".format(
                        res.returncode, " ".join(attach_argv), res.stdout, res.stderr
                    )
                )
            delay = min(2 * (attempt + 1), 10)
            log(
                f"  hdiutil attach busy (attempt {attempt + 1}/{max_attempts}); "
                f"retrying after {delay}s"
            )
            time.sleep(delay)
        if not attached:
            raise PackagingError("hdiutil attach did not mount the DMG")
        app = mount / app_name
        if not app.is_dir():
            raise PackagingError(f"mounted DMG has no {app_name}")
        link = mount / "Applications"
        if not link.is_symlink():
            raise PackagingError("mounted DMG has no Applications symlink")
        target = os.readlink(link)
        if target != "/Applications":
            raise PackagingError(
                f"Applications symlink points at {target!r}, expected '/Applications'"
            )
        verify_signed_app(app, adhoc=adhoc)
        bundled_dylib = app / "Contents" / "Frameworks" / "libmpv.2.dylib"
        audit_dylib(
            bundled_dylib, arch=arch, forbid_homebrew_rpath=True
        )
        log(
            "OK dmg-mount-verify: "
            f"{app_name} + Applications symlink verified, signature verified, unmounted cleanly"
        )
    finally:
        if attached:
            detach = run(
                ["hdiutil", "detach", str(mount)], check=False, quiet=True, timeout=180
            )
            if detach.returncode != 0:
                run(
                    ["hdiutil", "detach", "-force", str(mount)],
                    check=False,
                    quiet=True,
                    timeout=180,
                )
        shutil.rmtree(mount, ignore_errors=True)


def notarize_and_assess(*, dmg, app, profile, hardened):
    """Submit, require Accepted, staple, validate and assess (Developer ID only)."""
    submit = run(
        build_notary_submit_command(dmg, profile), check=False, quiet=False, timeout=3600
    )
    combined = (submit.stdout or "") + "\n" + (submit.stderr or "")
    if submit.returncode != 0:
        raise PackagingError(
            "notarytool submit failed (exit {}):\n{}".format(submit.returncode, combined)
        )
    status = parse_notary_status(combined)
    if status != "Accepted":
        raise PackagingError(
            f"notarization status is {status!r}, not 'Accepted'; refusing to staple.\n"
            f"{combined}"
        )
    log("  notarization: Accepted")

    # Submitting the DMG notarizes both the DMG container and the inner .app
    # bundle with Apple. Staple and validate both so the published standalone
    # .app and the DMG each carry an offline ticket.
    run(build_stapler_staple_command(dmg), timeout=600)
    run(build_stapler_validate_command(dmg), timeout=600)
    run(build_stapler_staple_command(app), timeout=600)
    run(build_stapler_validate_command(app), timeout=600)
    log("  stapler: stapled and validated dmg and app")

    for command, label in (
        (build_spctl_app_command(app), "app"),
        (build_spctl_dmg_command(dmg), "dmg"),
    ):
        result = run(command, check=False, quiet=True, timeout=300)
        combined = (result.stdout or "") + (result.stderr or "")
        assessment = parse_spctl_assessment(combined)
        if result.returncode != 0 or not assessment["accepted"] or not assessment["notarized"]:
            raise PackagingError(
                f"Gatekeeper assessment failed for the {label}:\n{combined}"
            )
        log(f"  spctl: {label} accepted, Notarized Developer ID")


# ---------------------------------------------------------------------------
# Subcommands
# ---------------------------------------------------------------------------


def cmd_fetch_libmpv(args):
    allow_loopback = bool(getattr(args, "allow_loopback_http", False))
    lock = load_lock(args.lock, allow_loopback_http=allow_loopback)
    validate_lock(
        lock, source=str(args.lock or DEFAULT_LOCK), allow_loopback_http=allow_loopback
    )
    arch = args.arch or default_arch()
    cache_dir = Path(
        args.cache_dir
        or os.environ.get("MPVKIT_CACHE_DIR")
        or (REPO_ROOT / "packaging" / "vendor" / "mpvkit")
    ).resolve()
    out_dir = Path(args.out_dir).resolve()
    zips_dir = cache_dir / "zips"
    extract_dir = cache_dir / "x"
    libs_dir = cache_dir / f"lib-{arch}"
    for directory in (zips_dir, extract_dir, libs_dir, out_dir):
        directory.mkdir(parents=True, exist_ok=True)

    components = lock["components"]
    log(
        f"fetch-libmpv: tag={lock['tag']} mpv={lock['mpv_version']} "
        f"ffmpeg={lock['ffmpeg_version']} min_macos={lock['min_macos']} "
        f"components={len(components)} arch={arch}"
    )
    verified = 0
    for component in components:
        name = component["name"]
        zip_path = zips_dir / f"{name}.zip"
        ensure_component_zip(
            component, zip_path, allow_loopback_http=allow_loopback
        )
        verified += 1

        component_dir = extract_dir / name
        archive, reused = ensure_component_extraction(
            component, lock, zip_path, component_dir, arch, extract_root=extract_dir
        )
        destination = libs_dir / f"{name}.a"
        thin_archive(archive, arch, destination)
        log(
            f"  [{verified}/{len(components)}] {name}: "
            f"{archive.relative_to(component_dir)} -> {destination.name} "
            f"({destination.stat().st_size} bytes)"
            + (" (cached extraction)" if reused else " (extracted)")
        )

    # Remove stale static archives left over from older lock revisions so they
    # cannot be linked into the new dylib.
    expected_archives = {f"{component['name']}.a" for component in components}
    for archive in sorted(libs_dir.glob("*.a")):
        if archive.name not in expected_archives:
            archive.unlink()
            log(f"  pruned stale archive: {archive.name}")

    exports = cache_dir / "exports.txt"
    exports.write_text(lock["exports_prefix"] + "*\n", encoding="utf-8")

    sdk_swift, toolchain_swift = compile_swift_search_paths()
    out_file = out_dir / "libmpv.2.dylib"
    pending_dir = cache_dir / f"link-{arch}.part"
    if pending_dir.exists():
        shutil.rmtree(pending_dir)
    pending_dir.mkdir(parents=True)
    pending_dylib = pending_dir / "libmpv.2.dylib"
    command = build_link_command(
        libs_dir,
        exports,
        pending_dylib,
        arch=arch,
        min_macos=lock["min_macos"],
        frameworks=lock["link_flags"]["frameworks"],
        libraries=lock["link_flags"]["libraries"],
        sdk_swift_dir=sdk_swift,
        toolchain_swift_dir=toolchain_swift,
    )
    run(command, timeout=900)
    verify_linked_dylib(pending_dylib, arch=arch, min_macos=lock["min_macos"])

    os.replace(pending_dylib, out_file)
    shutil.rmtree(pending_dir, ignore_errors=True)

    info = verify_linked_dylib(out_file, arch=arch, min_macos=lock["min_macos"])
    log(
        f"OK fetch-libmpv: wrote {out_file} (arch={arch}, mpv={lock['mpv_version']}, "
        f"tag={lock['tag']}, components={len(components)}, "
        f"sha256_of_components_verified={verified}/{len(components)})"
    )
    log(f"  lipo: {lipo_info(out_file)}")
    log(f"  install_name: {', '.join(info['install_name'])}")
    log(f"  exported_symbols: {info['symbols']}")
    log(f"  dependencies: {len(info['dependencies'])} (system-only)")
    log(f"  libmpv_sha256={sha256_file(out_file)}")
    return 0


def cmd_audit_dylib(args):
    result = audit_dylib(
        args.path,
        arch=args.arch or os.environ.get("NATIVEPLAYER_TARGET_ARCH") or default_arch(),
        forbid_homebrew_rpath=args.forbid_homebrew_rpath,
        allow_rpath=args.allow_rpath or (),
        bundle_dir=args.bundle_dir,
    )
    log(f"OK audit: {result['path']} (arch={' '.join(result['archs'])})")
    log(f"  dependencies: {len(result['dependencies'])}")
    for dependency in result["dependencies"]:
        log(f"    {dependency}")
    log(f"  rpaths: {result['rpaths']}")
    return 0


def cmd_dlopen_probe(args):
    import ctypes

    path = Path(args.path)
    if not path.is_file():
        raise PackagingError(f"no such dylib: {path}")
    library = ctypes.CDLL(str(path), mode=os.RTLD_NOW | os.RTLD_LOCAL)
    version_function = library.mpv_client_api_version
    version_function.restype = ctypes.c_ulong
    version = version_function()
    print(
        json.dumps(
            {
                "ok": True,
                "path": str(path),
                "mode": "RTLD_NOW|RTLD_LOCAL",
                "mpv_client_api_version": version,
                "mpv_client_api_version_hex": f"0x{version:04x}",
            }
        )
    )
    return 0


def cmd_verify_lock(args):
    lock = load_lock(args.lock)
    log(
        f"OK lock: tag={lock['tag']} mpv={lock['mpv_version']} "
        f"ffmpeg={lock['ffmpeg_version']} min_macos={lock['min_macos']} "
        f"components={len(lock['components'])}"
    )
    if not args.verify_against_github:
        return 0

    groups = {}
    for component in lock["components"]:
        parsed = urllib.parse.urlparse(component["url"])
        parts = parsed.path.strip("/").split("/")
        if len(parts) >= 6 and parts[2] == "releases" and parts[3] == "download":
            owner, repo, tag, asset = parts[0], parts[1], parts[4], parts[5]
            groups.setdefault((owner, repo, tag), []).append((component, asset))
        else:
            log(f"  skip {component['name']}: not a GitHub release asset URL")

    matched = mismatched = missing = no_digest = 0
    for (owner, repo, tag), items in sorted(groups.items()):
        api = (
            f"https://api.github.com/repos/{owner}/{repo}/releases/tags/"
            f"{urllib.parse.quote(tag)}"
        )
        request = urllib.request.Request(
            api,
            headers={"Accept": "application/vnd.github+json", "User-Agent": USER_AGENT},
        )
        with urllib.request.urlopen(request, timeout=120) as response:
            payload = json.load(response)
        assets = {asset["name"]: asset for asset in payload.get("assets", [])}
        for component, asset_name in items:
            info = assets.get(asset_name)
            if info is None:
                missing += 1
                log(f"  {component['name']}: release asset {asset_name} not found on GitHub")
                continue
            digest = (info.get("digest") or "").lower()
            if not digest:
                no_digest += 1
                log(f"  {component['name']}: GitHub reports no digest (skipped)")
                continue
            if digest == "sha256:" + component["sha256"]:
                matched += 1
            else:
                mismatched += 1
                log(
                    f"  {component['name']}: DIGEST MISMATCH lock={component['sha256']} "
                    f"github={digest}"
                )
    log(
        f"OK github-lock-verify: match={matched} mismatch={mismatched} "
        f"missing={missing} no_digest={no_digest}"
    )
    if mismatched or missing:
        raise PackagingError("lock/GitHub cross-check failed")
    return 0


def cmd_package(args):
    repo_root = Path(args.repo_root).resolve() if args.repo_root else REPO_ROOT
    nsh_json_path = Path(args.nsh_json) if args.nsh_json else repo_root / "nsh.json"
    nsh_metadata = load_nsh_json(nsh_json_path)
    name = str(nsh_metadata["name"])
    version = str(nsh_metadata.get("version", "0.0.0"))
    arch = args.arch or os.environ.get("TARGET_ARCH") or default_arch()
    out_dir = Path(args.out_dir or (repo_root / "dist")).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    identity = (os.environ.get("SIGN_IDENTITY") or "-").strip()
    adhoc = identity == "-"
    hardened = not adhoc
    profile = (os.environ.get("NOTARYTOOL_PROFILE") or "").strip()
    require_notarization = env_flag("REQUIRE_NOTARIZATION")
    entitlements_path = Path(args.entitlements or DEFAULT_ENTITLEMENTS)
    icon_png = Path(args.icon or (repo_root / "packaging" / "icon.png"))

    if adhoc and require_notarization:
        raise PackagingError(
            "REQUIRE_NOTARIZATION=1 requires Developer ID signing, but "
            f"SIGN_IDENTITY is {identity!r} (ad-hoc): notarization cannot run. "
            "Set SIGN_IDENTITY to 'Developer ID Application: …' or unset "
            "REQUIRE_NOTARIZATION; nothing was built, signed or notarized."
        )
    if hardened and require_notarization and not profile:
        raise PackagingError(
            "REQUIRE_NOTARIZATION=1 requires NOTARYTOOL_PROFILE to be set; "
            "nothing was built, signed or notarized."
        )

    require_tools(["codesign", "otool", "install_name_tool", "lipo", "plutil", "hdiutil"])
    assert_minimal_entitlements(read_entitlements(entitlements_path))

    log(
        f"package: name={name} version={version} arch={arch} "
        f"mode={'ad-hoc' if adhoc else 'Developer ID'}"
    )

    work_dir = Path(tempfile.mkdtemp(prefix=".np-package-", dir=str(out_dir)))
    try:
        if args.app:
            source_app = Path(args.app).resolve()
            verify_app_bundle(source_app, expected_name=name)
            log(f"using prebuilt bundle {source_app}")
        else:
            source_app = stage_nsh_package(repo_root, name, arch, work_dir)

        built = work_dir / "bundle" / f"{name}.app"
        built.parent.mkdir(parents=True, exist_ok=True)
        log(f"copying bundle to {built} (the source bundle is never modified)")
        shutil.copytree(source_app, built, symlinks=True)

        # 1. libmpv: fetch (unless given), audit, bundle, normalize install name.
        if args.libmpv:
            libmpv = Path(args.libmpv).resolve()
            log(f"using provided libmpv {libmpv}")
        else:
            lib_dir = work_dir / "libmpv"
            fetch_command = [
                str(repo_root / "scripts" / "fetch_libmpv.sh"),
                "--out-dir",
                str(lib_dir),
                "--arch",
                arch,
            ]
            cache = os.environ.get("MPVKIT_CACHE_DIR")
            if cache:
                fetch_command += ["--cache-dir", cache]
            run(fetch_command, timeout=1500)
            libmpv = lib_dir / "libmpv.2.dylib"
        audit_dylib(libmpv, arch=arch, forbid_homebrew_rpath=True)

        frameworks_dir = built / "Contents" / "Frameworks"
        frameworks_dir.mkdir(parents=True, exist_ok=True)
        bundled_dylib = frameworks_dir / "libmpv.2.dylib"
        shutil.copy2(libmpv, bundled_dylib)
        if otool_install_name(bundled_dylib)[:1] != [INSTALL_NAME]:
            run(["install_name_tool", "-id", INSTALL_NAME, str(bundled_dylib)])
        if otool_install_name(bundled_dylib)[:1] != [INSTALL_NAME]:
            raise PackagingError(
                f"{bundled_dylib}: install name is not {INSTALL_NAME}"
            )
        audit_dylib(bundled_dylib, arch=arch, forbid_homebrew_rpath=True)

        info_path = built / "Contents" / "Info.plist"
        info = verify_app_bundle(built, expected_name=name)
        executable = info["CFBundleExecutable"]
        executable_path = built / "Contents" / "MacOS" / executable

        # 2. rpath cleanup on the main executable (Homebrew out, bundle in).
        cleanup = apply_rpath_cleanup(executable_path)
        log(
            "  rpath cleanup: deleted={} added={}".format(
                cleanup["deleted"] or "none", cleanup["added"] or "none"
            )
        )
        audit_dylib(
            executable_path,
            arch=arch,
            forbid_homebrew_rpath=True,
            allow_rpath={"libmpv.2.dylib"},
            bundle_dir=frameworks_dir,
        )

        # 3. Icon: keep NSH's .icns when present, otherwise build it here.
        resources = built / "Contents" / "Resources"
        resources.mkdir(parents=True, exist_ok=True)
        default_icns = resources / "AppIcon.icns"
        if not default_icns.is_file():
            render_icns(icon_png, default_icns, work_dir / "iconset-work")
            log(f"  icon: generated {default_icns.name} from {icon_png.name}")
        icon_file = str(info.get("CFBundleIconFile") or "AppIcon")
        icon_stem = Path(icon_file).stem
        if not (resources / f"{icon_stem}.icns").is_file():
            if default_icns.is_file():
                icon_file = "AppIcon"
            else:
                raise PackagingError(f"{resources}: no .icns for CFBundleIconFile {icon_file!r}")

        # 4. Info.plist: version/build/icon/copyright/category/document types.
        info["CFBundleIconFile"] = icon_file
        updated, changes = update_info_plist(info, nsh_metadata)
        write_info_plist(info_path, updated)
        log(
            "  Info.plist: "
            + (", ".join(changes) if changes else "already complete")
        )
        covered = document_type_extensions(updated)
        required = set()
        for file_type in nsh_metadata.get("fileTypes") or []:
            required.update(str(item).lower() for item in file_type.get("extensions") or [])
        missing_types = sorted(required - covered)
        if missing_types:
            raise PackagingError(
                f"Info.plist CFBundleDocumentTypes misses extensions: {missing_types}"
            )
        log(f"  document types: {len(covered)} extensions covered")

        # 5. Sign inside-out (dylib first, app last), verify, inspect.
        sign_nested_and_app(
            built,
            dylib=bundled_dylib,
            identity=identity,
            hardened=hardened,
            entitlements=entitlements_path,
        )
        verify_signed_app(built, adhoc=adhoc)

        # 6. DMG: stage inside work_dir so a failed build/verify/notarization
        # never writes a half-baked or rejected DMG into out_dir.
        staging = work_dir / "dmg"
        staging.mkdir(parents=True)
        shutil.copytree(built, staging / f"{name}.app", symlinks=True)
        os.symlink("/Applications", staging / "Applications")
        dmg_name = f"{name}-{version}-{arch}.dmg"
        staged_dmg = work_dir / dmg_name
        dmg_path = out_dir / dmg_name
        run(
            [
                "hdiutil",
                "create",
                "-volname",
                name,
                "-srcfolder",
                str(staging),
                "-ov",
                "-format",
                "UDZO",
                str(staged_dmg),
            ],
            timeout=900,
        )
        sign_command = build_codesign_dmg_command(staged_dmg, identity, hardened)
        run(sign_command, timeout=300)
        verify = run(
            ["codesign", "--verify", str(staged_dmg)], check=False, quiet=True, timeout=120
        )
        if verify.returncode != 0:
            raise PackagingError(
                f"codesign --verify failed for the DMG {staged_dmg}:\n{verify.stderr}"
            )
        verify_dmg_mount(
            staged_dmg, f"{name}.app", arch=arch, adhoc=adhoc, work_dir=work_dir / "mnt"
        )

        # 7. Notarization only in Developer ID mode with a keychain profile.
        if hardened and profile:
            notarize_and_assess(
                dmg=staged_dmg, app=built, profile=profile, hardened=hardened
            )
        elif hardened and require_notarization:
            raise PackagingError(
                "REQUIRE_NOTARIZATION=1 but NOTARYTOOL_PROFILE is unset"
            )
        elif hardened:
            log("  NOTARYTOOL_PROFILE unset: signed but not notarized")

        # 8. Publish the verified DMG and .app into out_dir atomically.
        os.replace(staged_dmg, dmg_path)
        staged_final_app = work_dir / "final" / f"{name}.app"
        staged_final_app.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(built, staged_final_app, symlinks=True)
        final_app = out_dir / f"{name}.app"
        backup_app = None
        if final_app.exists():
            if final_app.parent != out_dir:
                raise PackagingError(f"refusing to replace {final_app}")
            backup_app = work_dir / f"previous-{name}.app"
            os.replace(final_app, backup_app)
        try:
            os.replace(staged_final_app, final_app)
        except Exception:
            if backup_app is not None and backup_app.exists() and not final_app.exists():
                os.replace(backup_app, final_app)
            raise
        log(
            f"OK package: app={final_app} dmg={dmg_path} "
            f"arch={arch} version={version} mode={'ad-hoc' if adhoc else 'Developer ID'}"
        )
        return 0
    finally:
        shutil.rmtree(work_dir, ignore_errors=True)


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def build_parser():
    parser = argparse.ArgumentParser(prog="macos_packaging.py", description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    fetch = subparsers.add_parser(
        "fetch-libmpv", help="download, verify and link the MPVKit libmpv dylib"
    )
    fetch.add_argument("--lock", default=None, help="lock file (default packaging/mpvkit.lock.json)")
    fetch.add_argument("--out-dir", required=True, help="directory for libmpv.2.dylib")
    fetch.add_argument("--cache-dir", default=None, help="download/extract cache directory")
    fetch.add_argument("--arch", default=None, help="arm64 (default) or x86_64")
    fetch.add_argument(
        "--allow-loopback-http",
        action="store_true",
        help=(
            "allow plain-HTTP downloads from a loopback test server "
            "(production default is HTTPS-only; non-loopback HTTP stays rejected)"
        ),
    )
    fetch.set_defaults(func=cmd_fetch_libmpv)

    audit = subparsers.add_parser(
        "audit-dylib", help="audit one Mach-O file's architecture and dependencies"
    )
    audit.add_argument("path")
    audit.add_argument("--arch", default=None, help="required architecture (or 'universal')")
    audit.add_argument(
        "--forbid-homebrew-rpath",
        action="store_true",
        help="fail when LC_RPATH keeps /opt/homebrew or /usr/local entries",
    )
    audit.add_argument(
        "--allow-rpath",
        action="append",
        default=[],
        metavar="NAME",
        help="allow an @rpath dependency and audit it in --bundle-dir",
    )
    audit.add_argument("--bundle-dir", default=None, help="bundle directory for @rpath deps")
    audit.set_defaults(func=cmd_audit_dylib)

    probe = subparsers.add_parser(
        "dlopen-probe", help="load a dylib with RTLD_NOW and call mpv_client_api_version"
    )
    probe.add_argument("path")
    probe.set_defaults(func=cmd_dlopen_probe)

    verify = subparsers.add_parser(
        "verify-lock", help="validate the lock and optionally cross-check GitHub digests"
    )
    verify.add_argument("--lock", default=None)
    verify.add_argument("--verify-against-github", action="store_true")
    verify.set_defaults(func=cmd_verify_lock)

    package = subparsers.add_parser(
        "package", help="bundle libmpv, fix rpaths/plist, sign and build the DMG"
    )
    package.add_argument("--app", default=None, help="prebuilt .app to package (skips nsh package)")
    package.add_argument("--libmpv", default=None, help="prebuilt libmpv.2.dylib (skips fetch)")
    package.add_argument("--out-dir", default=None, help="output directory (default dist/)")
    package.add_argument("--arch", default=None, help="arm64 (default) or x86_64")
    package.add_argument("--nsh-json", default=None, help="nsh.json path")
    package.add_argument("--repo-root", default=None, help="repository root")
    package.add_argument("--entitlements", default=None, help="entitlements plist")
    package.add_argument("--icon", default=None, help="source icon PNG")
    package.set_defaults(func=cmd_package)

    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return args.func(args)
    except PackagingError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("error: interrupted", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
