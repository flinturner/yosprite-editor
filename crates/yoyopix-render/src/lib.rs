pub mod compositor;
pub mod crt_cpu;
pub mod gpu;

pub use compositor::{composite_frame, composite_frame_for_export, composite_frame_layers};
pub use crt_cpu::CrtCpuEffect;
pub use gpu::CanvasRenderer;
pub use gpu::{CrtEffect, CrtParams, ShaderCompileError};
pub use gpu::{ACCUM_SHADER, BLUR_SHADER, FINAL_SHADER};
pub use gpu::{ParsedShaderParams, SliderDef, parse_shader_params};
