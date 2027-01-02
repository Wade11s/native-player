#!/usr/bin/env python3
"""Release tooling and workflow tests (P3.8, issue #32; cross-platform ADR 0038).

Runs offline with the Python standard library (`python3
scripts/test_release_scripts.py`), plus `bash -n` syntax checks of every
workflow `run:` block — a **parse only**, no workflow command is executed,
no GitHub API is called and nothing is published. `actionlint` is run against
`.github/workflows/release.yml` when a binary is available (set
`ACTIONLINT_BIN=/path/to/actionlint`; the test never downloads anything).

What is covered:

* `extract_changelog.py`: exact version headings, `v` prefix, prerelease
  boundaries, empty and missing sections (zero bytes, exit 0), CRLF, and the
  real `CHANGELOG.md`'s current version section;
* `generate_update_manifest.py`: every tag rule against the committed oracle
  (13 cases), strict SemVer parse (11 cases), `latest.json` schema against the
  oracle's 15 manifest cases, multi-platform assets (`macos_arm64`,
  `linux_x86_64`, `windows_x86_64`) and `--extra-file`, `SHA256SUMS.txt`
  verified with `shasum -a 256 -c` (including corrupted copy rejection), and
  the prerelease / `--no-latest-json` skip;
* `bump_version.py`: reading, validating, and updating `nsh.json`,
  `ext/player-core/Cargo.toml`, and `src/features/shell/appInfo.ts` atomically,
  tag matching, and mismatch/SemVer rejection;
* `package_linux.py`: collecting `.tar.gz` (with `LICENSE`), `.deb`, and
  executable `.AppImage` from NSH's Linux output directory;
* `package_windows.py`: HTTPS URL validation, `mpv-windows.lock.json` schema,
  verified loopback download + SHA-256 mismatch rejection + cache reuse, and
  `.zip` bundling (`NativePlayer.exe` + `libmpv-2.dll` + `LICENSE`);
* `.github/workflows/release.yml`: 4-job cross-platform pipeline
  (`build-macos`, `build-linux`, `build-windows`, `publish`), triggers,
  permissions, no `secrets` in any `if:`, every `run:` block parses with
  `bash -n`, SHA-pinned actions, all 3 NSH 0.12.0 platform archive SHA-256s
  and pinned `appimagetool` SHA-256, keychain `always()` cleanup, `set +x` in
  secret steps, real packaging flags, forbidden-command checks, ad-hoc default
  with optional Developer ID signing, prerelease `latest.json` exclusion, and
  secret-name parity across `release.yml`, `release-secrets.env.example`, and
  `docs/RELEASING.md`.
"""

from __future__ import annotations

import hashlib
import http.server
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import threading
import unittest
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = REPO_ROOT / ".github" / "workflows" / "release.yml"
CHANGELOG = REPO_ROOT / "CHANGELOG.md"
ORACLE = REPO_ROOT / "ext" / "player-core" / "tests" / "fixtures" / "update" / "update_oracle.json"
ENV_EXAMPLE = REPO_ROOT / "packaging" / "release-secrets.env.example"
RELEASING_DOC = REPO_ROOT / "docs" / "RELEASING.md"
WIN_LOCK = REPO_ROOT / "packaging" / "mpv-windows.lock.json"

SECRETS = {
    "MACOS_CERTIFICATE_P12",
    "MACOS_CERTIFICATE_PASSWORD",
    "MACOS_SIGN_IDENTITY",
    "ASC_KEY_P8",
    "ASC_KEY_ID",
    "ASC_ISSUER_ID",
}

EXPECTED_JOBS = ("build-macos", "build-linux", "build-windows", "publish")

PACKAGING_SCRIPTS = (
    "scripts/package_macos.sh",
    "scripts/fetch_libmpv.sh",
    "scripts/audit_dylib_deps.sh",
    "scripts/package_linux.py",
    "scripts/package_windows.py",
    "scripts/bump_version.py",
    "scripts/generate_update_manifest.py",
)

NSH_DIGESTS = {
    "nsh-macos-arm64.tar.gz": "630bf19f5a5c056029a3d6d87053ba3432773b0d5abc936663c8932dd75ed5b2",
    "nsh-linux-x86_64.tar.gz": "51bfac1ad4a0cda659142aa786fb90de2f141ef26c8c93571348c13a9a693cb0",
    "nsh-windows-x86_64.zip": "d2301b25c0356f74ff3fdbcf738a527f0eaec168ede43b5263639e7460073430",
}

APPIMAGETOOL_DIGEST = "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"


def load_script(name: str):
    """Import a `scripts/*.py` module by path (the directory is not a package)."""
    path = REPO_ROOT / "scripts" / name
    spec = importlib.util.spec_from_file_location(path.stem, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run_python(script: str, *args: str, cwd: Path | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(REPO_ROOT / "scripts" / script), *args],
        cwd=str(cwd) if cwd is not None else str(REPO_ROOT),
        capture_output=True,
        timeout=120,
        check=False,
    )


def workflow_text() -> str:
    return WORKFLOW.read_text(encoding="utf-8")


# ---------------------------------------------------------------------------
# A tiny indentation-based YAML reader: enough for this workflow, no PyYAML.
# ---------------------------------------------------------------------------


def indent_of(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


def parse_jobs(text: str) -> dict[str, list[str]]:
    lines = text.splitlines()
    try:
        start = next(index for index, line in enumerate(lines) if line.rstrip() == "jobs:")
    except StopIteration:  # pragma: no cover - the workflow always has jobs
        raise AssertionError("release.yml has no jobs: block")
    jobs: dict[str, list[str]] = {}
    current: str | None = None
    for line in lines[start + 1 :]:
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if indent_of(line) == 2 and stripped.endswith(":") and not stripped.startswith("-"):
            current = stripped[:-1]
            jobs[current] = []
        elif current is not None:
            jobs[current].append(line)
    return jobs


def parse_steps(job_lines: list[str]) -> list[list[str]]:
    steps: list[list[str]] = []
    current: list[str] | None = None
    for line in job_lines:
        stripped = line.strip()
        if stripped.startswith("- ") and indent_of(line) == 6:
            if current is not None:
                steps.append(current)
            current = [line]
        elif current is not None:
            current.append(line)
    if current is not None:
        steps.append(current)
    return steps


def step_run(step: list[str]) -> str | None:
    for index, line in enumerate(step):
        match = re.match(r"^(\s*)(?:-\s+)?run:\s*\|\s*$", line)
        if match:
            key_indent = len(match.group(1))
            block: list[str] = []
            for follow in step[index + 1 :]:
                if follow.strip() and indent_of(follow) <= key_indent:
                    break
                block.append(follow)
            while block and not block[-1].strip():
                block.pop()
            return textwrap.dedent("\n".join(block)) + "\n"
    return None


def step_env_names(step: list[str]) -> set[str]:
    names: set[str] = set()
    for index, line in enumerate(step):
        match = re.match(r"^(\s*)env:\s*$", line)
        if not match:
            continue
        key_indent = len(match.group(1))
        for follow in step[index + 1 :]:
            if follow.strip() and indent_of(follow) <= key_indent:
                break
            name = re.match(r"^\s*([A-Z][A-Z0-9_]*):", follow)
            if name:
                names.add(name.group(1))
    return names


def step_if(step: list[str]) -> str | None:
    for line in step:
        match = re.match(r"^\s*(?:-\s+)?if:\s*(.+)$", line)
        if match:
            return match.group(1).strip()
    return None


def step_name(step: list[str]) -> str:
    for line in step:
        match = re.match(r"^\s*(?:-\s+)?name:\s*(.+)$", line)
        if match:
            return match.group(1).strip().strip("'\"")
    return ""


def command_lines(run: str) -> list[str]:
    """Join backslash continuations so a flag on its own line is still seen."""
    commands: list[str] = []
    buffer = ""
    for line in run.splitlines():
        piece = line.strip()
        buffer = f"{buffer} {piece}" if buffer else piece
        if buffer.endswith("\\"):
            buffer = buffer[:-1].rstrip()
            continue
        if buffer:
            commands.append(buffer)
        buffer = ""
    if buffer:
        commands.append(buffer)
    return commands


class ExtractChangelogTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_script("extract_changelog.py")

    def test_exact_heading_boundaries(self):
        text = (
            "# Changelog\n\n"
            "## [Unreleased]\n\n- Wip.\n\n"
            "## [0.2.0] - 2025-12-26\n\n### Added\n\n- Feature.\n\n"
            "## [0.2.0-rc.1] - 2025-12-20\n\n- Candidate.\n"
        )
        self.assertEqual(self.module.extract_changelog(text, "0.2.0"), "### Added\n\n- Feature.")
        self.assertEqual(self.module.extract_changelog(text, "v0.2.0"), "### Added\n\n- Feature.")
        self.assertEqual(self.module.extract_changelog(text, "0.2.0-rc.1"), "- Candidate.")
        self.assertEqual(self.module.extract_changelog(text, "0.20.0"), "")
        self.assertEqual(self.module.extract_changelog(text, "0.1.0"), "")

    def test_body_keeps_deeper_headings_and_stops_at_the_next_section(self):
        text = "## [1.0.0]\n\n### Added\n\n- A.\n\n### Fixed\n\n- B.\n\n## [0.9.0]\n\n- Old.\n"
        self.assertEqual(
            self.module.extract_changelog(text, "1.0.0"), "### Added\n\n- A.\n\n### Fixed\n\n- B."
        )

    def test_bracketless_heading_empty_section_and_crlf(self):
        self.assertEqual(self.module.extract_changelog("## 0.3.0 - x\n\n- y\n", "0.3.0"), "- y")
        self.assertEqual(self.module.extract_changelog("## [0.4.0]\n\n## [0.3.0]\n\n- y\n", "0.4.0"), "")
        self.assertEqual(self.module.extract_changelog("## [0.5.0]\r\n\r\n- z\r\n", "0.5.0"), "- z")

    def test_cli_prints_the_section_and_is_silent_for_a_missing_one(self):
        found = run_python("extract_changelog.py", "0.1.0")
        self.assertEqual(found.returncode, 0, found.stderr)
        self.assertGreater(len(found.stdout), 0)
        self.assertIn(b"Multi-video grid playback", found.stdout)

        missing = run_python("extract_changelog.py", "9.9.9")
        self.assertEqual(missing.returncode, 0, missing.stderr)
        self.assertEqual(missing.stdout, b"", "a missing section is zero bytes")

        absent = run_python("extract_changelog.py", "0.1.0", "--changelog", "/nonexistent/CHANGELOG.md")
        self.assertEqual(absent.returncode, 0, absent.stderr)
        self.assertEqual(absent.stdout, b"", "a missing changelog is zero bytes")

    def test_self_test_passes(self):
        result = run_python("extract_changelog.py", "--self-test")
        self.assertEqual(result.returncode, 0, result.stdout.decode() + result.stderr.decode())
        self.assertIn(b"self-test OK", result.stdout)

    def test_real_changelog_matches_the_package_version(self):
        nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
        body = self.module.extract_changelog(CHANGELOG.read_text(encoding="utf-8"), nsh["version"])
        self.assertNotEqual(body, "", "nsh.json version has a changelog section")


class GenerateManifestTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_script("generate_update_manifest.py")
        cls.oracle = json.loads(ORACLE.read_text(encoding="utf-8"))["buckets"]

    def test_tag_rules_agree_with_every_oracle_case(self):
        cases = self.oracle["tag_and_release_rules_cases"]
        self.assertEqual(len(cases), 13)
        for case in cases:
            tag = case["tag"]
            try:
                version = self.module.version_from_tag(tag)
                valid = True
            except ValueError:
                version, valid = None, False
            self.assertEqual(valid, case["expected_valid"], tag)
            if valid:
                self.assertEqual(version, case["expected_version"], tag)
                self.assertEqual(
                    self.module.is_prerelease_tag(tag), case["expected_is_prerelease"], tag
                )
                self.assertEqual(
                    self.module.should_publish_stable_latest_json(tag),
                    case["expected_updates_latest_json"],
                    tag,
                )
            else:
                self.assertIsNone(case["expected_is_prerelease"], tag)
                self.assertFalse(case["expected_updates_latest_json"], tag)

    def test_strict_semver_parse_agrees_with_the_oracle(self):
        cases = self.oracle["semver_strict_parse_cases"]
        self.assertEqual(len(cases), 11)
        for case in cases:
            try:
                self.module.parse_semver(case["input"])
                valid = True
            except ValueError:
                valid = False
            self.assertEqual(valid, case["expected_valid"], case["input"])

    def test_manifest_validation_agrees_with_every_oracle_case(self):
        cases = self.oracle["latest_manifest_cases"]
        self.assertEqual(len(cases), 15)
        for case in cases:
            ok, reason = self.module.validate_manifest(case["input"])
            self.assertEqual(ok, case["expected_ok"], f"{case['input']}: {reason}")
            if ok:
                self.assertEqual(case["expected_is_prerelease"], self.module.manifest_is_prerelease(case["input"]))

    def test_stable_release_writes_both_files_and_shasum_verifies(self):
        with tempfile.TemporaryDirectory(prefix="np-release-scripts-") as temporary:
            root = Path(temporary)
            out = root / "dist"
            out.mkdir()
            dmg = out / "NativePlayer-0.2.0-arm64.dmg"
            dmg.write_bytes(b"fake dmg bytes" * 1024)
            manifest_path = out / "latest.json"
            result = run_python(
                "generate_update_manifest.py",
                "--tag",
                "v0.2.0",
                "--repo",
                "Wade11s/native-player",
                "--dmg",
                str(dmg),
                "--out-dir",
                str(out),
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(b"wrote latest.json", result.stdout)
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(manifest["version"], "0.2.0")
            self.assertEqual(manifest["tag"], "v0.2.0")
            self.assertEqual(
                manifest["notes_url"],
                "https://github.com/Wade11s/native-player/releases/tag/v0.2.0",
            )
            self.assertEqual(
                manifest["macos_arm64"]["url"],
                "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-arm64.dmg",
            )
            self.assertRegex(manifest["macos_arm64"]["sha256"], r"^[0-9a-f]{64}$")
            self.assertNotIn("notes", manifest, "an empty excerpt is omitted")
            ok, reason = self.module.validate_manifest(manifest)
            self.assertTrue(ok, reason)

            verified = subprocess.run(
                ["/usr/bin/shasum", "-a", "256", "-c", "SHA256SUMS.txt"],
                cwd=out,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            self.assertEqual(verified.returncode, 0, verified.stdout + verified.stderr)

    def test_multi_platform_assets_and_extra_files(self):
        with tempfile.TemporaryDirectory(prefix="np-release-multi-") as temporary:
            out = Path(temporary) / "dist"
            out.mkdir()
            dmg = out / "NativePlayer-0.2.0-arm64.dmg"
            appimage = out / "NativePlayer-0.2.0-linux-x86_64.AppImage"
            winzip = out / "NativePlayer-0.2.0-windows-x86_64.zip"
            targz = out / "NativePlayer-0.2.0-linux-x86_64.tar.gz"
            deb = out / "NativePlayer-0.2.0-linux-x86_64.deb"
            for idx, path in enumerate((dmg, appimage, winzip, targz, deb)):
                path.write_bytes(f"asset-{idx}".encode() * 128)

            result = run_python(
                "generate_update_manifest.py",
                "--tag",
                "v0.2.0",
                "--repo",
                "Wade11s/native-player",
                "--dmg",
                str(dmg),
                "--asset",
                f"linux_x86_64={appimage}",
                "--asset",
                f"windows_x86_64={winzip}",
                "--extra-file",
                str(targz),
                "--extra-file",
                str(deb),
                "--out-dir",
                str(out),
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            manifest = json.loads((out / "latest.json").read_text(encoding="utf-8"))
            self.assertEqual(
                manifest["linux_x86_64"]["url"],
                "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-linux-x86_64.AppImage",
            )
            self.assertEqual(
                manifest["windows_x86_64"]["url"],
                "https://github.com/Wade11s/native-player/releases/download/v0.2.0/NativePlayer-0.2.0-windows-x86_64.zip",
            )
            ok, reason = self.module.validate_manifest(manifest)
            self.assertTrue(ok, reason)

            sums = (out / "SHA256SUMS.txt").read_text(encoding="utf-8").splitlines()
            self.assertEqual(len(sums), 5, "all 5 release assets are checksummed")
            verified = subprocess.run(
                ["/usr/bin/shasum", "-a", "256", "-c", "SHA256SUMS.txt"],
                cwd=out,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            self.assertEqual(verified.returncode, 0, verified.stdout + verified.stderr)

    def test_a_corrupted_dmg_fails_shasum(self):
        with tempfile.TemporaryDirectory(prefix="np-release-scripts-") as temporary:
            root = Path(temporary)
            out = root / "dist"
            out.mkdir()
            dmg = out / "NativePlayer-0.2.0-arm64.dmg"
            dmg.write_bytes(b"fake dmg bytes" * 1024)
            self.module.write_sha256sums([dmg], out / "SHA256SUMS.txt")
            data = bytearray(dmg.read_bytes())
            data[10] ^= 0xFF
            dmg.write_bytes(bytes(data))
            failed = subprocess.run(
                ["/usr/bin/shasum", "-a", "256", "-c", "SHA256SUMS.txt"],
                cwd=out,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            self.assertNotEqual(failed.returncode, 0, "a corrupted asset must not verify")

    def test_prerelease_tag_writes_sums_and_never_a_manifest(self):
        cases = [("v0.2.0-rc.1", []), ("v0.2.0", ["--no-latest-json"])]
        with tempfile.TemporaryDirectory(prefix="np-release-scripts-") as temporary:
            root = Path(temporary)
            for tag, extra in cases:
                ver = tag[1:]
                dmg = root / f"NativePlayer-{ver}-arm64.dmg"
                dmg.write_bytes(b"fake dmg bytes" * 64)
                out = root / tag.replace(".", "_").replace("/", "_")
                result = run_python(
                    "generate_update_manifest.py",
                    "--tag",
                    tag,
                    "--repo",
                    "Wade11s/native-player",
                    "--dmg",
                    str(dmg),
                    "--out-dir",
                    str(out),
                    *extra,
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertTrue((out / "SHA256SUMS.txt").is_file())
                self.assertFalse((out / "latest.json").exists(), tag)

    def test_notes_file_is_attached_and_self_test_passes(self):
        with tempfile.TemporaryDirectory(prefix="np-release-scripts-") as temporary:
            root = Path(temporary)
            dmg = root / "NativePlayer-0.2.0-arm64.dmg"
            dmg.write_bytes(b"fake dmg bytes")
            notes = root / "notes.md"
            notes.write_text("## Added\n\n- A feature.\n", encoding="utf-8")
            out = root / "dist"
            result = run_python(
                "generate_update_manifest.py",
                "--tag",
                "v0.2.0",
                "--repo",
                "Wade11s/native-player",
                "--dmg",
                str(dmg),
                "--out-dir",
                str(out),
                "--notes-file",
                str(notes),
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            manifest = json.loads((out / "latest.json").read_text(encoding="utf-8"))
            self.assertEqual(manifest["notes"], "## Added\n\n- A feature.")

        self_test = run_python("generate_update_manifest.py", "--self-test")
        self.assertEqual(self_test.returncode, 0, self_test.stdout.decode() + self_test.stderr.decode())
        self.assertIn(b"self-test OK", self_test.stdout)

    def test_print_is_prerelease(self):
        stable = run_python("generate_update_manifest.py", "--print-is-prerelease", "v0.2.0")
        self.assertEqual(stable.returncode, 0, stable.stderr)
        self.assertEqual(stable.stdout.strip(), b"0")
        rc = run_python("generate_update_manifest.py", "--print-is-prerelease", "v0.2.0-rc.1")
        self.assertEqual(rc.returncode, 0, rc.stderr)
        self.assertEqual(rc.stdout.strip(), b"1")
        invalid = run_python("generate_update_manifest.py", "--print-is-prerelease", "latest")
        self.assertNotEqual(invalid.returncode, 0)

    def test_manifest_rejects_mismatched_dmg_version_and_unknown_asset_keys(self):
        with self.assertRaises(ValueError):
            self.module.build_latest_manifest(
                "v0.2.0",
                "Wade11s/native-player",
                "NativePlayer-0.1.0-arm64.dmg",
                "a" * 64,
            )
        for bad_key in ("linux-x86_64", "macos_arm64", "version", "notes_url"):
            with self.assertRaises(ValueError, msg=bad_key):
                self.module.build_latest_manifest(
                    "v0.2.0",
                    "Wade11s/native-player",
                    "NativePlayer-0.2.0-arm64.dmg",
                    "a" * 64,
                    extra_assets={bad_key: ("NativePlayer-0.2.0-x.zip", "b" * 64)},
                )


class BumpVersionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_script("bump_version.py")

    def _seed_tree(self, root: Path, version: str = "0.1.0") -> None:
        (root / "ext/player-core").mkdir(parents=True)
        (root / "src/features/shell").mkdir(parents=True)
        (root / "nsh.json").write_text(
            json.dumps({"name": "NativePlayer", "version": version}, indent=2) + "\n",
            encoding="utf-8",
        )
        (root / "ext/player-core/Cargo.toml").write_text(
            f'[package]\nname = "player-core"\nversion = "{version}"\nedition = "2024"\n',
            encoding="utf-8",
        )
        (root / "ext/player-core/Cargo.lock").write_text(
            f'version = 4\n\n[[package]]\nname = "player-core"\nversion = "{version}"\n',
            encoding="utf-8",
        )
        (root / "src/features/shell/appInfo.ts").write_text(
            f'export const APP_VERSION = "{version}";\n',
            encoding="utf-8",
        )

    def test_real_repo_versions_agree(self):
        result = run_python("bump_version.py", "--check")
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertIn(b"OK version:", result.stdout)

    def test_set_version_updates_all_three_files_and_validates_tags(self):
        with tempfile.TemporaryDirectory(prefix="np-bump-") as tmp:
            root = Path(tmp)
            self._seed_tree(root, "0.1.0")
            self.assertEqual(self.module.check_versions(root, tag="v0.1.0"), "0.1.0")

            self.module.set_version("0.1.0-rc.1", root)
            self.assertEqual(self.module.check_versions(root, tag="v0.1.0-rc.1"), "0.1.0-rc.1")

            with self.assertRaises(ValueError):
                self.module.check_versions(root, tag="v0.1.0")
            with self.assertRaises(ValueError):
                self.module.set_version("not-a-semver", root)
            with self.assertRaises(ValueError):
                self.module.set_version("0.1.0-01", root)

    def test_mismatch_across_manifests_is_rejected(self):
        with tempfile.TemporaryDirectory(prefix="np-bump-mismatch-") as tmp:
            root = Path(tmp)
            self._seed_tree(root, "0.1.0")
            (root / "src/features/shell/appInfo.ts").write_text(
                'export const APP_VERSION = "0.2.0";\n', encoding="utf-8"
            )
            with self.assertRaises(ValueError):
                self.module.check_versions(root)


class PackageLinuxTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_script("package_linux.py")

    def test_collect_linux_artifacts_creates_tar_deb_and_appimage(self):
        with tempfile.TemporaryDirectory(prefix="np-linux-pkg-") as tmp:
            root = Path(tmp)
            nsh_out = root / "nsh-out"
            app_dir = nsh_out / "NativePlayer"
            (app_dir / "nsh").mkdir(parents=True)
            (app_dir / "NativePlayer").write_bytes(b"fake-elf")
            (app_dir / "nsh/index.js").write_text("console.log('ok');\n", encoding="utf-8")
            (nsh_out / "nativeplayer_0.1.0_amd64.deb").write_bytes(b"fake-deb")
            (nsh_out / "NativePlayer-0.1.0-x86_64.AppImage").write_bytes(b"fake-appimage")
            license_path = root / "LICENSE"
            license_path.write_text("GPL-3.0\n", encoding="utf-8")

            dist = root / "dist"
            artifacts = self.module.collect_linux_artifacts(
                nsh_out=nsh_out,
                out_dir=dist,
                app_name="NativePlayer",
                version="0.1.0-rc.1",
                license_file=license_path,
            )
            self.assertEqual(artifacts["tar_gz"].name, "NativePlayer-0.1.0-rc.1-linux-x86_64.tar.gz")
            self.assertEqual(artifacts["deb"].name, "NativePlayer-0.1.0-rc.1-linux-x86_64.deb")
            self.assertEqual(artifacts["appimage"].name, "NativePlayer-0.1.0-rc.1-linux-x86_64.AppImage")
            self.assertTrue(os.access(artifacts["appimage"], os.X_OK))

            with tarfile.open(artifacts["tar_gz"], "r:gz") as tf:
                names = set(tf.getnames())
                self.assertIn("NativePlayer/NativePlayer", names)
                self.assertIn("NativePlayer/LICENSE", names)

    def test_missing_deb_raises_linux_packaging_error(self):
        with tempfile.TemporaryDirectory(prefix="np-linux-err-") as tmp:
            root = Path(tmp)
            nsh_out = root / "nsh-out"
            (nsh_out / "NativePlayer").mkdir(parents=True)
            with self.assertRaises(self.module.LinuxPackagingError):
                self.module.collect_linux_artifacts(nsh_out, root / "dist", "NativePlayer", "0.1.0")


class PackageWindowsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_script("package_windows.py")

    def test_real_windows_lock_file_is_valid_and_https(self):
        lock = self.module.load_lock(WIN_LOCK)
        asset = lock["asset"]
        self.module.validate_download_url(asset["url"])
        self.assertRegex(asset["sha256"], r"^[0-9a-f]{64}$")
        self.assertEqual(asset["dll_name"], "libmpv-2.dll")

        with tempfile.TemporaryDirectory(prefix="np-win-badlock-") as tmp:
            bad = Path(tmp) / "lock.json"
            bad.write_text(
                json.dumps(
                    {
                        "asset": {
                            "name": "../escape.7z",
                            "url": "https://example.com/a.7z",
                            "sha256": "a" * 64,
                            "dll_name": "libmpv-2.dll",
                        }
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(self.module.WindowsPackagingError):
                self.module.load_lock(bad)

            bad.write_text(
                json.dumps(
                    {
                        "asset": {
                            "name": "ok.7z",
                            "url": "https://example.com/a.7z",
                            "sha256": "not-hex",
                            "dll_name": "libmpv-2.dll",
                        }
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(self.module.WindowsPackagingError):
                self.module.load_lock(bad)

    def test_non_https_url_is_rejected(self):
        with self.assertRaises(self.module.WindowsPackagingError):
            self.module.validate_download_url("http://example.com/mpv.7z")
        with self.assertRaises(self.module.WindowsPackagingError):
            self.module.validate_download_url("file:///etc/passwd")

    def test_fetch_verified_archive_checks_sha256_and_uses_cache(self):
        payload = b"mock-mpv-7z-archive-bytes" * 64
        good_sha = hashlib.sha256(payload).hexdigest()

        class Handler(http.server.BaseHTTPRequestHandler):
            hits = 0

            def do_GET(self):
                Handler.hits += 1
                self.send_response(200)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

            def log_message(self, format, *args):
                pass

        server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
        port = server.server_address[1]
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory(prefix="np-win-fetch-") as tmp:
                cache = Path(tmp) / "cache"
                lock = {
                    "asset": {
                        "name": "mpv-dev.7z",
                        "url": f"http://127.0.0.1:{port}/mpv-dev.7z",
                        "sha256": good_sha,
                        "dll_name": "libmpv-2.dll",
                    }
                }
                path = self.module.fetch_verified_archive(lock, cache, allow_loopback_http=True)
                self.assertEqual(path.read_bytes(), payload)
                self.assertEqual(Handler.hits, 1)

                # Cache hit skips network fetch.
                again = self.module.fetch_verified_archive(lock, cache, allow_loopback_http=True)
                self.assertEqual(again, path)
                self.assertEqual(Handler.hits, 1)

                # Tampered digest fails loudly and leaves no archive.
                bad_lock = {
                    "asset": {
                        **lock["asset"],
                        "name": "bad.7z",
                        "sha256": "0" * 64,
                    }
                }
                with self.assertRaises(self.module.WindowsPackagingError):
                    self.module.fetch_verified_archive(bad_lock, cache, allow_loopback_http=True)
                self.assertFalse((cache / "bad.7z").exists())
        finally:
            server.shutdown()
            server.server_close()

    def test_package_windows_bundles_dll_and_license_into_zip(self):
        with tempfile.TemporaryDirectory(prefix="np-win-pkg-") as tmp:
            root = Path(tmp)
            prebuilt = root / "prebuilt"
            (prebuilt / "nsh").mkdir(parents=True)
            (prebuilt / "NativePlayer.exe").write_bytes(b"MZ-fake-exe")
            (prebuilt / "nsh/index.js").write_text("console.log('win');\n", encoding="utf-8")
            fake_dll = root / "libmpv-2.dll"
            fake_dll.write_bytes(b"MZ-fake-mpv-dll")
            dist = root / "dist"

            zip_path = self.module.package_windows(
                repo_root=REPO_ROOT,
                out_dir=dist,
                cache_dir=root / "cache",
                prebuilt_app_dir=prebuilt,
                dll_override=fake_dll,
            )
            nsh = json.loads((REPO_ROOT / "nsh.json").read_text(encoding="utf-8"))
            self.assertEqual(zip_path.name, f"NativePlayer-{nsh['version']}-windows-x86_64.zip")
            with zipfile.ZipFile(zip_path, "r") as zf:
                names = set(zf.namelist())
                self.assertIn("NativePlayer/NativePlayer.exe", names)
                self.assertIn("NativePlayer/libmpv-2.dll", names)
                self.assertIn("NativePlayer/LICENSE", names)


class ReleaseWorkflowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.text = workflow_text()
        cls.jobs = parse_jobs(cls.text)
        cls.job_steps = {name: parse_steps(lines) for name, lines in cls.jobs.items()}

    def test_expected_cross_platform_jobs_exist(self):
        self.assertEqual(tuple(self.jobs.keys()), EXPECTED_JOBS)

    def test_triggers_and_concurrency(self):
        self.assertRegex(self.text, r"(?m)^on:\s*$")
        self.assertIn('      - "v*"', self.text)
        self.assertRegex(self.text, r"(?m)^  workflow_dispatch:\s*$")
        self.assertIn("cancel-in-progress: false", self.text)

    def test_job_permissions_and_publish_dependencies(self):
        for job in ("build-macos", "build-linux", "build-windows"):
            body = "\n".join(self.jobs[job])
            self.assertRegex(body, r"permissions:\s*\n\s+contents: read", job)
        publish = "\n".join(self.jobs["publish"])
        self.assertRegex(publish, r"permissions:\s*\n\s+contents: write")
        self.assertIn("needs: [build-macos, build-linux, build-windows]", publish)

    def test_no_if_condition_reads_a_secret(self):
        conditions = re.findall(r"(?m)^\s*(?:-\s+)?if:\s*(.+)$", self.text)
        self.assertGreaterEqual(len(conditions), 5)
        for condition in conditions:
            self.assertNotIn("secrets", condition, condition)

    def test_every_run_block_parses_with_bash_n(self):
        blocks = []
        for job_name, steps in self.job_steps.items():
            for step in steps:
                run = step_run(step)
                if run is not None:
                    blocks.append((f"{job_name}/{step_name(step)}", run))
        self.assertGreaterEqual(len(blocks), 16, "the workflow has its expected run blocks")
        for name, run in blocks:
            checked = subprocess.run(
                ["bash", "-n"],
                input=run,
                text=True,
                capture_output=True,
                timeout=15,
                check=False,
            )
            self.assertEqual(checked.returncode, 0, f"{name}: {checked.stderr}")

    def test_the_cleanup_step_is_last_in_build_macos_and_deletes_the_keychain(self):
        last = self.job_steps["build-macos"][-1]
        condition = step_if(last)
        self.assertIsNotNone(condition)
        self.assertIn("always()", condition)
        run = step_run(last)
        self.assertIsNotNone(run)
        self.assertIn("set +x", run)
        self.assertIn("delete-keychain", run)
        self.assertIn("rm -rf", run)
        self.assertIn("default-keychain", run)

    def test_secret_steps_turn_off_tracing(self):
        touching = 0
        for steps in self.job_steps.values():
            for step in steps:
                references = "secrets." in "\n".join(step) or bool(step_env_names(step) & SECRETS)
                if references:
                    touching += 1
                    run = step_run(step) or ""
                    self.assertIn("set +x", run, step_name(step))
        self.assertGreaterEqual(touching, 2, "the keychain and signing steps read secrets")

    def test_packaging_scripts_are_called_with_real_flags(self):
        sources = {
            path: (REPO_ROOT / path).read_text(encoding="utf-8")
            for path in (*PACKAGING_SCRIPTS, "scripts/macos_packaging.py")
        }
        checked = 0
        for steps in self.job_steps.values():
            for step in steps:
                run = step_run(step)
                if not run:
                    continue
                for command in command_lines(run):
                    for script in PACKAGING_SCRIPTS:
                        if script not in command:
                            continue
                        for flag in re.findall(r"--([a-z][a-z0-9-]*)", command):
                            checked += 1
                            self.assertTrue(
                                any(f"--{flag}" in source for source in sources.values()),
                                f"{script} is passed --{flag}, which no packaging script defines",
                            )
        self.assertGreater(checked, 10, "the workflow passes the packaging flags")

    def test_the_workflow_never_uses_the_forbidden_commands(self):
        for token in ("nsh update-manifest", "nsh run", "nsh test --target"):
            self.assertNotIn(token, self.text, token)
        self.assertNotIn("--run", self.text, "nsh package is never launched")
        for token in ("curl", "wget"):
            self.assertNotIn(token, self.text, token)
        for match in re.finditer(r"(?m)^\s*(?:-\s*)?open\s+\S", self.text):
            self.fail(f"the workflow opens something: {match.group(0)!r}")

    def test_ad_hoc_default_and_upload_steps_require_files(self):
        macos_steps = self.job_steps["build-macos"]
        package = next(step for step in macos_steps if "Package ad-hoc macOS DMG" in step_name(step))
        run = step_run(package) or ""
        self.assertIn('SIGN_IDENTITY="-"', run)
        self.assertIn('REQUIRE_NOTARIZATION="0"', run)
        self.assertNotIn("REQUIRE_NOTARIZATION=1", run)

        # Every upload-artifact step must error when files are missing.
        upload_steps = [
            step
            for steps in self.job_steps.values()
            for step in steps
            if "actions/upload-artifact@" in "\n".join(step)
        ]
        self.assertEqual(len(upload_steps), 4)
        for step in upload_steps:
            self.assertIn("if-no-files-found: error", "\n".join(step), step_name(step))

        dry_run_upload = next(
            step for step in self.job_steps["publish"] if "Upload combined dry-run" in step_name(step)
        )
        upload_text = "\n".join(dry_run_upload)
        for ext in ("*.dmg", "*.tar.gz", "*.deb", "*.AppImage", "*.zip", "SHA256SUMS.txt"):
            self.assertIn(ext, upload_text)
        self.assertNotIn("latest.json", upload_text)

    def test_the_publish_step_never_attaches_latest_json_to_a_prerelease(self):
        publish = next(
            step for step in self.job_steps["publish"] if "Publish the GitHub Release" in step_name(step)
        )
        run = step_run(publish) or ""
        self.assertIn("--prerelease", run)
        lines = run.splitlines()
        prerelease_if = next(
            index for index, line in enumerate(lines) if line.strip() == 'if [ "$IS_PRE" = "1" ]; then'
        )
        else_index = next(
            index for index in range(prerelease_if + 1, len(lines)) if lines[index].strip() == "else"
        )
        fi_index = next(
            index for index in range(else_index + 1, len(lines)) if lines[index].strip() == "fi"
        )
        latest_lines = [index for index, line in enumerate(lines) if "latest.json" in line]
        self.assertTrue(latest_lines, "the stable branch attaches latest.json")
        for index in latest_lines:
            self.assertTrue(
                else_index < index < fi_index,
                "latest.json is only added on the stable branch",
            )

    def test_pinned_nsh_archives_appimagetool_and_tests_are_present(self):
        for archive, digest in NSH_DIGESTS.items():
            self.assertIn(archive, self.text)
            self.assertIn(digest, self.text)
        self.assertIn(APPIMAGETOOL_DIGEST, self.text)
        self.assertIn("gh release download 1.9.1 --repo AppImage/appimagetool", self.text)
        self.assertNotIn("gh release download continuous --repo AppImage/appimagetool", self.text)
        self.assertNotRegex(self.text, r"gh release edit[^\n]*--generate-notes")
        self.assertIn("python3 scripts/test_release_scripts.py", self.text)
        self.assertIn("python3 scripts/test_macos_packaging.py", self.text)
        self.assertIn("*0.12.0*", self.text)
        self.assertIn("nsh check", self.text)
        self.assertIn("nsh build", self.text)
        self.assertIn("nsh test --junit", self.text)
        self.assertIn("cargo test --locked", self.text)

    def test_no_manifest_is_written_for_workflow_dispatch(self):
        generate = next(
            step for step in self.job_steps["publish"] if "Generate release files" in step_name(step)
        )
        run = step_run(generate) or ""
        self.assertIn("--no-latest-json", run)
        self.assertIn("sha256sum -c SHA256SUMS.txt", run)

    def test_the_secret_name_sets_are_identical_across_the_three_files(self):
        workflow_secrets = set(re.findall(r"secrets\.([A-Za-z_][A-Za-z0-9_]*)", self.text))
        self.assertEqual(workflow_secrets, SECRETS)

        example_keys = {
            match.group(1)
            for match in re.finditer(r"(?m)^([A-Z][A-Z0-9_]*)=", ENV_EXAMPLE.read_text(encoding="utf-8"))
        }
        self.assertEqual(example_keys, SECRETS, "packaging/release-secrets.env.example")
        for value in re.findall(r"(?m)^[A-Z][A-Z0-9_]*=(.*)$", ENV_EXAMPLE.read_text(encoding="utf-8")):
            self.assertEqual(value.strip(), "", "the example never carries a value")

        doc = RELEASING_DOC.read_text(encoding="utf-8")
        block = re.search(r"<!-- SECRETS-LIST-START -->(.*?)<!-- SECRETS-LIST-END -->", doc, re.S)
        self.assertIsNotNone(block, "docs/RELEASING.md has the secret-name block")
        documented = set(re.findall(r"`([A-Z][A-Z0-9_]*)`", block.group(1)))
        self.assertEqual(documented, SECRETS, "docs/RELEASING.md")

    def test_optional_apple_signing_path_is_guarded_and_complete(self):
        run_text = "\n".join(step_run(step) or "" for step in self.job_steps["build-macos"])
        self.assertIn("notarytool store-credentials", run_text)
        self.assertIn("--keychain", run_text)
        self.assertIn("REQUIRE_NOTARIZATION=1", run_text)
        self.assertIn("xcrun stapler validate", run_text)
        self.assertNotIn('echo "KP=$KP" >> "$GITHUB_ENV"', self.text)
        self.assertIn('echo "::add-mask::$KP"', self.text)

    def test_all_actions_are_sha_pinned(self):
        uses = re.findall(r"(?m)^\s*(?:-\s+)?uses:\s*(\S+)", self.text)
        self.assertGreater(len(uses), 8)
        for target in uses:
            self.assertRegex(
                target,
                r"^[^@]+@[0-9a-f]{40}$",
                f"workflow action is not pinned to a 40-char SHA: {target}",
            )

    def test_version_consistency_check_runs_on_push_with_tag(self):
        meta = next(
            step for step in self.job_steps["publish"] if "Compute release metadata" in step_name(step)
        )
        run = step_run(meta) or ""
        self.assertIn('python3 scripts/bump_version.py --check --tag "$REF_NAME"', run)


class SourceAuditTests(unittest.TestCase):
    """No release script invokes a forbidden tool or shells out with a string."""

    def test_release_scripts_do_not_use_forbidden_tools(self):
        no_package_scripts = [
            REPO_ROOT / "scripts" / "extract_changelog.py",
            REPO_ROOT / "scripts" / "generate_update_manifest.py",
            REPO_ROOT / "scripts" / "bump_version.py",
        ]
        all_scripts = [
            *no_package_scripts,
            REPO_ROOT / "scripts" / "package_linux.py",
            REPO_ROOT / "scripts" / "package_windows.py",
        ]
        for path in all_scripts:
            text = path.read_text(encoding="utf-8")
            self.assertNotIn("curl", text, path.name)
            self.assertNotIn("wget", text, path.name)
            self.assertNotIn("shell=True", text, path.name)
            self.assertNotIn("nsh update-manifest", text, path.name)
            for match in re.finditer(r"(?m)^\s*open\s+\S", text):
                self.fail(f"{path.name} opens something: {match.group(0)!r}")
        for path in no_package_scripts:
            self.assertNotIn("nsh package", path.read_text(encoding="utf-8"), path.name)

    def test_release_scripts_only_run_parse_safe_commands(self):
        text = (REPO_ROOT / "scripts" / "test_release_scripts.py").read_text(encoding="utf-8")
        # The suite itself is offline: actionlint is skipped unless a binary is
        # supplied, and nothing downloads from the internet.
        self.assertIn('["bash", "-n"]', text)
        self.assertNotIn("urllib" + ".request", text)


class ActionlintTests(unittest.TestCase):
    def test_release_workflow_is_actionlint_clean(self):
        binary = os.environ.get("ACTIONLINT_BIN", "") or shutil.which("actionlint")
        if not binary:
            self.skipTest("actionlint is not installed; set ACTIONLINT_BIN to run this check")
        result = subprocess.run(
            [str(binary), "-no-color", ".github/workflows/release.yml"],
            cwd=str(REPO_ROOT),
            capture_output=True,
            text=True,
            timeout=120,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout.strip(), "", "actionlint is silent on success")
        self.assertEqual(result.stderr.strip(), "", "actionlint is silent on success")


if __name__ == "__main__":
    unittest.main(verbosity=2)
