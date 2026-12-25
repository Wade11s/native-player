# 0006 — The macOS video pipeline: SW render baseline, VideoToolbox, and the zero-copy window

> **Numbering.** SPEC §5.2 reserves the name "`0001` pipeline" for this
> decision. In `docs/decisions/` the number `0001` is already the P0.3
> `gpuView`-mounting ADR (and `0000` is the P0.2 libmpv loader), so this file is
> `0006`: **it is SPEC §5.2's ADR 0001 ("macOS video pipeline")**. Links to SPEC
> "ADR 0001" point here.

- **Status:** accepted (P0.5, issue #6)
- **Date:** 2026-12-25
- **Context:** SPEC §5.6 (`MediaSource`), §7.4 (SW render contract), §8.2–§8.7
  (gpuView, alpha/stride, hardware zero-copy target and fallbacks), §10.4
  (panels), §12.1 (Homebrew dev / MPVKit release)
- **Measured on:** Apple M2 (8 cores), 16 GB, macOS 27.3 (build 26C62),
  Homebrew libmpv `0.42.0` (client API 2.6, built with zimg), `nsh-gpu` 0.10.1
  (`wgpu` 30.0.2, Metal backend), ffmpeg 9.1
- **Evidence:** [`docs/spike/p0.5-videotoolbox-notes.md`](../spike/p0.5-videotoolbox-notes.md)
  (commands, raw logs), `ext/player-core/examples/vt_probe.rs` (reproducible
  measurement), `docs/spike/p0.3-render-benchmark.md` (the SW baseline this
  builds on)

## Context

Every cell's picture reaches a `gpuView` through wgpu, so the pipeline must
answer two separate questions: **how frames are decoded** and **how they reach
the wgpu texture the cell draws**. P0.3 answered the second for software decode
(libmpv's software renderer → `write_texture` → one `gpuView` per cell) and
measured it at 1–16 streams. P0.5's job is the decoder question, the zero-copy
question Phase 2.8 (#23) owns, and a go/no-go for each — with numbers, not
expectations.

The four options considered:

1. **Path A — software decode + software render callback (the shipped
   baseline).** mpv decodes and converts on the CPU into a BGRA/BGR0 buffer;
   the app uploads it to a wgpu texture; a quad draws it into `frame.target`.
2. **Path A2 — VideoToolbox copy-back + software render.** `hwdec=videotoolbox-copy`:
   VideoToolbox decodes on the GPU, then hands every frame back to CPU memory,
   where the existing software renderer consumes it. **No renderer change.**
3. **Path B — VideoToolbox GPU interop + OpenGL render context + IOSurface.**
   An OpenGL **3.2 Core** CGL context; mpv's `MPV_RENDER_API_TYPE_OPENGL` into
   an FBO backed by an `IOSurface`; the same IOSurface wrapped as a Metal
   texture and composited by wgpu. Frames never leave the GPU.
4. **AVPlayer / NSH `<Video>`.** Rejected in SPEC §8.1 (no per-cell seek,
   options, filters, timing or frame access the grid needs) and re-rejected
   here: the app owns decode options (`hwdec`, `vd-lavc-threads`, `vf`
   transform chains, subtitle burn-in) that AVPlayer cannot express, and NSH's
   `<Video>` host cannot be tiled 36 times with independent clocks.

## Measurements

Real runs on the machine above, `ext/player-core/examples/vt_probe.rs` (4
simultaneous silent streams, `ao=null`, the app's own playback options with
`hwdec` swapped, 2 s warm-up + 8 s measured, software render target 1920×1080,
process CPU from `getrusage`, RSS from `ps`). `hwdec-current` is mpv's own
report of the decoder that actually ran.

### Path A / A2 — decode modes with the software renderer

| clip | requested `hwdec` | `hwdec-current` | fps (total, 4 streams) | playback rate | CPU (% of one core) | RSS |
| --- | --- | --- | --- | --- | --- | --- |
| H.264 1080p | `no` | `no` | 120.6 | 0.974 | **143.5 %** | 251 MB |
| H.264 1080p | `videotoolbox` | **`no`** (fell back) | 119.7 | 0.990 | 149.5 % | 267 MB |
| H.264 1080p | `videotoolbox-copy` | `videotoolbox-copy` | 120.0 | 0.982 | **110.9 %** | 392 MB |
| HEVC Main10 1080p | `no` | `no` | 118.4 | 0.985 | 168.1 % | 422 MB |
| HEVC Main10 1080p | `videotoolbox` | **`no`** (fell back) | 120.2 | 0.985 | 169.4 % | 457 MB |
| HEVC Main10 1080p | `videotoolbox-copy` | `videotoolbox-copy` | 120.5 | 0.988 | **118.6 %** | 657 MB |

A second identical run moved CPU by −5 % … +5 % (e.g. H.264 `videotoolbox-copy`
110.9 % → 119.6 %, HEVC `no` 168.1 % → 160.1 %), the same spread P0.3 measured.

4K HEVC Main10, 4 streams, software render target still 1920×1080 (the cell
size in a grid; only decode and the 4K→1080p conversion change):

| requested `hwdec` | `hwdec-current` | fps (total) | playback rate | CPU | RSS |
| --- | --- | --- | --- | --- | --- |
| `no` | `no` | 115.1 | 0.986 | **446.4 %** | 1277 MB |
| `videotoolbox` | **`no`** (fell back) | 67.3 | 0.870 | 381.7 % | 1280 MB |
| `videotoolbox-copy` | `videotoolbox-copy` | 104.9 | 0.945 | **198.8 %** | 1280 MB |

Findings that decide the code:

- **`hwdec=videotoolbox` does nothing on the software path.** With a
  `MPV_RENDER_API_TYPE_SW` context mpv reports `hwdec-current=no`: the GPU
  interop VideoToolbox needs has no consumer, so mpv decodes in software.
  It is not even the copy-back mode — the request silently costs a little
  (the 4K run above: **slower** than plain `no`, 0.870 vs 0.986 playback rate,
  because the failed attempt is overhead).
- **`hwdec=videotoolbox-copy` engages and pays.** −23 % CPU for 4×1080p H.264,
  −29 % for 4×1080p HEVC Main10, **−55 % for 4×4K HEVC Main10** — for +140 MB…
  +235 MB RSS (the copy-back surfaces plus the decoder's frame pool).
- Playback stayed real time (0.97–0.99) in every 1080p case, so the CPU savings
  are not bought with dropped frames; the 4K `videotoolbox-copy` case is the
  only one under 1.0 (0.945) and the only one where copy-back is close to its
  limit on this machine.

### Path B — the two halves, measured separately

**Decode half (works).** A CGL **3.2 Core** context (`kCGLOGLPVersion_3_2_Core`,
reports `4.1 Metal - 91.7`) with `MPV_RENDER_API_TYPE_OPENGL`:

| clip | requested | `hwdec-current` | `hwdec-interop` |
| --- | --- | --- | --- |
| H.264 1080p | `videotoolbox` | **`videotoolbox`** | `videotoolbox` |
| HEVC Main10 1080p | `videotoolbox` | **`videotoolbox`** | `videotoolbox` |
| HEVC Main10 4K | `videotoolbox` | **`videotoolbox`** | `videotoolbox` |

Single 4K HEVC Main10 stream into the GL FBO, 8 s of playback:

| `hwdec` | `hwdec-current` | user CPU | max RSS |
| --- | --- | --- | --- |
| `no` | `no` | 7.39 s (**92 % of a core**) | 710 MB |
| `videotoolbox` | `videotoolbox` | 0.54 s (**7 % of a core**) | 194 MB |
| `videotoolbox-copy` | `videotoolbox-copy` | 2.95 s (37 %) | 537 MB |

So SPEC §8.7's premise is confirmed on this machine: **only a 3.2 Core OpenGL
render context makes `hwdec=videotoolbox` keep frames on the GPU**, and it is
13× cheaper in CPU than software decode for 4K HEVC (5× cheaper than
copy-back).

**Presentation half (IOSurface works, wgpu import is blocked).** mpv renders
into an IOSurface-backed FBO through `CGLTexImageIOSurface2D`, and the surface
holds the rendered pixels (a `glReadPixels` sample equals the IOSurface's own
base-address sample). The exact recipe that works on macOS 27.3:

- texture target `GL_TEXTURE_RECTANGLE` (not `GL_TEXTURE_2D`: that answers
  `kCGLBadValue`), internal format `GL_RGBA`;
- IOSurface properties `kIOSurfacePixelFormat = 'BGRA'`, `BytesPerElement = 4`,
  `BytesPerRow = width * 4`;
- `CGLTexImageIOSurface2D(…, GL_RGBA, w, h, GL_BGRA, GL_UNSIGNED_INT_8_8_8_8_REV, surface, 0)`
  → `kCGLNoError`, FBO complete, `hwdec-current=videotoolbox` at the same time.

The missing link is on the **wgpu/NSH side**, verified in the pinned sources:

| what Path B needs | what `nsh-gpu` 0.10.1 / `wgpu` 30.0.2 actually expose | verdict |
| --- | --- | --- |
| The wgpu device to create a texture from an existing `MTLTexture` (the IOSurface wrap) | `wgpu::Device::create_texture_from_hal::<wgpu::hal::api::Metal>` exists, but takes `wgpu_hal::metal::Texture`; that type's fields are private and it has **no constructor from a raw `MTLTexture`** — only `raw_handle()` outward (`wgpu-hal-30.0.2/src/metal/mod.rs:870–889`) | **blocked** |
| Alternatively, blit the IOSurface into `frame.target` with a Metal command buffer | `frame.target()` is a `wgpu::TextureView`; `TextureView::texture()` → `Texture::as_hal::<Metal>()` → `hal::metal::Texture::raw_handle()` is reachable, and `Queue::as_hal::<Metal>()` exposes the raw `MTLCommandQueue` (`as_raw()`, `wgpu-hal-30.0.2/src/metal/mod.rs:492`). But the submission order against wgpu's own encoder/submit is undocumented, and wgpu-core is never told about a foreign write to a texture it tracks | **possible but unsupported/fragile** |
| A native hook to present an external surface instead of `frame.target` | `GpuFrame` exposes `device`/`queue`/`target`/`format`/size/`scale`/`time`/`encoder`/`emit`/`on_gpu_done` (`nsh-gpu-0.10.1/src/lib.rs:203–330`); `GpuContext` exposes only `device()`, `queue()`, `waker()` (no `adapter()`/`instance()`), and nothing takes or returns an `IOSurface` | **absent** |

The `wgpu` HDR/metadata question is separate and irrelevant here (SDR target,
SPEC §8.8): the blocker is texture interop, not colour.

## Decision

1. **Ship Path A (software decode + software render) as the MVP baseline.**
   It needs no GPU API beyond what P0.3 already proved, is deterministic in
   pixel format and stride, works on every Mac and in CI, and is the fallback
   every hardware path degrades to.
2. **Make `hwdec=videotoolbox-copy` the first hardware option (Phase 2.8's
   step 1), behind the same fallback logic**, because it is a decoder-only
   change with measured wins (−23 % … −55 % CPU) and no renderer work. It is
   also what SPEC §8.7's fallback needs anyway.
3. **Defer zero-copy (Path B's presentation half) to Phase 2.8 with an explicit
   upstream dependency.** The decode half and the IOSurface half are proven
   feasible on this machine, but wgpu 30 cannot wrap an external Metal texture
   and NSH 0.10.1 exposes no way to present one; building on `Device::as_hal`
   plus a hand-submitted Metal blit would be an unsupported interop inside a
   renderer callback, not an optimization. P2.8 should request (or wait for)
   one of: a `GpuFrame` accessor for the target `wgpu::Texture` plus a
   documented external-texture import, an NSH `present(iosurface)` hook, or a
   wgpu version exposing a hal-texture constructor.
4. **Never request `videotoolbox` on the software path.** It silently falls
   back and can be *slower* than software decode (4K measurement above); the
   engine must classify `hwdec-current` and either use `videotoolbox-copy` or
   `no`.

## Consequences

- **The engine classifies the decoder, never the request.**
  `platform::macos::videotoolbox::classify(requested, current)` (unit-tested)
  turns `hwdec-current` into `Software` / `HardwareOnGpu` / `HardwareCopyBack` /
  `Other`, with the one user-facing notice when a request was not honored. P1.1's
  session engine and P3.6's Checkup call it; the ADR's numbers become the
  "Decoder" row.
- **Fallback triggers are concrete** (SPEC §8.7): `hwdec-current` not
  `videotoolbox-copy` ⇒ switch to `hwdec=no` and keep playing; a 4K HEVC stream
  whose playback rate stays below ~0.95 with copy-back ⇒ software decode (the
  measurement above shows copy-back is the first thing to fall over).
- **RSS budget**: copy-back adds ~35 MB per 1080p stream, while four 4K copy-back
  streams consume ~1.3 GB **in total** (of which copy-back itself adds only ~3 MB — the bulk
  is 4K decode and 4K→1080p conversion buffers), so a 3×3 4K grid cannot enable copy-back at once on a 16 GB
  machine; the session engine must budget it (per-cell opt-in, P2.3's settings).
- **Panels** (the other half of P0.5) are independent of this decision; they use
  extension lists rather than `allowedContentTypes` (`UTType`) because `.gpls`
  has no registered content type and a dynamic UTI is machine-specific. Migrating
  to UTIs belongs with declaring a real `gpls` type in the bundle — revisit
  together with Path B, not before.
- Revisit this ADR at Phase 2.8 (#23) with: upstream NSH/wgpu status, the 4K
  copy-back playback rate above, and a GL-fence-based sync design
  (`glFenceSync`/`glFinish` on the render worker before the surface is
  published) if the interop API lands.
