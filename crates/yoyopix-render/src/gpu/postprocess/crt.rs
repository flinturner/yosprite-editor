use wgpu::util::DeviceExt;

/// Error returned when a custom shader fails to compile.
#[derive(Clone, Debug)]
pub struct ShaderCompileError {
    pub pass_name: String,
    pub message: String,
}

impl std::fmt::Display for ShaderCompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.pass_name, self.message)
    }
}

/// User-facing CRT parameters exposed as sliders.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CrtParams {
    pub curvature: f32,
    pub vignette: f32,
    pub ghosting: f32,
    pub acc_modulate: f32,
    pub blur_x: f32,
    pub blur_y: f32,
    pub scanroll: f32,
    pub wiggle: f32,
    pub time: f32,
    pub frame_count: f32,
    pub gamma: f32,
    pub contrast: f32,
    pub r_gain: f32,
    pub g_gain: f32,
    pub b_gain: f32,
    pub _pad0: f32,
}

impl Default for CrtParams {
    fn default() -> Self {
        Self {
            curvature: 0.3,
            vignette: 0.25,
            ghosting: 0.3,
            acc_modulate: 0.65,
            blur_x: 1.0,
            blur_y: 1.0,
            scanroll: 0.3,
            wiggle: 0.0,
            time: 0.0,
            frame_count: 0.0,
            gamma: 1.0,
            contrast: 1.0,
            r_gain: 1.0,
            g_gain: 1.0,
            b_gain: 1.0,
            _pad0: 0.0,
        }
    }
}

// ── Shader sources (included at compile time) ──

pub const ACCUM_SHADER: &str = include_str!("../../../../../assets/shaders/crt_accumulate.wgsl");
pub const BLUR_SHADER: &str = include_str!("../../../../../assets/shaders/crt_blur.wgsl");
pub const FINAL_SHADER: &str = include_str!("../../../../../assets/shaders/crt_final.wgsl");

// ── Per-pass uniform structs (must match WGSL layout) ──

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct AccumUniforms {
    acc_modulate: f32,
    ghosting: f32,
    _pad0: f32,
    _pad1: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniforms {
    direction: [f32; 2],
    blur_amount: f32,
    _pad: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CrtFinalUniforms {
    resolution: [f32; 2],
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
}

/// Holds all GPU resources for the 4-pass CRT post-processing chain.
#[allow(dead_code)]
pub struct CrtEffect {
    // Pipelines
    accum_pipeline: wgpu::RenderPipeline,
    blur_pipeline: wgpu::RenderPipeline,
    final_pipeline: wgpu::RenderPipeline,

    // Source texture (uploaded from CPU each frame)
    source_tex: wgpu::Texture,
    source_view: wgpu::TextureView,

    // Intermediate textures
    accum_tex: wgpu::Texture,
    accum_view: wgpu::TextureView,
    blur_h_tex: wgpu::Texture,
    blur_h_view: wgpu::TextureView,
    blur_v_tex: wgpu::Texture,
    blur_v_view: wgpu::TextureView,

    // Feedback (ping-pong) for frame persistence
    feedback_tex: wgpu::Texture,
    feedback_view: wgpu::TextureView,

    // Uniform buffers
    accum_ub: wgpu::Buffer,
    blur_h_ub: wgpu::Buffer,
    blur_v_ub: wgpu::Buffer,
    final_ub: wgpu::Buffer,

    // Bind groups
    accum_bg: wgpu::BindGroup,
    blur_h_bg: wgpu::BindGroup,
    blur_v_bg: wgpu::BindGroup,
    final_bg: wgpu::BindGroup,

    // Bind group layouts (needed for recreation on resize)
    accum_bgl: wgpu::BindGroupLayout,
    blur_bgl: wgpu::BindGroupLayout,
    final_bgl: wgpu::BindGroupLayout,

    // Sampler
    linear_sampler: wgpu::Sampler,

    // Canvas dimensions
    width: u32,
    height: u32,

    // Target format for the final pass output
    target_format: wgpu::TextureFormat,
}

const INTERMEDIATE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

impl CrtEffect {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("CRT Linear Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // ── Create textures ──
        let source_tex = Self::create_texture(device, width, height, wgpu::TextureFormat::Rgba8UnormSrgb, "CRT Source", true);
        let source_view = source_tex.create_view(&Default::default());

        let accum_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT Accum", false);
        let accum_view = accum_tex.create_view(&Default::default());

        let blur_h_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT BlurH", false);
        let blur_h_view = blur_h_tex.create_view(&Default::default());

        let blur_v_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT BlurV", false);
        let blur_v_view = blur_v_tex.create_view(&Default::default());

        let feedback_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT Feedback", false);
        let feedback_view = feedback_tex.create_view(&Default::default());

        // ── Uniform buffers ──
        let accum_ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CRT Accum UB"),
            contents: bytemuck::bytes_of(&AccumUniforms { acc_modulate: 0.65, ghosting: 0.3, _pad0: 0.0, _pad1: 0.0 }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let blur_h_ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CRT BlurH UB"),
            contents: bytemuck::bytes_of(&BlurUniforms { direction: [1.0 / width as f32, 0.0], blur_amount: 1.0, _pad: 0.0 }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let blur_v_ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CRT BlurV UB"),
            contents: bytemuck::bytes_of(&BlurUniforms { direction: [0.0, 1.0 / height as f32], blur_amount: 1.0, _pad: 0.0 }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let final_ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("CRT Final UB"),
            contents: bytemuck::bytes_of(&CrtFinalUniforms {
                resolution: [width as f32, height as f32],
                curvature: 0.3,
                vignette_strength: 0.25,
                scanline_strength: 0.5,
                scanroll: 0.3,
                time: 0.0,
                glow_strength: 0.4,
                chrom_aberration: 0.5,
                noise_strength: 0.3,
                flicker_strength: 0.2,
                wiggle: 0.0,
                mask_strength: 0.4,
                brightness: 1.0,
                gamma: 1.0,
                contrast: 1.0,
                r_gain: 1.0,
                g_gain: 1.0,
                b_gain: 1.0,
                _pad0: 0.0,
                _pad1: 0.0,
                _pad2: 0.0,
                _pad3: 0.0,
                _pad4: 0.0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        // ── Bind group layouts ──
        let accum_bgl = Self::create_accum_bgl(device);
        let blur_bgl = Self::create_blur_bgl(device);
        let final_bgl = Self::create_final_bgl(device);

        // ── Bind groups ──
        let accum_bg = Self::create_accum_bg(device, &accum_bgl, &source_view, &feedback_view, &linear_sampler, &accum_ub);
        let blur_h_bg = Self::create_blur_bg(device, &blur_bgl, &accum_view, &linear_sampler, &blur_h_ub);
        let blur_v_bg = Self::create_blur_bg(device, &blur_bgl, &blur_h_view, &linear_sampler, &blur_v_ub);
        let final_bg = Self::create_final_bg(device, &final_bgl, &accum_view, &blur_v_view, &linear_sampler, &final_ub);

        // ── Pipelines ──
        let accum_pipeline = Self::create_pipeline(device, &accum_bgl, ACCUM_SHADER, "CRT Accum", INTERMEDIATE_FORMAT);
        let blur_pipeline = Self::create_pipeline(device, &blur_bgl, BLUR_SHADER, "CRT Blur", INTERMEDIATE_FORMAT);
        let final_pipeline = Self::create_pipeline(device, &final_bgl, FINAL_SHADER, "CRT Final", target_format);

        Self {
            accum_pipeline,
            blur_pipeline,
            final_pipeline,
            source_tex,
            source_view,
            accum_tex,
            accum_view,
            blur_h_tex,
            blur_h_view,
            blur_v_tex,
            blur_v_view,
            feedback_tex,
            feedback_view,
            accum_ub,
            blur_h_ub,
            blur_v_ub,
            final_ub,
            accum_bg,
            blur_h_bg,
            blur_v_bg,
            final_bg,
            accum_bgl,
            blur_bgl,
            final_bgl,
            linear_sampler,
            width,
            height,
            target_format,
        }
    }

    /// Recreate intermediate textures and bind groups if canvas dimensions changed.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;

        self.source_tex = Self::create_texture(device, width, height, wgpu::TextureFormat::Rgba8UnormSrgb, "CRT Source", true);
        self.source_view = self.source_tex.create_view(&Default::default());

        self.accum_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT Accum", false);
        self.accum_view = self.accum_tex.create_view(&Default::default());

        self.blur_h_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT BlurH", false);
        self.blur_h_view = self.blur_h_tex.create_view(&Default::default());

        self.blur_v_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT BlurV", false);
        self.blur_v_view = self.blur_v_tex.create_view(&Default::default());

        self.feedback_tex = Self::create_texture(device, width, height, INTERMEDIATE_FORMAT, "CRT Feedback", false);
        self.feedback_view = self.feedback_tex.create_view(&Default::default());

        // Recreate bind groups
        self.accum_bg = Self::create_accum_bg(device, &self.accum_bgl, &self.source_view, &self.feedback_view, &self.linear_sampler, &self.accum_ub);
        self.blur_h_bg = Self::create_blur_bg(device, &self.blur_bgl, &self.accum_view, &self.linear_sampler, &self.blur_h_ub);
        self.blur_v_bg = Self::create_blur_bg(device, &self.blur_bgl, &self.blur_h_view, &self.linear_sampler, &self.blur_v_ub);
        self.final_bg = Self::create_final_bg(device, &self.final_bgl, &self.accum_view, &self.blur_v_view, &self.linear_sampler, &self.final_ub);
    }

    /// Upload the CPU-composited RGBA buffer to the source texture.
    pub fn upload_source(&self, queue: &wgpu::Queue, rgba_data: &[u8]) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.source_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Update uniform buffers from CrtParams.
    pub fn update_params(&self, queue: &wgpu::Queue, params: &CrtParams) {
        queue.write_buffer(&self.accum_ub, 0, bytemuck::bytes_of(&AccumUniforms {
            acc_modulate: params.acc_modulate,
            ghosting: params.ghosting,
            _pad0: 0.0,
            _pad1: 0.0,
        }));

        queue.write_buffer(&self.blur_h_ub, 0, bytemuck::bytes_of(&BlurUniforms {
            direction: [1.0 / self.width as f32, 0.0],
            blur_amount: params.blur_x,
            _pad: 0.0,
        }));

        queue.write_buffer(&self.blur_v_ub, 0, bytemuck::bytes_of(&BlurUniforms {
            direction: [0.0, 1.0 / self.height as f32],
            blur_amount: params.blur_y,
            _pad: 0.0,
        }));

        queue.write_buffer(&self.final_ub, 0, bytemuck::bytes_of(&CrtFinalUniforms {
            resolution: [self.width as f32, self.height as f32],
            curvature: params.curvature,
            vignette_strength: params.vignette,
            scanline_strength: 0.5,
            scanroll: params.scanroll,
            time: params.time,
            glow_strength: 0.4,
            chrom_aberration: 0.5,
            noise_strength: 0.3,
            flicker_strength: 0.2,
            wiggle: params.wiggle,
            mask_strength: 0.4,
            brightness: 1.0,
            gamma: params.gamma,
            contrast: params.contrast,
            r_gain: params.r_gain,
            g_gain: params.g_gain,
            b_gain: params.b_gain,
            _pad0: 0.0,
            _pad1: 0.0,
            _pad2: 0.0,
            _pad3: 0.0,
            _pad4: 0.0,
        }));
    }

    /// Write raw bytes directly to the uniform buffers.
    /// Used when custom shaders define their own uniform layouts via @slider annotations.
    /// Each `_data` slice must match the size expected by the corresponding shader's struct.
    /// If a buffer needs to grow, it is recreated along with its bind group.
    pub fn update_raw_uniforms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        accum_data: &[u8],
        blur_h_data: &[u8],
        blur_v_data: &[u8],
        final_data: &[u8],
    ) {
        ensure_buffer_size(device, &mut self.accum_ub, accum_data.len(), "CRT Accum UB");
        queue.write_buffer(&self.accum_ub, 0, accum_data);

        ensure_buffer_size(device, &mut self.blur_h_ub, blur_h_data.len(), "CRT BlurH UB");
        queue.write_buffer(&self.blur_h_ub, 0, blur_h_data);

        ensure_buffer_size(device, &mut self.blur_v_ub, blur_v_data.len(), "CRT BlurV UB");
        queue.write_buffer(&self.blur_v_ub, 0, blur_v_data);

        ensure_buffer_size(device, &mut self.final_ub, final_data.len(), "CRT Final UB");
        queue.write_buffer(&self.final_ub, 0, final_data);

        // Recreate bind groups since buffers may have changed
        self.accum_bg = Self::create_accum_bg(device, &self.accum_bgl, &self.source_view, &self.feedback_view, &self.linear_sampler, &self.accum_ub);
        self.blur_h_bg = Self::create_blur_bg(device, &self.blur_bgl, &self.accum_view, &self.linear_sampler, &self.blur_h_ub);
        self.blur_v_bg = Self::create_blur_bg(device, &self.blur_bgl, &self.blur_h_view, &self.linear_sampler, &self.blur_v_ub);
        self.final_bg = Self::create_final_bg(device, &self.final_bgl, &self.accum_view, &self.blur_v_view, &self.linear_sampler, &self.final_ub);
    }

    /// Run the 4-pass CRT shader chain using the provided command encoder.
    /// After this, the result is in `accum_tex` (sharp) and `blur_v_tex` (glow).
    pub fn run_passes(&self, encoder: &mut wgpu::CommandEncoder) {
        // Pass 1: Accumulate (source + feedback → accum)
        Self::fullscreen_pass(encoder, &self.accum_pipeline, &self.accum_bg, &self.accum_view, "CRT Accum Pass", INTERMEDIATE_FORMAT);

        // Pass 2: Blur Horizontal (accum → blur_h)
        Self::fullscreen_pass(encoder, &self.blur_pipeline, &self.blur_h_bg, &self.blur_h_view, "CRT BlurH Pass", INTERMEDIATE_FORMAT);

        // Pass 3: Blur Vertical (blur_h → blur_v)
        Self::fullscreen_pass(encoder, &self.blur_pipeline, &self.blur_v_bg, &self.blur_v_view, "CRT BlurV Pass", INTERMEDIATE_FORMAT);

        // Copy accum → feedback for next frame's persistence
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.accum_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.feedback_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Draw the final CRT composite into the provided render pass.
    /// This is called during egui's paint phase.
    pub fn draw_final(&self, render_pass: &mut wgpu::RenderPass<'static>) {
        render_pass.set_pipeline(&self.final_pipeline);
        render_pass.set_bind_group(0, &self.final_bg, &[]);
        render_pass.draw(0..3, 0..1);
    }

    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }

    /// Try to compile custom shader sources and swap pipelines on success.
    /// On failure, returns the error and leaves existing pipelines unchanged.
    ///
    /// Validates WGSL with naga BEFORE creating GPU resources, so invalid
    /// shaders are caught synchronously (even on WebGPU/WASM where
    /// `create_shader_module` doesn't report errors synchronously).
    pub fn try_recompile_pipelines(
        &mut self,
        device: &wgpu::Device,
        accum_src: &str,
        blur_src: &str,
        final_src: &str,
    ) -> Result<(), ShaderCompileError> {
        // Step 1: Validate all 3 shaders with naga BEFORE touching GPU state.
        for (name, src) in [("Accumulate", accum_src), ("Blur", blur_src), ("Final", final_src)] {
            validate_wgsl(name, src)?;
        }

        // Step 2: All shaders are valid WGSL — create GPU pipelines.
        let passes: [(&str, &str, &wgpu::BindGroupLayout, wgpu::TextureFormat); 3] = [
            ("Accumulate", accum_src, &self.accum_bgl, INTERMEDIATE_FORMAT),
            ("Blur", blur_src, &self.blur_bgl, INTERMEDIATE_FORMAT),
            ("Final", final_src, &self.final_bgl, self.target_format),
        ];

        let mut new_pipelines = Vec::with_capacity(3);
        for (name, src, bgl, fmt) in &passes {
            let pipeline = Self::create_pipeline(device, bgl, src, name, *fmt);
            new_pipelines.push(pipeline);
        }

        // Step 3: Swap pipelines.
        self.accum_pipeline = new_pipelines.remove(0);
        self.blur_pipeline = new_pipelines.remove(0);
        self.final_pipeline = new_pipelines.remove(0);

        Ok(())
    }

    /// Render one frame through the full CRT pipeline and return RGBA bytes.
    /// Used for GIF export with shader effects.
    pub fn render_to_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_input: &[u8],
        params: &CrtParams,
    ) -> Vec<u8> {
        self.upload_source(queue, rgba_input);
        self.update_params(queue, params);

        // Create a temporary output texture for the final pass
        let output_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("CRT Export Output"),
            size: wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let output_view = output_tex.create_view(&Default::default());

        // We need a final pipeline that targets Rgba8UnormSrgb for readback.
        // If self.target_format is already Rgba8UnormSrgb, use existing pipeline.
        // Otherwise create a temporary one.
        let needs_temp_pipeline = self.target_format != wgpu::TextureFormat::Rgba8UnormSrgb;
        let temp_pipeline = if needs_temp_pipeline {
            Some(Self::create_pipeline(
                device,
                &self.final_bgl,
                FINAL_SHADER,
                "CRT Export Final",
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ))
        } else {
            None
        };

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("CRT Export Encoder"),
        });

        // Run passes 1-3 (accumulate + blur h + blur v)
        self.run_passes(&mut encoder);

        // Pass 4: Final composite into output texture
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("CRT Export Final Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let pipeline = temp_pipeline.as_ref().unwrap_or(&self.final_pipeline);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.final_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // Copy output texture to staging buffer
        let bytes_per_row = self.width * 4;
        // wgpu requires rows aligned to 256 bytes
        let padded_bytes_per_row = (bytes_per_row + 255) & !255;
        let buffer_size = (padded_bytes_per_row * self.height) as u64;

        let staging_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("CRT Export Staging"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &output_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );

        queue.submit(std::iter::once(encoder.finish()));

        // Map and read back
        let slice = staging_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });
        rx.recv().unwrap().unwrap();

        let mapped = slice.get_mapped_range();
        let mut result = Vec::with_capacity((self.width * self.height * 4) as usize);
        for row in 0..self.height {
            let start = (row * padded_bytes_per_row) as usize;
            let end = start + (self.width * 4) as usize;
            result.extend_from_slice(&mapped[start..end]);
        }
        drop(mapped);
        staging_buffer.unmap();

        result
    }

    // ── Private helpers ──

    fn create_texture(device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat, label: &str, copy_dst: bool) -> wgpu::Texture {
        let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
        if copy_dst {
            usage |= wgpu::TextureUsages::COPY_DST;
        }
        // Intermediate textures need COPY_SRC for feedback copy
        if format == INTERMEDIATE_FORMAT {
            usage |= wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        }
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    }

    fn create_accum_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("CRT Accum BGL"),
            entries: &[
                // binding 0: current texture
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                // binding 1: feedback texture
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                // binding 2: sampler
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // binding 3: uniforms
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        })
    }

    fn create_blur_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("CRT Blur BGL"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        })
    }

    fn create_final_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("CRT Final BGL"),
            entries: &[
                // binding 0: sharp (accumulated) texture
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                // binding 1: blur (glow) texture
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                // binding 2: sampler
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // binding 3: uniforms
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        })
    }

    fn create_accum_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        source_view: &wgpu::TextureView,
        feedback_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        ub: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CRT Accum BG"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(feedback_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: ub.as_entire_binding() },
            ],
        })
    }

    fn create_blur_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        input_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        ub: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CRT Blur BG"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(input_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: ub.as_entire_binding() },
            ],
        })
    }

    fn create_final_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sharp_view: &wgpu::TextureView,
        blur_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        ub: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("CRT Final BG"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(sharp_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(blur_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: ub.as_entire_binding() },
            ],
        })
    }

    fn create_pipeline(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        shader_source: &str,
        label: &str,
        target_format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(shader_source.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(bgl)],
            immediate_size: 0,
        });

        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[], // fullscreen triangle from vertex_index
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    fn fullscreen_pass(
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        bind_group: &wgpu::BindGroup,
        target_view: &wgpu::TextureView,
        label: &str,
        _format: wgpu::TextureFormat,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1); // fullscreen triangle
    }
}

/// Recreate a uniform buffer if it's too small for the needed size.
fn ensure_buffer_size(device: &wgpu::Device, buffer: &mut wgpu::Buffer, needed: usize, label: &str) {
    if buffer.size() < needed as u64 {
        *buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: needed as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
    }
}

/// Validate WGSL source using naga's parser and validator.
/// This catches syntax errors and type mismatches BEFORE creating GPU resources,
/// which is critical on WebGPU/WASM where `create_shader_module` fails silently.
fn validate_wgsl(pass_name: &str, source: &str) -> Result<(), ShaderCompileError> {
    if source.trim().is_empty() {
        return Err(ShaderCompileError {
            pass_name: pass_name.to_string(),
            message: "Shader source is empty".into(),
        });
    }

    let module = naga::front::wgsl::parse_str(source).map_err(|e| {
        ShaderCompileError {
            pass_name: pass_name.to_string(),
            message: format!("{}", e),
        }
    })?;

    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator.validate(&module).map_err(|e| {
        ShaderCompileError {
            pass_name: pass_name.to_string(),
            message: format!("{}", e),
        }
    })?;

    // Check required entry points exist
    let has_vs = module.entry_points.iter().any(|ep| ep.name == "vs_main");
    let has_fs = module.entry_points.iter().any(|ep| ep.name == "fs_main");
    if !has_vs {
        return Err(ShaderCompileError {
            pass_name: pass_name.to_string(),
            message: "Missing required vertex entry point: fn vs_main".into(),
        });
    }
    if !has_fs {
        return Err(ShaderCompileError {
            pass_name: pass_name.to_string(),
            message: "Missing required fragment entry point: fn fs_main".into(),
        });
    }

    Ok(())
}
