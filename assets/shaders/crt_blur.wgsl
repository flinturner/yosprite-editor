// CRT Pass 2-3: Separable 9-tap Gaussian Blur
// Used twice: once horizontal, once vertical, for phosphor glow effect.
//
// @slider blur_amount 0.0 4.0 1.0 "Blur Amount"

struct BlurUniforms {
    direction: vec2<f32>,   // (1/w, 0) for H or (0, 1/h) for V
    blur_amount: f32,       // Blur radius multiplier
    _pad: f32,
};

@group(0) @binding(0) var input_tex: texture_2d<f32>;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var<uniform> params: BlurUniforms;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VertexOutput {
    var out: VertexOutput;
    let x = f32(i32(vi & 1u)) * 4.0 - 1.0;
    let y = f32(i32(vi >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // 9-tap Gaussian weights (sigma ~2.0)
    let w0 = 0.227027;
    let w1 = 0.194596;
    let w2 = 0.121597;
    let w3 = 0.054054;
    let w4 = 0.016216;

    let step = params.direction * params.blur_amount;

    var result = textureSampleLevel(input_tex, tex_sampler, in.uv, 0.0) * w0;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv + step * 1.0, 0.0) * w1;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv - step * 1.0, 0.0) * w1;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv + step * 2.0, 0.0) * w2;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv - step * 2.0, 0.0) * w2;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv + step * 3.0, 0.0) * w3;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv - step * 3.0, 0.0) * w3;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv + step * 4.0, 0.0) * w4;
    result += textureSampleLevel(input_tex, tex_sampler, in.uv - step * 4.0, 0.0) * w4;

    return result;
}
