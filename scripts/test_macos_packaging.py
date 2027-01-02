#!/usr/bin/env python3
"""Unit and integration tests for NativePlayer's macOS packaging scripts.

Run with::

    /usr/bin/python3 scripts/test_macos_packaging.py -v

The tests are real wherever they can be: Mach-O binaries are compiled with
``cc``, static archives with ``ar``, dylibs are linked by the actual
``fetch_libmpv.sh`` pipeline, and DMGs are created and mounted with
``hdiutil``. Only Apple credentials are absent, so Developer ID and
notarization sequencing runs against PATH stubs that record their argv and
never touch a keychain or the network.

Nothing here starts an app, opens a window, or runs a built binary.
"""

from __future__ import annotations

import ast
import argparse
import contextlib
import functools
import hashlib
import http.server
import json
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest import mock
import uuid
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = REPO_ROOT / "scripts"
sys.path.insert(0, str(SCRIPTS))

import macos_packaging as mp  # noqa: E402


def shell(command, *, timeout=300, env=None, cwd=None):
    return subprocess.run(
        [str(part) for part in command],
        capture_output=True,
        text=True,
        timeout=timeout,
        env=env,
        cwd=str(cwd) if cwd else None,
    )


def must_succeed(result, label):
    if result.returncode != 0:
        raise AssertionError(
            f"{label} failed ({result.returncode})\nstdout:\n{result.stdout}\nstderr:\n{result.stderr}"
        )
    return result


def sha256(path):
    return mp.sha256_file(path)


class TempDirTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="np-i31-test-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)


# ---------------------------------------------------------------------------
# Small builders used by several tests
# ---------------------------------------------------------------------------


def build_dylib(path, source, *, install_name=None, rpaths=(), extra=()):
    path = Path(path)
    work = Path(tempfile.mkdtemp(prefix="np-cc-dylib-"))
    try:
        source_file = work / "source.c"
        source_file.write_text(source, encoding="utf-8")
        command = ["cc", "-dynamiclib", str(source_file)]
        if install_name:
            command += ["-install_name", install_name]
        for rpath in rpaths:
            command += [f"-Wl,-rpath,{rpath}"]
        command += list(extra)
        command += ["-o", str(path)]
        must_succeed(shell(command), f"compile dylib {path.name}")
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return path


def build_executable(path, source="int main(void){return 0;}\n", *, rpaths=(), link=()):
    path = Path(path)
    work = Path(tempfile.mkdtemp(prefix="np-cc-exe-"))
    try:
        source_file = work / "main.c"
        source_file.write_text(source, encoding="utf-8")
        command = ["cc", str(source_file), *link]
        for rpath in rpaths:
            command += [f"-Wl,-rpath,{rpath}"]
        command += ["-o", str(path)]
        must_succeed(shell(command), f"compile executable {path.name}")
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return path


def build_static_archive(root, name, source, arch):
    work = Path(root) / f"cc-{name}-{uuid.uuid4().hex[:8]}"
    work.mkdir(parents=True, exist_ok=True)
    source_file = work / f"{name}.c"
    source_file.write_text(source, encoding="utf-8")
    object_file = work / f"{name}.o"
    must_succeed(
        shell(["cc", "-arch", arch, "-c", str(source_file), "-o", str(object_file)]),
        f"compile {name}.o",
    )
    archive = work / f"{name}.a"
    must_succeed(shell(["ar", "rcs", str(archive), str(object_file)]), f"archive {name}")
    return archive


def make_libmpv_stub(root):
    """A tiny system-only dylib with the real install name."""
    return build_dylib(
        Path(root) / "libmpv.2.dylib",
        "int mpv_create(void){return 1;}\n",
        install_name="@rpath/libmpv.2.dylib",
    )


def make_fixture_app(root, *, name="NativePlayer", version="0.1.0", build="1", rpaths=("/opt/homebrew/lib",), with_icns=True):
    root = Path(root)
    app = root / f"{name}.app"
    (app / "Contents" / "MacOS").mkdir(parents=True, exist_ok=True)
    (app / "Contents" / "Resources").mkdir(parents=True, exist_ok=True)
    build_executable(app / "Contents" / "MacOS" / name, rpaths=rpaths)
    info = {
        "CFBundleName": name,
        "CFBundleDisplayName": name,
        "CFBundleExecutable": name,
        "CFBundleIdentifier": "com.wade11s.nativeplayer",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": build,
        "CFBundlePackageType": "APPL",
        "CFBundleIconFile": "AppIcon",
    }
    with open(app / "Contents" / "Info.plist", "wb") as handle:
        plistlib.dump(info, handle)
    if with_icns:
        mp.render_icns(
            REPO_ROOT / "packaging" / "icon.png",
            app / "Contents" / "Resources" / "AppIcon.icns",
            root / "icns-work",
        )
    return app


def read_plist(path):
    with open(path, "rb") as handle:
        return plistlib.load(handle)


@contextlib.contextmanager
def loopback_server(directory):
    """Serve ``directory`` over loopback HTTP and count requests."""
    counter = [0]

    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=str(directory), **kwargs)

        def log_message(self, *args):  # keep test output quiet
            pass

        def do_GET(self):
            counter[0] += 1
            return super().do_GET()

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield server.server_address[1], counter
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


def synthetic_component_zip(root, component_name, framework_name, archive, layout="framework"):
    # Deterministic zip container: fixed ZipInfo date_time and Unix mode for
    # every entry and bytes via writestr (ZipFile.write would copy filesystem
    # mtime and writestr would stamp wall-clock time, making identical
    # component payloads hash differently across seconds).
    zip_path = Path(root) / f"{component_name}.zip"
    slice_dir = f"{framework_name}.xcframework/macos-arm64_x86_64"

    def write_entry(zf, name, payload):
        info = zipfile.ZipInfo(name, date_time=(2024, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.create_system = 3  # Unix, fixed
        info.external_attr = 0o100644 << 16
        zf.writestr(info, payload)

    member_name = (
        f"{slice_dir}/{framework_name}.framework/Versions/A/{framework_name}"
        if layout == "framework"
        else f"{slice_dir}/{framework_name}.a"
    )
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED) as archive_zip:
        write_entry(archive_zip, f"{slice_dir}/{framework_name}.framework/Info.plist", b"<plist/>")
        write_entry(
            archive_zip,
            f"{slice_dir}/{framework_name}.framework/Headers/module.modulemap",
            b"// module",
        )
        write_entry(archive_zip, member_name, Path(archive).read_bytes())
        write_entry(
            archive_zip,
            f"{framework_name}.xcframework/ios-arm64/{framework_name}.framework/{framework_name}",
            b"this is not a Mach-O file and must be ignored",
        )
    return zip_path


def synthetic_lock(zip_dir, components, port, *, main_sha=None, tag="synthetic"):
    """Lock document for the two-component synthetic pipeline."""
    entries = []
    for component_name, zip_path in components.items():
        digest = sha256(zip_path)
        if main_sha is not None and component_name == "Libmpv-GPL":
            digest = main_sha
        entries.append(
            {
                "name": component_name,
                "url": f"http://127.0.0.1:{port}/{Path(zip_path).name}",
                "sha256": digest,
            }
        )
    return {
        "schema_version": 1,
        "tag": tag,
        "mpv_version": "0.0.0",
        "ffmpeg_version": "synthetic",
        "min_macos": "12.0",
        "install_name": "@rpath/libmpv.2.dylib",
        "exports_prefix": "_mpv_",
        "link_flags": {"frameworks": ["CoreFoundation"], "libraries": ["z"]},
        "components": sorted(entries, key=lambda entry: entry["name"]),
    }


# ---------------------------------------------------------------------------
# Lock file
# ---------------------------------------------------------------------------


class LockTests(TempDirTest):
    def test_committed_lock_is_pinned_and_complete(self):
        lock = mp.load_lock(REPO_ROOT / "packaging" / "mpvkit.lock.json")
        self.assertEqual(lock["schema_version"], 1)
        self.assertEqual(lock["tag"], "1.1.1")
        self.assertEqual(lock["mpv_version"], "0.42.0")
        self.assertEqual(lock["ffmpeg_version"], "n9.1")
        self.assertEqual(lock["min_macos"], "12.0")
        self.assertEqual(lock["install_name"], "@rpath/libmpv.2.dylib")
        self.assertEqual(lock["exports_prefix"], "_mpv_")
        self.assertEqual(len(lock["components"]), 30)
        names = [entry["name"] for entry in lock["components"]]
        self.assertIn("Libmpv-GPL", names)
        self.assertEqual(names, sorted(names), "components must be deterministically sorted")
        for entry in lock["components"]:
            self.assertTrue(entry["url"].startswith("https://"), entry["url"])
            self.assertRegex(entry["sha256"], r"^[0-9a-f]{64}$")
        self.assertEqual(len({entry["name"] for entry in lock["components"]}), 30)
        self.assertEqual(len({entry["url"] for entry in lock["components"]}), 30)
        self.assertIn("AVFoundation", lock["link_flags"]["frameworks"])
        self.assertEqual(lock["link_flags"]["libraries"], ["bz2", "iconv", "expat", "resolv", "xml2", "z", "c++"])

    def test_validate_lock_rejects_bad_documents(self):
        lock = mp.load_lock(REPO_ROOT / "packaging" / "mpvkit.lock.json")
        broken = json.loads(json.dumps(lock))
        broken["components"][0]["sha256"] = "ABC"
        with self.assertRaises(mp.PackagingError):
            mp.validate_lock(broken)
        broken = json.loads(json.dumps(lock))
        del broken["tag"]
        with self.assertRaises(mp.PackagingError):
            mp.validate_lock(broken)
        broken = json.loads(json.dumps(lock))
        broken["components"].append(dict(broken["components"][0]))
        with self.assertRaises(mp.PackagingError):
            mp.validate_lock(broken)
        broken = json.loads(json.dumps(lock))
        broken["components"][0]["url"] = "http://example.com/x.zip"
        with self.assertRaises(mp.PackagingError):
            mp.validate_lock(broken)
        broken = json.loads(json.dumps(lock))
        broken["install_name"] = "@rpath/other.dylib"
        with self.assertRaises(mp.PackagingError):
            mp.validate_lock(broken)

    def test_download_url_policy(self):
        self.assertEqual(mp.validate_download_url("https://example.com/a.zip"), "https://example.com/a.zip")
        self.assertEqual(
            mp.validate_download_url("http://127.0.0.1:8000/a.zip", allow_loopback_http=True),
            "http://127.0.0.1:8000/a.zip",
        )
        with self.assertRaises(mp.PackagingError):
            mp.validate_download_url("http://example.com/a.zip")
        with self.assertRaises(mp.PackagingError):
            mp.validate_download_url("http://127.0.0.1:8000/a.zip")
        with self.assertRaises(mp.PackagingError):
            mp.validate_download_url("ftp://example.com/a.zip")


# ---------------------------------------------------------------------------
# fetch_libmpv.sh: SHA, cache, zip-slip and the real link pipeline
# ---------------------------------------------------------------------------


class FetchPipelineTests(TempDirTest):
    def _make_two_component_lock(self, port, *, main_sha=None, tag="synthetic", helper_source=None):
        zips, _helper_archive = self._two_component_zips(helper_source=helper_source)
        lock = synthetic_lock(self.tmp, zips, port, main_sha=main_sha, tag=tag)
        lock_path = self.tmp / "synthetic.lock.json"
        lock_path.write_text(json.dumps(lock, indent=2), encoding="utf-8")
        return lock_path, lock

    def _two_component_zips(self, *, helper_source=None):
        """Build the two synthetic component zips; returns (zips, helper archive)."""
        arch = mp.default_arch()
        # Reuse the unchanged Libmpv-GPL archive bytes across calls in one test
        # so component-level equality checks isolate only what the test changes.
        libmpv_archive = getattr(self, "_libmpv_archive_cache", None)
        if libmpv_archive is None or not Path(libmpv_archive).is_file():
            libmpv_archive = build_static_archive(
                self.tmp,
                "Libmpv-GPL",
                "int internal_helper(void);\nint mpv_create(void){return internal_helper()+1;}\n",
                arch,
            )
            self._libmpv_archive_cache = libmpv_archive
        helper_archive = build_static_archive(
            self.tmp,
            "Libhelper",
            helper_source or "int internal_helper(void){return 7;}\n",
            arch,
        )
        libmpv_zip = synthetic_component_zip(
            self.tmp, "Libmpv-GPL", "Libmpv-GPL", libmpv_archive, layout="framework"
        )
        helper_zip = synthetic_component_zip(
            self.tmp, "Libhelper", "Libhelper", helper_archive, layout="archive"
        )
        return {"Libmpv-GPL": libmpv_zip, "Libhelper": helper_zip}, helper_archive

    def _fetch(self, lock_path, cache, out=None, *, arch=None, allow_loopback=True, timeout=300):
        command = [
            "bash",
            SCRIPTS / "fetch_libmpv.sh",
            "--lock",
            lock_path,
            "--cache-dir",
            cache,
            "--out-dir",
            out if out is not None else self.tmp / "out",
            "--arch",
            arch or mp.default_arch(),
        ]
        if allow_loopback:
            command.append("--allow-loopback-http")
        return shell(command, timeout=timeout)

    def test_full_synthetic_fetch_link_and_audit(self):
        arch = mp.default_arch()
        with loopback_server(self.tmp) as (port, counter):
            lock_path, lock = self._make_two_component_lock(port)
            cache = self.tmp / "cache"
            out = self.tmp / "out"
            result = self._fetch(lock_path, cache, out, arch=arch)
            must_succeed(result, "fetch_libmpv.sh synthetic run")
            dylib = out / "libmpv.2.dylib"
            self.assertTrue(dylib.is_file())
            self.assertEqual(counter[0], 2, "one HTTP GET per component")
            self.assertIn(f"sha256_of_components_verified=2/2", result.stdout)
            self.assertEqual(mp.otool_install_name(dylib), ["@rpath/libmpv.2.dylib"])
            self.assertEqual(mp.lipo_archs(dylib), [arch])
            symbols = mp.nm_exported_symbols(dylib)
            self.assertIn("_mpv_create", symbols)
            self.assertNotIn("_internal_helper", symbols, "export list must hide internals")
            audit = shell(
                ["bash", SCRIPTS / "audit_dylib_deps.sh", dylib, "--arch", arch, "--forbid-homebrew-rpath"]
            )
            must_succeed(audit, "audit of the synthetic dylib")
            self.assertIn("OK audit:", audit.stdout)
            self.assertNotIn("/opt/homebrew", audit.stdout)

            # A second run is served entirely from the verified cache.
            counter[0] = 0
            again = self._fetch(lock_path, cache, out, arch=arch)
            must_succeed(again, "cached fetch run")
            self.assertEqual(counter[0], 0, "no component may be downloaded twice")
            self.assertIn("(cached extraction)", again.stdout)

    def test_extraction_cache_rekeys_on_tag_and_component_sha(self):
        """M1: a tag bump (and a changed component) must re-extract, not relink."""
        arch = mp.default_arch()
        cache = self.tmp / "cache"
        lock_path = self.tmp / "synthetic.lock.json"
        component_dir = cache / "x" / "Libhelper"
        marker = component_dir / ".np-extracted"
        with loopback_server(self.tmp) as (port, counter):
            zips_v1, helper_v1 = self._two_component_zips(
                helper_source="int internal_helper(void){return 7;}\n"
            )
            lock_v1 = synthetic_lock(self.tmp, zips_v1, port, tag="synthetic-v1")
            lock_path.write_text(json.dumps(lock_v1, indent=2), encoding="utf-8")
            must_succeed(self._fetch(lock_path, cache), "v1 fetch")

            extracted = mp.find_macos_static_archive(component_dir, arch)
            self.assertEqual(sha256(extracted), sha256(helper_v1))
            v1_component = next(e for e in lock_v1["components"] if e["name"] == "Libhelper")
            self.assertEqual(
                marker.read_text(encoding="utf-8"),
                mp.extraction_marker_text("synthetic-v1", v1_component),
            )
            self.assertIn(v1_component["sha256"], marker.read_text(encoding="utf-8"))

            # An archive from an imaginary older pin, left in the cached tree.
            stale = component_dir / "stale-old-version.a"
            shutil.copy2(helper_v1, stale)

            zips_v2, helper_v2 = self._two_component_zips(
                helper_source="int internal_helper(void){return 11;}\n"
            )
            self.assertNotEqual(sha256(helper_v2), sha256(helper_v1))
            lock_v2 = synthetic_lock(self.tmp, zips_v2, port, tag="synthetic-v2")
            lock_path.write_text(json.dumps(lock_v2, indent=2), encoding="utf-8")
            counter[0] = 0
            second = self._fetch(lock_path, cache)
            must_succeed(second, "v2 fetch over a warm v1 cache")
            self.assertGreaterEqual(counter[0], 1, "the changed component digest is re-downloaded")
            self.assertIn("(extracted)", second.stdout)

            # The unchanged component is re-extracted because the tag changed too.
            libmpv_v1 = next(e for e in lock_v1["components"] if e["name"] == "Libmpv-GPL")
            libmpv_v2 = next(e for e in lock_v2["components"] if e["name"] == "Libmpv-GPL")
            self.assertEqual(libmpv_v1["sha256"], libmpv_v2["sha256"], "the v1/v2 zips are byte-identical")

            # Deterministic container proof: identical payload bytes produce
            # identical zip bytes even if the source archive's filesystem mtime
            # is changed between writes.
            libmpv_src = Path(self._libmpv_archive_cache)
            self.assertTrue(libmpv_src.is_file())
            src_stat = libmpv_src.stat()
            det_a = self.tmp / "zip-det-a"
            det_b = self.tmp / "zip-det-b"
            det_a.mkdir()
            det_b.mkdir()
            zip_a = synthetic_component_zip(det_a, "LibDet", "LibDet", libmpv_src, layout="archive")
            try:
                future = src_stat.st_mtime + 500.0
                os.utime(libmpv_src, (future, future))
                zip_b = synthetic_component_zip(det_b, "LibDet", "LibDet", libmpv_src, layout="archive")
            finally:
                os.utime(libmpv_src, ns=(src_stat.st_atime_ns, src_stat.st_mtime_ns))
            self.assertEqual(sha256(zip_a), sha256(zip_b), "zip bytes must not depend on file mtime")
            with zipfile.ZipFile(zip_a) as zf_a, zipfile.ZipFile(zip_b) as zf_b:
                for info in zf_a.infolist():
                    self.assertEqual(info.date_time, (2024, 1, 1, 0, 0, 0))
                    self.assertEqual(info.CRC, zf_b.getinfo(info.filename).CRC)
            self.assertEqual(
                (cache / "x" / "Libmpv-GPL" / ".np-extracted").read_text(encoding="utf-8"),
                mp.extraction_marker_text("synthetic-v2", libmpv_v2),
                "a tag-only bump must re-extract even when the component sha is unchanged",
            )

            extracted = mp.find_macos_static_archive(component_dir, arch)
            self.assertEqual(
                sha256(extracted), sha256(helper_v2), "the v2 archive must be linked, not the stale v1 one"
            )
            v2_component = next(e for e in lock_v2["components"] if e["name"] == "Libhelper")
            self.assertEqual(
                marker.read_text(encoding="utf-8"),
                mp.extraction_marker_text("synthetic-v2", v2_component),
            )
            self.assertFalse(stale.exists(), "a fresh extraction replaces the tree, so no stale .a survives")

            # A third run with the matching marker must reuse the extraction.
            counter[0] = 0
            directory_stat = os.stat(component_dir)
            marker_stat = os.stat(marker)
            archive_stat = os.stat(extracted)
            third = self._fetch(lock_path, cache)
            must_succeed(third, "third fetch with a matching marker")
            self.assertEqual(counter[0], 0, "the warm cache must not touch the network")
            self.assertIn("(cached extraction)", third.stdout)
            self.assertNotIn("(extracted)", third.stdout)
            self.assertEqual(os.stat(component_dir).st_ino, directory_stat.st_ino)
            self.assertEqual(os.stat(marker).st_mtime_ns, marker_stat.st_mtime_ns)
            self.assertEqual(os.stat(extracted).st_ino, archive_stat.st_ino)
            self.assertEqual(sha256(extracted), sha256(helper_v2))

    def test_bare_tag_marker_from_r1_is_not_trusted(self):
        """An old-format marker (bare tag, no SHA) must force a re-extraction."""
        arch = mp.default_arch()
        cache = self.tmp / "cache"
        component_dir = cache / "x" / "Libhelper"
        marker = component_dir / ".np-extracted"
        with loopback_server(self.tmp) as (port, _counter):
            lock_path, lock = self._make_two_component_lock(port, tag="synthetic-r1")
            must_succeed(self._fetch(lock_path, cache), "initial fetch")
            marker.write_text("synthetic-r1\n", encoding="utf-8")
            archive = mp.find_macos_static_archive(component_dir, arch)
            stale = component_dir / "stale-r1-archive.a"
            shutil.copy2(archive, stale)

            again = self._fetch(lock_path, cache)
            must_succeed(again, "fetch over an r1-format marker")
            self.assertIn("(extracted)", again.stdout)
            component = next(e for e in lock["components"] if e["name"] == "Libhelper")
            self.assertEqual(
                marker.read_text(encoding="utf-8"),
                mp.extraction_marker_text("synthetic-r1", component),
            )
            self.assertNotEqual(marker.read_text(encoding="utf-8"), "synthetic-r1\n")
            self.assertFalse(stale.exists(), "the untrusted tree is replaced with a clean extraction")

    def test_partial_extraction_dir_without_marker_is_rebuilt(self):
        arch = mp.default_arch()
        cache = self.tmp / "cache"
        component_dir = cache / "x" / "Libhelper"
        marker = component_dir / ".np-extracted"
        with loopback_server(self.tmp) as (port, _counter):
            zips, helper_archive = self._two_component_zips()
            lock = synthetic_lock(self.tmp, zips, port)
            lock_path = self.tmp / "synthetic.lock.json"
            lock_path.write_text(json.dumps(lock, indent=2), encoding="utf-8")
            must_succeed(self._fetch(lock_path, cache), "initial fetch")

            # Truncate the cached tree: marker gone, archive gone, junk left.
            mp.find_macos_static_archive(component_dir, arch).unlink()
            marker.unlink()
            junk = component_dir / "half-written.bin"
            junk.write_bytes(b"incomplete extraction")

            again = self._fetch(lock_path, cache)
            must_succeed(again, "fetch over a partial extraction")
            self.assertIn("(extracted)", again.stdout)
            self.assertFalse(junk.exists(), "the partial tree is replaced, never merged")
            self.assertTrue(marker.is_file())
            self.assertEqual(
                sha256(mp.find_macos_static_archive(component_dir, arch)),
                sha256(helper_archive),
            )

    def test_loopback_http_requires_the_explicit_flag(self):
        """L9: production is HTTPS-only; loopback HTTP needs --allow-loopback-http."""
        arch = mp.default_arch()
        cache = self.tmp / "cache"
        with loopback_server(self.tmp) as (port, counter):
            lock_path, _lock = self._make_two_component_lock(port)
            refused = self._fetch(lock_path, cache, allow_loopback=False)
            self.assertNotEqual(refused.returncode, 0)
            self.assertIn("loopback HTTP is only allowed for tests", refused.stderr)
            self.assertEqual(counter[0], 0, "the URL policy must refuse before any HTTP request")
            self.assertFalse((cache / "zips" / "Libmpv-GPL.zip").exists())

            # A programmatic caller whose Namespace predates the flag stays safe.
            legacy = argparse.Namespace(
                lock=lock_path, out_dir=self.tmp / "out-legacy", cache_dir=cache, arch=arch
            )
            self.assertFalse(hasattr(legacy, "allow_loopback_http"))
            with self.assertRaises(mp.PackagingError):
                mp.cmd_fetch_libmpv(legacy)
            self.assertEqual(counter[0], 0, "a missing flag attribute must default to HTTPS-only")
            parsed = mp.build_parser().parse_args(["fetch-libmpv", "--out-dir", str(self.tmp / "x")])
            self.assertFalse(parsed.allow_loopback_http)

            allowed = self._fetch(lock_path, cache)
            must_succeed(allowed, "fetch with --allow-loopback-http")
            self.assertEqual(counter[0], 2, "one HTTP GET per component once the flag is given")

            # Non-loopback plain HTTP stays rejected even with the flag.
            with self.assertRaises(mp.PackagingError):
                mp.validate_download_url("http://example.com/a.zip", allow_loopback_http=True)

    def test_sha_mismatch_fails_without_leaving_artifacts(self):
        with loopback_server(self.tmp) as (port, _counter):
            lock_path, _lock = self._make_two_component_lock(port, main_sha="0" * 64)
            cache = self.tmp / "cache"
            out = self.tmp / "out"
            result = self._fetch(lock_path, cache, out)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("SHA-256 mismatch", result.stderr)
            self.assertFalse((out / "libmpv.2.dylib").exists())
            self.assertFalse((cache / "zips" / "Libmpv-GPL.zip").exists())
            self.assertFalse((cache / "zips" / "Libmpv-GPL.zip.part").exists())

    def test_corrupt_cached_zip_is_refetched(self):
        with loopback_server(self.tmp) as (port, counter):
            lock_path, _lock = self._make_two_component_lock(port)
            cache = self.tmp / "cache"
            out = self.tmp / "out"
            first = self._fetch(lock_path, cache, out)
            must_succeed(first, "initial fetch")
            cached = cache / "zips" / "Libmpv-GPL.zip"
            cached.write_bytes(b"corrupted by the test")
            counter[0] = 0
            second = self._fetch(lock_path, cache, out)
            must_succeed(second, "refetch after a corrupt cache")
            self.assertGreaterEqual(counter[0], 1, "the corrupt zip must be downloaded again")
            self.assertIn("cached zip sha256 mismatch", second.stdout)
            lock = json.loads(lock_path.read_text(encoding="utf-8"))
            expected = next(e["sha256"] for e in lock["components"] if e["name"] == "Libmpv-GPL")
            self.assertEqual(sha256(cached), expected)

    def test_zip_slip_member_is_rejected(self):
        arch = mp.default_arch()
        outside_abs = Path(tempfile.gettempdir()) / f"np-zip-slip-abs-{uuid.uuid4().hex}.txt"
        self.addCleanup(lambda: outside_abs.exists() and outside_abs.unlink())
        archive = build_static_archive(self.tmp, "Libmpv-GPL", "int mpv_create(void){return 1;}\n", arch)
        zip_path = self.tmp / "Libmpv-GPL.zip"
        with zipfile.ZipFile(zip_path, "w") as evil:
            evil.write(archive, "Libmpv-GPL.xcframework/macos-arm64_x86_64/Libmpv-GPL.framework/Versions/A/Libmpv-GPL")
            evil.writestr("../evil.txt", "escaped")
            evil.writestr(str(outside_abs), "escaped")
        try:
            with loopback_server(self.tmp) as (port, _counter):
                lock = synthetic_lock(self.tmp, {"Libmpv-GPL": zip_path}, port)
                lock_path = self.tmp / "slip.lock.json"
                lock_path.write_text(json.dumps(lock), encoding="utf-8")
                cache = self.tmp / "cache"
                result = self._fetch(lock_path, cache, self.tmp / "out")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("would escape the destination", result.stderr)
                self.assertFalse((cache / "x" / "evil.txt").exists())
                self.assertFalse((self.tmp / "evil.txt").exists())
                self.assertFalse(outside_abs.exists(), "an absolute zip member must never be written")
        finally:
            if outside_abs.exists():
                outside_abs.unlink()

    def test_absolute_zip_member_is_rejected_by_the_helper(self):
        outside = Path(tempfile.gettempdir()) / f"np-zip-slip-abs-{uuid.uuid4().hex}.txt"
        try:
            zip_path = self.tmp / "absolute.zip"
            with zipfile.ZipFile(zip_path, "w") as evil:
                evil.writestr(str(outside), "escaped")
                evil.writestr("fine/inside.txt", "kept")
            destination = self.tmp / "absolute-dest"
            with self.assertRaises(mp.ZipSlipError):
                mp.safe_extract_zip(zip_path, destination)
            self.assertFalse(outside.exists(), "the absolute member must never be written")
        finally:
            if outside.exists():
                outside.unlink()

    def test_backslash_member_stays_inside_the_destination(self):
        zip_path = self.tmp / "backslash.zip"
        with zipfile.ZipFile(zip_path, "w") as archive_zip:
            archive_zip.writestr("..\\evil_win.txt", "a backslash is a filename character on POSIX")
        destination = self.tmp / "backslash-dest"
        mp.safe_extract_zip(zip_path, destination)  # must not raise, must not escape
        root = os.path.realpath(destination)
        extracted = list(destination.rglob("*"))
        self.assertTrue(any(path.is_file() for path in extracted))
        for path in extracted:
            resolved = os.path.realpath(path)
            self.assertTrue(
                resolved == root or resolved.startswith(root + os.sep),
                f"{path} resolved outside the destination: {resolved}",
            )
        self.assertTrue((destination / "..\\evil_win.txt").is_file())
        self.assertFalse((self.tmp / "evil_win.txt").exists())
        self.assertFalse((self.tmp.parent / "evil_win.txt").exists())

    def test_framework_binary_beats_decoys_and_ambiguity_fails(self):
        arch = mp.default_arch()
        archive = build_static_archive(self.tmp, "X", "int x(void){return 1;}\n", arch)

        component = self.tmp / "framework-component"
        binary_dir = component / "X.xcframework" / "macos-arm64" / "X.framework" / "Versions" / "A"
        binary_dir.mkdir(parents=True)
        shutil.copy2(archive, binary_dir / "X")
        shutil.copy2(archive, binary_dir / "decoy")
        self.assertEqual(
            mp.find_macos_static_archive(component, arch), binary_dir / "X"
        )

        ambiguous = self.tmp / "ambiguous-component"
        slice_dir = ambiguous / "Y.xcframework" / "macos-arm64"
        slice_dir.mkdir(parents=True)
        shutil.copy2(archive, slice_dir / "one.a")
        shutil.copy2(archive, slice_dir / "two.a")
        with self.assertRaises(mp.PackagingError):
            mp.find_macos_static_archive(ambiguous, arch)


# ---------------------------------------------------------------------------
# audit_dylib_deps.sh
# ---------------------------------------------------------------------------


class AuditTests(TempDirTest):
    def test_homebrew_dependency_fails(self):
        bad = build_dylib(
            self.tmp / "fakebad.dylib",
            "int fake(void){return 1;}\n",
            install_name="/opt/homebrew/lib/fakebad.dylib",
        )
        consumer = self.tmp / "consumer.dylib"
        work = self.tmp / "src-consumer"
        work.mkdir()
        (work / "c.c").write_text("int fake(void);\nint consume(void){return fake();}\n", encoding="utf-8")
        must_succeed(shell(["cc", "-dynamiclib", str(work / "c.c"), str(bad), "-o", str(consumer)]), "consumer dylib")
        self.assertTrue(any("/opt/homebrew/lib" in dep for dep in mp.otool_deps(consumer)))
        result = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", consumer, "--arch", mp.default_arch()])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("/opt/homebrew/lib/", result.stderr)
        self.assertIn("non-system dylib dependency", result.stderr)

    def test_usr_local_dependency_fails(self):
        bad = build_dylib(
            self.tmp / "fakebad2.dylib",
            "int fake2(void){return 1;}\n",
            install_name="/usr/local/lib/fakebad2.dylib",
        )
        work = self.tmp / "src-consumer2"
        work.mkdir()
        (work / "c.c").write_text("int fake2(void);\nint consume2(void){return fake2();}\n", encoding="utf-8")
        consumer = self.tmp / "consumer2.dylib"
        must_succeed(shell(["cc", "-dynamiclib", str(work / "c.c"), str(bad), "-o", str(consumer)]), "consumer2")
        result = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", consumer, "--arch", mp.default_arch()])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("/usr/local/lib/", result.stderr)

    def test_system_only_dylib_passes_and_rpath_rule(self):
        tiny = build_dylib(self.tmp / "tiny.dylib", "int tiny(void){return 1;}\n")
        result = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", tiny, "--arch", mp.default_arch()])
        must_succeed(result, "system-only dylib audit")

        with_rpath = build_dylib(
            self.tmp / "tiny-rpath.dylib",
            "int tiny2(void){return 2;}\n",
            rpaths=["/opt/homebrew/lib"],
        )
        # Dependencies are system-only; only the LC_RPATH is a developer path.
        must_succeed(
            shell(["bash", SCRIPTS / "audit_dylib_deps.sh", with_rpath]), "audit without rpath rule"
        )
        forbidden = shell(
            ["bash", SCRIPTS / "audit_dylib_deps.sh", with_rpath, "--forbid-homebrew-rpath"]
        )
        self.assertNotEqual(forbidden.returncode, 0)
        self.assertIn("developer rpath", forbidden.stderr)

    def test_wrong_arch_and_non_macho_fail(self):
        tiny = build_dylib(self.tmp / "tiny.dylib", "int tiny(void){return 1;}\n")
        other = "x86_64" if mp.default_arch() == "arm64" else "arm64"
        result = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", tiny, "--arch", other])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing required architecture", result.stderr)

        text = self.tmp / "not-a-binary.dylib"
        text.write_text("hello", encoding="utf-8")
        result = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", text])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is not a Mach-O binary", result.stderr)

    def test_paths_with_spaces_work(self):
        directory = self.tmp / "dir with space"
        directory.mkdir()
        tiny = build_dylib(directory / "lib tiny.dylib", "int tiny(void){return 1;}\n")
        result = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", tiny])
        must_succeed(result, "audit of a path with spaces")

    def test_bundled_rpath_dependency_is_audited_recursively(self):
        frameworks = self.tmp / "Frameworks"
        frameworks.mkdir()
        bundled = build_dylib(
            frameworks / "libmpv.2.dylib",
            "int mpv_create(void){return 1;}\n",
            install_name="@rpath/libmpv.2.dylib",
        )
        main = build_executable(
            self.tmp / "main",
            "int mpv_create(void);\nint main(void){return mpv_create();}\n",
            link=[str(bundled)],
        )
        self.assertIn("@rpath/libmpv.2.dylib", mp.otool_deps(main))
        without = shell(["bash", SCRIPTS / "audit_dylib_deps.sh", main])
        self.assertNotEqual(without.returncode, 0, "an unallowed @rpath dep must fail")
        allowed = shell(
            [
                "bash",
                SCRIPTS / "audit_dylib_deps.sh",
                main,
                "--allow-rpath",
                "libmpv.2.dylib",
                "--bundle-dir",
                frameworks,
            ]
        )
        must_succeed(allowed, "allowed bundled @rpath dependency")


# ---------------------------------------------------------------------------
# Info.plist, icon, rpath
# ---------------------------------------------------------------------------


class InfoPlistTests(TempDirTest):
    def test_required_keys_and_extension_coverage(self):
        nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
        info = {
            "CFBundleExecutable": "NativePlayer",
            "CFBundleIdentifier": "com.wade11s.nativeplayer",
            "CFBundleShortVersionString": nsh["version"],
            "CFBundleVersion": str(nsh["build"]),
            "CFBundleIconFile": "AppIcon",
        }
        updated, changes = mp.update_info_plist(info, nsh)
        self.assertEqual(updated["CFBundleShortVersionString"], nsh["version"])
        self.assertEqual(updated["CFBundleVersion"], str(nsh["build"]))
        self.assertEqual(updated["CFBundleIconFile"], "AppIcon")
        self.assertEqual(updated["LSApplicationCategoryType"], "public.app-category.video")
        self.assertIn("GPL-3.0", updated["NSHumanReadableCopyright"])
        required = set()
        for entry in nsh["fileTypes"]:
            required.update(item.lower() for item in entry["extensions"])
        self.assertEqual(len(required), 16, "gpls plus the 15 video extensions")
        self.assertTrue(required <= mp.document_type_extensions(updated))
        self.assertIn("CFBundleDocumentTypes", changes)

        path = self.tmp / "Info.plist"
        mp.write_info_plist(path, updated)
        self.assertEqual(read_plist(path)["CFBundleIdentifier"], "com.wade11s.nativeplayer")

    def test_update_is_idempotent_and_preserves_custom_keys(self):
        nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
        info = {
            "CFBundleExecutable": "NativePlayer",
            "CFBundleIdentifier": "com.wade11s.nativeplayer",
            "CFBundleName": "NativePlayer",
            "CFBundleShortVersionString": nsh["version"],
            "CFBundleVersion": str(nsh["build"]),
        }
        first, _ = mp.update_info_plist(info, nsh)
        second, changes = mp.update_info_plist(first, nsh)
        self.assertEqual(first, second)
        self.assertEqual(changes, [])
        self.assertEqual(second["CFBundleExecutable"], "NativePlayer")
        self.assertEqual(second["CFBundleName"], "NativePlayer")
        self.assertEqual(second["CFBundleIdentifier"], "com.wade11s.nativeplayer")

    def test_version_mismatch_is_an_error(self):
        nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
        with self.assertRaises(mp.PackagingError):
            mp.update_info_plist({"CFBundleShortVersionString": "9.9.9"}, nsh)

    def test_icon_is_a_1024_square_png(self):
        nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
        self.assertEqual(nsh["icon"], "packaging/icon.png")
        icon = REPO_ROOT / nsh["icon"]
        self.assertTrue(icon.is_file())
        output = must_succeed(shell(["sips", "-g", "pixelWidth", "-g", "pixelHeight", icon]), "sips icon")
        self.assertIn("pixelWidth: 1024", output.stdout)
        self.assertIn("pixelHeight: 1024", output.stdout)
        self.assertTrue(icon.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"))

    def test_icns_generation(self):
        icns = self.tmp / "AppIcon.icns"
        mp.render_icns(REPO_ROOT / "packaging" / "icon.png", icns, self.tmp / "work")
        self.assertTrue(icns.is_file())
        self.assertGreater(icns.stat().st_size, 1000)
        kind = must_succeed(shell(["file", icns]), "file icns").stdout
        self.assertIn("Mac OS X icon", kind)


class RpathTests(TempDirTest):
    def test_parse_plan_and_real_cleanup(self):
        binary = build_executable(
            self.tmp / "bin",
            rpaths=["/opt/homebrew/lib", "/usr/lib/swift"],
        )
        rpaths = mp.otool_rpaths(binary)
        self.assertIn("/opt/homebrew/lib", rpaths)
        self.assertIn("/usr/lib/swift", rpaths)
        self.assertNotIn(mp.EXECUTABLE_RPATH, rpaths)

        delete, add = mp.plan_rpath_cleanup(rpaths)
        self.assertEqual(delete, ["/opt/homebrew/lib"])
        self.assertEqual(add, [mp.EXECUTABLE_RPATH])

        mp.apply_rpath_cleanup(binary)
        after = mp.otool_rpaths(binary)
        self.assertIn(mp.EXECUTABLE_RPATH, after)
        self.assertNotIn("/opt/homebrew/lib", after)
        self.assertIn("/usr/lib/swift", after, "system rpaths are preserved")

        # Idempotent: a second pass adds nothing and deletes nothing.
        again = mp.apply_rpath_cleanup(binary)
        self.assertEqual(again["deleted"], [])
        self.assertEqual(again["added"], [])

    def test_plan_never_duplicates_the_bundle_rpath(self):
        delete, add = mp.plan_rpath_cleanup(
            [mp.EXECUTABLE_RPATH, "/opt/local/lib", "/usr/lib/swift"]
        )
        self.assertEqual(delete, ["/opt/local/lib"])
        self.assertEqual(add, [])


# ---------------------------------------------------------------------------
# Entitlements, parsers, command builders, source invariants
# ---------------------------------------------------------------------------


class SigningLogicTests(TempDirTest):
    def test_entitlements_are_minimal(self):
        data = mp.read_entitlements(REPO_ROOT / "packaging" / "entitlements.plist")
        self.assertNotIn("com.apple.security.app-sandbox", data)
        self.assertNotIn("com.apple.security.cs.disable-library-validation", data)
        mp.assert_minimal_entitlements(data)
        with self.assertRaises(mp.PackagingError):
            mp.assert_minimal_entitlements({"com.apple.security.app-sandbox": True})

    def test_command_builders_adhoc_and_developer_id(self):
        adhoc_dylib = mp.build_codesign_dylib_command("x.dylib", "-", False)
        self.assertEqual(adhoc_dylib, ["codesign", "--force", "--sign", "-", "x.dylib"])
        self.assertNotIn("--timestamp", adhoc_dylib)
        self.assertNotIn("--options", adhoc_dylib)

        dev_dylib = mp.build_codesign_dylib_command("x.dylib", "Developer ID Application: T (X)", True)
        self.assertIn("--options", dev_dylib)
        self.assertIn("runtime", dev_dylib)
        self.assertIn("--timestamp", dev_dylib)

        adhoc_app = mp.build_codesign_app_command("A.app", "-", False, "e.plist")
        self.assertNotIn("--timestamp", adhoc_app)
        self.assertNotIn("--deep", adhoc_app)
        self.assertIn("--entitlements", adhoc_app)

        dev_app = mp.build_codesign_app_command("A.app", "Developer ID Application: T (X)", True, "e.plist")
        self.assertIn("--timestamp", dev_app)
        self.assertIn("runtime", dev_app)
        self.assertIn("e.plist", dev_app)
        self.assertNotIn("--deep", dev_app)

        self.assertNotIn("--timestamp", mp.build_codesign_dmg_command("a.dmg", "-", False))
        self.assertIn("--timestamp", mp.build_codesign_dmg_command("a.dmg", "Developer ID Application: T (X)", True))

        verify = mp.build_codesign_verify_command("A.app")
        for flag in ("--verify", "--deep", "--strict", "--verbose=2"):
            self.assertIn(flag, verify)

        notary = mp.build_notary_submit_command("a.dmg", "profile")
        self.assertEqual(notary, ["xcrun", "notarytool", "submit", "a.dmg", "--keychain-profile", "profile", "--wait"])
        self.assertNotIn("--password", notary)
        self.assertEqual(mp.build_stapler_staple_command("a.dmg"), ["xcrun", "stapler", "staple", "a.dmg"])
        self.assertEqual(mp.build_stapler_validate_command("a.dmg"), ["xcrun", "stapler", "validate", "a.dmg"])
        self.assertEqual(mp.build_spctl_app_command("A.app"), ["spctl", "-a", "-vv", "-t", "exec", "A.app"])
        self.assertEqual(
            mp.build_spctl_dmg_command("a.dmg"),
            ["spctl", "-a", "-vv", "-t", "open", "--context", "context:primary-signature", "a.dmg"],
        )

    def test_notary_status_parser(self):
        text = (
            "Conducting pre-submission checks for NativePlayer.dmg\n"
            "Submission ID received\n  id: 1234\n  status: Accepted\n"
        )
        self.assertEqual(mp.parse_notary_status(text), "Accepted")
        self.assertEqual(
            mp.parse_notary_status('{"id": "1234", "status": "Invalid", "message": "x"}'),
            "Invalid",
        )
        with self.assertRaises(mp.PackagingError):
            mp.parse_notary_status("nothing useful here")

    def test_spctl_parser(self):
        self.assertEqual(
            mp.parse_spctl_assessment("/tmp/NativePlayer.app: accepted\nsource=Notarized Developer ID"),
            {"accepted": True, "notarized": True},
        )
        self.assertEqual(
            mp.parse_spctl_assessment("/tmp/NativePlayer.app: rejected\nsource=Unnotarized Developer ID"),
            {"accepted": False, "notarized": False},
        )
        self.assertEqual(
            mp.parse_spctl_assessment("/tmp/x: rejected\nsource=Notarized Developer ID")["accepted"],
            False,
        )

    def test_require_notarization_flag_parsing(self):
        for value in ("1", "true", "TRUE", "Yes", "on"):
            with mock.patch.dict(os.environ, {"REQUIRE_NOTARIZATION": value}):
                self.assertTrue(mp.env_flag("REQUIRE_NOTARIZATION"), value)
        for value in ("0", "false", "no", "", "  "):
            with mock.patch.dict(os.environ, {"REQUIRE_NOTARIZATION": value}):
                self.assertFalse(mp.env_flag("REQUIRE_NOTARIZATION"), value)
        with mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("REQUIRE_NOTARIZATION", None)
            self.assertFalse(mp.env_flag("REQUIRE_NOTARIZATION"))

    def test_source_invariants(self):
        sources = {
            "fetch_libmpv.sh": (SCRIPTS / "fetch_libmpv.sh").read_text(encoding="utf-8"),
            "audit_dylib_deps.sh": (SCRIPTS / "audit_dylib_deps.sh").read_text(encoding="utf-8"),
            "package_macos.sh": (SCRIPTS / "package_macos.sh").read_text(encoding="utf-8"),
            "macos_packaging.py": (SCRIPTS / "macos_packaging.py").read_text(encoding="utf-8"),
        }
        for name, text in sources.items():
            self.assertNotIn("--run", text, f"{name} must never pass the nsh launch flag")
            self.assertNotIn("curl", text, f"{name} must not use curl")
            self.assertNotIn("wget", text, f"{name} must not use wget")
            self.assertNotIn("security import", text, f"{name} must not import keychain items")
            self.assertNotIn("set -x", text, f"{name} must not trace secrets")

        shell_text = sources["package_macos.sh"] + sources["fetch_libmpv.sh"] + sources["audit_dylib_deps.sh"]
        self.assertIsNone(
            re.search(r"(?m)^\s*(sudo\s+)?open\b", shell_text),
            "the shell entry points must not invoke open",
        )

        tree = ast.parse(sources["macos_packaging.py"])
        for node in ast.walk(tree):
            if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "run":
                if node.args and isinstance(node.args[0], ast.List) and node.args[0].elts:
                    first = node.args[0].elts[0]
                    if isinstance(first, ast.Constant) and isinstance(first.value, str):
                        self.assertNotEqual(first.value, "open")
                        self.assertNotIn("--run", first.value)
        self.assertNotIn("subprocess.run(", sources["package_macos.sh"])


# ---------------------------------------------------------------------------
# PATH-stubbed Developer ID sequencing (no credentials, no network)
# ---------------------------------------------------------------------------


CODE_SIGN_STUB = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a", encoding="utf-8") as log:
    log.write(json.dumps({"tool": "codesign", "argv": args}) + "\n")
mode = os.environ.get("STUB_SIGNATURE_MODE", "devid")
if "-dvv" in args:
    if mode == "adhoc":
        sys.stderr.write("Executable=/x\nCodeDirectory v=20400 size=1 flags=0x2(adhoc) hashes=1+1 location=embedded\nSignature=adhoc\n")
    else:
        sys.stderr.write("Executable=/x\nCodeDirectory v=20400 size=1 flags=0x10000(runtime) hashes=1+1 location=embedded\nAuthority=Developer ID Application: Test (TEAM123)\n")
    sys.exit(0)
if "--entitlements" in args:
    print('<plist version="1.0"><dict></dict></plist>')
    sys.exit(0)
sys.exit(0)
"""

XCRUN_STUB = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a", encoding="utf-8") as log:
    log.write(json.dumps({"tool": "xcrun", "argv": args}) + "\n")
if args[:2] == ["notarytool", "submit"]:
    status = os.environ.get("STUB_NOTARY_STATUS", "Accepted")
    print("Conducting pre-submission checks for the DMG")
    print("Waiting for processing to complete.")
    print("  status: " + status)
    sys.exit(0)
if args[:1] == ["stapler"]:
    sys.exit(0)
sys.exit(0)
"""

SPCTL_STUB = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a", encoding="utf-8") as log:
    log.write(json.dumps({"tool": "spctl", "argv": args}) + "\n")
print("/tmp/NativePlayer.app: accepted")
print("source=Notarized Developer ID")
sys.exit(0)
"""


class StubbedDeveloperIdTests(TempDirTest):
    def setUp(self):
        super().setUp()
        self.bin = self.tmp / "stub-bin"
        self.bin.mkdir()
        for name, content in (("codesign", CODE_SIGN_STUB), ("xcrun", XCRUN_STUB), ("spctl", SPCTL_STUB)):
            path = self.bin / name
            path.write_text(content, encoding="utf-8")
            path.chmod(0o755)
        self.log = self.tmp / "stub.log"
        self.app = make_fixture_app(self.tmp / "fixture")
        self.libmpv = make_libmpv_stub(self.tmp)

    def _env(self, **extra):
        env = dict(os.environ)
        env["PATH"] = f"{self.bin}:{env['PATH']}"
        env["STUB_LOG"] = str(self.log)
        env.pop("SIGN_IDENTITY", None)
        env.pop("NOTARYTOOL_PROFILE", None)
        env.pop("REQUIRE_NOTARIZATION", None)
        env.update({key: str(value) for key, value in extra.items()})
        return env

    def _package(self, env, out_name="out"):
        return shell(
            [
                "bash",
                SCRIPTS / "package_macos.sh",
                "--app",
                self.app,
                "--libmpv",
                self.libmpv,
                "--out-dir",
                self.tmp / out_name,
            ],
            env=env,
            timeout=300,
        )

    def _entries(self):
        if not self.log.exists():
            return []
        return [json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines() if line.strip()]

    def test_developer_id_sign_order_notary_order_and_flags(self):
        env = self._env(
            SIGN_IDENTITY="Developer ID Application: Test (TEAM123)",
            NOTARYTOOL_PROFILE="np-test-profile",
            STUB_NOTARY_STATUS="Accepted",
        )
        result = self._package(env)
        must_succeed(result, "Developer ID packaging with stubs")
        entries = self._entries()
        self.assertTrue(entries, "the stubs must have observed commands")

        signs = [e for e in entries if e["tool"] == "codesign" and "--force" in e["argv"]]
        self.assertGreaterEqual(len(signs), 2)
        for entry in signs:
            self.assertNotIn("--deep", entry["argv"], "never sign with --deep")
        dylib_index = next(
            i for i, e in enumerate(entries) if e["tool"] == "codesign" and any(a.endswith("libmpv.2.dylib") and "--force" in e["argv"] for a in e["argv"])
        )
        app_index = next(
            i for i, e in enumerate(entries) if e["tool"] == "codesign" and any(a.endswith("NativePlayer.app") and "--force" in e["argv"] for a in e["argv"])
        )
        self.assertLess(dylib_index, app_index, "the dylib must be signed before the app")

        app_sign = entries[app_index]["argv"]
        self.assertIn("--options", app_sign)
        self.assertIn("runtime", app_sign)
        self.assertIn("--timestamp", app_sign)
        self.assertIn("--entitlements", app_sign)

        verify_index = next(
            i for i, e in enumerate(entries) if e["tool"] == "codesign" and "--verify" in e["argv"]
        )
        self.assertGreater(verify_index, app_index, "verification follows signing")

        tools = [(e["tool"], tuple(e["argv"][:2])) for e in entries]
        submit = tools.index(("xcrun", ("notarytool", "submit")))
        staple_indices = [i for i, t in enumerate(tools) if t == ("xcrun", ("stapler", "staple"))]
        validate_indices = [i for i, t in enumerate(tools) if t == ("xcrun", ("stapler", "validate"))]
        self.assertEqual(len(staple_indices), 2, "staple both dmg and app")
        self.assertEqual(len(validate_indices), 2, "validate both dmg and app")
        self.assertTrue(any(entries[i]["argv"][2].endswith(".dmg") for i in staple_indices))
        self.assertTrue(any(entries[i]["argv"][2].endswith("NativePlayer.app") for i in staple_indices))
        self.assertTrue(any(entries[i]["argv"][2].endswith(".dmg") for i in validate_indices))
        self.assertTrue(any(entries[i]["argv"][2].endswith("NativePlayer.app") for i in validate_indices))
        spctl_app = next(i for i, e in enumerate(entries) if e["tool"] == "spctl" and "exec" in e["argv"])
        spctl_dmg = next(i for i, e in enumerate(entries) if e["tool"] == "spctl" and "open" in e["argv"])
        self.assertLess(submit, min(staple_indices))
        self.assertLess(max(staple_indices), spctl_app)
        self.assertLess(max(validate_indices), spctl_app)
        self.assertLess(spctl_app, spctl_dmg)
        self.assertIn("context:primary-signature", entries[spctl_dmg]["argv"])
        notary_argv = entries[submit]["argv"]
        self.assertIn("--keychain-profile", notary_argv)
        self.assertIn("np-test-profile", notary_argv)
        self.assertNotIn("--password", notary_argv)
        self.assertNotIn("--password", notary_argv[: notary_argv.index("--keychain-profile") + 1])

        self.assertTrue((self.tmp / "out" / "NativePlayer.app").is_dir())
        self.assertTrue((self.tmp / "out" / f"NativePlayer-0.1.0-{mp.default_arch()}.dmg").is_file())

    def test_invalid_notarization_aborts_before_stapling(self):
        env = self._env(
            SIGN_IDENTITY="Developer ID Application: Test (TEAM123)",
            NOTARYTOOL_PROFILE="np-test-profile",
            STUB_NOTARY_STATUS="Invalid",
        )
        result = self._package(env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not 'Accepted'", result.stderr)
        tools = [tuple(e["argv"][:2]) for e in self._entries() if e["tool"] == "xcrun"]
        self.assertIn(("notarytool", "submit"), tools)
        self.assertNotIn(("stapler", "staple"), tools)
        self.assertNotIn(("stapler", "validate"), tools)
        self.assertFalse(list((self.tmp / "out").glob("*.dmg")), "failed notarization must leave no DMG in out_dir")
        self.assertFalse((self.tmp / "out" / "NativePlayer.app").exists())

    def test_adhoc_never_timestamps_or_notarizes(self):
        env = self._env(SIGN_IDENTITY="-", STUB_SIGNATURE_MODE="adhoc", NOTARYTOOL_PROFILE="ignored-profile")
        result = self._package(env)
        must_succeed(result, "ad-hoc packaging with stubs")
        entries = self._entries()
        self.assertFalse([e for e in entries if e["tool"] in ("xcrun", "spctl")], "ad-hoc mode must not notarize or assess")
        for entry in entries:
            if entry["tool"] == "codesign":
                self.assertNotIn("--timestamp", entry["argv"])
                self.assertNotIn("--options", entry["argv"])

    def test_require_notarization_without_profile_fails(self):
        env = self._env(SIGN_IDENTITY="Developer ID Application: Test (TEAM123)", REQUIRE_NOTARIZATION="1")
        result = self._package(env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("REQUIRE_NOTARIZATION", result.stderr)
        self.assertEqual([], self._entries(), "must fail fast before running any signing/notarization tool")
        self.assertFalse(list((self.tmp / "out").glob("*.dmg")), "no DMG may be produced")
        self.assertFalse((self.tmp / "out" / "NativePlayer.app").exists())

    def test_verify_linked_dylib_enforces_homebrew_rpath_and_min_macos(self):
        with tempfile.TemporaryDirectory() as tmp:
            dylib = Path(tmp) / "libmpv.2.dylib"
            dylib.write_bytes(b"fake")
            with (
                mock.patch.object(mp, "otool_install_name", return_value=[mp.INSTALL_NAME]),
                mock.patch.object(mp, "lipo_archs", return_value=["arm64"]),
                mock.patch.object(mp, "nm_exported_symbols", return_value=["_mpv_create"]),
                mock.patch.object(mp, "audit_dylib", return_value={"dependencies": []}) as audit_mock,
                mock.patch.object(mp, "otool_min_macos", return_value="14.0"),
            ):
                with self.assertRaises(mp.PackagingError) as ctx:
                    mp.verify_linked_dylib(dylib, arch="arm64", min_macos="12.0")
                self.assertIn("min_macos", str(ctx.exception))
                audit_mock.assert_called_once_with(dylib, arch="arm64", forbid_homebrew_rpath=True)

            with (
                mock.patch.object(mp, "otool_install_name", return_value=[mp.INSTALL_NAME]),
                mock.patch.object(mp, "lipo_archs", return_value=["arm64"]),
                mock.patch.object(mp, "nm_exported_symbols", return_value=["_mpv_create"]),
                mock.patch.object(mp, "audit_dylib", return_value={"dependencies": []}),
                mock.patch.object(mp, "otool_min_macos", return_value="12.0"),
            ):
                info = mp.verify_linked_dylib(dylib, arch="arm64", min_macos="12.0")
                self.assertEqual(info["min_macos"], "12.0")

    def test_adhoc_with_require_notarization_fails_before_any_work(self):
        """L3: an ad-hoc release job with REQUIRE_NOTARIZATION=1 must fail loudly."""
        for identity in ("-", None, ""):
            label = "unset" if identity is None else (identity or "empty")
            with self.subTest(sign_identity=label):
                out = self.tmp / f"out-{label}"
                extra = {"REQUIRE_NOTARIZATION": "1"}
                if identity is not None:
                    extra["SIGN_IDENTITY"] = identity
                result = self._package(self._env(**extra), out_name=out.name)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("REQUIRE_NOTARIZATION", result.stderr)
                self.assertIn("Developer ID", result.stderr)
                self.assertIn("(ad-hoc)", result.stderr)
                self.assertEqual([], self._entries(), "no codesign/xcrun/spctl may run")
                self.assertFalse(list(out.glob("*.dmg")), "no DMG may be produced")
                self.assertFalse((out / "NativePlayer.app").exists())

    def test_secrets_never_appear_in_output_or_argv(self):
        secret = "np-secret-" + uuid.uuid4().hex
        env = self._env(
            SIGN_IDENTITY="Developer ID Application: Test (TEAM123)",
            NOTARYTOOL_PROFILE="np-test-profile",
            NOTARY_PASSWORD=secret,
            STUB_NOTARY_STATUS="Accepted",
        )
        result = self._package(env)
        must_succeed(result, "Developer ID packaging")
        self.assertNotIn(secret, result.stdout)
        self.assertNotIn(secret, result.stderr)
        self.assertNotIn(secret, self.log.read_text(encoding="utf-8"))

    def test_profile_name_with_metacharacters_is_one_argument(self):
        marker = self.tmp / "pwn"
        profile = f'np-profile"; touch {marker}; "'
        env = self._env(
            SIGN_IDENTITY="Developer ID Application: Test (TEAM123)",
            NOTARYTOOL_PROFILE=profile,
            STUB_NOTARY_STATUS="Accepted",
        )
        result = self._package(env)
        must_succeed(result, "packaging with a hostile profile name")
        self.assertFalse(marker.exists(), "the profile name must never be executed")
        submits = [
            e for e in self._entries() if e["tool"] == "xcrun" and e["argv"][:2] == ["notarytool", "submit"]
        ]
        self.assertTrue(submits)
        self.assertIn(profile, submits[0]["argv"])


# ---------------------------------------------------------------------------
# Real ad-hoc end-to-end packaging, DMG mount and cleanup
# ---------------------------------------------------------------------------


def real_mpvkit_dylib_path():
    """Prefer the release workflow's fetched LIBMPV_DYLIB, then the local /tmp build."""
    candidates = []
    env_path = os.environ.get("LIBMPV_DYLIB")
    if env_path:
        candidates.append(Path(env_path))
    candidates.append(Path("/tmp/np-i31-mpvkit-out/libmpv.2.dylib"))
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    return None


class AdHocEndToEndTests(TempDirTest):
    def _package_adhoc(self, libmpv):
        self.app = make_fixture_app(self.tmp / "fixture", rpaths=("/opt/homebrew/lib",))
        self.out = self.tmp / "out"
        env = dict(os.environ)
        env.pop("SIGN_IDENTITY", None)
        env.pop("NOTARYTOOL_PROFILE", None)
        before = sha256(self.app / "Contents" / "Info.plist")
        result = shell(
            [
                "bash",
                SCRIPTS / "package_macos.sh",
                "--app",
                self.app,
                "--libmpv",
                libmpv,
                "--out-dir",
                self.out,
            ],
            env=env,
            timeout=300,
        )
        must_succeed(result, "ad-hoc packaging")
        self.assertEqual(before, sha256(self.app / "Contents" / "Info.plist"), "source bundle must not change")
        return result

    def _mount_and_check(self, dmg, app_name):
        mount = self.tmp / "mnt-independent"
        if mount.exists():
            shutil.rmtree(mount)
        mount.mkdir()
        attached = False
        try:
            must_succeed(
                shell(
                    [
                        "hdiutil",
                        "attach",
                        "-nobrowse",
                        "-readonly",
                        "-mountpoint",
                        mount,
                        dmg,
                    ]
                ),
                "attach DMG",
            )
            attached = True
            app = mount / app_name
            self.assertTrue(app.is_dir())
            link = mount / "Applications"
            self.assertTrue(link.is_symlink())
            self.assertEqual(os.readlink(link), "/Applications")
            must_succeed(shell(["codesign", "--verify", "--deep", app]), "verify mounted app")
        finally:
            if attached:
                detach = shell(["hdiutil", "detach", mount])
                if detach.returncode != 0:
                    shell(["hdiutil", "detach", "-force", mount])
            shutil.rmtree(mount, ignore_errors=True)
        self.assertFalse(os.path.ismount(mount))
        info = must_succeed(shell(["hdiutil", "info"]), "hdiutil info").stdout
        self.assertNotIn(str(mount), info, "no test mountpoint may remain")

    def test_adhoc_package_and_dmg(self):
        libmpv = make_libmpv_stub(self.tmp)
        result = self._package_adhoc(libmpv)
        app = self.out / "NativePlayer.app"
        dmg = self.out / f"NativePlayer-0.1.0-{mp.default_arch()}.dmg"
        self.assertTrue(app.is_dir())
        self.assertTrue(dmg.is_file() and dmg.stat().st_size > 0)
        self.assertIn("OK dmg-mount-verify", result.stdout)

        must_succeed(shell(["codesign", "--verify", "--deep", app]), "verify app")
        display = must_succeed(shell(["codesign", "-dvv", app]), "codesign -dvv")
        self.assertIn("Signature=adhoc", display.stderr)
        must_succeed(shell(["codesign", "--verify", dmg]), "verify DMG signature")

        info = read_plist(app / "Contents" / "Info.plist")
        nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
        self.assertEqual(info["CFBundleIdentifier"], "com.wade11s.nativeplayer")
        self.assertEqual(info["CFBundleShortVersionString"], nsh["version"])
        self.assertEqual(info["CFBundleVersion"], str(nsh["build"]))
        self.assertTrue((app / "Contents" / "Resources" / "AppIcon.icns").is_file())
        self.assertEqual(info["LSApplicationCategoryType"], "public.app-category.video")
        self.assertIn("GPL-3.0", info["NSHumanReadableCopyright"])
        required = set()
        for entry in nsh["fileTypes"]:
            required.update(item.lower() for item in entry["extensions"])
        self.assertTrue(required <= mp.document_type_extensions(info))

        executable = app / "Contents" / "MacOS" / info["CFBundleExecutable"]
        rpaths = mp.otool_rpaths(executable)
        self.assertIn(mp.EXECUTABLE_RPATH, rpaths)
        self.assertNotIn("/opt/homebrew/lib", rpaths)

        bundled = app / "Contents" / "Frameworks" / "libmpv.2.dylib"
        self.assertEqual(mp.otool_install_name(bundled), ["@rpath/libmpv.2.dylib"])
        must_succeed(
            shell(["bash", SCRIPTS / "audit_dylib_deps.sh", bundled, "--forbid-homebrew-rpath"]),
            "audit bundled dylib",
        )
        must_succeed(
            shell(["bash", SCRIPTS / "audit_dylib_deps.sh", executable, "--forbid-homebrew-rpath", "--allow-rpath", "libmpv.2.dylib", "--bundle-dir", app / "Contents" / "Frameworks"]),
            "audit main executable",
        )

        self._mount_and_check(dmg, "NativePlayer.app")
        self._assert_dmg_mount_transient_retry()

    def _assert_dmg_mount_transient_retry(self):
        # LIBMPV_DYLIB takes precedence when it names an existing file.
        fake_env_dylib = self.tmp / "env-libmpv.2.dylib"
        fake_env_dylib.write_bytes(b"stub")
        with mock.patch.dict(os.environ, {"LIBMPV_DYLIB": str(fake_env_dylib)}):
            self.assertEqual(real_mpvkit_dylib_path(), fake_env_dylib)
        with mock.patch.dict(os.environ, {"LIBMPV_DYLIB": str(self.tmp / "missing-libmpv.dylib")}):
            self.assertNotEqual(real_mpvkit_dylib_path(), self.tmp / "missing-libmpv.dylib")

        def completed(argv, rc, stderr=""):
            return subprocess.CompletedProcess(argv, rc, "", stderr)

        # 1) Two transient attach failures then success: 3 attach attempts,
        # two backoff sleeps (mocked), layout verified, detached once.
        mount_root = self.tmp / "retry-ok"
        calls = []
        sleeps = []

        def fake_run_ok(argv, **_kwargs):
            argv = [str(a) for a in argv]
            calls.append(argv)
            if argv[:2] == ["hdiutil", "attach"]:
                mount = Path(argv[argv.index("-mountpoint") + 1])
                attach_calls = [c for c in calls if c[:2] == ["hdiutil", "attach"]]
                if len(attach_calls) <= 2:
                    return completed(argv, 1, "hdiutil: attach failed - Resource temporarily unavailable\n")
                (mount / "NativePlayer.app").mkdir(parents=True, exist_ok=True)
                link = mount / "Applications"
                if not link.exists():
                    link.symlink_to("/Applications")
                return completed(argv, 0)
            if argv[:2] == ["hdiutil", "detach"]:
                return completed(argv, 0)
            raise AssertionError(f"unexpected command in unit mock: {argv}")

        with (
            mock.patch.object(mp, "run", side_effect=fake_run_ok),
            mock.patch.object(mp.time, "sleep", side_effect=lambda s: sleeps.append(s)),
            mock.patch.object(mp, "verify_signed_app", return_value="deep") as vs,
            mock.patch.object(mp, "audit_dylib") as ad,
        ):
            mp.verify_dmg_mount(
                self.tmp / "fake-ok.dmg",
                "NativePlayer.app",
                arch=mp.default_arch(),
                adhoc=True,
                work_dir=mount_root,
            )
        self.assertEqual(sum(1 for c in calls if c[:2] == ["hdiutil", "attach"]), 3)
        self.assertEqual(sum(1 for c in calls if c[:2] == ["hdiutil", "detach"]), 1)
        self.assertEqual(sleeps, [2, 4])
        self.assertTrue(vs.called and ad.called)

        # 2) Non-transient failure aborts on first attempt without sleeping
        # and without detaching (nothing was attached).
        mount_perm = self.tmp / "retry-perm"
        perm_calls = []

        def fake_run_perm(argv, **_kwargs):
            argv = [str(a) for a in argv]
            perm_calls.append(argv)
            if argv[:2] == ["hdiutil", "attach"]:
                return completed(argv, 1, "hdiutil: attach failed - Operation not permitted\n")
            if argv[:2] == ["hdiutil", "detach"]:
                return completed(argv, 0)
            raise AssertionError(f"unexpected command in unit mock: {argv}")

        with (
            mock.patch.object(mp, "run", side_effect=fake_run_perm),
            mock.patch.object(mp.time, "sleep", side_effect=AssertionError("must not sleep on non-transient error")),
            self.assertRaises(mp.PackagingError),
        ):
            mp.verify_dmg_mount(
                self.tmp / "fake-perm.dmg",
                "NativePlayer.app",
                arch=mp.default_arch(),
                adhoc=True,
                work_dir=mount_perm,
            )
        self.assertEqual(sum(1 for c in perm_calls if c[:2] == ["hdiutil", "attach"]), 1)
        self.assertEqual(sum(1 for c in perm_calls if c[:2] == ["hdiutil", "detach"]), 0)

        # 3) Persistent transient failure gives up after bounded attempts (5)
        # and never detaches what never mounted.
        mount_exhaust = self.tmp / "retry-exhaust"
        ex_calls = []
        ex_sleeps = []

        def fake_run_exhaust(argv, **_kwargs):
            argv = [str(a) for a in argv]
            ex_calls.append(argv)
            if argv[:2] == ["hdiutil", "attach"]:
                return completed(argv, 1, "hdiutil: attach failed - Resource busy\n")
            if argv[:2] == ["hdiutil", "detach"]:
                return completed(argv, 0)
            raise AssertionError(f"unexpected command in unit mock: {argv}")

        with (
            mock.patch.object(mp, "run", side_effect=fake_run_exhaust),
            mock.patch.object(mp.time, "sleep", side_effect=lambda s: ex_sleeps.append(s)),
            self.assertRaises(mp.PackagingError),
        ):
            mp.verify_dmg_mount(
                self.tmp / "fake-busy.dmg",
                "NativePlayer.app",
                arch=mp.default_arch(),
                adhoc=True,
                work_dir=mount_exhaust,
            )
        self.assertEqual(sum(1 for c in ex_calls if c[:2] == ["hdiutil", "attach"]), 10)
        self.assertEqual(sum(1 for c in ex_calls if c[:2] == ["hdiutil", "detach"]), 0)
        self.assertEqual(ex_sleeps, [2, 4, 6, 8, 10, 10, 10, 10, 10])

    @unittest.skipUnless(
        real_mpvkit_dylib_path() is not None,
        "real MPVKit dylib not found (set LIBMPV_DYLIB or build into /tmp)",
    )
    def test_adhoc_package_with_real_mpvkit_dylib(self):
        libmpv = real_mpvkit_dylib_path()
        self.assertIsNotNone(libmpv)
        result = self._package_adhoc(libmpv)
        app = self.out / "NativePlayer.app"
        dmg = self.out / f"NativePlayer-0.1.0-{mp.default_arch()}.dmg"
        self.assertTrue(dmg.is_file())
        self.assertIn("OK package:", result.stdout)
        must_succeed(shell(["codesign", "--verify", "--deep", app]), "verify app with real MPVKit dylib")
        bundled = app / "Contents" / "Frameworks" / "libmpv.2.dylib"
        self.assertGreater(bundled.stat().st_size, 10_000_000)
        must_succeed(
            shell(["bash", SCRIPTS / "audit_dylib_deps.sh", bundled, "--arch", mp.default_arch(), "--forbid-homebrew-rpath"]),
            "audit real bundled dylib",
        )


STRICT_FALLBACK_STUB = r"""#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a", encoding="utf-8") as log:
    log.write(json.dumps({"tool": "codesign", "argv": args}) + "\n")
if "-dvv" in args:
    sys.stderr.write("CodeDirectory flags=0x2(adhoc) hashes=1+1 location=embedded\nSignature=adhoc\n")
    sys.exit(0)
if "--entitlements" in args:
    print('<plist version="1.0"><dict></dict></plist>')
    sys.exit(0)
if "--verify" in args and "--strict" in args and os.environ.get("STUB_STRICT_FAIL") == "1":
    sys.stderr.write("/x.app: valid on disk\n/x.app: does not satisfy its designated Requirement\n")
    sys.exit(3)
sys.exit(0)
"""


class AdHocStrictFallbackTests(TempDirTest):
    def setUp(self):
        super().setUp()
        self.bin = self.tmp / "bin"
        self.bin.mkdir()
        stub = self.bin / "codesign"
        stub.write_text(STRICT_FALLBACK_STUB, encoding="utf-8")
        stub.chmod(0o755)
        self.log = self.tmp / "stub.log"
        self.app = make_fixture_app(self.tmp / "fixture", with_icns=False)

    def test_adhoc_strict_designated_requirement_falls_back(self):
        env = {
            "PATH": f"{self.bin}:{os.environ['PATH']}",
            "STUB_LOG": str(self.log),
            "STUB_STRICT_FAIL": "1",
        }
        with mock.patch.dict(os.environ, env):
            self.assertEqual(mp.verify_signed_app(self.app, adhoc=True), "deep")
        argv = [json.loads(line)["argv"] for line in self.log.read_text().splitlines() if line.strip()]
        self.assertTrue(any("--strict" in entry for entry in argv))
        self.assertTrue(any("--strict" not in entry and "--deep" in entry for entry in argv),
                        "the fallback must verify deeply without --strict")

    def test_developer_id_strict_failure_is_fatal(self):
        env = {
            "PATH": f"{self.bin}:{os.environ['PATH']}",
            "STUB_LOG": str(self.log),
            "STUB_STRICT_FAIL": "1",
        }
        with mock.patch.dict(os.environ, env):
            with self.assertRaises(mp.PackagingError):
                mp.verify_signed_app(self.app, adhoc=False)


class DylibProbeTests(TempDirTest):
    def test_dlopen_probe_binds_all_symbols(self):
        dylib = build_dylib(
            self.tmp / "probe.dylib",
            "unsigned long mpv_client_api_version(void){return 0x206;}\n"
            "void *mpv_create(void){return 0;}\n",
            install_name="@rpath/libmpv.2.dylib",
        )
        result = must_succeed(
            shell(["/usr/bin/python3", SCRIPTS / "macos_packaging.py", "dlopen-probe", dylib]),
            "dlopen probe",
        )
        payload = json.loads(result.stdout)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["mpv_client_api_version"], 0x206)
        self.assertEqual(payload["mpv_client_api_version_hex"], "0x0206")


if __name__ == "__main__":
    unittest.main(verbosity=2)
