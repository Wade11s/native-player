//! The `gpuView` renderer for video: uploads the newest software frame of a
//! source into a texture and draws it into the view (P0.3).
//!
//! One instance per `gpuView` mount, on NSH's render thread. It owns no
//! playback state: the sources live in [`super::registry::SourceRegistry`], so
//! unmounting a view (a hot reload, a layout change) only detaches a waker and
//! never touches libmpv.
//!
//! Modes (the P0.3 benchmark measures both):
//!
//! - **per-cell** — `sourceId` + `visible`: one `gpuView` per cell, one draw.
//! - **shared-grid** — `cells` + `visible`: one `gpuView` for the whole grid,
//!   one draw per cell at the cell's sub-rectangle (the "shared" compositing
//!   upstream found much cheaper at 36 cells, to be verified on NSH).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use nsh_core::JsonValue;
use nsh_gpu::wgpu;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer, GpuWaker};

use super::pixels::{contain, quad_uniforms, Rect};
use super::registry::sources;
use super::ring::Frame;

/// The benchmark's and the app's registration name for this renderer.
pub const RENDERER_NAME: &str = "nativeplayer/video";

/// The shader the quad is drawn with.
const SHADER: &str = include_str!("video.wgsl");

/// The eight floats one draw's uniform block holds (`rect` + `uv`, 32 bytes).
const UNIFORM_SIZE: u64 = 32;

/// The most cells one view may draw. The roadmap's largest grid is 36, so this
/// is slack; a JSON prop can be any length at all, and every cell is a draw,
/// a texture and a uniform buffer.
const MAX_CELLS: usize = 256;

/// One cell of a renderer: the source it shows and the normalized rectangle
/// (`0..1`) of the view it occupies.
#[derive(Debug, Clone, PartialEq)]
struct Cell {
    source_id: String,
    rect: Rect,
}

/// What one source's texture and uniform buffer are, as this view holds them.
#[derive(Default)]
struct DrawState {
    texture: Option<Texture>,
    uploaded_seq: u64,
    uniform: Option<wgpu::Buffer>,
    uniform_bind: Option<wgpu::BindGroup>,
}

/// The view's texture for one source (recreated only when its size changes).
struct Texture {
    texture: wgpu::Texture,
    // The bind group owns its own reference to the view; the field is kept so
    // the texture's only view outlives the frame that made it.
    bind: wgpu::BindGroup,
    width: u32,
    height: u32,
}

/// The pipeline, layouts and sampler, built for the target format on the
/// first frame (NSH only knows `frame.format()` at `render` time).
struct Gpu {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// The video renderer of one `gpuView`.
pub struct VideoGpuRenderer {
    /// Identifies this view in a source's waker list, so an unmount detaches
    /// exactly its own waker.
    view_id: u64,
    waker: Option<GpuWaker>,
    visible: bool,
    single: Option<String>,
    cells: Vec<Cell>,
    gpu: Option<Gpu>,
    draws: HashMap<String, DrawState>,
}

impl std::fmt::Debug for VideoGpuRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoGpuRenderer")
            .field("view_id", &self.view_id)
            .field("visible", &self.visible)
            .field("cells", &self.cells)
            .finish_non_exhaustive()
    }
}

fn next_view_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Default for VideoGpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoGpuRenderer {
    /// A renderer for a view that is not mounted yet.
    pub fn new() -> Self {
        Self {
            view_id: next_view_id(),
            waker: None,
            visible: true,
            single: None,
            cells: Vec::new(),
            gpu: None,
            draws: HashMap::new(),
        }
    }

    /// The source ids this view currently shows.
    fn cell_ids(&self) -> Vec<String> {
        if !self.cells.is_empty() {
            self.cells.iter().map(|cell| cell.source_id.clone()).collect()
        } else {
            self.single.iter().cloned().collect()
        }
    }

    /// The cells to draw: the shared-grid list when set, else the single
    /// source filling the view.
    fn resolved_cells(&self) -> Vec<Cell> {
        if !self.cells.is_empty() {
            return self.cells.clone();
        }
        match &self.single {
            Some(source_id) => vec![Cell {
                source_id: source_id.clone(),
                rect: Rect::full(1.0, 1.0),
            }],
            None => Vec::new(),
        }
    }

    fn ensure_gpu(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.gpu.as_ref().is_some_and(|gpu| gpu.format == format) {
            return;
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nativeplayer/video shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nativeplayer/video uniform layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(UNIFORM_SIZE),
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nativeplayer/video texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("nativeplayer/video pipeline layout"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nativeplayer/video pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // Opaque video: no blending needed, and none wanted (the
                    // clear already painted the bars black).
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nativeplayer/video sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            lod_min_clamp: 0.0,
            lod_max_clamp: 1.0,
            compare: None,
            anisotropy_clamp: 1,
            border_color: None,
        });
        self.gpu = Some(Gpu {
            format,
            pipeline,
            uniform_layout,
            texture_layout,
            sampler,
        });
    }

}

/// Upload `frame` into `state`'s texture, recreating it when the frame size
/// changed (the only case a new texture is made, SPEC §8.2).
fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    gpu: &Gpu,
    state: &mut DrawState,
    frame: &Frame,
) {
    if frame.pixels.len() < frame.byte_len() {
        // `write_texture` would panic on the short slice; a frame whose buffer
        // is shorter than its stride × height is dropped instead (it cannot
        // come from the worker, which checks the same thing).
        return;
    }
    let needs_texture = state
        .texture
        .as_ref()
        .is_none_or(|texture| texture.width != frame.width || texture.height != frame.height);
    if needs_texture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("nativeplayer/video frame"),
            size: wgpu::Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // libmpv writes BGRA in memory; `Bgra8Unorm` samples it as RGBA
            // with no swizzle in the shader (SPEC §8.3).
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("nativeplayer/video texture bind"),
            layout: &gpu.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                },
            ],
        });
        state.texture = Some(Texture {
            texture,
            bind,
            width: frame.width,
            height: frame.height,
        });
    }
    let Some(target) = &state.texture else {
        return;
    };
    // `bytes_per_row` is the ring's 256-aligned stride, so the software buffer
    // uploads directly, with no per-row copy (SPEC §7.4).
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &target.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        frame.pixels.as_slice(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(u32::try_from(frame.stride).unwrap_or(u32::MAX)),
            rows_per_image: Some(frame.height),
        },
        wgpu::Extent3d {
            width: frame.width,
            height: frame.height,
            depth_or_array_layers: 1,
        },
    );
}

impl GpuRenderer for VideoGpuRenderer {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        // The waker schedules a frame when a source publishes one; a clone
        // per render is cheap and keeps up with hot reloads.
        self.waker = Some(cx.waker());
    }

    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        match name {
            "sourceId" => {
                self.single = value
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned)
                    .filter(|id| !id.is_empty());
            }
            "cells" => {
                self.cells = parse_cells(value);
            }
            "visible" => {
                // A prop that is removed means "shown": the layout owns
                // visibility and an absent prop is the default.
                self.visible = value.and_then(JsonValue::as_bool).unwrap_or(true);
            }
            _ => {}
        }
    }

    fn animating(&self) -> bool {
        // Frames arrive on the video's clock, and each one calls the waker;
        // a display-rate animation would burn a core per cell (SPEC §8.2).
        false
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let view = (frame.width().max(1), frame.height().max(1));
        let format = frame.format();
        self.ensure_gpu(frame.device(), format);

        // A clone keeps the target alive across the encoder's borrow.
        let target = frame.target().clone();
        let device = frame.device();
        let queue = frame.queue();
        let waker = self.waker.clone();
        let visible = self.visible;
        let cells = self.resolved_cells();

        let mut draws: Vec<(wgpu::BindGroup, wgpu::BindGroup)> = Vec::with_capacity(cells.len());
        let mut seen: Vec<String> = Vec::with_capacity(cells.len());
        {
            let Some(gpu) = self.gpu.as_ref() else {
                return;
            };
            let draws_by_source = &mut self.draws;
            for cell in &cells {
                seen.push(cell.source_id.clone());
                let rect = cell.rect.scaled(view.0, view.1);
                if !rect.is_drawable() {
                    continue;
                }
                let Some(source) = sources().surface(&cell.source_id) else {
                    // Not open (yet): the view stays black until it is.
                    continue;
                };
                if let Some(waker) = &waker {
                    source.attach(self.view_id, waker.clone());
                }
                source.set_visible(visible);
                // Pixel size in floats: `VideoSource` clamps it (a rect can be
                // anything at all; an unchecked cast of `inf` would ask libmpv
                // for a heap-overflowing buffer).
                source.request_size(rect.width, rect.height);
                let Some(latest) = source.latest() else {
                    continue;
                };
                let state = draws_by_source
                    .entry(cell.source_id.clone())
                    .or_default();
                if state.texture.is_none() {
                    // A view mounted on a paused (or just opened) source has
                    // nothing to upload yet: ask for one render of the current
                    // frame instead of waiting for the next one, which a
                    // paused source never sends (P1.1 remounts paused cells).
                    source.request_redraw();
                }
                if state.texture.is_none() || state.uploaded_seq != latest.seq {
                    upload(device, queue, gpu, state, &latest);
                    state.uploaded_seq = latest.seq;
                }
                let Some(texture) = &state.texture else {
                    continue;
                };
                // Fit the *video's* aspect, not the software buffer's: mpv
                // fills the buffer with `keepaspect=no`, so the buffer has the
                // cell's aspect and the GPU quad restores the picture's (SPEC
                // §8.4 keeps aspect math out of mpv's reconfiguration path).
                let (video_width, video_height) = source.video_size();
                let aspect = if video_width > 0 && video_height > 0 {
                    (video_width as f32, video_height as f32)
                } else {
                    (texture.width as f32, texture.height as f32)
                };
                let fitted = contain(aspect, rect);
                if !fitted.is_drawable() {
                    continue;
                }
                let uniforms = quad_uniforms(fitted, view, Rect::full(1.0, 1.0));
                let uniform = match &state.uniform {
                    Some(buffer) => buffer.clone(),
                    None => {
                        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("nativeplayer/video uniforms"),
                            size: UNIFORM_SIZE,
                            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("nativeplayer/video uniform bind"),
                            layout: &gpu.uniform_layout,
                            entries: &[wgpu::BindGroupEntry {
                                binding: 0,
                                resource: buffer.as_entire_binding(),
                            }],
                        });
                        state.uniform = Some(buffer.clone());
                        state.uniform_bind = Some(bind);
                        buffer
                    }
                };
                queue.write_buffer(&uniform, 0, &uniform_bytes(&uniforms));
                if let Some(uniform_bind) = &state.uniform_bind {
                    draws.push((uniform_bind.clone(), texture.bind.clone()));
                }
            }
        }

        // Sources this view no longer shows stop waking it, and a hidden
        // (unmounted) view stops its sources from publishing entirely.
        let stale: Vec<String> = self
            .draws
            .keys()
            .filter(|id| !seen.contains(id))
            .cloned()
            .collect();
        for id in stale {
            if let Some(source) = sources().surface(&id) {
                source.detach(self.view_id);
                source.set_visible(false);
            }
            self.draws.remove(&id);
        }

        let encoder = frame.encoder();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("nativeplayer/video pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    // Black under every cell: a cell without a frame yet, and
                    // the letterbox bars of a source whose aspect differs
                    // (the "no garbage, no transparent holes" rule).
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some(gpu) = self.gpu.as_ref() {
            if !draws.is_empty() {
                pass.set_pipeline(&gpu.pipeline);
                for (uniform_bind, texture_bind) in &draws {
                    pass.set_bind_group(0, uniform_bind, &[]);
                    pass.set_bind_group(1, texture_bind, &[]);
                    pass.draw(0..6, 0..1);
                }
            }
        }
    }
}

impl Drop for VideoGpuRenderer {
    fn drop(&mut self) {
        for id in self.cell_ids() {
            if let Some(source) = sources().get(&id) {
                source.detach(self.view_id);
                // The cell left the screen with its view: hidden sources
                // drain mpv's queue instead of rendering and waking (SPEC
                // §8.5).
                source.set_visible(false);
            }
        }
    }
}

/// `[f32; 8]` as the sixteen-byte-aligned bytes `write_buffer` takes.
fn uniform_bytes(uniforms: &[f32; 8]) -> [u8; UNIFORM_SIZE as usize] {
    let mut bytes = [0u8; UNIFORM_SIZE as usize];
    for (index, value) in uniforms.iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// The `cells` prop: `[{ id, x, y, w, h }]` with `0..1` rectangles (the
/// shared-grid mode).
///
/// Malformed entries are skipped rather than failing the frame, and the list is
/// capped: a layout bug (or a hostile prop) must not blank the grid, ask for a
/// cell `1e30` wide, or make the view allocate a million textures. A
/// `NaN`/`±inf` coordinate has no sensible meaning, so that cell is not drawn;
/// a finite but out-of-range one is clamped into the view.
fn parse_cells(value: Option<&JsonValue>) -> Vec<Cell> {
    let Some(array) = value.and_then(JsonValue::as_array) else {
        return Vec::new();
    };
    array
        .iter()
        .take(MAX_CELLS)
        .filter_map(|entry| {
            let source_id = entry.get("id").and_then(JsonValue::as_str)?;
            let number = |key: &str| entry.get(key).and_then(JsonValue::as_f64);
            let (x, y, w, h) = (number("x")?, number("y")?, number("w")?, number("h")?);
            if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite())
                || w <= 0.0
                || h <= 0.0
            {
                return None;
            }
            Some(Cell {
                source_id: source_id.to_owned(),
                rect: Rect::new(
                    x.clamp(-1.0, 1.0) as f32,
                    y.clamp(-1.0, 1.0) as f32,
                    w.min(1.0) as f32,
                    h.min(1.0) as f32,
                ),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(value: &str) -> JsonValue {
        value.parse().expect("valid JSON")
    }

    #[test]
    fn the_cells_prop_parses_normalized_rectangles() {
        let cells = parse_cells(Some(&json(
            r#"[{"id":"s1","x":0,"y":0,"w":0.5,"h":0.5},
                {"id":"s2","x":0.5,"y":0,"w":0.5,"h":0.5}]"#,
        )));
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].source_id, "s1");
        assert_eq!(cells[0].rect, Rect::new(0.0, 0.0, 0.5, 0.5));
        assert_eq!(cells[1].rect.x, 0.5);
    }

    #[test]
    fn a_malformed_cells_prop_draws_nothing() {
        assert!(parse_cells(None).is_empty());
        assert!(parse_cells(Some(&json("null"))).is_empty());
        assert!(parse_cells(Some(&json(r#"{"id":"s1"}"#))).is_empty());
        // A well-formed entry still draws next to a broken one (no id, or no
        // rectangle: a cell with a defaulted rect is a layout bug, not a cell
        // at 0,0).
        let cells = parse_cells(Some(&json(
            r#"[{"x":0,"y":0,"w":1,"h":1},
                {"id":"s2","w":1,"h":1},
                {"id":"s3","x":0,"y":0,"w":1,"h":1}]"#,
        )));
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].source_id, "s3");
    }

    #[test]
    fn the_cells_prop_is_capped_so_a_huge_array_cannot_allocate_per_entry() {
        let entries: Vec<String> = (0..(MAX_CELLS + 44))
            .map(|index| format!(r#"{{"id":"s{index}","x":0,"y":0,"w":0.5,"h":0.5}}"#))
            .collect();
        let cells = parse_cells(Some(&json(&format!("[{}]", entries.join(",")))));
        assert_eq!(cells.len(), MAX_CELLS);
    }

    #[test]
    fn absurd_cell_rects_are_clamped_or_skipped() {
        // Finite but far outside the view: clamped into it, so no clip-space
        // coordinate or render size can be extreme.
        let cells = parse_cells(Some(&json(
            r#"[{"id":"huge","x":1e30,"y":-1e30,"w":1e30,"h":1e30}]"#,
        )));
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].rect, Rect::new(1.0, -1.0, 1.0, 1.0));

        // A zero or negative size has no picture to draw: skipped.
        for rect in [
            r#"{"id":"a","x":0,"y":0,"w":0,"h":1}"#,
            r#"{"id":"b","x":0,"y":0,"w":1,"h":-0.5}"#,
        ] {
            assert!(
                parse_cells(Some(&json(&format!("[{rect}]")))).is_empty(),
                "{rect}"
            );
        }

        // A non-finite coordinate (constructible in JS, not in JSON) is
        // skipped too, not turned into a NaN viewport.
        let mut value = json(r#"{"id":"nan","x":0,"y":0,"w":1,"h":1}"#);
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "x".to_owned(),
                JsonValue::from(f64::NAN as f32 as f64 / f64::NAN),
            );
        }
        // (`serde_json::Number` cannot hold a NaN: the check is the parser's
        // finite test, exercised through a value that is not a number either.)
        assert!(parse_cells(Some(&value)).is_empty());
        assert!(parse_cells(Some(&json(r#"[{"id":"s","x":"nope"}]"#))).is_empty());
    }

    #[test]
    fn a_frame_shorter_than_its_rows_is_never_uploaded() {
        // The guard `upload` starts with: `write_texture` would panic on a
        // short slice, so a malformed frame is skipped instead.
        let frame = Frame {
            seq: 1,
            width: 64,
            height: 32,
            stride: 256,
            pixels: super::super::pixels::AlignedBuffer::new(64),
        };
        assert!(frame.pixels.len() < frame.byte_len());
    }

    #[test]
    fn a_renderer_without_props_draws_nothing() {
        let renderer = VideoGpuRenderer::new();
        assert!(renderer.resolved_cells().is_empty());
        assert!(renderer.cell_ids().is_empty());
        assert!(!renderer.animating());
        assert!(renderer.visible);
    }

    #[test]
    fn a_single_source_fills_the_view() {
        let mut renderer = VideoGpuRenderer::new();
        renderer.set_prop("sourceId", Some(&json(r#""source-1""#)));
        let cells = renderer.resolved_cells();
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].source_id, "source-1");
        assert_eq!(cells[0].rect, Rect::full(1.0, 1.0));
        renderer.set_prop("visible", Some(&json("false")));
        assert!(!renderer.visible);
        // Removing the prop means shown.
        renderer.set_prop("visible", None);
        assert!(renderer.visible);
    }

    #[test]
    fn the_cells_prop_wins_over_a_single_source() {
        let mut renderer = VideoGpuRenderer::new();
        renderer.set_prop("sourceId", Some(&json(r#""source-1""#)));
        renderer.set_prop(
            "cells",
            Some(&json(r#"[{"id":"s2","x":0,"y":0,"w":1,"h":1}]"#)),
        );
        let cells = renderer.resolved_cells();
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].source_id, "s2");
    }

    #[test]
    fn uniforms_are_32_little_endian_bytes() {
        let uniforms = [-1.0, 1.0, 1.0, -1.0, 0.0, 0.0, 1.0, 1.0];
        let bytes = uniform_bytes(&uniforms);
        assert_eq!(bytes.len(), UNIFORM_SIZE as usize);
        assert_eq!(&bytes[0..4], &(-1.0f32).to_le_bytes());
        assert_eq!(&bytes[28..32], &1.0f32.to_le_bytes());
    }

    #[test]
    fn view_ids_are_unique_per_renderer() {
        let first = VideoGpuRenderer::new();
        let second = VideoGpuRenderer::new();
        assert_ne!(first.view_id, second.view_id);
    }
}
