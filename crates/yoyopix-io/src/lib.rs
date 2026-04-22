mod ase;
mod png;
mod gif;
mod gpl;
mod godot;
mod sprite_sheet;
mod yoyo;

pub use ase::import_ase_from_bytes;
pub use png::{import_png_from_bytes, export_png_to_bytes};
pub use gif::{import_gif_from_bytes, export_gif_to_bytes};
pub use gpl::{import_gpl_from_bytes, export_gpl_to_bytes};
pub use sprite_sheet::{
    export_sprite_sheet_to_bytes, export_sprite_sheet_configured,
    SheetLayout, SpriteSheetConfig, SheetType, SheetConstraint,
    SheetSource, SheetLayerSelection, SheetFrameSelection,
};
pub use yoyo::{import_yoyo_from_bytes, export_yoyo_to_bytes};
pub use godot::{
    export_godot_scene, export_godot_scene_separate, export_godot_zip, generate_tscn,
    GodotSceneType, GodotCollisionShape, GodotExportConfig,
    GodotAnimation, GodotFrameRect,
    // Project template exports
    GodotResolutionPreset, GodotWindowScale, GodotStretchMode,
    GodotProjectConfig, generate_project_godot, generate_sandbox_tscn,
    export_godot_project_zip, generate_project_files, PROJECT_DIRECTORIES,
    // GDScript template library
    GdScriptTemplate, generate_gdscript_template,
};

#[cfg(not(target_arch = "wasm32"))]
pub use ase::import_ase;
#[cfg(not(target_arch = "wasm32"))]
pub use png::{import_png, export_png};
#[cfg(not(target_arch = "wasm32"))]
pub use gif::{import_gif, export_gif};
#[cfg(not(target_arch = "wasm32"))]
pub use sprite_sheet::export_sprite_sheet;
#[cfg(not(target_arch = "wasm32"))]
pub use yoyo::{import_yoyo, export_yoyo};

use thiserror::Error;

#[derive(Error, Debug)]
pub enum IoError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("Unsupported format: {0}")]
    UnsupportedFormat(String),
}

pub type IoResult<T> = Result<T, IoError>;
