# Release secrets (GitHub Actions)

This file is the **template** for the six repository secrets
`.github/workflows/release.yml` reads when a `v*` tag is pushed. It lives in
`packaging/` next to the packaging scripts because it belongs to the signing
half of the release, not to the app. It is a template: the real values are
never committed, never echoed and never passed on a command line.

Two values are base64 of a binary file, because GitHub secrets are text:

| Secret | What it holds | How to produce it |
| --- | --- | --- |
| `MACOS_CERTIFICATE_P12` | The Developer ID Application certificate and its private key, base64-encoded `.p12` | Keychain Access → export the identity as `.p12`, then `base64 -i cert.p12 -o cert.p12.b64` |
| `MACOS_CERTIFICATE_PASSWORD` | The `.p12` export password | Chosen when exporting; never reused elsewhere |
| `MACOS_SIGN_IDENTITY` | The full identity string `codesign` signs with | `security find-identity -v -p codesigning` prints `Developer ID Application: Name (TEAMID)` |
| `ASC_KEY_P8` | The App Store Connect API key, base64-encoded `.p8` | App Store Connect → Users and Access → Integrations → App Store Connect API → download the key once |
| `ASC_KEY_ID` | That key's Key ID | Shown next to the key in App Store Connect |
| `ASC_ISSUER_ID` | The issuer UUID | Shown on the same App Store Connect API page |

Exact secret names, for the workflow and documentation cross-checks:

<!-- SECRETS-LIST-START -->
- `MACOS_CERTIFICATE_P12`
- `MACOS_CERTIFICATE_PASSWORD`
- `MACOS_SIGN_IDENTITY`
- `ASC_KEY_P8`
- `ASC_KEY_ID`
- `ASC_ISSUER_ID`
<!-- SECRETS-LIST-END -->

The workflow never writes these into the repository: it writes the `.p12` and
`.p8` to `$RUNNER_TEMP` with mode `0600`, imports the certificate into a
temporary keychain, stores the notarization credentials in a keychain profile
(`xcrun notarytool store-credentials`), and a final `if: always()` step deletes
the keychain and the files. `set +x` is active in every step that touches a
secret, and the `macos_packaging.py` helper never prints environment values.

## Configuring them (maintainer, once per repository)

Use a file, so a value never lands in shell history:

```sh
gh secret set MACOS_CERTIFICATE_P12 < cert.p12.b64
gh secret set MACOS_CERTIFICATE_PASSWORD < cert-password.txt
gh secret set MACOS_SIGN_IDENTITY < sign-identity.txt
gh secret set ASC_KEY_P8 < AuthKey_KEYID.p8.b64
gh secret set ASC_KEY_ID < key-id.txt
gh secret set ASC_ISSUER_ID < issuer-id.txt
rm -f cert.p12.b64 cert-password.txt sign-identity.txt AuthKey_KEYID.p8.b64 key-id.txt issuer-id.txt
```

`gh secret set` reads the value from standard input; pass a file with `<` and
delete it afterwards. Do not paste a certificate, a password or a key into an
issue, a PR, a CI log or a commit — GitHub masks secret values in logs, but a
committed file is not masked anywhere.

## What runs when

| Trigger | Job | Result |
| --- | --- | --- |
| `workflow_dispatch` (Actions → release → Run workflow) | `build` | Ad-hoc (`SIGN_IDENTITY=-`, `REQUIRE_NOTARIZATION=0`) `.app` + DMG, `SHA256SUMS.txt`, uploaded as the `nativeplayer-adhoc-<run>` workflow artifact. No release, no `latest.json`, no secrets touched. |
| Push of a `v*` tag **with** the six secrets | `build` then `release` | Developer ID signed, notarized, stapled DMG; `SHA256SUMS.txt`; `latest.json` for a stable tag (prerelease tags get a GitHub prerelease and **no** `latest.json`); a GitHub Release with the DMG, the sums and (stable only) the manifest. |
| Push of a `v*` tag **without** the secrets | `build` then `release` | `build` still proves check/build/test and produces the ad-hoc artifact; `release` fails its first guard with `Tag release requires maintainer signing/notarization secrets` and publishes nothing. |

## Publishing a release (maintainer)

1. Confirm `nsh.json` `"version"` matches the tag and `CHANGELOG.md` has the
   section (`python3 scripts/extract_changelog.py 0.2.0` prints it; an empty
   section makes the workflow fall back to `--generate-notes`).
2. Run the dry run first and check the artifact:
   `gh workflow run release.yml --ref main`, then
   `gh run watch`, then download `nativeplayer-adhoc-<run>` and verify
   `(cd dist && shasum -a 256 -c SHA256SUMS.txt)`.
3. Tag and push: `git tag -a v0.2.0 -m "NativePlayer 0.2.0" && git push origin v0.2.0`.
4. Watch the `release` job. It logs the exact packaging, signing, notarization
   and `spctl` lines (`scripts/package_macos.sh` reads `SIGN_IDENTITY`,
   `NOTARYTOOL_PROFILE` and `REQUIRE_NOTARIZATION=1`).
5. Verify the published release:
   - `shasum -a 256 -c SHA256SUMS.txt` inside the downloaded folder;
   - `codesign --verify --deep --strict --verbose=2 NativePlayer.app`;
   - `spctl -a -vv -t exec NativePlayer.app` reports `accepted` with source
     `Notarized Developer ID`;
   - `xcrun stapler validate NativePlayer-0.2.0-arm64.dmg` succeeds;
   - for a stable tag, `latest.json` is attached and its `macos_arm64.sha256`
     equals the DMG's SHA-256; for a prerelease tag it is **absent** and the
     release is marked prerelease.

## Verifying the update path (maintainer)

The in-app check reads
`https://github.com/Wade11s/native-player/releases/latest/download/latest.json`.
After a stable release, run a build of the previous version, open
Settings → Updates, press **Check for Updates…**, and confirm the dialog names
the new version and **Open Download Page** opens the GitHub release page
(the app never opens the DMG directly, and never installs anything itself).

To test an unreleased manifest shape safely, run against a fork's tag
`v0.0.0-test.1` (prerelease): the release job must mark the GitHub release
prerelease, attach the DMG and `SHA256SUMS.txt`, and **not** attach
`latest.json`.

## Why the manifest is published only for stable tags

`nsh/updater`'s own `nsh update-manifest` writes an asset also named
`latest.json`. This project does **not** use `nsh/updater` (ADR `0003`), so
the name is free for the in-app check's manifest — but a prerelease must never
overwrite it, or every user would be offered a release candidate. The
generator enforces that (`scripts/generate_update_manifest.py` skips the
manifest for a prerelease tag), and `.github/workflows/release.yml` attaches
it only on the stable path.
