# 0026 — Diagnostics: the Checkup screen, the rotating file log and the support bundle

**Status:** accepted (P3.6, issue #30).

**Builds on** ADR [`0003`](0003-libmpv-dynamic-loading.md) *(the loader whose
search order the library row reports)*, ADR
[`0006`](0006-macos-video-pipeline.md) (the software renderer whose pixel format
the filters row must agree with), ADR
[`0012`](0012-settings-overrides-and-persistence.md) (the settings store the
storage row and the `logging/log_level` key use), ADR
[`0016`](0016-snapshot-capture-and-naming.md) (the private-pasteboard rule this
screen reuses) and ADR [`0023`](0023-hardware-decoding-path.md) (the decoder
whose engaged mode the VideoToolbox row reports).

**Measured on:** Apple M2 (8 cores, 16 GB), macOS 27.3 (build 26C62), Homebrew
libmpv `0.42.0` (runtime: FFmpeg 9.1, client API 2.6), ffmpeg 9.1, pinned NSH
0.10.1.

**Evidence:** `docs/spike/p3.6-diagnostics-verification.md` (commands, logs and
the numbers quoted below), `ext/player-core/tests/fixtures/diagnostics/` (the
640-case upstream oracle and the one-second clip, byte-identical/self-generated),
`ext/player-core/tests/diagnostics_*.rs` (the Rust half),
`src/features/diagnostics/*.test.ts(x)` (the screen).

## 1. Context

Upstream GridPlayer answers "why did it not play?" with a **Checkup** dialog
(`gridplayer/utils/checkup.py`, `dialogs/checkup.py`, `main/self_check.py`) that
walks ordered steps, shows a status per step, prints a pasteable report, and
reports what its libmpv build can do (`mpv_player/abilities.py`). It logs to a
rotating file (`utils/log_config.py`) and can print a `--self-check` report.

Issue #30 asks for the same three things here, macOS-scoped:

1. a Checkup view with **background** checks, progressive rows, a summary line
   and a progress clock;
2. a **file log** under the data directory, rotating, plus a panic record;
3. a **support bundle** (`.zip`) with the report, settings, the last logs and —
   only on request — the playlist, and a "Copy Report" that really copies.

What it must **not** do: touch the network, the user's clipboard in a test,
launch Finder or a save panel from a test, or block a frame while a check runs.

## 2. Decisions

### 2.1 Two halves: pure rules (oracle-replayed) and isolated probes

`ext/player-core/src/diagnostics/checkup.rs` is the pure half — statuses, tags,
`report_text`, `elapsed_text`, `summary_line`, the crash text, the guarded-run
boundary, the decoded verdict, `names_under`, `Abilities` and the lib-problem
table. It is a byte-for-byte port of upstream's five modules with **no I/O**, so
the committed oracle (`tests/fixtures/diagnostics/checkup_oracle.json`, SHA-256
`e18ed6f5…1072`, 640 cases across 9 buckets) replays against the **production**
functions — the bridge calls the same ones, so a rule cannot be right in the
test and different on screen. The replay's `non_vacuity` object is recomputed
from the entries themselves, and every `match` over an oracle string ends in
`panic!`: nothing is skipped silently.

`probe.rs` is the measured half. Every libmpv probe opens its **own** throwaway
handle (`vo=null`, `ao=null`, `mute=yes`, `config=no`, `load-scripts=no`,
`idle=yes`) inside the production function and closes only that handle. No probe
reads `mpv.conf`, opens an audio device, shows a window or touches the app's
sessions or the global engine.

Two facts only the shell knows travel in as arguments, so they agree by
construction: the **data directory** (`process.dataDir`, passed to every probe)
and the **displays** (`nsh/desktop`'s `displays()`, passed as JSON).

### 2.2 Capabilities come from `option-info`, not from log scraping

Upstream reads libmpv's filter/GPU-context lists out of **log messages**
(`vf set lavfi=[help]`, `gpu-context=help`, a `print-text` sentinel). The
`ffi` layer here exposes no `mpv_request_log_messages` (and `src/ffi/` is
0-diff), so this build asks the same question through properties, which is
strictly better: no callback, no sentinel, no 2-second wait, and no `vo` needed.

Measured on this Mac (evidence in the spike):

| what | how | result |
|---|---|---|
| filters | `option-info/vf` + `option-info/af` `choices` | 388 names, includes `hflip`, `vflip`, `transpose`, `yadif`, `bwdif`, `firequalizer`, `volume`; **no** `sofalizer` (this Homebrew build has none — the row says so) |
| demuxers | `demuxer-lavf-list` (a CSV string) | 371 names |
| GPU contexts | `option-info/gpu-context` `choices` | `auto, macvk, displayvk` |
| zimg | `option-info/zimg-scaler` readable | present → software format **`bgra`** |
| software format | `render::pixels::software_format(has_zimg)` (the renderer's own rule) | `bgra`; asserted equal to the renderer's value in `cargo test` |

The `Abilities` pure methods are still replayed against the oracle (54 cases),
and the live set feeds `view_playback::deinterlace::unavailable_modes`, so the
Filters row can name the deinterlace modes this build cannot serve.

### 2.3 The debug-log setting is upstream's own key

Upstream has `logging/log_level` — a `ComboField` over an **int** choice
(`None`, Critical, Error, Warning, Info, Debug → 51, 50, 40, 30, 20, 10, default
**30**/Warning) — plus `logging/log_limit*` for the file handler. Rather than
inventing a `player/debug_logging`, this ADR reuses the upstream key, added to
`schema.rs` as **two lines**: one `APP_DEFAULTS` entry (`30`) and one
`constrained_kind` entry (`Kind::IntChoice(vec![51, 50, 40, 30, 20, 10])`).
Nothing else in the schema changed (0 deletions), and the existing importer and
`.gpls` precedence see it for free.

The checkbox-shaped surface the first phase needs is `Diagnostics.setDebugLogging
(bool)` → `log::set_max_level(Debug | Info)`; the full combo is issue #28's.

### 2.4 The log: one line per record, rotated at 10 MB, redacted, never fatal

`${dataDir}/logs/nativeplayer.log`, one record per line:

```
2026-12-26T01:30:00.123Z [INFO] [diagnostics] NativePlayer 0.1.0 (NSH 0.10.1) starting
```

- **UTC, hand-formatted** (`format_timestamp_utc`, Hinnant's `civil_from_days`)
  — no date crate is added for one format, and the conversion is pure so it is
  unit-tested against fixed instants (`1970-01-01T00:00:00.000Z`,
  `2024-02-29`, `2024-12-31T23:59:59.999Z`).
- **rotation**: past `LOG_MAX_BYTES` (10 MB) `nativeplayer.log` → `.1`, `.1` →
  `.2`, …, keeping `LOG_KEEP_ROTATED` (3) files. The only paths the writer ever
  renames or removes are built from `LOG_FILE_NAME` inside its own `logs`
  directory, so no caller can point it at a user file.
- **redaction** happens in `format_log_line`, before the write: `token=`,
  `password:`, `api_key=`, `authorization:`, `client_secret`, `credential`,
  `secret`, `Bearer <t>` and quoted JSON values become `<redacted>`. The rule is
  deliberately blunt (losing a diagnostic tail beats publishing a token); a test
  proves `token=zzTop1` and `Bearer secretvalue` never reach the file.
- **never fatal**: `log::Log::log` returns `()`, so a missing directory, a full
  disk or a poisoned mutex (recovered with `into_inner`) loses a line, never the
  app. A test deletes the log directory and logs again.
- **idempotent install**: `log::set_logger` may only be called once per process,
  so `init_file_logging` is a `Once` + `OnceLock<FileLogger>` and answers
  `Initialized` the first time, `AlreadyInitialized` afterwards (a hot reload or
  a second window must not fail). Proved in a dedicated test binary, because the
  logger is process-global.
- **panic hook**: `install_panic_hook(logs_dir)` returns a guard; the hook
  appends one line to `${logsDir}/panic.log` (`timestamp [PANIC] [thread]
  payload (at file:line)`, redacted) and then calls the hook that was installed
  before it — the default stderr output and `cargo test`'s panic message still
  happen. Dropping the guard takes *our* hook out and puts the previous one back;
  a test proves a later panic reaches the restored hook and writes no second
  record.

### 2.5 The support bundle: three logs, redacted settings, opt-in playlist

`build_support_bundle(dest, data_dir, options)` writes, in this order:

| entry | when | why |
|---|---|---|
| `report.txt` | always | the Checkup report, byte-identical to the copy button's text |
| `settings.json` | when `${dataDir}/settings.json` exists | pretty-printed with credential-shaped values → `<redacted>`; the file itself is never modified |
| `nativeplayer.log`, `.1`, `.2` | up to **3** of the log family, newest first | the issue's "last 3 log files"; `.3` is deliberately out (`MAX_LOG_FILES = 3`, proved with 4 files present) |
| `panic.log` | when present | the crash record a report is most likely about |
| `playlist.gpls` | **only** when the user ticks the box | it carries the user's own paths |

- **atomic**: the zip is written to a sibling `…​.partial-<pid>` file and renamed
  only after `finish()`, so a failed export (a missing parent, a directory in the
  way, a full disk) leaves **no** `.zip` and no partial file — the one file the
  code removes is the partial it just created.
- **pure Rust deflate**: `zip` with `default-features = false, features =
  ["deflate"]` (no bzip2/zstd/AES crates). `Cargo.lock` gains only that tree
  (`zip`, `zopfli`, `arbitrary`, `derive_arbitrary`) and **no existing package
  version changes**.
- **three readers agree**: every test archive is read by Rust's `ZipArchive`
  (CRC-checked), by `/usr/bin/python3`'s `zipfile.testzip()` and by
  `/usr/bin/unzip -t`; `unzip -l` lists the same entries. Archive Utility is a
  GUI app and is **not** launched (see §5).
- **privacy, proved by content**: a playlist carrying
  `/Users/test/SecretFolder/secret-video.mp4` is (a) not in any entry of a
  default bundle — every decompressed entry is scanned for the marker — and
  (b) byte-identical under `playlist.gpls` when the box is ticked. The dialog
  shows `INCLUDE_PLAYLIST_LABEL` (`Include current playlist (contains local file
  paths)`) and `PRIVACY_NOTICE` ("Logs and settings may contain local file
  paths…") above it, unchecked by default.

### 2.6 The self-check decodes a committed clip on a silent handle

The decode step loads `tests/fixtures/diagnostics/self_check_clip.mp4` (one
second, 320×180 H.264 + AAC, 25 KB, self-generated with `ffmpeg` — see the
fixture's `SELF-CHECK-CLIP.md` for the exact command and its CC0/self-generated
origin), so Checkup works on a Mac **without ffmpeg**, and no test generates
media at run time. The verdict reuses upstream's `_decoded` rule (frames and
`audio-params`), and the summary adds the numbers the issue asks for:
`picture and sound decoded (position 0.03s of 1.00s, 1 frames, 107 ms)`.

The run is bounded by `SELF_CHECK_TIMEOUT = 10 s` (not upstream's 30: a
one-second clip needs a fraction of it) and polls every 25 ms; `eof-reached`
drains libmpv's events for the last error so a failure explains itself. A
missing or broken library is a **FAILED row naming the loader's reason** — never
a panic: `run_self_check` reports `libmpv could not be loaded: libmpv was not
found; tried /nonexistent/… (no such file) (0 ms)`, measured in 53 ms end to end
in a child process.

### 2.7 Clipboard, Finder and the save panel are ports; the module runs nothing

The production module contains **no** `Command::new`, no `NSWorkspace`, no
`open`, and never names the app-wide pasteboard. It cannot: the tests above audit
the module's own source for those strings (with `concat!`-built needles, so the
audit cannot match itself) and fail the build if one appears. Instead:

- `report::write_text_to_pasteboard(&NSPasteboard, text)` takes the pasteboard
  as an argument. Production passes the app-wide one from the shell; the test
  passes a **private** `NSPasteboard.pasteboardWithUniqueName()` (released with
  `releaseGlobally`), writes a two-row report and reads it back exactly. The
  user's clipboard is never touched by a test.
- `Open Logs Folder`, `Open Data Folder` and `Reveal in Finder` are typed ports
  on the TSX controller (`FolderPort`, `FinderPort`); tests press the real
  buttons and assert the exact path. Nothing is launched.
- The save panel is a `SaveDialogPort`: a test answers a temp path or `null`
  (Cancel), and the controller shows the done/cancelled/failed line.

Shell wiring (the shell owns these; this branch does not edit `App.tsx`):

```tsx
// App.tsx — the only place the system is touched.
import { Clipboard } from "nsh";
import { displays } from "nsh/desktop";
import { Diagnostics, Panel, Snapshot } from "player-core";
import { CheckupDialog, createCheckupController } from "./src/features/diagnostics";

const dataDir = process.dataDir ?? "";

const checkup = createCheckupController({
  diagnostics: Diagnostics,                       // the nshm, unchanged
  clipboard: { writeText: (text) => Clipboard.writeText(text) },
  saveDialog: {
    // The shell's own NSSavePanel (issue #6's `Panel`); the suggested name is
    // `Diagnostics.defaultBundleFilename()`'s, which the controller asks for.
    saveZipPath: (defaultName) => Panel.saveSnapshot(defaultName),
  },
  finder: { revealInFinder: (path) => { Snapshot.revealInFinder(path); } },
  folder: { openFolder: (path) => { Snapshot.openFolder(path); } },
  dataDir,
  screenshotsDir: screenshotsDirFromSettings(),
  displays: () => displays().map(({ name, scaleFactor }) => ({ name, scaleFactor })),
  playlistPath: () => currentPlaylistPath(),
  playlistName: () => currentPlaylistName(),
});

// At startup, once (idempotent: a hot reload's second call answers
// `already_initialized`): the log and the panic hook.
Diagnostics.installLogging(dataDir);
Diagnostics.logStartup(appVersion, "0.10.1", decodeMode, dataDir);

// Wherever the shell puts the menu item:
<CheckupDialog open={checkupOpen()} onOpenChange={({ open }) => checkupOpen.set(open)} controller={checkup} />;
```

Two consequences worth stating:

- `Diagnostics` has **no** `revealInFinder`/`openFolder` members in this phase
  on purpose: adding them would be exactly the `open`-invoking code this ADR
  keeps out of tests. The shell calls the existing `Snapshot` members
  (`Snapshot.revealInFinder(path)`, `Snapshot.openFolder(path)`, issue #21) from
  the same ports, which is one implementation and one review trail.
- the clipboard write in production is `nsh`'s `Clipboard.writeText`, again from
  the shell only.

### 2.8 The screen: progressive rows, a stale-run guard, no blocking

`src/features/diagnostics/` owns the run. One `blocking(...)` call per probe on
NSH's blocking pool (`checkRuntime`, `checkFilters`, `checkSelfCheck`,
`exportSupportBundle`), so a 10-second self-check never holds a frame. The
controller:

- writes each step's answer the moment it arrives (`rows` is one signal);
- takes a **generation** number per run and drops any answer from an older one:
  pressing "Run Again" mid-run means the second run owns the screen (a test
  holds the first run at a probe, finishes the second, releases the first, and
  asserts the newer text survives);
- ticks the progress text with upstream's own `%v/%m - m:ss` format on a
  scheduler the shell (or a test) supplies;
- turns a probe that throws into a `FAILED` row and carries on with the rest;
- keeps `text` for status, never colour alone: every row starts with the
  upstream tag (`[ ok ]`, `[warn]`, `[fail]`, `[skip]`, `[ -- ]`), the same
  string the copied report prints.

The dialog is a controlled `Dialog` with a `Switch` whose children are a
`<Text>` (an unlabelled switch inside a `Switch` warns), the privacy note above
it, and three buttons: Run Checks/Run Again, Copy Report to Clipboard, and
Export Support Bundle…. `Reveal in Finder` appears only after a bundle is
written. Theme tokens only (`text-foreground`, `text-muted-foreground`,
`text-destructive`, `border-border`) — no hex, and the failure tone is readable
in both themes.

## 3. Testing: what runs where

| layer | files | notes |
|---|---|---|
| upstream parity | `tests/diagnostics_oracle.rs` | 640 cases, `non_vacuity` recomputed, `panic!` on unknown status/op/label |
| pure units | `src/diagnostics/*.rs` `mod tests` | formats, rotation, redaction, bundle contents, plan, storage rows |
| process-global | `tests/diagnostics_logging.rs` | `Once` install, level toggle, panic hook + restoration (own binary) |
| real libmpv | `tests/diagnostics_probe.rs` | versions, zimg/format, filters, VideoToolbox, library rule, a real decode — canonical self-skip |
| broken library | `tests/diagnostics_selfcheck.rs` | subprocess with `NATIVEPLAYER_LIBMPV=/nonexistent/…`, 15 s `try_wait` + `kill` |
| archive readers | `tests/diagnostics_bundle.rs` | Rust + Python `zipfile` + `/usr/bin/unzip -t`, playlist marker absent/present |
| privacy audit | `tests/diagnostics_privacy.rs` | source scan for pasteboard/`open`/`NSWorkspace`/network, `chmod 0o500` write denial |
| screen | `src/features/diagnostics/*.test.ts(x)` | controller over fakes (13), bridge against the real module (5), the mounted dialog (6) |

CI has neither libmpv nor ffmpeg: the real-libmpv tests use the repo's canonical
`libmpv_available` guard (a default install that will not load **panics**; an
explicit override that will not load **panics**; only a genuinely missing
library prints `SKIP`), and the TS tests never call a real libmpv probe. Locally
every one of them ran: `0` `SKIP` lines in the full `cargo test --locked` run.

## 4. Consequences

- **Positive**: the report/list/bundle share one formatter; a support bundle is
  produced without a single network call or process launch; the log cannot leak
  a token and cannot kill the app; the Checkup cannot freeze a frame.
- **Costs**: `zip` (+3 transitive crates) is a new dependency, pinned to deflate
  only. `Abilities` is measured through `option-info`, which lists the option's
  own choice names — if a future libmpv stops exposing filter names there, the
  Filters row degrades to "not known" (everything offered), never to a wrong
  "missing".
- **Out of scope, as the issue says**: VLC, Qt, yt-dlp and network checks; the
  full log-level combo (#28); HDR and per-display colour profiles.
- `report_text`'s first line is the **local** wall clock
  (`localtime_r`), not UTC: upstream prints `datetime.now().astimezone()` and the
  report is read by a person. The log lines stay UTC.

## 5. Deferred to the native-cloud workflow

Not run on the development Mac (AGENTS.md §4's owner override forbids
`--target`/`open`/GUI launches), and **not claimed** here:

- light and dark **screenshots** of the Checkup running, completed and with the
  playlist box ticked (native `app.screenshot` captures; to be taken on a cloud
  VM);
- the dialog **on screen beside four playing videos**, proving no visual frame
  stall while a check runs and while the bundle is written;
- **Copy Report pasted into TextEdit** by hand (the headless test proves the
  report text reaches the injected clipboard port; the real system pasteboard is
  touched only by the shell's wiring);
- `Open Logs Folder`, `Open Data Folder` and `Reveal in Finder` opening real
  Finder windows;
- the native `NSSavePanel` flow, and opening the exported `.zip` in **Archive
  Utility** (the archive itself is verified by `unzip -t`, Python and Rust).
