use eframe::egui_wgpu;
use yoyopix_render::{CrtEffect, CrtParams, ShaderCompileError};
use std::sync::{Arc, Mutex};

/// GPU resources stored in egui_wgpu's `Renderer::callback_resources` TypeMap.
/// Persists across frames.
pub struct CanvasGpuResources {
    pub crt: Option<CrtEffect>,
    pub target_format: wgpu::TextureFormat,
    /// Pending shader sources to compile (set by UI, consumed by prepare()).
    pub pending_shaders: Arc<Mutex<Option<(String, String, String)>>>,
    /// Last compilation result (read by UI to show errors).
    pub compile_result: Arc<Mutex<Option<Result<(), ShaderCompileError>>>>,
    /// Active custom shader sources (for re-applying after CrtEffect recreation).
    pub active_shaders: Option<(String, String, String)>,
}

impl CanvasGpuResources {
    pub fn new(target_format: wgpu::TextureFormat) -> Self {
        Self {
            crt: None,
            target_format,
            pending_shaders: Arc::new(Mutex::new(None)),
            compile_result: Arc::new(Mutex::new(None)),
            active_shaders: None,
        }
    }
}

/// Raw uniform byte buffers for all 4 passes (when using dynamic @slider annotations).
pub struct CustomUniformData {
    pub accum: Vec<u8>,
    pub blur_h: Vec<u8>,
    pub blur_v: Vec<u8>,
    pub final_pass: Vec<u8>,
}

/// Per-frame data carried by the paint callback.
pub struct CrtPaintCallback {
    pub rgba_buffer: Vec<u8>,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub params: CrtParams,
    /// If set, use these raw uniform bytes instead of CrtParams.
    pub custom_uniforms: Option<CustomUniformData>,
}

impl egui_wgpu::CallbackTrait for CrtPaintCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let resources = callback_resources
            .get_mut::<CanvasGpuResources>()
            .expect("CanvasGpuResources not initialized");

        // Create or resize CRT effect
        let mut just_created = false;
        match resources.crt {
            Some(ref mut crt) => {
                crt.resize(device, self.canvas_width, self.canvas_height);
            }
            None => {
                resources.crt = Some(CrtEffect::new(
                    device,
                    resources.target_format,
                    self.canvas_width,
                    self.canvas_height,
                ));
                just_created = true;
            }
        }

        let crt = resources.crt.as_mut().unwrap();

        // If CrtEffect was just (re)created and we have active custom shaders, re-apply them.
        if just_created {
            if let Some((ref a, ref b, ref f)) = resources.active_shaders {
                let _ = crt.try_recompile_pipelines(device, a, b, f);
            }
        }

        // Check for pending shader recompilation
        let pending = resources.pending_shaders.lock().unwrap().take();
        if let Some((accum_src, blur_src, final_src)) = pending {
            let result = crt.try_recompile_pipelines(device, &accum_src, &blur_src, &final_src);
            if result.is_ok() {
                resources.active_shaders = Some((accum_src, blur_src, final_src));
            }
            *resources.compile_result.lock().unwrap() = Some(result);
        }

        // Upload source texture
        crt.upload_source(queue, &self.rgba_buffer);

        // Update uniforms — use custom raw bytes if available, otherwise typed CrtParams
        if let Some(ref custom) = self.custom_uniforms {
            crt.update_raw_uniforms(
                device, queue,
                &custom.accum,
                &custom.blur_h,
                &custom.blur_v,
                &custom.final_pass,
            );
        } else {
            crt.update_params(queue, &self.params);
        }

        // Run the 3 offscreen passes (accum, blur_h, blur_v)
        crt.run_passes(encoder);

        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let resources = callback_resources
            .get::<CanvasGpuResources>()
            .expect("CanvasGpuResources not initialized");

        if let Some(ref crt) = resources.crt {
            // Pass 4: Draw final CRT composite into egui's render pass
            crt.draw_final(render_pass);
        }
    }
}
