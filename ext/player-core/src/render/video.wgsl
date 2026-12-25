// The quad a video cell draws. One draw per source, positioned by the
// uniform block: per-cell views pass the whole view, the shared-grid view
// passes each cell's sub-rectangle (SPEC §8.2). The fragment shader forces
// the output alpha to 1.0 so the fourth byte of libmpv's `"bgra"` (zimg leaves
// it 0) or `"bgr0"` (undefined) can never punch a see-through hole (SPEC
// §8.3).

struct Uniforms {
    // [left, top, right, bottom] in clip space (y up, the view's y is down).
    rect: vec4<f32>,
    // [u0, v0, u1, v1], v measured from the top row of the software frame.
    uv: vec4<f32>,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(1) @binding(0) var frame_texture: texture_2d<f32>;
@group(1) @binding(1) var frame_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    // Two triangles, corner coordinates with (0, 0) at the cell's top left.
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let corner = corners[index];
    var output: VertexOutput;
    output.position = vec4<f32>(
        mix(uniforms.rect.x, uniforms.rect.z, corner.x),
        mix(uniforms.rect.y, uniforms.rect.w, corner.y),
        0.0,
        1.0,
    );
    output.uv = vec2<f32>(
        mix(uniforms.uv.x, uniforms.uv.z, corner.x),
        mix(uniforms.uv.y, uniforms.uv.w, corner.y),
    );
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let frame = textureSample(frame_texture, frame_sampler, input.uv);
    // Premultiplied over the black the pass cleared: alpha stays 1.
    return vec4<f32>(frame.rgb, 1.0);
}
