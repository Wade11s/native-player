# ADR 0003 — Update strategy: a release-page check, not self-replacement

- **Status:** accepted
- **Date:** 2025-12-26
- **Issue:** [#32](https://github.com/Wade11s/native-player/issues/32) (`P3.8`, update mechanism and Release CI)
- **Supersedes:** none
- **Related:** ADR [`0027`](0027-macos-packaging-and-signing.md) (packaging and signing),
  [`docs/RELEASING.md`](../RELEASING.md) (maintainer guide)

## 1. Context

Issue #32 asks for an update mechanism and a GitHub Release workflow, and lets
the implementer choose between three shapes:

- **Option A** — NSH's `nsh/updater`: check a manifest, download an archive,
  replace the app and restart;
- **Option B** — a safe download-page flow: check a small `latest.json`, show
  what is new, and open the GitHub release page in the browser;
- **Option C** — a gated hybrid of the two.

The decision is constrained by this app's architecture and by the issue itself:

1. `ext/player-core` is an **nshm**: the engine's libmpv sessions, the render
   pipeline, the playlist codec and the settings store are Rust binaries in
   the app bundle, not TSX. An update that carries a fix in any of them must
   deliver a new **app binary**, not only new app code.
2. The issue forbids silently replacing an app with a differently signed
   binary: "ad-hoc signed builds must not silently self-replace with
   differently signed binaries", and a full binary replacement requires
   Developer ID signing consistency between the running app and the
   replacement.
3. The project has no update server and no release key infrastructure. The
   owner's policy is to implement everything that does not need an external
   credential and to document the credential-gated rest honestly
   (`AGENTS.md` §3.4).
4. Release artifacts are Developer ID signed and notarized, or ad-hoc for
   local testing/dry runs, where a quarantined ad-hoc app is not accepted by
   Gatekeeper (ADR `0027`).

## 2. What NSH's `nsh/updater` actually provides (verified against 0.10.1 docs)

The findings below are quoted from the official 0.10.1 documentation cached in
this repository's task context (`app-updates.md`, `nsh-updater.md`,
`signed-packages.md`, `packaging.md`). Line numbers refer to those files.

### 2.1 The OTA path delivers TSX, not native code

`nsh-updater.md` `## OTA updates` (lines 179–184): "OTA (over-the-air)
updates deliver a packaged app's TSX as a signed package (`nsh publish`)
instead of a new app." `signed-packages.md` line 13: "A package holds TSX. The
host app's Rust code (an app written in Rust, its crates' components, modules
and classes) …". `nsh-updater.md` lines 190–193 add that `checkForPackage`
offers a package only when "its runtime, the Rust nshm it links and its
runtime parts meet what the manifest's entry says the package needs".

Consequence: OTA packages can carry `src/features/**` changes, but never a new
`player-core` binary. Every libmpv, renderer, codec or settings-schema fix
needs a new `.app`, so an OTA-only mechanism cannot be this app's update story.

### 2.2 Trust is bound to the manifest, not to the installed app's Team ID

`app-updates.md` `## What is checked` (lines 137–139): "The new app: one
runnable app (its executable, and on macOS its code signature). Its id and
executable name may differ from the installed app's, so an update can rename
the app or move it to a new id: the manifest's signature is what binds an
update to the app. Apps sharing a signing key install whatever their
`"updater"` source serves."

`nsh-updater.md` `## installAndRestart` (lines 146–152): "NSH unpacks the
archive next to the app and checks that it contains one runnable app. On macOS
it also checks the code signature. The app can change its ID and name."

Consequence: NSH validates that the replacement **is** signed, not that it is
signed by the **same Apple Team ID** as the running app. An ad-hoc build, or a
Developer ID build, could be replaced by a binary signed by another team if the
manifest source served one — exactly what issue #32 forbids.

### 2.3 No staged-bundle hook before install

`nsh-updater.md` `## downloadUpdate` (lines 108–127) downloads and verifies
into "the app's data directory" and reports progress; it returns no path.
`installAndRestart` (lines 146–152) then unpacks and installs internally. The
JS API surface has no documented callback or return value that exposes the
staged `.app` for our own `codesign -dvv` Team ID comparison before the
replacement happens.

Consequence: enforcing Team ID equality with NSH alone would need an
undocumented hook or a second, native download-and-verify installer of our own.

### 2.4 Signing and manifest prerequisites

- `nsh-updater.md` `## nsh.json` table, line 364: `publicKey` is "Required
  with `url` and `channels`"; the `github` row (line 362) says the manifest is
  "the asset `latest.json` of its latest release. Drafts and prereleases are
  skipped". So `"updater": { "github": "owner/repo" }` **without** `publicKey`
  accepts an unsigned manifest (`app-updates.md` line 133: "The manifest's
  signature, when there is a `publicKey`").
- `app-updates.md` lines 145–148: after Developer ID signing and
  notarization, the app must be "archive[d] … again under the same name
  (`tar -czf … .app`) before `nsh update-manifest`", because `nsh package`
  archived the earlier ad-hoc signature. The release pipeline would have to
  re-archive the notarized bundle.
- `nsh update-manifest` writes an asset named `latest.json` (plus
  `latest.json.sig` with `--key`) — `nsh-updater.md` lines 369–370.

Consequence: a safe Option A needs a generated Ed25519 key pair whose secret is
provisioned in release CI (external credential), the re-archive step, and a
Team ID enforcement path pre-install.

## 3. Decision

**Option B** for v1, with no `nsh/updater` configuration at all:

1. The app fetches
   `https://github.com/Wade11s/native-player/releases/latest/download/latest.json`
   with `fetch` and an `AbortController` 15 s timeout (`src/features/updates/fetcher.ts`).
2. `player-core`'s `Updates` nshm validates the document and compares versions
   with the `semver` crate's **precedence** rule; the app never compares
   version strings itself.
3. An automatic check (opt-in, default off, first run 5 s after startup,
   throttled by `daily`/`weekly`/`monthly`) shows a **non-modal banner**.
4. "Check for Updates…" in the App menu always checks (ignoring the toggle,
   the interval and the skipped version) and shows the themed dialog.
5. The offer's buttons are **Open Download Page**, **Later** and **Skip This
   Version**. "Open Download Page" opens the GitHub **release page** in the
   browser through NSH's `openUrl`; the user downloads the DMG and drags the
   app out. The app never downloads, unpacks, installs or restarts itself.
6. `nsh.json` is **unchanged** (`0` diff): no `"updater"` key, no key pair, no
   `capabilities` addition. `release.yml` never runs `nsh update-manifest`.

That gives every acceptance criterion in issue #32 without any of Option A's
risks:

| Requirement | How Option B satisfies it |
| --- | --- |
| Check for a newer release | `latest.json` at a stable HTTPS URL, SemVer precedence |
| Manual + automatic checks | Menu item and opt-in startup check, separate policies |
| Skip a version | `player/update_skipped`; automatic check suppresses it, manual check still offers it |
| Never silently self-replace | No installer at all; the browser + Gatekeeper install it |
| Ad-hoc builds behave the same | The flow never inspects the running build's signature |
| Testable headless | fetch/ports injected; the policy is pure Rust; the oracle replays it |
| No external credentials needed to ship the code | Only the signed release path needs Apple secrets |

## 4. Manifest schema

`latest.json` (the update check's only network document; written by
`scripts/generate_update_manifest.py`):

| Field | Rule |
| --- | --- |
| `version` | bare strict SemVer (`0.2.0`, `0.2.0-rc.1`); no leading `v`, no leading zeroes |
| `tag` | the git tag; `strip_v(tag) == version` (a `v` is stripped only before a digit) |
| `notes_url` | non-empty string; the **GitHub release page** URL (`https://github.com/<owner>/<repo>/releases/tag/<tag>`), which "Open Download Page" opens |
| `notes` | optional string: the changelog section, so the dialog has an excerpt without a second request |
| `macos_arm64.url` | `https://` URL of the DMG |
| `macos_arm64.sha256` | exactly 64 lowercase hex characters |

Validation (`ext/player-core/src/updates/manifest.rs`) is strict: a non-object,
a mismatched tag, an `http` URL or an uppercase/short digest is an error, and
the manual check shows it politely. Unknown keys are ignored so the manifest can
grow (another architecture, a signature) without breaking older apps. The
`notes_url` being the release page (not the DMG) is deliberate: it is what the
browser opens, and it preserves the normal Gatekeeper download flow.

Only a **stable** tag publishes `latest.json`. A prerelease tag
(`v0.2.0-rc.1`) produces `SHA256SUMS.txt`, a GitHub prerelease and **no**
manifest, so a release candidate can never replace the stable channel; the
client additionally refuses a prerelease manifest without the dev opt-in
(`player/update_check_dev`).

## 5. Settings and policy

The five upstream GridPlayer keys are validated by `settings/schema.rs` and
persisted through the existing `SettingsStore` (#15):

| Key | Default | Kind |
| --- | --- | --- |
| `player/update_check` | `false` | bool (opt-in, upstream's default) |
| `player/update_check_dev` | `false` | bool (include dev builds) |
| `player/update_check_interval` | `"weekly"` | enum `daily` \| `weekly` \| `monthly` |
| `player/update_last_check` | `0.0` | float, Unix seconds, `0..=1e12` |
| `player/update_skipped` | `""` | text (the skipped version) |

Rules (all pure functions in `ext/player-core/src/updates/policy.rs`, all
replayed by the golden oracle):

- the automatic check runs only when `player/update_check` is on **and**
  `is_due` says so (never checked, interval elapsed, or the clock went
  backwards — upstream's rule);
- a success always records `player/update_last_check`; a **failure records
  nothing** and shows nothing (log line only), so the next start retries;
- a skipped version is logged and not offered automatically; the manual check
  always offers it;
- the manual check asks for dev builds only when **both** toggles are on
  (`update_check && update_check_dev`);
- the automatic check's own dev flag is `player/update_check_dev`.

There is no `"never"` interval value: turning `player/update_check` off is the
"never" setting, which matches upstream's enum and keeps one source of truth.

## 6. Release workflow and the `latest.json` collision

`.github/workflows/release.yml` has two jobs:

- **`build`** (read-only): install pinned NSH 0.10.1, fetch and audit the pinned
  MPVKit libmpv, run `nsh check`/`build`/`test` and
  `cargo test --locked` in `ext/player-core`, run the 45 packaging helper tests,
  then — on `workflow_dispatch`, or a tag without release secrets — package an
  **ad-hoc** app (`SIGN_IDENTITY="-"`, `REQUIRE_NOTARIZATION=0`), write
  `SHA256SUMS.txt` with no manifest, verify it with `shasum -a 256 -c`, and
  upload the DMG and sums as a workflow artifact.
- **`release`** (only on a `v*` tag, `contents: write`): require all six
  signing/notarization secrets (a missing one fails before anything is
  published), import the Developer ID certificate into an ephemeral keychain,
  store the App Store Connect key as a keychain profile, package with
  `REQUIRE_NOTARIZATION=1`, verify the signature and the stapled ticket, write
  `SHA256SUMS.txt` and (stable tags only) `latest.json`, then create or update
  the GitHub Release with `gh`. A final `if: always()` step deletes the keychain
  and the temporary credential files.

`nsh/updater`'s `nsh update-manifest` also writes a `latest.json` asset. Because
this project sets no `"updater"` key and the workflow never invokes that
command, the name belongs exclusively to this check: no collision, no
`publicKey` secret, no OTA keys. **Future rule:** if Option A is ever enabled
alongside, the two manifests must use distinct asset names (for example NSH's
`latest.json` and this check's `nativeplayer-latest.json`) or a channel — never
the same name.

### Capabilities

`nsh.json` declares no `capabilities` key, so the app is not restricted and
`fetch` reaches GitHub without a grant. If a later change declares
capabilities, it must add a `network` grant for `github.com` (and the release
CDN host it redirects to, `objects.githubusercontent.com`) or the check will be
refused by the platform. This ADR does not add a `capabilities` key, because
declaring one restricts the whole app.

## 7. Why not Option C now

A gated hybrid would add, without enabling anything Option B lacks:

1. an Ed25519 release key pair (`nsh keygen`) with the secret provisioned as a
   CI secret — an external credential this run does not have;
2. the re-archive step after notarization (`tar -czf … .app`) so the archive
   carries the Developer ID signature, not `nsh package`'s earlier ad-hoc one;
3. a Team ID equality check on the staged bundle before installing, which NSH's
   documented API does not expose (§2.3), so it would need our own native
   installer path or a new upstream hook;
4. a channel/manifest naming scheme that cannot collide with this check's
   `latest.json`;
5. a policy decision for ad-hoc builds, which must never self-replace at all.

Those are the preconditions for revisiting Option A; until they hold, Option B
is the only shape that cannot replace a binary with a differently signed one.

## 8. Verification

Run locally (pure headless / pure CLI; no network in tests, no browser, no
keychain):

- `cargo test --locked` in `ext/player-core`, including the committed golden
  oracle (`tests/fixtures/update/update_oracle.json`, SHA-256
  `23931cc88ed317c2f40f6062395b59f484d14e993e968beb9a0b3ddcf0bd4d04`, 753 cases
  in 11 buckets) replayed against the production transitions;
- `nsh check`, `nsh build`, two full pure-headless `nsh test` runs;
- `python3 scripts/test_release_scripts.py` (changelog extraction, manifest
  generation, `shasum -a 256 -c` on temporary fake DMGs, and static checks of
  `release.yml`, including `bash -n` of every `run:` block and the secret-name
  set equality with `packaging/release-secrets.env.example` and
  `docs/RELEASING.md`);
- `actionlint` over `.github/workflows/release.yml`.

Deferred to real cloud/credentialed runs (see `docs/RELEASING.md`):

- the `workflow_dispatch` ad-hoc dry run on GitHub Actions
  (`gh workflow run release.yml --ref main` once this file is on `main`) and
  its artifact;
- a real tag release with the six maintainer secrets, Developer ID signing,
  Apple notarization, stapling and the GitHub Release assets;
- the windowed banner/dialog screenshots (native screenshots are deferred by
  the owner's policy, `AGENTS.md` §4).

At PR time none of those are run yet; this ADR does not claim they were.

## 9. Consequences

- The app has one update UX for ad-hoc and Developer ID builds: a banner or a
  dialog, and a browser page. Users keep Gatekeeper's normal protection.
- An update that changes Rust needs no special path: the release page's DMG is
  the whole app.
- The manifest, the release job and the client share one schema, pinned by a
  Rust parser and a Python generator test.
- Enabling automatic self-replacement later is a deliberate, gated change with
  the prerequisites in §7 — not a configuration toggle.
