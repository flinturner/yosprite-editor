// CRT Pass 4: Final CRT Composite
// Applies barrel distortion, scanlines, shadow mask, vignette, chromatic aberration,
// phosphor glow, noise/flicker, rolling scanline, interference/wiggle, curves, and RGB balance.
//
// @builtin resolution
// @builtin time
// @slider curvature 0.0 1.0 0.3 "Curvature"
// @slider vignette_strength 0.0 1.0 0.25 "Vignette"
// @slider scanline_strength 0.0 1.0 0.5 "Scanline Strength"
// @slider scanroll 0.0 1.0 0.3 "Scanroll"
// @slider glow_strength 0.0 2.0 0.4 "Glow Strength"
// @slider chrom_aberration 0.0 2.0 0.5 "Chromatic Aberration"
// @slider noise_strength 0.0 1.0 0.3 "Noise"
// @slider flicker_strength 0.0 1.0 0.2 "Flicker"
// @slider wiggle 0.0 1.0 0.0 "Interference"
// @slider mask_strength 0.0 1.0 0.4 "Shadow Mask"
// @slider brightness 0.5 2.0 1.0 "Brightness"
// @slider gamma 0.3 3.0 1.0 "Gamma"
// @slider contrast 0.5 2.0 1.0 "Contrast"
// @slider r_gain 0.0 2.0 1.0 "Red"
// @slider g_gain 0.0 2.0 1.0 "Green"
// @slider b_gain 0.0 2.0 1.0 "Blue"

struct CrtUniforms {
    resolution: vec2<f32>,
    curvature: f32,
    vignette_strength: f32,
    scanline_strength: f32,
    scanroll: f32,
    time: f32,
    glow_strength: f32,
    chrom_aberration: f32,
    noise_strength: f32,
    flicker_strength: f32,
    wiggle: f32,
    mask_strength: f32,
    brightness: f32,
    gamma: f32,
    contrast: f32,
    r_gain: f32,
    g_gain: f32,
    b_gain: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
    _pad3: f32,
    _pad4: f32,
};

@group(0) @binding(0) var sharp_tex: texture_2d<f32>;   // Accumulated (sharp) image
@group(0) @binding(1) var blur_tex: texture_2d<f32>;     // Blurred (glow) image
@group(0) @binding(2) var tex_sampler: sampler;
@group(0) @binding(3) var<uniform> params: CrtUniforms;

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

// Barrel distortion: warp UV coordinates to simulate curved CRT screen
fn barrel_distort(uv: vec2<f32>, curvature: f32) -> vec2<f32> {
    let centered = uv * 2.0 - 1.0;
    let r2 = dot(centered, centered);
    let warped = centered * (1.0 + curvature * r2);
    return warped * 0.5 + 0.5;
}

// Simple hash for pseudo-random noise
fn hash13(p3: vec3<f32>) -> f32 {
    var p = fract(p3 * 0.1031);
    p += dot(p, p.zyx + 31.32);
    return fract((p.x + p.y) * p.z);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var uv = in.uv;

    // Interference / wiggle
    if params.wiggle > 0.0 {
        let wiggle_amount = params.wiggle * 0.003;
        uv.x += sin(uv.y * 40.0 + params.time * 6.0) * wiggle_amount;
        uv.x += sin(uv.y * 100.0 + params.time * 3.0) * wiggle_amount * 0.3;
    }

    // Barrel distortion
    uv = barrel_distort(uv, params.curvature);

    // Check bounds after distortion
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    // Chromatic aberration
    let ca_offset = params.chrom_aberration * 0.002;
    let r = textureSampleLevel(sharp_tex, tex_sampler, uv + vec2<f32>(ca_offset, 0.0), 0.0).r;
    let g = textureSampleLevel(sharp_tex, tex_sampler, uv, 0.0).g;
    let b = textureSampleLevel(sharp_tex, tex_sampler, uv - vec2<f32>(ca_offset, 0.0), 0.0).b;
    var color = vec3<f32>(r, g, b);

    // Phosphor glow: additive blend of blurred image
    let glow_r = textureSampleLevel(blur_tex, tex_sampler, uv + vec2<f32>(ca_offset, 0.0), 0.0).r;
    let glow_g = textureSampleLevel(blur_tex, tex_sampler, uv, 0.0).g;
    let glow_b = textureSampleLevel(blur_tex, tex_sampler, uv - vec2<f32>(ca_offset, 0.0), 0.0).b;
    let glow = vec3<f32>(glow_r, glow_g, glow_b);
    color += glow * params.glow_strength;

    // Scanlines
    let scan_y = uv.y * params.resolution.y;
    let scanline = 1.0 - params.scanline_strength * 0.5 * (1.0 - cos(scan_y * 3.14159265 * 2.0));
    color *= scanline;

    // Rolling scanline bar
    if params.scanroll > 0.0 {
        let roll_pos = fract(params.time * 0.1);
        let roll_dist = abs(uv.y - roll_pos);
        let roll_band = smoothstep(0.08, 0.0, roll_dist) * params.scanroll * 0.15;
        color += vec3<f32>(roll_band);
    }

    // Shadow mask (vertical RGB sub-pixel pattern)
    if params.mask_strength > 0.0 {
        let px = i32(uv.x * params.resolution.x);
        let mask_phase = px % 3;
        var mask = vec3<f32>(1.0);
        if mask_phase == 0 {
            mask = vec3<f32>(1.0, 1.0 - params.mask_strength * 0.5, 1.0 - params.mask_strength * 0.5);
        } else if mask_phase == 1 {
            mask = vec3<f32>(1.0 - params.mask_strength * 0.5, 1.0, 1.0 - params.mask_strength * 0.5);
        } else {
            mask = vec3<f32>(1.0 - params.mask_strength * 0.5, 1.0 - params.mask_strength * 0.5, 1.0);
        }
        color *= mask;
    }

    // Noise
    if params.noise_strength > 0.0 {
        let noise = hash13(vec3<f32>(in.uv * params.resolution, params.time * 100.0));
        color += (noise - 0.5) * params.noise_strength * 0.1;
    }

    // Flicker (temporal brightness variation)
    if params.flicker_strength > 0.0 {
        let flicker = 1.0 - params.flicker_strength * 0.02 * sin(params.time * 15.0);
        color *= flicker;
    }

    // Vignette
    let centered = uv * 2.0 - 1.0;
    let dist = dot(centered, centered);
    let vignette = 1.0 - dist * params.vignette_strength;
    color *= clamp(vignette, 0.0, 1.0);

    // Brightness
    color *= params.brightness;

    // RGB gain (color balance)
    color = vec3<f32>(
        color.r * params.r_gain,
        color.g * params.g_gain,
        color.b * params.b_gain,
    );

    // Contrast: pivot around mid-grey (0.5)
    color = (color - vec3<f32>(0.5)) * params.contrast + vec3<f32>(0.5);

    // Gamma curve: pow(color, 1/gamma)
    // gamma > 1 = darker midtones (preserves blacks), gamma < 1 = brighter
    let inv_gamma = vec3<f32>(1.0 / params.gamma);
    color = pow(max(color, vec3<f32>(0.0)), inv_gamma);

    // Clamp
    color = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(color, 1.0);
}
