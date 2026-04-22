//! CPU-based CRT post-processing for GIF/image export.
//!
//! Replicates the 4-pass GPU CRT pipeline (accumulate, blur H, blur V, final composite)
//! entirely on the CPU. This avoids the `device.poll(Wait)` deadlock that occurs when
//! doing GPU readback on WASM/WebGPU.

use crate::CrtParams;

/// CPU CRT renderer with frame-to-frame persistence (ghosting feedback buffer).
pub struct CrtCpuEffect {
    width: u32,
    height: u32,
    /// Feedback buffer for ghosting/persistence (linear RGB, 4 floats per pixel).
    feedback: Vec<f32>,
}

impl CrtCpuEffect {
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width * height * 4) as usize;
        Self {
            width,
            height,
            feedback: vec![0.0; len],
        }
    }

    /// Process one frame through the full CRT pipeline, returning sRGB RGBA bytes.
    pub fn process_frame(&mut self, rgba_srgb: &[u8], params: &CrtParams) -> Vec<u8> {
        let w = self.width as usize;
        let h = self.height as usize;
        let npx = w * h;

        // Convert input sRGB to linear float
        let mut linear = vec![0.0f32; npx * 4];
        for i in 0..npx {
            linear[i * 4] = srgb_to_linear(rgba_srgb[i * 4]);
            linear[i * 4 + 1] = srgb_to_linear(rgba_srgb[i * 4 + 1]);
            linear[i * 4 + 2] = srgb_to_linear(rgba_srgb[i * 4 + 2]);
            linear[i * 4 + 3] = rgba_srgb[i * 4 + 3] as f32 / 255.0;
        }

        // ── Pass 1: Accumulate (blend current with feedback for ghosting) ──
        let blend = params.ghosting * params.acc_modulate;
        let mut accum = vec![0.0f32; npx * 4];
        for i in 0..npx * 4 {
            accum[i] = lerp(linear[i], self.feedback[i], blend);
        }
        // Update feedback for next frame
        self.feedback.copy_from_slice(&accum);

        // ── Pass 2-3: Separable 9-tap Gaussian blur ──
        let blur_h = gaussian_blur_1d(&accum, w, h, params.blur_x / w as f32, 0.0);
        let blurred = gaussian_blur_1d(&blur_h, w, h, 0.0, params.blur_y / h as f32);

        // ── Pass 4: Final CRT composite ──
        let resolution = [w as f32, h as f32];
        let mut output = vec![0u8; npx * 4];

        for py in 0..h {
            for px in 0..w {
                let mut uv = [px as f32 / (w as f32 - 1.0).max(1.0),
                              py as f32 / (h as f32 - 1.0).max(1.0)];

                // Interference / wiggle
                if params.wiggle > 0.0 {
                    let wiggle_amount = params.wiggle * 0.003;
                    uv[0] += (uv[1] * 40.0 + params.time * 6.0).sin() * wiggle_amount;
                    uv[0] += (uv[1] * 100.0 + params.time * 3.0).sin() * wiggle_amount * 0.3;
                }

                // Barrel distortion
                uv = barrel_distort(uv, params.curvature);

                // Out of bounds → black
                if uv[0] < 0.0 || uv[0] > 1.0 || uv[1] < 0.0 || uv[1] > 1.0 {
                    let idx = (py * w + px) * 4;
                    output[idx] = 0;
                    output[idx + 1] = 0;
                    output[idx + 2] = 0;
                    output[idx + 3] = 255;
                    continue;
                }

                // Chromatic aberration
                let ca_offset = 0.5 * 0.002; // chrom_aberration hardcoded 0.5
                let r = sample_linear(&accum, w, h, uv[0] + ca_offset, uv[1], 0);
                let g = sample_linear(&accum, w, h, uv[0], uv[1], 1);
                let b = sample_linear(&accum, w, h, uv[0] - ca_offset, uv[1], 2);
                let mut color = [r, g, b];

                // Phosphor glow (blurred image with CA)
                let glow_strength = 0.4;
                let glow_r = sample_linear(&blurred, w, h, uv[0] + ca_offset, uv[1], 0);
                let glow_g = sample_linear(&blurred, w, h, uv[0], uv[1], 1);
                let glow_b = sample_linear(&blurred, w, h, uv[0] - ca_offset, uv[1], 2);
                color[0] += glow_r * glow_strength;
                color[1] += glow_g * glow_strength;
                color[2] += glow_b * glow_strength;

                // Scanlines
                let scanline_strength = 0.5;
                let scan_y = uv[1] * resolution[1];
                let scanline = 1.0 - scanline_strength * 0.5
                    * (1.0 - (scan_y * std::f32::consts::PI * 2.0).cos());
                color[0] *= scanline;
                color[1] *= scanline;
                color[2] *= scanline;

                // Rolling scanline bar
                if params.scanroll > 0.0 {
                    let roll_pos = (params.time * 0.1).fract();
                    let roll_dist = (uv[1] - roll_pos).abs();
                    let roll_band = smoothstep(0.08, 0.0, roll_dist) * params.scanroll * 0.15;
                    color[0] += roll_band;
                    color[1] += roll_band;
                    color[2] += roll_band;
                }

                // Shadow mask (vertical RGB sub-pixel pattern)
                let mask_strength = 0.4;
                if mask_strength > 0.0 {
                    let mask_px = (uv[0] * resolution[0]) as i32;
                    let mask_phase = ((mask_px % 3) + 3) % 3;
                    let mask = match mask_phase {
                        0 => [1.0, 1.0 - mask_strength * 0.5, 1.0 - mask_strength * 0.5],
                        1 => [1.0 - mask_strength * 0.5, 1.0, 1.0 - mask_strength * 0.5],
                        _ => [1.0 - mask_strength * 0.5, 1.0 - mask_strength * 0.5, 1.0],
                    };
                    color[0] *= mask[0];
                    color[1] *= mask[1];
                    color[2] *= mask[2];
                }

                // Noise
                let noise_strength = 0.3;
                if noise_strength > 0.0 {
                    let orig_uv = [px as f32 / (w as f32 - 1.0).max(1.0),
                                   py as f32 / (h as f32 - 1.0).max(1.0)];
                    let noise = hash13(
                        orig_uv[0] * resolution[0],
                        orig_uv[1] * resolution[1],
                        params.time * 100.0,
                    );
                    let n = (noise - 0.5) * noise_strength * 0.1;
                    color[0] += n;
                    color[1] += n;
                    color[2] += n;
                }

                // Flicker
                let flicker_strength = 0.2;
                if flicker_strength > 0.0 {
                    let flicker = 1.0 - flicker_strength * 0.02 * (params.time * 15.0).sin();
                    color[0] *= flicker;
                    color[1] *= flicker;
                    color[2] *= flicker;
                }

                // Vignette
                let centered = [uv[0] * 2.0 - 1.0, uv[1] * 2.0 - 1.0];
                let dist = centered[0] * centered[0] + centered[1] * centered[1];
                let vignette = (1.0 - dist * params.vignette).clamp(0.0, 1.0);
                color[0] *= vignette;
                color[1] *= vignette;
                color[2] *= vignette;

                // Brightness (hardcoded 1.0 in update_params)
                // color unchanged

                // RGB gain
                color[0] *= params.r_gain;
                color[1] *= params.g_gain;
                color[2] *= params.b_gain;

                // Contrast: pivot around mid-grey (0.5 in linear)
                color[0] = (color[0] - 0.5) * params.contrast + 0.5;
                color[1] = (color[1] - 0.5) * params.contrast + 0.5;
                color[2] = (color[2] - 0.5) * params.contrast + 0.5;

                // Gamma
                let inv_gamma = 1.0 / params.gamma;
                color[0] = color[0].max(0.0).powf(inv_gamma);
                color[1] = color[1].max(0.0).powf(inv_gamma);
                color[2] = color[2].max(0.0).powf(inv_gamma);

                // Clamp
                color[0] = color[0].clamp(0.0, 1.0);
                color[1] = color[1].clamp(0.0, 1.0);
                color[2] = color[2].clamp(0.0, 1.0);

                // Convert linear back to sRGB and write output
                let idx = (py * w + px) * 4;
                output[idx] = linear_to_srgb(color[0]);
                output[idx + 1] = linear_to_srgb(color[1]);
                output[idx + 2] = linear_to_srgb(color[2]);
                output[idx + 3] = 255;
            }
        }

        output
    }
}

// ── Helper functions ──

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Barrel distortion matching the GPU shader.
fn barrel_distort(uv: [f32; 2], curvature: f32) -> [f32; 2] {
    let cx = uv[0] * 2.0 - 1.0;
    let cy = uv[1] * 2.0 - 1.0;
    let r2 = cx * cx + cy * cy;
    let factor = 1.0 + curvature * r2;
    [cx * factor * 0.5 + 0.5, cy * factor * 0.5 + 0.5]
}

/// Hash function matching the GPU shader's `hash13`.
fn hash13(x: f32, y: f32, z: f32) -> f32 {
    let mut px = (x * 0.1031).fract();
    let mut py = (y * 0.1031).fract();
    let mut pz = (z * 0.1031).fract();
    let dot = px * (pz + 31.32) + py * (px + 31.32) + pz * (py + 31.32);
    px += dot;
    py += dot;
    pz += dot;
    ((px + py) * pz).fract()
}

/// Bilinear sample from a linear float buffer, single channel.
fn sample_linear(buf: &[f32], w: usize, h: usize, u: f32, v: f32, channel: usize) -> f32 {
    let fx = u * (w as f32 - 1.0);
    let fy = v * (h as f32 - 1.0);
    let x0 = (fx.floor() as isize).clamp(0, w as isize - 1) as usize;
    let y0 = (fy.floor() as isize).clamp(0, h as isize - 1) as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = fx.fract();
    let fy = fy.fract();

    let c00 = buf[(y0 * w + x0) * 4 + channel];
    let c10 = buf[(y0 * w + x1) * 4 + channel];
    let c01 = buf[(y1 * w + x0) * 4 + channel];
    let c11 = buf[(y1 * w + x1) * 4 + channel];

    lerp(lerp(c00, c10, fx), lerp(c01, c11, fx), fy)
}

/// Separable 9-tap Gaussian blur (matches crt_blur.wgsl).
fn gaussian_blur_1d(src: &[f32], w: usize, h: usize, dx: f32, dy: f32) -> Vec<f32> {
    let npx = w * h;
    let mut dst = vec![0.0f32; npx * 4];

    const W0: f32 = 0.227027;
    const W1: f32 = 0.194596;
    const W2: f32 = 0.121597;
    const W3: f32 = 0.054054;
    const W4: f32 = 0.016216;
    let weights = [W0, W1, W2, W3, W4];

    for py in 0..h {
        for px in 0..w {
            let u = px as f32 / (w as f32 - 1.0).max(1.0);
            let v = py as f32 / (h as f32 - 1.0).max(1.0);
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut a = 0.0f32;

            for (i, &wt) in weights.iter().enumerate() {
                let offsets: &[f32] = if i == 0 { &[0.0] } else { &[i as f32, -(i as f32)] };
                for &off in offsets {
                    let su = u + dx * off;
                    let sv = v + dy * off;
                    r += sample_linear(src, w, h, su, sv, 0) * wt;
                    g += sample_linear(src, w, h, su, sv, 1) * wt;
                    b += sample_linear(src, w, h, su, sv, 2) * wt;
                    a += sample_linear(src, w, h, su, sv, 3) * wt;
                }
            }

            let idx = (py * w + px) * 4;
            dst[idx] = r;
            dst[idx + 1] = g;
            dst[idx + 2] = b;
            dst[idx + 3] = a;
        }
    }

    dst
}

/// sRGB byte → linear float (approximate inverse sRGB).
fn srgb_to_linear(v: u8) -> f32 {
    let s = v as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear float → sRGB byte.
fn linear_to_srgb(v: f32) -> u8 {
    let s = if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}
