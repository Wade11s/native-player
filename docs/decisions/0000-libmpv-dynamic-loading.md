# ADR 0000 — libmpv dynamic loading and hand-written FFI (P0.2)

> Numbered `0000` so the SPEC §5.2 reservations (`0001` video pipeline,
> `0002` loop mechanism, `0003` update strategy) stay free for the issues that
> own them.

- **Status**: Accepted (P0.2, issue #3)
- **Context**: SPEC §3.1, §7.1–§7.4; upstream `vzhd1701/gridplayer`
  `utils/media_libs.py`, `mpv_player/mpv.py`, `mpv_player/renderer.py`

## Context

NativePlayer embeds libmpv in-process, but must build and test on machines
without libmpv (GitHub `macos-15` runners have no Homebrew mpv), must never
link a Homebrew dylib into a shipped `.app`, and must load the bundled MPVKit
dylib in release. It also has to be honest about a library that is present but
unusable (wrong architecture, stale version, incomplete build) — upstream
distinguishes `MISSING` / `WONT_LOAD` / `TOO_OLD` for exactly that reason.

## Decisions

1. **Hand-written `#[repr(C)]` bindings + `dlsym`, no `-lmpv`, no `*-sys`
   crate with a link attribute.** The crate has no `build.rs` and no
   `#[link]`; `otool -L` on the test binary and the NSH host shows no libmpv.
   `libloading` 0.8 (with `libc` for flags) resolves a flat `Copy` table of
   function pointers (`MpvSymbolTable`).

2. **The dylib outlives everything that can call into it.** `LibmpvInner`
   holds the `libloading::Library` and the symbol table behind one `Arc`;
   `LoadedLibmpv` and every `MpvHandle` hold that `Arc`. Dropping a
   `LoadedLibmpv` while a handle lives therefore cannot unload the dylib.

3. **`RTLD_NOW | RTLD_LOCAL`.** Verified on the dev machine (mpv 0.42.0): the
   core initializes, a software render context is created, a frame renders,
   and teardown is clean under local scope, so libmpv's FFmpeg symbols cannot
   collide with the host's media stack. `RTLD_LAZY` was not needed.

4. **An explicit override never falls back.** `NATIVEPLAYER_LIBMPV` (or
   `load_with_override`) that is missing or unloadable is reported as a
   structured error naming the path; the loader does not silently pick
   Homebrew instead. Tests and dev overrides stay deterministic. Everything
   else follows the SPEC §7.1 order: bundle → Homebrew (arm64) → Homebrew
   (Intel) → loader default search.

5. **Two-step availability.** `locate()` only `stat`s candidates (cheap, no
   `dlopen`) so startup and Checkup can answer "is libmpv available?"; the
   real load happens lazily at first video open (SPEC §7.1, upstream
   `MPV.md`: ~1 ms to find, 7–94 ms to load).

6. **Version rule: numeric `>= (2 << 16) | 2`.** `mpv_client_api_version()`
   returns `unsigned long` encoded by `MPV_MAKE_VERSION(major, minor)`
   (verified in `client.h`: 0.42.0 → `2.6` → `131078`). Per SPEC §7.1 a
   version at or above 2.2 is accepted; a genuinely incompatible future
   library cannot slip through, because the symbol table requires all 31
   functions before anything is created (`SymbolMissing`).

7. **ABI facts are verified mechanically, not by reading the header once.**
   `scripts/mpv-abi-probe.c` is compiled against real headers and
   `scripts/verify_mpv_ffi_layout.sh` writes
   `ext/player-core/tests/fixtures/mpv_abi_layout.json` (13 struct
   sizes/alignments/offsets, 72 enum constants, primitive sizes, the client
   API version of the header set). `cargo test` compares every Rust
   `size_of`/`align_of`/`offset_of!` and constant against that committed
   fixture, so the check runs on CI without headers or Homebrew, and a
   libmpv upgrade that changes a layout fails the build until the bindings
   (and the fixture) are re-verified.

8. **`mpv_render_context_set_flip` is not bound.** It does not exist in
   `render.h` as of libmpv 0.42; flipping is the `MPV_RENDER_PARAM_FLIP_Y`
   render parameter. A test asserts we never require the nonexistent symbol.

9. **Drop/teardown semantics are explicit.** `MpvHandle` calls `mpv_destroy`
   on drop; `MpvHandle::terminate_destroy(self)` consumes the handle and
   calls `mpv_terminate_destroy`, suppressing drop. Escape hatches are `unsafe`
   (`raw()`, `set_wakeup_callback`). `MpvRenderContext<'h>` borrows its
   `MpvHandle`, so the render context is provably freed before the core — the
   SPEC §7.3 close order is a compile-time requirement, not a comment.

10. **Threading is documented, not serialized here.** `MpvHandle` is
    `Send + Sync`, and that safety claim rests on obligations the session
    layer (P1.1, SPEC §7.3) must honour — they are part of this ADR, not a
    later detail:

    - **Exactly one `mpv_wait_event` consumer per handle.** The session layer
      spawns one dedicated event-wait thread per `MpvHandle`; no other thread
      ever calls `wait_event` on that handle (libmpv documents one waiting
      thread per handle — concurrent callers race on the shared `mpv_event`).
      Producers elsewhere (`wakeup`, async commands, property writes) are
      allowed and are how that one thread is woken.
    - **One render thread per `mpv_render_context`.** Only the thread that
      created a context drives it (`update`/`render`/`report_swap`/
      `set_update_callback`), and the update callback itself may only set an
      atomic/wake a channel — never call mpv, take the session lock or touch
      JS. `MpvRenderContext<'h>` additionally borrows its handle so the
      context is provably freed before `mpv_terminate_destroy`.
    - **All other calls go through the session command mutex**, with the
      `is_closing` check made after acquiring it (SPEC §7.3.1); that mutex is
      what makes the remaining `&self` methods safe to call from several
      threads.

    Until P1.1 provides that discipline (event thread, render thread, command
    mutex), treat a handle as usable from one coordinating thread plus the
    documented async producers. If the discipline is ever relaxed, the
    replacement is an explicit token guard in this crate (a `wait_event`
    token held by the one consumer), not a silent assumption. `wait_event`
    returns a copied `MpvEventSnapshot`, so an event's scalars stay readable
    after the next wait, while payload pointers are only reachable through
    `unsafe`.

## Consequences

- CI needs no libmpv; the real-load tests (`tests/mpv_ffi.rs`) self-skip when
  the default search finds nothing, and fail loudly on a machine that has
  libmpv installed but cannot load it.
- Every test handle uses `ao=null`/`vo=null`, so the suite can never make a
  sound or open a window. Playback handles must not (SPEC §7.2).
- A libmpv upgrade requires regenerating the ABI fixture and re-reading the
  changed header, not just bumping a version string.
- `#[repr(C)]` types use `c_int` aliases plus constant modules instead of Rust
  `enum`s, because a newer library may return an id we do not know yet and an
  unknown value must not be instant UB.
- `terminate_destroy` frees the `mpv_handle` through libmpv and then lets the
  ordinary `Drop` release the fields (notably the `Arc<LibmpvInner>`); a
  test asserts the reference count drops, because suppressing the drop there
  would leak the dylib reference once per closed cell.
