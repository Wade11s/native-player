# ADR 0016 — Snapshot capture, naming and the pasteboard

- Status: Accepted (P2.6, issue #21)
- Context: upstream GridPlayer `0d395209d6a59a98c64019ab0fbe92d147602f83`
- Supersedes: nothing. Relates to ADR `0004` (picture geometry, whose
  `calc_view_borders` / `calc_crop_region` / `calc_full_pixel_shape` the
  screenshot cut calls), `0005` (session engine bridge) and `0006` (the macOS
  video pipeline).

## What "snapshot" means here

Upstream has **two** features with similar names and they must not be
confused:

- **Frame screenshots** — `gridplayer/utils/screenshots.py`,
  `gridplayer/widgets/video_block_screenshot.py` (`ScreenshotControl.take` /
  `taken`) and `gridplayer/mpv_player/player.py` (`take_screenshot`,
  `_screenshot_image`). These save the picture a cell has on show. **This ADR
  and issue #21 implement these.**
- **Layout snapshots** — `gridplayer/player/managers/snapshots.py`
  (`SnapshotsManager`, `Snapshot { grid_state, videos }`), stored in a
  playlist's `snapshots` map. Those are arrangement snapshots, already the
  `.gpls` codec's business (ADR `0012`); no part of this issue builds them.

## The command and its mode

Upstream asks mpv for the frame with

```text
self.mpv.command_async("screenshot-raw", "video", callback=taken)
```

(`player.py:1563-1577`; the string is exactly `player.py:1574`). The mode is
**`"video"`**: the clean decoded picture, *without* burned-in soft subtitles
and *without* the OSD. Upstream has no `"subtitles"`/`"window"` screenshot
setting, so neither does this port; `snapshot::capture::screenshot_argv()`
returns `["screenshot-raw", "video"]` and a unit test pins it, so the mode
cannot drift. `tests/snapshot_capture.rs` runs that exact command against the
machine's libmpv.

Upstream sends it asynchronously and reads the answer on mpv's event thread.
This port calls `mpv_command_ret` instead — a blocking call that returns the
same `mpv_node` — but **only from a worker thread**
(`capture::capture_on_worker` / `capture_and_save_on_worker`, bounded by
`CAPTURE_BUDGET` = 10 s). Nothing in this module runs on the UI, render or
event thread, and the raw pixels never cross into TSX: the worker encodes and
writes the file, and TSX receives `{ok, path, width, height, format}`.

## The picture's format and stride

`_screenshot_image` (`player.py:360-373`) is the upstream contract:

```text
if not result or result.get("format") != "bgr0": return None
width, height, stride = result["w"], result["h"], result["stride"]
data = result["data"]
if width <= 0 or height <= 0 or len(data) < stride * height: return None
return QImage(data, width, height, stride, Format_RGB32).copy()
```

So: the map keys are `w`, `h`, `stride`, `format`, `data`; upstream accepts
only `bgr0` (byte order B, G, R, X — Qt's `Format_RGB32` on a little-endian
CPU), and it passes the stride straight into `QImage`, whose `bytesPerLine`
may be **larger** than `w * 4` (padding) or **negative** (the first line in
memory is the image's bottom line). `src/snapshot/pixels.rs` ports exactly
that:

- `bgr0` is the primary format; `bgra`, `rgb0` and `rgba` are accepted as well
  because their channel orders are unambiguous;
- any other format (a planar `yuv420p`, `nv12`, something new) is a clean
  `SnapshotError::UnsupportedFormat`, never a panic;
- rows are copied through the stride without the padding bytes, and a negative
  stride flips the rows so the saved picture is never upside down;
- every length is checked (checked multiplication, `stride.abs() >= width*4`,
  `data.len() >= |stride| * height`) **before** a slice is taken, so a
  malformed node cannot read out of bounds.

The `mpv_node` is freed **exactly once** by `pixels::NodeGuard`
(`mpv_free_node_contents` on drop, idempotent `release_now`, also on the
"command refused, partial node" path). A unit test builds a synthetic
`screenshot-raw` map, wraps it in the guard with a counting release stub, and
asserts exactly one release per guard — the leak rule the issue asks for, with
no libmpv needed. `tests/snapshot_capture.rs` additionally runs 20 real
captures on a worker and prints the RSS delta (indicative only; the guard is
the proof).

`ffi` already had everything the capture needs (`MpvHandle::raw`,
`LoadedLibmpv::symbols()`), so **`src/ffi/` is unchanged**.

## Naming, the folder and collisions

`src/snapshot/naming.rs` is the port of `utils/screenshots.py`, evaluated by
`tests/snapshot_oracle.rs` against a byte-identical fixture
(`tests/fixtures/snapshot/screenshots_oracle.json`, SHA-256
`6a6a78e3ce8cc0f3d76d703488bf0c96f4817df4997226e7a56291c7f8e35995`) that was
produced by executing upstream's own functions: 1,488 template rows, 18
sanitize rows, 4 folder rows, 3 candidate rows, 10 collision rows and 1,296
cut rows joined with 8 `ViewParams` variants through the P1.5 geometry.

- **Specifiers**: `%f` (title, first 100 *code points*), `%F` (title without a
  plausible extension), `%p` (`HH-MM-SS`), `%P` (`HH-MM-SS.mmm`), `%n`
  (`0001` up), `%D` (`2026-09-24`), `%T` (`2026-09-24_13-05-09`), `%tX`
  (`strftime` letters `Y y m d H M S`), `%%`. The scanner is upstream's
  `%(t.?|.?)` with DOTALL, by code point, so `"%"`, `"%t"`, `"50%"`, `"%tQ"`,
  `"%x"` and friends all render exactly as upstream leaves them.
- **Sanitization order** (the order matters): collapse whitespace runs, replace
  `<>:"/\|?*` plus control characters with `_`, truncate to 150 code points,
  `.strip().rstrip(". ")`, empty → `screenshot`, and a Windows reserved name
  (`CON`, `NUL`, `LPT1`…) gets a leading `_`.
- **Folder**: `screenshots/dir` empty or whitespace → `<app data>/screenshots`
  (`SCREENSHOTS_DIR_NAME`); otherwise `.strip()` + `~` expansion. Only `~` and
  `~/…` expand: upstream's `Path.expanduser()` also resolves `~otheruser`
  through `getpwnam`, and this port deliberately does not (no `libc` user-dir
  lookup; the setting is the user's own folder), so an exotic value stays a
  literal path — a visible divergence, pinned by a unit test.
- **Defaults**: `screenshots/dir = ""`, `filename_template = "%F_%P"`,
  `format = "png"` (`png`/`jpg` only — upstream has no webp), `jpg_quality =
  90`. The TS controller applies the same defaults to anything missing or
  malformed in the settings store (issue #15's keys), so a corrupt value never
  reaches Rust.
- **Collisions**: `%n` counts `0001`, `0002`, …; a template without `%n`
  starts at the bare name and then `" (2)"`, `" (3)"` (never `" (1)"`). The
  name is taken by **creating** the file (`O_CREAT | O_EXCL`,
  `OpenOptions::create_new`), not by looking for it, so eight concurrent saves
  get eight distinct names (`tests/snapshot_save.rs`). A failure after the
  reservation unlinks the empty placeholder, so a failed screenshot leaves
  nothing behind (upstream's `try/except: path.unlink(missing_ok=True)`).

Encoding is the `image` crate with exactly `png` + `jpeg` features. PNG is
lossless; JPEG drops alpha (JPEG has none) at `jpg_quality.clamp(1, 100)`.
When the cell's view is passed (`ScreenshotView`), the frame is first cut to
the part on show and reshaped for a rotated frame, over the **P1.5 geometry
functions** (`calc_view_borders`, `calc_crop_region`, `calc_full_pixel_shape`,
`round_i64` for Python's half-even `round`), then resized with the triangle
filter (Qt's "smooth" reshape). `cut_cases` pins this against upstream.

The capture's picture is already turned/flipped by mpv's video chain, which is
why `ScreenshotView` here has no `orientation` field: the upstream field only
exists to turn the PNG file VLC wrote, a path this app does not have.

## Pasteboard: `&NSPasteboard`, never the general one in a test

`src/snapshot/pasteboard_macos.rs` writes a PNG with `clearContents` +
`setData:forType:` under `NSPasteboardTypePNG`, and reads it back with `types`
+ `dataForType:`. The helpers take `&NSPasteboard` **explicitly**; there is no
module-level shortcut a test could reach.

- **Production** is `write_png_to_general_pasteboard` →
  `NSPasteboard::generalPasteboard()`, called only by the `Snapshot` bridge's
  `writeClipboardFile` (which reads the PNG file the capture saved, so the
  clipboard copy is the same file, not a second encode crossing JS). That
  export is `async` and pooled: the read, the JPEG decode and the PNG
  re-encode run on NSH's blocking pool, so a big JPEG never freezes the UI.
- **The test** creates a private, uniquely named pasteboard
  (`NSPasteboard::pasteboardWithUniqueName()`), writes a known PNG with the
  same functions, asserts `types` contains `public.png` and `dataForType:`
  returns data that decodes to the exact width, height and pixels, then
  releases it (`releaseGlobally`, sent as a selector because `objc2-app-kit`
  0.3.2 does not generate the legacy category). **No test ever calls
  `generalPasteboard`, and the user's clipboard is never touched.**

This is the owner's strict rule (no automated test may overwrite the user's
clipboard or launch a GUI app), and it is also the faithful check: the only
difference from the production path is which pasteboard object is passed; the
write, the type and the read-back are the same code. A manual "paste into
Preview" check would add nothing automated and would launch an app, so it is
deferred to a human step (cloud/manual), never claimed as run.

## Finder: an argv array through a port

`src/snapshot/finder.rs` reveals with `open -R <path>` and opens the folder
with `open <path>`, always as an **argv array** (`Command::new("open").args(...)`,
never a shell string), so a folder called `我的 文件夹/截图 (1).png` is one
argument. The launcher is a trait (`FinderLauncher`); the production
implementation is `OpenCommandLauncher`, and every test passes a recording
launcher. **No test spawns a process or opens Finder.**

## Actions, shortcut and the shell wiring

Upstream's action manifest (`params/actions.py:1470-1475`) has `Take
Screenshot` with key `Alt+S` and `show_if: "is_active_has_video"`, and at
`2758` `Take Screenshot [ALL]` with `Shift+Alt+S`. NSH spells those
`"alt+s"` and `"shift+alt+s"`. This issue adds two actions upstream does not
have: `snapshot_to_clipboard` ("Copy Frame to Clipboard") and
`open_screenshots_folder` ("Open Screenshots Folder").

`src/runtime/actions.ts` and the action manifest are P1.7's (issue #13), and
this change does not edit them. Instead `src/features/snapshot/snapshotActions.ts`
exports the descriptors and the binder, and the shell composes them:

```tsx
import {
  createSnapshotController,
  SnapshotToasts,
  SNAPSHOT_ACTIONS,
  bindSnapshotShortcuts,
  runSnapshotAction,
  rustSnapshotPorts,
  snapshotActionList,
  snapshotKeymapPort,
  snapshotSettingsFromStore,
  type SnapshotIntentHandlers,
} from "./features/snapshot";

```tsx
import {
  createSnapshotController,
  SnapshotToasts,
  SNAPSHOT_ACTIONS,
  bindSnapshotShortcuts,
  runSnapshotAction,
  rustSnapshotPorts,
  snapshotActionList,
  snapshotKeymapPort,
  snapshotSettingsFromStore,
  type SnapshotIntentHandlers,
} from "./features/snapshot";

// once, for the window's life (the capture runs in Rust, on NSH's blocking
// pool; the session id comes from the shell's cell -> session map):
const native = rustSnapshotPorts(Snapshot, {
  sessionId: (cellId) => cellSessionId(cellId),
  dataDir: () => dataDir,
});
const snapshots = createSnapshotController({
  capture: native.capture,          // Rust: screenshot-raw + encode + write
  clipboard: native.clipboard,
  finder: native.finder,
  settings: () => snapshotSettingsFromStore(settingsStore.get),
  screenshotsFolder: () => native.naming.screenshotsDir("", dataDir),
});

// the menu items: `snapshotActionList()` for the titles/actions/shortcut
// labels, `runSnapshotAction(key, intents)` for the press, and
// `SNAPSHOT_ACTIONS.takeScreenshot.id` where the registry's id is needed.
const intents: SnapshotIntentHandlers = {
  activeCell: () => actionState().activeId,
  allCells: () => actionState().order.filter((id) => actionState().hasVideo[id]),
  hasActiveVideo: () => activeCellHasVideo(),
  takeToFile: (cellId) => snapshots.takeToFile(cellId),
  takeToClipboard: (cellId) => snapshots.takeToClipboard(cellId),
  takeAllToFile: (ids) => snapshots.takeAllToFile(ids),
  openScreenshotsFolder: () => snapshots.openScreenshotsFolder(),
};

// the default keys, next to ActionRoot:
const unbind = bindSnapshotShortcuts(snapshotKeymapPort(), (key) =>
  runSnapshotAction(key, intents),
);

// once, at the root, above the grid (the stack itself never takes focus):
<SnapshotToasts controller={snapshots} />

// with the window:
unbind();
snapshots.dispose();
```

The menu's disabled state should mirror `show_if: "is_active_has_video"`,
which `runSnapshotAction` also enforces, so a stale menu cannot take a
screenshot of nothing.

## The capture seam: implemented

The seam the first round of review flagged as a deferral is now real, end to
end, and it is add-only in `engine/` (the original ownership exclusion, and the
fix round's narrow permission):

### 1. The engine accessor (add-only)

`ext/player-core/src/engine/session.rs` adds, and changes nothing else:

```rust
impl PlayerSession {
    pub fn capture_handle(&self) -> Result<Arc<MpvHandle>, String>
}
impl Engine {
    pub fn session_handle(&self, session_id: &str) -> Result<Arc<MpvHandle>, String>
}
pub fn session_mpv_handle(session_id: &str) -> Result<Arc<MpvHandle>, String>
```

`MpvBackend` gains one defaulted method (`capture_handle() -> Option<Arc<MpvHandle>>`,
`None` for the fake) and `RealMpvBackend` implements it by cloning the
`Arc<MpvHandle>` it already owns. `engine/bridge.rs` is untouched, so the
`PlayerEngine` TSX surface does not change.

The invariants, with the files they come from:

- **The lock and the check.** `capture_handle` takes the session's one command
  mutex and checks `is_closing` **inside** it, exactly like every command
  (SPEC §7.3.1, the discipline documented at `ffi/handle.rs:41-48`). A close
  that won the lock first makes the accessor answer `Err` (`session \`{id}\` is
  closed`), so a capture can never issue `screenshot-raw` on a closing session.
- **The lifetime.** The clone keeps the core alive for the capture:
  `MpvHandle::terminate_destroy(mut self)` (`ffi/handle.rs:476`) consumes the
  handle, so the teardown's `Arc::try_unwrap` cannot succeed while a capture
  holds a clone — `mpv_command_ret` on the capture worker therefore never races
  `mpv_terminate_destroy`. (If a clone did outlive the event thread, teardown
  logs it and leaves the core to that reference, as it already did.)
- **The concurrency.** The lock is released before the capture runs.
  `mpv_command_ret` is thread-safe on one handle (libmpv serializes it against
  its event loop; see `ffi/handle.rs`'s `unsafe impl Send`/`Sync` note), and
  holding the session lock for a whole capture would also block `close`.
- **Unknown, closed, modeless.** An unknown id is `no session with id \`…\``, a
  closing session `is closed`, and a backend with no handle `has no live libmpv
  handle`: three `Err`s, never a panic.

Proven against real libmpv sessions in `ext/player-core/tests/snapshot_session.rs`
(a new `snapshot_*.rs` file, so no existing test block was edited):
`a_live_session_hands_out_its_handle_and_a_closed_one_does_not`,
`a_session_without_a_libmpv_handle_answers_a_clean_error`,
`a_closed_sessions_id_is_a_clean_error_from_the_capture`,
`a_live_sessions_frame_saves_a_pixel_exact_png`,
`a_hidden_session_with_no_render_context_captures_cleanly` and
`twenty_captures_across_four_playing_sessions_all_succeed`.

### 2. The bridge export (non-blocking)

`ext/player-core/src/snapshot/bridge.rs` adds two exports; the first is the one
that reaches libmpv:

```rust
pub async fn capture_to_file(session_id: String, request_json: String) -> String
```

The request is `{template, directory, format, jpg_quality, title?, position_ms?,
now?}`; the answer is `{ok: true, value: {path, width, height, format}}` or
`{ok: false, error}` — never a pixel. The folder is resolved on the TSX side
(`rustSnapshotPorts` asks Rust's own `screenshotsDir` rule with the app data
folder), the title and the position come from the **session's own snapshot**
when the request does not override them (`%F`/`%P` therefore name the file the
frame came from), and a `%n` template numbers itself by the atomic reservation
(`0001`, `0002`, …).

The body — lookup, handle, `screenshot-raw video`, encode, atomic write — runs
inside `blocking(move || capture_to_file_with(engine_handle(), …)).await`, the
exact idiom `Library::scan_folder` uses (`library/bridge.rs:215`; the clipboard
export uses the same one, `:240`'s pattern). That is the fix for the review's
L1: the `recv_timeout` inside `capture_and_save_on_worker` (bounded by
`CAPTURE_BUDGET` = 10 s) waits on an NSH **blocking-pool thread**, never on the
JS/UI thread, so a 4K grab plus a JPEG encode cannot stutter a frame.

`capture_to_file_with(engine, id, request)` is the same job with the engine
passed in, which is how `tests/snapshot_session.rs` drives it against an engine
of its own — never the app's singleton, never a TSX thread.

### 3. The ports (production wiring needs no fake)

`rustSnapshotPorts(module?, options?)` now returns **four** real ports:
`capture`, `naming`, `clipboard`, `finder`. The capture port is the async one
described above; `options.sessionId(cellId)` is the shell's cell → session map
(the id `engineCommands.createSession` returned for that cell) and
`options.dataDir()` is the app data folder an empty `screenshots/dir` falls back
to. A cell with no session, or a request that resolves to no folder, is a
`{ok: false, error}` result — never a throw, never a write.

The controller accepts a synchronous or an asynchronous port
(`SnapshotResult | Promise<SnapshotResult>`): a synchronous fake raises its
toast in the same turn (what the mounted tests read), a production promise
raises it when the worker answers. `takeToFile`/`takeToClipboard`/
`takeAllToFile` answer promises; a batch runs one capture at a time for an
asynchronous port.

## Thread model and errors

- the JS thread calls `Snapshot.captureToFile` and gets a `Promise`; the work
  happens on NSH's blocking pool (`blocking(...)`), which spawns the capture
  worker;
- one worker thread per capture (`snapshot-capture`), joined with a 10 s
  budget on that pool thread; nobody waits on the UI thread, on mpv's event
  thread or on the render thread;
- the session's command lock is taken only to check `is_closing` and clone the
  handle, then released, so a capture never blocks `close` and a `close` never
  blocks a capture (the `Arc` keeps the handle alive instead);
- the `mpv_node` is freed once, before the frame's bytes are encoded;
- failures are `SnapshotError` values with the failing path in the message;
  the bridge answers `{"ok": false, "error": "…"}`, the controller turns it
  into a non-modal error toast whose detail names the path, and quiet mode
  (`[ALL]`) shows a brief warning instead of a dialog per cell.

## Consequences

- Screenshots follow upstream's naming, sanitization, folder and collision
  behaviour, proven by the oracle fixture rather than by reading the Python.
- The pasteboard path is verified without touching the user's clipboard, and
  the Finder path without launching Finder — both are owner policy and both
  are the same production code from the argument inwards.
- A live session can be captured: the `engine/` accessor hands out the
  `Arc<MpvHandle>` under the session's command lock with `is_closing` checked
  inside it, and the whole path — session id → handle → `screenshot-raw video`
  → encode → atomic write → path — is proved against real libmpv sessions,
  including 20 captures across 4 playing ones.
- The engine addition is strictly add-only (`git diff --numstat` against the
  base: `0` deletions on every `engine/` file), so ADR `0005`'s session
  machinery is unchanged.
- The one thing this branch cannot prove is what a **native** window looks
  like: light/dark screenshots stay deferred to the cloud native VM, and no
  image is fabricated.

## Verification notes (round 2)

- **L2 — a skip is visible.** The real-libmpv tests keep their portability
  guard (a runner with no Homebrew mpv must not fail), and this Mac runs them
  for real: the `cargo test` logs for the snapshot suites contain their
  `… ok` lines and **zero** `SKIP:` lines. The cloud `native-cloud` job should
  audit the same two names — `snapshot_capture` and `snapshot_session` — for
  `SKIP:`, so a runner that silently skips the acceptance proof is caught
  instead of passing quietly.
- **L3 — criterion #4 literally.**
  `twenty_captures_across_four_playing_sessions_all_succeed` creates **four**
  real playing sessions (`vo=null ao=null` on the engine's own silent
  pre-initialize set), waits for each to report its picture, takes **five**
  captures per session (**20**), decodes every PNG and asserts the red/blue
  halves, checks the twenty distinct `%n` names are all on disk, then closes
  every session and asserts the roster is back to its baseline. RSS is
  printed as indicative only; the `NodeGuard` exactly-once counter test
  remains the per-node leak proof.
- **L4 — the clipboard write is pooled.** `Snapshot::write_clipboard_file` is
  `async` and runs its read + (for a JPEG) decode + PNG re-encode on NSH's
  blocking pool, so a large JPEG's tens of milliseconds never sit on the JS
  thread. The pure half (`png_bytes_for_pasteboard`) is unit-tested without a
  file or a pasteboard: a JPEG becomes a PNG with the same size, and a PNG
  passes through byte for byte.
- **L5 — the numbers are reproducible.** The `--nocapture` run that prints the
  `PIXELS:` and `RSS:` lines is saved with both binaries' output in
  `/tmp/np-i21-fix-capture-nocapture.log`, so every value quoted in
  `docs/spike/p2.6-snapshot-verification.md` can be re-read from a file rather
  than remembered.
- **L6 — `~user` and the strings.** `naming::expand_user` expands only `~` and
  `~/…`; `~someone/…` stays literal on purpose (no `libc`/`getpwnam` lookup,
  the setting is the user's own folder), pinned by
  `another_users_tilde_stays_literal` and documented on the function. The
  feature's English strings are centralized in
  `src/features/snapshot/labels.ts` — including the toast's Dismiss button,
  which reads `SNAPSHOT_TEXT.dismiss` — so the i18n pass (P3.4, issue #28) has
  one file to extract into `locales/`. The only other literal text lives in
  `SnapshotPreview.tsx`, a verification harness with no production role.
- **Private pasteboard, never the user's.** Every pasteboard test uses
  `pasteboardWithUniqueName()` with `releaseGlobally`; `generalPasteboard()` is
  reachable only from the production export, which no test calls.
