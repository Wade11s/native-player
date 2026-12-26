# Scenario — update check and release artifacts (P3.8, issue #32)

Automated headless only: no network, no browser, no clipboard, no real
`settings.json`, no window. Each row names the test that proves it.

## A. Version and manifest rules

| Scenario | Expected | Test |
| --- | --- | --- |
| `0.2.0` against `0.1.10` | newer | `cargo test` oracle `semver_compare_cases`; `src/features/updates/bridge.test.ts` |
| `1.0.0` against `0.99.99` | newer | same |
| `0.2.0-rc.1` against `0.2.0` | not newer | same |
| equal versions | not an update; "You have the latest version" | same + mounted manual check |
| `version` with a leading `v` | refused | oracle `latest_manifest_cases`, bridge test |
| `tag` whose stripped form differs from `version` | refused | oracle, bridge test |
| `http://` asset URL / uppercase or short `sha256` | refused | oracle, bridge test |
| extra/absent optional `notes` | accepted, ignored or empty | oracle + Rust manifest tests |

## B. Automatic check

| Scenario | Expected | Test |
| --- | --- | --- |
| `player/update_check` unset/false (default) | no fetch, no banner | `updateController.test.ts`, `Updates.test.tsx` |
| enabled and due, newer | non-modal banner; dialog stays closed | `Updates.test.tsx` |
| banner "View Update" | details dialog opens with notes and three buttons | `Updates.test.tsx` |
| enabled, not yet due (weekly) | no fetch | `updateController.test.ts` |
| a week later | fetch, `player/update_last_check` recorded | `updateController.test.ts`, `Updates.test.tsx` |
| clock set before `player/update_last_check` | due (upstream's rule) | `updateController.test.ts` |
| network error/timeout | no banner, no dialog, no `last_check` write, one log line | `updateController.test.ts`, `Updates.test.tsx` |
| version in `player/update_skipped` | no banner; `last_check` still recorded | `updateController.test.ts` |
| toggle turned off while fetching | stale answer dropped, nothing written | `updateController.test.ts` |
| `dispose()` | scheduled check cleared, no later fetch | `updateController.test.ts`, `Updates.test.tsx` |

## C. Manual check

| Scenario | Expected | Test |
| --- | --- | --- |
| menu item label | exactly `Check for Updates…`; disabled while checking | `updateController.test.ts` |
| menu placement | immediately before Settings… | `updateController.test.ts` |
| no newer version | "You have the latest version" | `Updates.test.tsx` |
| newer version | notes excerpt, informative "You have X.", version | `Updates.test.tsx` + oracle manual buckets |
| Open Download Page | browser port receives the release page URL; dialog closes | `updateController.test.ts`, `Updates.test.tsx` |
| Later | no URL, no settings write | `updateController.test.ts`, `Updates.test.tsx` |
| Skip This Version | `player/update_skipped` = offered version; banner hidden | `updateController.test.ts`, `Updates.test.tsx` |
| skipped version, manual check | dialog still shown | `updateController.test.ts`, `Updates.test.tsx`, oracle 24 cases |
| network error/timeout | "Couldn't check for updates" + sanitized reason | `updateController.test.ts`, `Updates.test.tsx` |
| two overlapping checks | the newer response wins; the stale one is ignored | `updateController.test.ts`, `Updates.test.tsx` |
| fetch timeout | `AbortSignal` aborted, timer cleared | `fetcher.test.ts` |

## D. Settings

| Scenario | Expected | Test |
| --- | --- | --- |
| switch on/off | `player/update_check` true/false; off clears the timer | `Updates.test.tsx`, `updateController.test.ts` |
| interval Monthly | `player/update_check_interval` persists `"monthly"` | `Updates.test.tsx` |
| schema | five keys validate; `player/update_last_check` is non-negative; interval is one of three | `cargo test` settings schema tests |

## E. Release artifacts

| Scenario | Expected | Test |
| --- | --- | --- |
| changelog section extraction | exact heading; `0.1.0` not `0.1.0-rc.1`; missing is zero bytes | `scripts/test_release_scripts.py` |
| `SHA256SUMS.txt` | `shasum -a 256 -c` passes; a corrupted DMG fails | `scripts/test_release_scripts.py` |
| stable tag | `latest.json` + `SHA256SUMS.txt` | `scripts/test_release_scripts.py` |
| prerelease tag | `SHA256SUMS.txt`, no `latest.json`, GitHub prerelease | Python test + workflow static test |
| `workflow_dispatch` dry run | ad-hoc DMG + sums artifact, no manifest, no release | workflow static test (real dispatch deferred) |
| tag without secrets | `release` fails before publishing | workflow static test |
| workflow syntax | every `run:` block parses with `bash -n`; `actionlint` clean | Python static tests + `actionlint` |
| secret names | workflow = `packaging/release-secrets.env.example` = `docs/RELEASING.md` | Python test |

## F. Out of scope here

- Real network fetches, real browser opens, keychain mutations, `gh release`
  and `workflow_dispatch` — performed only by the orchestrator/cloud after
  merge, never locally.
- Native screenshots — deferred by the owner's headless-only policy.
