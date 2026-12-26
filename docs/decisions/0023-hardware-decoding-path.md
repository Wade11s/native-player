# 0023 — The hardware-decoding path: VideoToolbox copy-back on the software renderer

**Status:** accepted (P2.8, issue #23). **Builds on** ADR
[`0006`](0006-macos-video-pipeline.md) (the P0.5 pipeline decision whose Phase
2.8 revisit item this resolves), ADR
[`0014`](0014-view-playback-parameters.md) (placement is the renderer's) and
ADR [`0005`](0005-session-engine-bridge.md) (the session lock every command
here goes through).

**Measured on:** Apple M2 (8 cores, 16 GB), macOS 27.3 (build 26C62), Homebrew
libmpv `0.42.0` (runtime report: client API 2.6), pinned `nsh-gpu` 0.10.1
(`wgpu` 30.0.2, Metal backend), ffmpeg 9.1.

**Evidence:** `docs/benchmarks/p2.8-hardware-decoding.md` (the off-screen table
with real numbers and their logs), `docs/spike/p2.8-hwdec-verification.md`
(commands, logs, the oracle replay counts),
`ext/player-core/tests/hwdec_oracle.rs` (100 % of the pinned upstream oracle),
`ext/player-core/tests/hwdec_real_session.rs` (real libmpv, silent, no window).

## 1. Context: what ADR 0006 left open

ADR `0006` measured four ways a picture can reach a cell and decided three
things: ship Path A (software decode + software render), make
`hwdec=videotoolbox-copy` (Path A2) the **first** hardware option because it is
a decoder-only change with measured wins, and defer zero-copy Path B
(VideoToolbox frames kept on the GPU) until wgpu/NSH can wrap an external Metal
texture. Its closing section listed exactly what Phase 2.8 must revisit:

1. upstream NSH/wgpu status for the IOSurface → wgpu import;
2. the 4K copy-back playback rate;
3. a GL-fence based sync design **if** the interop API lands.

Issue #23 asks for a hardware-decoded render path and allows an alternative if
an ADR proves it strictly better and safe. This ADR is that proof for Path A2
and the re-verification that Path B is still blocked.

### What P0.5 measured (ADR `0006`, off-screen, release, 4 streams)

| clip | `hwdec` | `hwdec-current` | CPU (% of one core) | RSS |
| --- | --- | --- | --- | --- |
| H.264 1080p | `no` | `no` | 143.5 % | 251 MB |
| H.264 1080p | `videotoolbox` | **`no`** (fell back) | 149.5 % | 267 MB |
| H.264 1080p | `videotoolbox-copy` | `videotoolbox-copy` | **110.9 %** (−23 %) | 392 MB |
| HEVC Main10 1080p | `no` | `no` | 168.1 % | 422 MB |
| HEVC Main10 1080p | `videotoolbox-copy` | `videotoolbox-copy` | **118.6 %** (−29 %) | 657 MB |
| HEVC Main10 4K | `no` | `no` | 446.4 % | 1277 MB |
| HEVC Main10 4K | `videotoolbox-copy` | `videotoolbox-copy` | **198.8 %** (−55 %) | 1280 MB |

Two findings decide this ADR:

- **`hwdec=videotoolbox` is worthless on the software render context.** With
  `MPV_RENDER_API_TYPE_SW` mpv reports `hwdec-current=no` and pays for the
  failed attempt: the 4K row is *slower* than plain `no` (playback rate 0.870
  vs 0.986). So this app never requests it there.
- **`videotoolbox-copy` engages and pays** — and stays real time at 1080p, with
  the only sub-1.0 rate at 4×4K (0.945).

## 2. Re-verified: Path B is still blocked on the pinned versions

Read-only inspection of the installed sources (never edited):

| what Path B needs | what the pinned crates expose | verdict |
| --- | --- | --- |
| wrap an `IOSurface`/`MTLTexture` as a `wgpu::Texture` | `wgpu-hal-30.0.2/src/metal/mod.rs:870-887`: `metal::Texture` has **private** fields (`raw`, `format`, `raw_type`, …) and only `raw_handle()` outward — no constructor from an `MTLTexture`; `wgpu-30.0.2/src/api/device.rs:341-358` `create_texture_from_hal::<A>` takes `A::Texture`, i.e. that unconstructible type | **blocked** |
| …or wrap it as a texture view some encoder can sample | `wgpu-hal-30.0.2/src/metal/mod.rs:895-900`: `metal::TextureView { raw, aspects }`, private, same problem | **blocked** |
| blit the surface into `frame.target` with a foreign Metal command buffer | reachable only through `unsafe`: `wgpu-30.0.2/src/api/texture.rs:62` `Texture::as_hal`, `wgpu-30.0.2/src/api/queue.rs:360` `Queue::as_hal`, `wgpu-30.0.2/src/api/device.rs:668` `Device::as_hal`. wgpu-core is never told about the foreign write to a texture it tracks, and the submission order against wgpu's encoder is undocumented | **possible but unsupported** |
| an NSH hook to present an external surface | `nsh-gpu-0.10.1/src/lib.rs:149-180` (`GpuContext`: `device()`, `queue()`, `waker()` only), `:219-240` (`GpuFrameParts`: device, queue, `target: &wgpu::TextureView`, format, size, scale, time, encoder, events). Nothing accepts or returns an `IOSurface` | **absent** |
| keep the surface alive until the GPU finished | `nsh-gpu-0.10.1/src/lib.rs:301-320` `frame.on_gpu_done(f)` — available and exactly the right hook for a future Path B | **available** |

ADR `0006`'s three blockers therefore still hold at the pinned versions. What a
future zero-copy Path B needs, precisely:

1. a safe public way to build a `wgpu::Texture` (or a texture view) from an
   `MTLTexture` with a declared initial state, **or** an NSH
   `present(iosurface)`/`GpuFrame::target_texture()` API that documents the
   import; and
2. a cross-API fence hand-off: `glFenceSync`/`glClientWaitSync` on the render
   thread before publishing, plus `frame.on_gpu_done(…)` holding the
   `IOSurface` (and the GL FBO) until wgpu's submission completes — the design
   the `GlContextLifecycle` state machine below already models.

## 3. Decision: `decode_mode` on the software renderer, and upstream's coupling

### 3.1 The setting

`player/decode_mode` (global, not per `.gpls` — upstream keeps the decoder
choice globally too) has exactly two values:

| mode | `hwdec` asked for on `MPV_RENDER_API_TYPE_SW` | what happens |
| --- | --- | --- |
| `auto` (default) | `videotoolbox-copy` (`request_for_software_render(true)`) | VideoToolbox decodes on the media engine, frames are copied back to CPU memory, the shipped software renderer draws them. Never `videotoolbox` (see §1) |
| `software` | `no` (`request_for_software_render(false)`) | decode on the CPU, always available |

`hwdec-extra-frames=0` is set with it (upstream `player.py:856-941`;
`docs/findings/MPV.md:112` measured ~130 MB of VRAM per extra 1080p 10-bit
surface — copy-back has nothing to pool on the GPU anyway), and
`vd-lavc-threads=4` stays as `render::source::playback_options` already had it.

The pool cap reaches **real production handles by two seams**, and both are
real code, not prose:

1. **A new session is created with it.** `policy::session_open_options(mode)`
   returns `[("hwdec", …), ("hwdec-extra-frames", "0")]` in exactly the shape
   `PlayerEngine.create_session(uri, options_json)` parses (a JSON **object** of
   option strings, `engine/bridge.rs`'s `parse_options`). It fills
   `MediaSource.options`, which `RealMpvBackend::load` applies before every
   `loadfile` (`engine/real.rs:215-222`), so a copy-back cell never opens with
   mpv's default `hwdec-extra-frames=auto` pool. `policy::merge_open_options`
   merges it into a caller's own per-file options (deduped by key, policy
   authoritative, unrelated options preserved); the `Decoding` bridge exposes
   both as `sessionOpenOptions(mode)` / `mergeSessionOpenOptions(mode, json)`.
2. **A live session gets it without being reopened.**
   `PlayerSessionControl::set_decode_mode` (the Reload All port) and
   `session::apply_decode_mode` apply the whole `policy::decode_options` list
   through `PlayerSession::set_av_property`, and
   `DecodeCoordinator::flush` sends `policy::handle_options` (the pool cap) to
   the session's sink — while `hwdec` itself stays the coupling's alone.

The readback proof is the real libmpv test
`the_production_session_handle_reads_the_pool_cap_back_as_zero`
(`ext/player-core/tests/hwdec_real_session.rs`): it opens a real `PlayerSession`
with `session_open_options`, reads `hwdec-extra-frames="0"` (and
`hwdec="videotoolbox-copy"`) back off the same handle, applies
`DecodeMode::Software` through `PlayerSessionControl`, reads
`hwdec-extra-frames="0"` / `hwdec="no"` back again, and confirms the handle
still decodes (printed as `POOL CAP readback hwdec-extra-frames="0"` in
`/tmp/np-i23-fix-real-nocapture.log`).

`render/source.rs` is **untouched**: `playback_options(silent, has_zimg)` keeps
`hwdec=no` as its safe default for direct callers, and the decode mode reaches a
playing cell through its session (`set_av_property("hwdec", …)`) — the same
typed seam #17 and #18 use. That keeps `numstat` for `source.rs` at zero and
every existing signature byte-compatible.

### 3.2 The decoder / deinterlace coupling (verbatim upstream)

`ext/player-core/src/hwdec/coupling.rs` ports upstream's choreography
(`player.py:1637-1772`, `deinterlace.py`), and
`tests/hwdec_oracle.rs` replays **100 %** of the pinned oracle:

| bucket | cases | what is compared |
| --- | --- | --- |
| `hwdec_for_cases` | 15 | `_hwdec_for(vf)` for every requested decoder × chain |
| `deinterlace_wanted_cases` | 464 | `_deinterlace_wanted()` with refused-at-runtime and missing-filter modes |
| `single_action_cases` | 10 472 | full state + exact ordered commands, before and after the action (with `setup` and `pre_closing`) |
| `refusal_cases` | 60 | the refusal callback path, with `setup`-then-closing built exactly as the generator did |
| `sequence_cases` | 800 (4 000 steps) | full state on all 4 000 steps, full command lists on the 800 last steps (the fixture's per-step `events` array is aliased to the last step — see §3.5) |

The rules carried over verbatim, each because it is load-bearing:

- `_hwdec_for(vf)` → `auto-copy` while a chain is wanted and the requested
  decoder is not `no`: a named filter needs the frames **on the CPU**.
- `_apply_deinterlace` order: tell `deinterlace`; **clear `vf` first** when no
  chain is wanted; tell `hwdec`; only then, and only if `hwdec-current` matches
  `no|.*-copy`, send the chain. A chain sent to a GPU-resident decoder fails to
  start and mpv leaves it in the list.
- On a decoder switch with the file read and not live, seek
  `["seek", 0, "relative+exact"]` — without it the picture freezes until the
  next key frame (upstream measured 8 s).
- `_conf_names` suppression: an option the user's `mpv.conf` set is not re-sent
  — **except `hwdec`**, which the coupling owns.
- `_is_closing`: commands are dropped, the bookkeeping still updates.
- A `vf set` that fails adds the mode to the refused set, sets
  `filters_sent = None` and re-runs the pass with the mode falling back to
  `AUTO`.

**Refused-set scoping (a deliberate, documented adaptation).** Upstream keeps
`_REFUSED_MODES` as a module-level set, i.e. process-wide across every player.
Here it is **per `CouplingState`**: cross-session bleed of one file's refused
filter into another cell's decoder choice is not a behaviour this app wants, and
the oracle replays each case with a fresh set exactly as the generator created a
fresh `FakePlayer` (whose `__init__` resets `ns['_REFUSED_MODES']`). Filter
*unavailability* (what the build has) stays global — it comes from the same
`abilities.known()` probe for every session.

### 3.3 Why Path A2 is strictly better and safe (the issue's alternative clause)

- **It delivers the measured saving now**: ADR `0006` −23 %…−55 %; this task's
  own off-screen release measurement is −38.7 % for 1×1080p H.264, −22.5 % for
  4×1080p H.264 and **−50.6 % for 4×1080p HEVC Main10** (see the benchmark doc:
  repeated runs spread widely on the H.264 rows, −9 %…−39 %, while the HEVC row
  stayed −46 %…−51 %).
- **It is a decoder change only**: no renderer, no window, no GL, no IOSurface,
  no fence — nothing that can tear, and nothing that changes the proven BGRA
  bytes of the software path. The channel-order test in
  `tests/hwdec_real_session.rs` renders the same red/blue clip with `hwdec=no`
  and `videotoolbox-copy` and measures identical `(254, 0, 0)`/`(0, 0, 255)`
  quadrants on both.
- **It cannot silently degrade**: the classification always comes from
  `hwdec-current`, and the one dangerous request (`videotoolbox`) is never sent
  on this render context.
- **Path B is not implementable on the pinned versions** (§2) — it would be an
  unsafe, undocumented interop inside a renderer callback, exactly what ADR
  `0006` refused to ship.

### 3.4 4K copy-back budget

ADR `0006` measured four 4K copy-back streams at ~1.28 GB RSS total on a 16 GB
machine and the only sub-1.0 playback rate (0.945) there, and concluded a 3×3 4K
grid cannot have copy-back on everywhere. `policy::MAX_CONCURRENT_4K_COPY_BACK = 2`
is that budget as a pure function (`admits_copy_back(height, active_4k)`,
`UHD_HEIGHT_THRESHOLD = 2000`), applied by `Decoding.applyToNewFile(...)` when a
cell opens: a 4K cell beyond the budget opens with `hwdec=no` under `auto`, and
the panel says so (`budget_applied`). The exact per-cell process cost remains a
measurement (the 4K rows of the benchmark matrix are deferred to native-cloud).

### 3.5 One fixture limitation, asserted instead of assumed

The pinned oracle's sequence generator reuses one `p.events` **list object**
across a sequence's five steps (`p.events.clear()` between them), so every
step's recorded `events` array is aliased to the **last** step's. The fixture is
byte-identical to the pinned oracle and is not edited; instead
`sequence_events_are_aliased_to_the_last_step` asserts the aliasing pattern,
`sequences_match_upstream` compares the full state on all 4 000 steps and the
full command list on the 800 last steps, and every `set_flags` step (whose
upstream driver issues no mpv call at all) is asserted to send no command. The
other 11 011 cases are unaffected: each is built on a fresh recorder list.

## 4. Fallback: two triggers, one latch, one notice

`hwdec/HardwareFallbackMonitor` (pure, clock as a parameter):

| trigger | condition | action |
| --- | --- | --- |
| decoder did not engage | `auto`, `hwdec-current` non-empty and classifying as `Software`, playback really ran ≥ `GRACE_MS` (1 500 ms) **and** a position past zero was seen | `hwdec=no` through the coupling (so the chain is cleared first), latch, one notice |
| sustained 4K copy-back under-rate | `hwdec-current = videotoolbox-copy`, height ≥ 2000, a **full** `RATE_WINDOW_MS` (2 000 ms) of at least two samples all below `MIN_PLAYBACK_RATE` (0.95), where the rate is `Δposition / (Δwall × speed)` | same, with its own notice |

Guards that make it deterministic instead of flaky: a pause, a load, a seek
(negative or far-forward jump) or a zero-length tick resets the window and none
of them can trigger; the grace window counts only time actually playing; a
speed change is divided out so neither 1.5× nor 0.5× slow motion is mistaken for
a slow stream (both directions are unit-tested:
`a_speed_change_is_not_a_rate_drop` at 1.5× and
`a_slow_motion_speed_is_not_a_rate_drop` at 0.5×, plus 0.5× → 1.0× mid-stream);
and
**once an episode falls back, nobody retries** — the latch clears only when the
user changes `decode_mode` (`reset_episode`) while a reload only restarts the
measurement (`reset_after_reload`). Notices are emitted once per episode
(`shown_notice()`), never as a modal.

## 5. Render backend abstraction and what syncs what

The shipped renderer keeps **one** render loop: `MPV_RENDER_API_TYPE_SW` into a
`FrameRing` of CPU buffers, `queue.write_texture` into a per-cell
`wgpu::Texture`, one quad into `frame.target` (`render/source.rs`
`render_worker` + `render/renderer.rs`). The decode mode does **not** branch
that loop; it only changes what mpv decodes into the buffer. That is why:

- texture lifetime stays as P0.3 proved it: the published frame owns its
  `AlignedBuffer` as an `Arc` (`render/ring.rs`), the worker publishes under the
  ring's lock and never across `mpv_render_context_render` or
  `write_texture`, and a renderer drawing while the next frame arrives recycles
  nothing underneath itself. wgpu owns the uploaded texture, so a recycled
  staging buffer cannot alias a texture the GPU is still reading;
- **there are no cross-API fences to get wrong on Path A2** — the hand-off is
  CPU memory through one mutex, so the tearing source a GL/IOSurface path has to
  fence away does not exist here;
- hidden cells keep the `MPV_RENDER_PARAM_SKIP_RENDERING` drain
  (`render/source.rs:725-738`): frames are consumed without conversion or
  upload, so audio never stalls and a cell can resume drawing at once.

For a future Path B the same abstraction is a state machine, not shipped unsafe
code: `fallback::GlContextLifecycle` (`Idle → Creating → Ready → Rendering →
Failed → TornDown → RecreatedSw`, with `RecreatedSw → Creating` the only retry
path) plus `fallback::RenderContextRecovery` (below). Its required
synchronisation is `glFenceSync`/`glClientWaitSync` on the render thread before
the surface is published and `frame.on_gpu_done(…)` holding the IOSurface until
wgpu's submission completes — `on_gpu_done` is verified available at
`nsh-gpu-0.10.1/src/lib.rs:301-320`.

### Recovery when the render context fails

`RenderContextRecovery` runs `Active → Lost → TearingDown → RecreatingSw →
RestoringPosition → Recovered` over a `RecoveryPort`, in exactly this order:
free the failed context, create the software context, `reload()` (same handle —
the file is never closed), wait for the file to load, `seek_absolute_ms(saved,
exact)`, restore play/pause, then one notice `"Switched to software rendering."`.
The outcome reports the restored position and asserts `|restored − saved| ≤
500 ms` (issue #23's tolerance), and a failure to even create the software
context leaves the machine `Failed` with the error and **no** close.

## 6. Reload All: what a reload really resets

`PlayerSession::reload()` (`engine/session.rs:380-402`) bumps the generation and
resets the position, the published position, the duration and the video size,
then re-loads the file (and re-plays only if the session was playing). The
requested volume, the cap, the mute flag, the speed and the loop bounds survive
**in the session's core** but are not re-sent to the fresh stream — and the
position is zero. So Reload All is:

1. `plan_reload_all(snapshots, mode, extra_restore)` → per cell
   `SetDecodeMode → Reload → RestorePosition (clamped to the duration) →
   RestorePlayback → RestoreVolume → RestoreVolumeMax → RestoreMuted →
   RestoreRate → RestoreLoop → (RestoreProperty × n)`;
2. `execute_reload_all(plan, host)` → runs the steps over a `SessionControl`
   port. A cell whose file has not finished reading is **deferred**
   (`PendingRestore`, its remaining steps), never closed and never failed, and
   `resume_restores` finishes it when the file is ready — the shell's pump calls
   it, so nothing blocks the UI thread;
3. The mode's **whole policy list** is set **before** the reload —
   `hwdec` *and* `hwdec-extra-frames=0` (`PlayerSessionControl::set_decode_mode`
   applies `policy::decode_options`) — so the new stream opens with the new
   decoder and the pool cap, and the coordinator's coupling state is updated
   with it so the next deinterlace pass agrees with mpv.

A deferred cell carries the mode it was planned with (`PendingRestore::decode_mode`)
and a finished one reports it (`CellReloadOutcome::decode_mode`), so a resumed
restore no longer claims a hard-coded `auto`
(`a_deferred_reload_remembers_the_mode_it_was_planned_with`).

**Aspect ratio.** Placement is the renderer's (ADR `0014` Decision 1: geometry,
not `video-aspect-override`), so a reload cannot lose it. The planner still
carries an explicit `video-aspect-override` step when a caller supplies
`aspect_override` (`SessionControlSnapshot::aspect_override`), and the real
adapter reads mpv's property (empty/`no` → no step), so a future mpv-side
override is restored by the same plan; the test asserts both branches.

**Sync offsets** (#19 is not merged on this base — nothing here imports
`crate::sync`): `ReloadPlan::extra_restore: Vec<(String, String)>` is the hook.
The shell passes `("sync-offset", …)` and every reloaded cell gets the property
**after** the reload; the test asserts the step's position in the order.

### The shell wiring (documented, not edited here)

`src/features/settings/**`, `SettingsDialog.tsx` and
`src/features/parameters/**` are other features' files and stay at zero diff.
The section is self-contained and mounts anywhere:

```tsx
// Settings → Playback/Decoding area, or the Playback panel:
const controller = createDecodeController({
  bridge: createRustDecodingBridge(),               // player-core::Decoding
  settings: storeSettingsPort(settingsHandle),      // SettingsStore get/set
  sessions: playerSessionDriver(openSessionIds),    // PlayerSession per cell
  extraRestore: [],                                 // ("sync-offset", …) after #19
});
<DecodeSettingsSection controller={controller} translate={t} />

// (a) A NEW cell opens with the pool cap already on its handle. The string is
// exactly what `create_session`'s `options_json` parses (a JSON object of
// option strings — `engine/bridge.rs::parse_options`):
const optionsJson = controller.sessionOpenOptions();  // current mode
// → {"hwdec":"videotoolbox-copy","hwdec-extra-frames":"0"}   (auto)
// → {"hwdec":"no","hwdec-extra-frames":"0"}                  (software)
await PlayerEngine.createSession(uri, optionsJson);

// (b) A LIVE cell follows the setting through Reload All: the plan's
// `SetDecodeMode` step applies `hwdec` and `hwdec-extra-frames=0` before the
// reload (PlayerSessionControl), and the coordinator's own apply path sends the
// pool cap to the session sink as well.
```

`mergeSessionOpenOptions(mode, json)` is the same options merged into a
caller's own per-file options (policy values win, keys deduped, unrelated
options preserved), for a cell that also needs e.g. an `audio-file`.

`player/decode_mode` is persisted through the existing `SettingsStore` handle:
the schema validates `auto`/`software`, so nothing here needs a second handle
map, and no test path can reach the user's real `settings.json`.

## 7. Verification

| what | command | result |
| --- | --- | --- |
| oracle replay | `cargo test --locked --test hwdec_oracle` | 9 tests, 15 + 464 + 10 472 + 60 + 800 cases replayed (4 000 steps) |
| policy / fallback / reload / recovery / store / pool cap | `cargo test --locked --test hwdec_policy` | 37 tests |
| real libmpv, silent, no window | `cargo test --locked --test hwdec_real_session -- --nocapture --test-threads=1` | 7 tests: software, copy-back, FFV1 fallback, BGRA channel order, 100-cycle churn, CPU/RSS table, **pool-cap readback on a real `PlayerSession`** |
| whole crate | `cargo test --locked` | see the spike doc's totals |
| types and tests | `nsh check`, `nsh test` | zero warnings, all pass |
| CI gate | `./scripts/ci-verify.sh` | `OK:`, zero warnings |
| benchmark helpers | `python3 scripts/bench_hwdec_aggregate.py --self-test`, `bash scripts/bench_playback.sh --plan` | exit 0, no GUI spawned |

**Deferred (not run here, native-cloud only).** The windowed release grid
(1/9/16 × 1080p30 and 4 × 4K30, process `%CPU`/RSS, ≥ 40 % reduction at
9 × 1080p30), the tear-free drag check, light/dark screenshots and any
windowed zero-copy presentation are to be verified on the native-cloud workflow
(deferred, not yet run). No screenshot or windowed number is claimed in this
repository.

## 8. Known limitations (honest list)

1. **Zero-copy remains blocked** by the pinned `wgpu` 30.0.2 / `nsh-gpu` 0.10.1
   (§2). Path A2 still pays one CPU copy per frame; that is where its remaining
   cost is, and it is why 4K copy-back is the weak case.
2. **4K copy-back is budgeted, not free**: at most two 4K cells copy back at
   once; the rest decode in software. The 16 GB 3×3-4K grid case is a policy
   decision (ADR `0006`), not a measurement of this task.
3. **The first `hwdec-current` report is a race** by design: mpv reports the
   decoder a frame or two after the load. The grace window keeps the mode from
   flip-flopping, at the cost of up to 1.5 s of software decode before a
   fallback switch on a file VideoToolbox cannot take.
4. **`hwdec` is applied at file open.** Changing `decode_mode` affects newly
   opened files immediately; cells already playing need Reload All, which is
   exactly upstream's model and the button's purpose. (The `hwdec-extra-frames=0`
   pool cap is *not* deferred: it is on every new session's option list and is
   also re-sent to a live handle by the coordinator and by the Reload All port,
   §3.1.)
5. **The coordinator starts from neutral deinterlace defaults.** `DecodeCoordinator::new`
   seeds the coupling with `deinterlace = off`, `mode = auto` and no picture
   filters, because the video's own deinterlace choices belong to the `.gpls`
   video and to the View & Playback panel (#18). A shell wiring the coordinator
   seeds those through `coupling_mut()` (`set_deinterlace`, `set_picture_filters`,
   `set_interlaced`) before the first `apply()`, exactly as upstream's
   `set_deinterlace`/`set_picture` do. The tests drive that path explicitly; the
   panel wiring is future shell work, not a hidden default.
6. **A refused `vf set` cannot reach the state machine through the current
   session seam.** Upstream learns about a filter that failed to start from the
   reply callback it attaches to `mpv_command_async`
   (`partial(self._on_filter_told, mode)`). Our `MpvBackend` seam
   (`engine/backend.rs`) runs `mpv_command_async` with no reply userdata and its
   event loop dispatches only the properties the session needs, so
   `CommandSink::send` reports only that the command was *queued*. The
   coupling's refusal path is fully proved against the oracle (60 dedicated
   cases plus every refusal in the 10 472), and `LibmpvCommandSink` carries the
   callback mode on the command value, but wiring it to libmpv's reply needs a
   reply-userdata hook in the backend — a strictly additive engine change this
   branch deliberately does not make (`engine/` stays at zero diff). Until
   then, a refused chain leaves `filters_sent` optimistic for that session;
   `av_property_string("vf")` is the property a future check reads.
7. **Recovery is a state machine with a stand-in render port**: the real
   `render/source.rs` render worker owns the render context, so
   `PlayerSessionRecovery` only reloads/seeks/plays the session and documents
   that the failed context is freed by the worker. A future Path B wires the
   same port to the worker's GL teardown.
