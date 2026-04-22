// CRT Pass 1: Frame Accumulation
// Blends the current frame with the previous frame for phosphor persistence (ghosting).
//
// @slider acc_modulate 0.0 1.0 0.65 "Persistence"
// @slider ghosting 0.0 1.0 0.3 "Ghosting"

struct AccumUniforms {
    acc_modulate: f32,  // How much of the old frame to keep (0=none, 1=full)
    ghosting: f32,      // Ghosting intensity
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0) var current_tex: texture_2d<f32>;
@group(0) @binding(1) var feedback_tex: texture_2d<f32>;
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> params: AccumUniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Fullscreen triangle from vertex index (no vertex buffer needed)
@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    // Generate a fullscreen triangle
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let current = textureSampleLevel(current_tex, tex_sampler, in.uv, 0.0);
    let feedback = textureSampleLevel(feedback_tex, tex_sampler, in.uv, 0.0);

    // Blend: mix current with feedback based on ghosting amount
    let blend = params.ghosting * params.acc_modulate;
    let result = mix(current, feedback, vec4<f32>(blend));

    return result;
}
