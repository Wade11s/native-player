# Releasing NativePlayer

NativePlayer releases are built and published on GitHub Releases by
`.github/workflows/release.yml` for **macOS (`arm64`)**, **Linux (`x86_64`)**,
and **Windows (`x86_64`)**.

By default, releases run in **ad-hoc / unsigned** mode with zero external
credentials required. If the six Apple Developer ID and notarization secrets
are configured, the macOS job automatically upgrades to Developer ID signing
and Apple notarization.

## Artifacts per release

| Platform | Artifacts | libmpv handling |
| --- | --- | --- |
| macOS (`arm64`) | `NativePlayer-<ver>-arm64.dmg` | Bundled `Contents/Frameworks/libmpv.2.dylib` from pinned `packaging/mpvkit.lock.json` |
| Linux (`x86_64`) | `NativePlayer-<ver>-linux-x86_64.tar.gz`, `.deb`, `.AppImage` | Loaded dynamically from system `libmpv2` (`libmpv.so.2`) or adjacent `libmpv.so.2` |
| Windows (`x86_64`) | `NativePlayer-<ver>-windows-x86_64.zip` | Bundled `libmpv-2.dll` beside `NativePlayer.exe` from pinned `packaging/mpv-windows.lock.json` |
| Checksums & manifest | `SHA256SUMS.txt` (all releases), `latest.json` (stable tags only) | Verified with `sha256sum -c SHA256SUMS.txt` |

## What runs when

| Trigger | Jobs | Result |
| --- | --- | --- |
| `workflow_dispatch` (Actions → release → Run workflow) | `build-macos`, `build-linux`, `build-windows`, `publish` | Builds and verifies all 3 platforms (ad-hoc/unsigned), generates `SHA256SUMS.txt` (no `latest.json`), and uploads the combined `nativeplayer-bundle-<tag>` workflow artifact. No GitHub Release is published. |
| Push of a `v*` prerelease tag (e.g. `v0.1.0-rc.1`) | `build-macos`, `build-linux`, `build-windows`, `publish` | Publishes a **GitHub Prerelease** with all 5 platform packages and `SHA256SUMS.txt` (no `latest.json`, so stable update checks are never affected). |
| Push of a `v*` stable tag (e.g. `v0.1.0`) | `build-macos`, `build-linux`, `build-windows`, `publish` | Publishes a **GitHub Release** with all 5 platform packages, `SHA256SUMS.txt`, and multi-platform `latest.json` (`macos_arm64`, `linux_x86_64`, `windows_x86_64`). |

## Cutting a release (maintainer)

1. Bump the version consistently across `nsh.json`, `ext/player-core/Cargo.toml`, and `src/features/shell/appInfo.ts`:
   ```sh
   python3 scripts/bump_version.py 0.1.0-rc.1
   python3 scripts/bump_version.py --check --tag v0.1.0-rc.1
   ```
2. Update `CHANGELOG.md` with the matching version section (`python3 scripts/extract_changelog.py 0.1.0-rc.1` previews it; an empty section falls back to GitHub generated notes).
3. Run a dry run first on `main`:
   ```sh
   gh workflow run release.yml --ref main
   ```
4. Tag and push:
   ```sh
   git tag -a v0.1.0-rc.1 -m "NativePlayer 0.1.0-rc.1"
   git push origin v0.1.0-rc.1
   ```

## Optional Apple Developer ID signing and notarization secrets

When all six secrets below are configured in GitHub Actions repository secrets,
`build-macos` signs with Developer ID, notarizes via `notarytool`, staples the
DMG, and cleans up the ephemeral keychain in an `if: always()` step:

<!-- SECRETS-LIST-START -->
- `MACOS_CERTIFICATE_P12`
- `MACOS_CERTIFICATE_PASSWORD`
- `MACOS_SIGN_IDENTITY`
- `ASC_KEY_P8`
- `ASC_KEY_ID`
- `ASC_ISSUER_ID`
<!-- SECRETS-LIST-END -->

```sh
gh secret set MACOS_CERTIFICATE_P12 < cert.p12.b64
gh secret set MACOS_CERTIFICATE_PASSWORD < cert-password.txt
gh secret set MACOS_SIGN_IDENTITY < sign-identity.txt
gh secret set ASC_KEY_P8 < AuthKey_KEYID.p8.b64
gh secret set ASC_KEY_ID < key-id.txt
gh secret set ASC_ISSUER_ID < issuer-id.txt
rm -f cert.p12.b64 cert-password.txt sign-identity.txt AuthKey_KEYID.p8.b64 key-id.txt issuer-id.txt
```
