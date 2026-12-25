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
  (`SCREENSHOTS_DIR_NAME`); otherwise `.strip()` + `~` expansion.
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
  clipboard copy is the same file, not a second encode crossing JS).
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

// once, for the window's life (a Rust-owned worker does the capture):
const native = rustSnapshotPorts();
const snapshots = createSnapshotController({
  capture: shellCapturePort,                    // see "The capture seam" below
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

## The capture seam (the one wiring gap, stated honestly)

The Rust capture API is
`snapshot::capture_and_save_on_worker(handle: Arc<MpvHandle>, request:
SaveRequest)` and `capture::capture_on_worker(handle)`, both fully tested
against real libmpv. It takes a session's **`MpvHandle`**, because that is what
`mpv_command_ret` needs.

`PlayerEngine` exposes no way to obtain a session's handle today:
`PlayerSession` keeps `backend: Arc<dyn MpvBackend>` private, and `MpvBackend`
has no handle or command accessor. This issue's file ownership excludes
`src/engine/`, so the shell's production `capture` port cannot be wired from
this branch. The seam is deliberately a port
(`SnapshotCapturePort.captureToFile(cellId, settings)`), and the follow-up is a
one-method addition in `engine/` (for example
`PlayerSession::screenshot_handle() -> Option<Arc<MpvHandle>>`, checked under
the session's command lock with `is_closing`), after which the production port
is:

```ts
const shellCapturePort: SnapshotCapturePort = {
  captureToFile: (cellId, settings) =>
    // a thin JSON wrapper over the Rust bridge once the handle is reachable;
    // the Rust side is `capture_and_save_on_worker`.
    JSON.parse(nativeSnapshot.captureToFile(JSON.stringify({ cellId, ...settings }))),
};
```

Nothing in this branch pretends otherwise: the controller's capture port is
injected, the integration tests drive the Rust capture directly with a real
handle, and the TS tests drive the controller with a recording port.

## Thread model and errors

- one worker thread per capture (`snapshot-capture`), joined with a 10 s
  budget; the caller waits on a channel, never on mpv;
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
- The one gap is stated: reaching a live `PlayerEngine` session's handle needs
  a small `engine/` addition, and the port is where it plugs in.
