use crate::{IoResult, IoError};
use crate::sprite_sheet::{
    SpriteSheetConfig, SheetType, SheetConstraint, SheetSource,
    SheetLayerSelection, SheetFrameSelection,
};
use yoyopix_core::Sprite;

use std::collections::HashMap;
use std::io::Write;

// ── Engine-agnostic input data ──────────────────────────────────────

/// A single frame's spatial data on the sprite sheet + its duration.
pub struct GodotFrameRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub duration_ms: u32,
}

/// One animation (maps 1:1 to a Tag, or a synthetic "default" if no tags).
pub struct GodotAnimation {
    pub name: String,
    pub frames: Vec<GodotFrameRect>,
    pub is_looping: bool,
}

// ── Godot-specific config ───────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GodotSceneType {
    Character,      // CharacterBody2D
    PhysicsProp,    // RigidBody2D
    ItemTrap,       // Area2D
    MovingPlatform, // AnimatableBody2D
    StaticProp,     // StaticBody2D
    Decoration,     // AnimatedSprite2D (root, no collision)
}

impl GodotSceneType {
    pub fn label(&self) -> &'static str {
        match self {
            GodotSceneType::Character => "Character (CharacterBody2D)",
            GodotSceneType::PhysicsProp => "Physics Prop (RigidBody2D)",
            GodotSceneType::ItemTrap => "Item / Trap (Area2D)",
            GodotSceneType::MovingPlatform => "Moving Platform (AnimatableBody2D)",
            GodotSceneType::StaticProp => "Static Prop (StaticBody2D)",
            GodotSceneType::Decoration => "Decoration (AnimatedSprite2D)",
        }
    }

    pub const ALL: [GodotSceneType; 6] = [
        GodotSceneType::Character,
        GodotSceneType::PhysicsProp,
        GodotSceneType::ItemTrap,
        GodotSceneType::MovingPlatform,
        GodotSceneType::StaticProp,
        GodotSceneType::Decoration,
    ];

    fn godot_type_str(&self) -> &'static str {
        match self {
            GodotSceneType::Character => "CharacterBody2D",
            GodotSceneType::PhysicsProp => "RigidBody2D",
            GodotSceneType::ItemTrap => "Area2D",
            GodotSceneType::MovingPlatform => "AnimatableBody2D",
            GodotSceneType::StaticProp => "StaticBody2D",
            GodotSceneType::Decoration => "AnimatedSprite2D",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GodotCollisionShape {
    Rectangle,
    Capsule,
    Circle,
    None,
}

impl GodotCollisionShape {
    pub fn label(&self) -> &'static str {
        match self {
            GodotCollisionShape::Rectangle => "Rectangle",
            GodotCollisionShape::Capsule => "Capsule",
            GodotCollisionShape::Circle => "Circle",
            GodotCollisionShape::None => "None",
        }
    }

    pub const ALL: [GodotCollisionShape; 4] = [
        GodotCollisionShape::Rectangle,
        GodotCollisionShape::Capsule,
        GodotCollisionShape::Circle,
        GodotCollisionShape::None,
    ];
}

pub struct GodotExportConfig {
    pub scene_name: String,
    pub resource_path: String,
    pub sprite_sheet_filename: String,
    pub scene_type: GodotSceneType,
    pub collision_shape: GodotCollisionShape,
    pub sprite_width: u32,
    pub sprite_height: u32,
    pub animations: Vec<GodotAnimation>,
}

// ── .tscn generation ────────────────────────────────────────────────

/// Compute animation FPS + per-frame duration multipliers.
fn compute_speed_and_durations(frames: &[GodotFrameRect]) -> (f64, Vec<f64>) {
    if frames.is_empty() {
        return (10.0, Vec::new());
    }

    // Find the most common duration_ms → use as base
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for f in frames {
        *counts.entry(f.duration_ms).or_insert(0) += 1;
    }
    let base_ms = counts.into_iter()
        .max_by_key(|&(_, count)| count)
        .map(|(ms, _)| ms)
        .unwrap_or(100);

    let speed = 1000.0 / base_ms as f64;
    let durations: Vec<f64> = frames.iter()
        .map(|f| f.duration_ms as f64 / base_ms as f64)
        .collect();

    (speed, durations)
}

/// Generate a valid Godot 4 `.tscn` text file.
pub fn generate_tscn(config: &GodotExportConfig) -> String {
    let mut out = String::new();

    // Count resources to compute load_steps
    let total_frames: usize = config.animations.iter().map(|a| a.frames.len()).sum();
    let has_collision = config.scene_type != GodotSceneType::Decoration
        && config.collision_shape != GodotCollisionShape::None;

    // load_steps = 1 (ext_resource texture) + total_frames (AtlasTextures) + 1 (SpriteFrames)
    //              + if collision: 1 (collision shape)
    let load_steps = 1 + total_frames + 1 + if has_collision { 1 } else { 0 };

    // Header
    out.push_str(&format!(
        "[gd_scene load_steps={} format=3]\n\n",
        load_steps
    ));

    // External resource: sprite sheet texture
    let png_path = format!("{}{}", config.resource_path, config.sprite_sheet_filename);
    out.push_str(&format!(
        "[ext_resource type=\"Texture2D\" path=\"{}\" id=\"1_sheet\"]\n\n",
        png_path
    ));

    // Sub-resources: AtlasTexture for each frame
    let mut atlas_ids: Vec<String> = Vec::with_capacity(total_frames);
    let mut atlas_idx = 0u32;
    for anim in &config.animations {
        for frame in &anim.frames {
            let id = format!("AtlasTexture_{}", atlas_idx);
            out.push_str(&format!(
                "[sub_resource type=\"AtlasTexture\" id=\"{}\"]\natlas = ExtResource(\"1_sheet\")\nregion = Rect2({}, {}, {}, {})\n\n",
                id, frame.x, frame.y, frame.w, frame.h
            ));
            atlas_ids.push(id);
            atlas_idx += 1;
        }
    }

    // Sub-resource: SpriteFrames
    out.push_str("[sub_resource type=\"SpriteFrames\" id=\"SpriteFrames_1\"]\nanimations = [");

    let mut global_frame_idx = 0usize;
    for (ai, anim) in config.animations.iter().enumerate() {
        if ai > 0 {
            out.push_str(", ");
        }

        let (speed, durations) = compute_speed_and_durations(&anim.frames);

        out.push_str("{\n");
        out.push_str("\"frames\": [");
        for (fi, _frame) in anim.frames.iter().enumerate() {
            if fi > 0 {
                out.push_str(", ");
            }
            let dur = durations.get(fi).copied().unwrap_or(1.0);
            out.push_str(&format!(
                "{{\"duration\": {:.4}, \"texture\": SubResource(\"{}\")}}",
                dur, atlas_ids[global_frame_idx]
            ));
            global_frame_idx += 1;
        }
        out.push_str("],\n");
        out.push_str(&format!("\"loop\": {},\n", anim.is_looping));
        out.push_str(&format!("\"name\": &\"{}\",\n", anim.name));
        out.push_str(&format!("\"speed\": {:.1}\n", speed));
        out.push('}');
    }

    out.push_str("]\n\n");

    // Sub-resource: collision shape (if needed)
    if has_collision {
        let sw = config.sprite_width as f64;
        let sh = config.sprite_height as f64;
        match config.collision_shape {
            GodotCollisionShape::Rectangle => {
                out.push_str(&format!(
                    "[sub_resource type=\"RectangleShape2D\" id=\"CollisionShape_1\"]\nsize = Vector2({}, {})\n\n",
                    sw, sh
                ));
            }
            GodotCollisionShape::Capsule => {
                let radius = sw / 2.0;
                let height = sh;
                out.push_str(&format!(
                    "[sub_resource type=\"CapsuleShape2D\" id=\"CollisionShape_1\"]\nradius = {:.1}\nheight = {:.1}\n\n",
                    radius, height
                ));
            }
            GodotCollisionShape::Circle => {
                let radius = sw.min(sh) / 2.0;
                out.push_str(&format!(
                    "[sub_resource type=\"CircleShape2D\" id=\"CollisionShape_1\"]\nradius = {:.1}\n\n",
                    radius
                ));
            }
            GodotCollisionShape::None => {}
        }
    }

    // Nodes
    let first_anim_name = config.animations.first()
        .map(|a| a.name.as_str())
        .unwrap_or("default");

    if config.scene_type == GodotSceneType::Decoration {
        // Root is AnimatedSprite2D directly
        out.push_str(&format!(
            "[node name=\"{}\" type=\"AnimatedSprite2D\"]\nsprite_frames = SubResource(\"SpriteFrames_1\")\nanimation = &\"{}\"\n",
            config.scene_name, first_anim_name
        ));
    } else {
        // Root is the physics body
        out.push_str(&format!(
            "[node name=\"{}\" type=\"{}\"]\n\n",
            config.scene_name, config.scene_type.godot_type_str()
        ));

        // AnimatedSprite2D child
        out.push_str(&format!(
            "[node name=\"AnimatedSprite2D\" type=\"AnimatedSprite2D\" parent=\".\"]\nsprite_frames = SubResource(\"SpriteFrames_1\")\nanimation = &\"{}\"\n",
            first_anim_name
        ));

        // CollisionShape2D child (if needed)
        if has_collision {
            out.push_str("\n[node name=\"CollisionShape2D\" type=\"CollisionShape2D\" parent=\".\"]\nshape = SubResource(\"CollisionShape_1\")\n");
        }
    }

    // Ensure trailing newline (Godot expects it)
    if !out.ends_with('\n') {
        out.push('\n');
    }

    out
}

// ── ZIP bundling ────────────────────────────────────────────────────

/// Bundle a .tscn and PNG into a ZIP archive in memory.
pub fn export_godot_zip(
    tscn_content: &str,
    tscn_filename: &str,
    png_bytes: &[u8],
    png_filename: &str,
) -> IoResult<Vec<u8>> {
    let buf = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buf);

    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    zip.start_file(tscn_filename, options)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    zip.write_all(tscn_content.as_bytes())?;

    zip.start_file(png_filename, options)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    zip.write_all(png_bytes)?;

    let cursor = zip.finish()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    Ok(cursor.into_inner())
}

// ── Bridge: Sprite → Godot data ─────────────────────────────────────

/// Shared core: Sprite → (PNG bytes, .tscn text).
/// `sprite_sheet_filename` is the PNG filename written into the .tscn (the Godot reference).
fn build_godot_assets(
    sprite: &Sprite,
    scene_name: &str,
    resource_path: &str,
    sprite_sheet_filename: &str,
    scene_type: GodotSceneType,
    collision_shape: GodotCollisionShape,
) -> IoResult<(Vec<u8>, String)> {
    let fw = sprite.width();
    let fh = sprite.height();

    // 1. Generate sprite sheet (horizontal strip, no padding)
    let sheet_config = SpriteSheetConfig {
        sheet_type: SheetType::HorizontalStrip,
        constraint: SheetConstraint::None,
        merge_duplicates: false,
        ignore_empty: false,
        source: SheetSource::Sprite,
        layer_selection: SheetLayerSelection::VisibleLayers,
        split_layers: false,
        frame_selection: SheetFrameSelection::AllFrames,
        split_tags: false,
        border_padding: 0,
        spacing: 0,
        inner_padding: 0,
        trim_sprite: false,
        trim_cels: false,
        extrude: false,
    };

    let png_filename = sprite_sheet_filename.to_string();
    let (png_bytes, json_str) = crate::sprite_sheet::export_sprite_sheet_configured(
        sprite, &sheet_config, &png_filename, None, None,
    )?;

    if png_bytes.is_empty() {
        return Err(IoError::UnsupportedFormat("Sprite has no frames".into()));
    }

    // 2. Parse JSON metadata to extract per-frame rects + durations
    let meta: serde_json::Value = serde_json::from_str(&json_str)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;

    let json_frames = meta["frames"].as_array()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "no frames in metadata"))?;

    let frame_rects: Vec<GodotFrameRect> = json_frames.iter().map(|jf| {
        let f = &jf["frame"];
        GodotFrameRect {
            x: f["x"].as_u64().unwrap_or(0) as u32,
            y: f["y"].as_u64().unwrap_or(0) as u32,
            w: f["w"].as_u64().unwrap_or(fw as u64) as u32,
            h: f["h"].as_u64().unwrap_or(fh as u64) as u32,
            duration_ms: jf["duration"].as_u64().unwrap_or(100) as u32,
        }
    }).collect();

    // 3. Map tags to animations
    let tags = sprite.tags();
    let mut animations: Vec<GodotAnimation> = Vec::new();

    if tags.is_empty() {
        animations.push(GodotAnimation {
            name: "default".to_string(),
            frames: frame_rects,
            is_looping: true,
        });
    } else {
        for tag in tags {
            let from = tag.from_frame as usize;
            let to = (tag.to_frame as usize).min(frame_rects.len().saturating_sub(1));
            if from <= to && from < frame_rects.len() {
                let tag_frames: Vec<GodotFrameRect> = (from..=to).map(|i| {
                    let r = &frame_rects[i];
                    GodotFrameRect {
                        x: r.x, y: r.y, w: r.w, h: r.h,
                        duration_ms: r.duration_ms,
                    }
                }).collect();
                animations.push(GodotAnimation {
                    name: tag.name.clone(),
                    frames: tag_frames,
                    is_looping: true,
                });
            }
        }
        if animations.is_empty() {
            animations.push(GodotAnimation {
                name: "default".to_string(),
                frames: frame_rects,
                is_looping: true,
            });
        }
    }

    // 4. Normalize resource path
    let res_path = if resource_path.is_empty() {
        "res://".to_string()
    } else {
        let mut p = resource_path.to_string();
        if !p.ends_with('/') { p.push('/'); }
        p
    };

    // 5. Build config and generate .tscn
    let godot_config = GodotExportConfig {
        scene_name: scene_name.to_string(),
        resource_path: res_path,
        sprite_sheet_filename: png_filename,
        scene_type,
        collision_shape,
        sprite_width: fw,
        sprite_height: fh,
        animations,
    };

    let tscn = generate_tscn(&godot_config);
    Ok((png_bytes, tscn))
}

// ── Pixel-Perfect Project Template ────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GodotResolutionPreset {
    GameBoy,       // 160x144
    Nes,           // 256x240
    NHD,           // 320x180 (16:9, perfect 1080p scale)
    StandardIndie, // 640x360 (16:9)
    Custom,
}

impl GodotResolutionPreset {
    pub const ALL: [GodotResolutionPreset; 5] = [
        GodotResolutionPreset::GameBoy,
        GodotResolutionPreset::Nes,
        GodotResolutionPreset::NHD,
        GodotResolutionPreset::StandardIndie,
        GodotResolutionPreset::Custom,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            GodotResolutionPreset::GameBoy => "GameBoy (160x144)",
            GodotResolutionPreset::Nes => "NES/SNES (256x240)",
            GodotResolutionPreset::NHD => "nHD 16:9 (320x180)",
            GodotResolutionPreset::StandardIndie => "Standard 16:9 (640x360)",
            GodotResolutionPreset::Custom => "Custom",
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            GodotResolutionPreset::GameBoy => (160, 144),
            GodotResolutionPreset::Nes => (256, 240),
            GodotResolutionPreset::NHD => (320, 180),
            GodotResolutionPreset::StandardIndie => (640, 360),
            GodotResolutionPreset::Custom => (320, 180), // fallback
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GodotWindowScale {
    X1,
    X2,
    X3,
    X4,
}

impl GodotWindowScale {
    pub const ALL: [GodotWindowScale; 4] = [
        GodotWindowScale::X1,
        GodotWindowScale::X2,
        GodotWindowScale::X3,
        GodotWindowScale::X4,
    ];

    pub fn multiplier(&self) -> u32 {
        match self {
            GodotWindowScale::X1 => 1,
            GodotWindowScale::X2 => 2,
            GodotWindowScale::X3 => 3,
            GodotWindowScale::X4 => 4,
        }
    }

    pub fn label_with_dims(&self, base_w: u32, base_h: u32) -> String {
        let m = self.multiplier();
        format!("{}x ({}x{})", m, base_w * m, base_h * m)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GodotStretchMode {
    Viewport,    // strict pixel perfect
    CanvasItems, // smooth camera, HD UI mixing
}

impl GodotStretchMode {
    pub const ALL: [GodotStretchMode; 2] = [
        GodotStretchMode::Viewport,
        GodotStretchMode::CanvasItems,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            GodotStretchMode::Viewport => "Viewport (Strict Pixel Art)",
            GodotStretchMode::CanvasItems => "Canvas Items (Smooth Camera)",
        }
    }

    fn godot_value(&self) -> &'static str {
        match self {
            GodotStretchMode::Viewport => "viewport",
            GodotStretchMode::CanvasItems => "canvas_items",
        }
    }
}

/// Configuration for generating a Godot project template.
pub struct GodotProjectConfig {
    pub project_name: String,
    pub resolution: GodotResolutionPreset,
    pub custom_width: u32,
    pub custom_height: u32,
    pub window_scale: GodotWindowScale,
    pub pixel_perfect: bool,
    pub integer_scaling: bool,
    pub keep_aspect: bool,
    pub stretch_mode: GodotStretchMode,
    pub clear_color: [u8; 3],
    pub generate_sandbox: bool,
    pub include_camera: bool,
    pub include_floor: bool,
    pub sprite_width: u32,
    pub sprite_height: u32,
}

impl GodotProjectConfig {
    /// Get the effective base resolution (preset or custom).
    pub fn base_resolution(&self) -> (u32, u32) {
        if self.resolution == GodotResolutionPreset::Custom {
            (self.custom_width.max(1), self.custom_height.max(1))
        } else {
            self.resolution.dimensions()
        }
    }
}

/// Generate a valid Godot 4 `project.godot` INI file.
pub fn generate_project_godot(config: &GodotProjectConfig) -> String {
    let mut out = String::new();
    let (base_w, base_h) = config.base_resolution();
    let scale = config.window_scale.multiplier();
    let override_w = base_w * scale;
    let override_h = base_h * scale;

    // Header
    out.push_str("; Engine configuration file.\n");
    out.push_str("; Generated by YoSprite — https://yosprite.com\n\n");
    out.push_str("config_version=5\n\n");

    // [application]
    out.push_str("[application]\n\n");
    out.push_str(&format!(
        "config/name=\"{}\"\n",
        config.project_name.replace('"', "\\\"")
    ));
    if config.generate_sandbox {
        out.push_str("run/main_scene=\"res://Scenes/sandbox.tscn\"\n");
    }
    out.push_str("config/features=PackedStringArray(\"4.6\")\n\n");

    // [display]
    out.push_str("[display]\n\n");
    out.push_str(&format!("window/size/viewport_width={}\n", base_w));
    out.push_str(&format!("window/size/viewport_height={}\n", base_h));
    if scale > 1 {
        out.push_str(&format!("window/size/window_width_override={}\n", override_w));
        out.push_str(&format!("window/size/window_height_override={}\n", override_h));
    }
    // Stretch settings
    out.push_str(&format!(
        "window/stretch/mode=\"{}\"\n",
        config.stretch_mode.godot_value()
    ));
    out.push_str(&format!(
        "window/stretch/aspect=\"{}\"\n",
        if config.keep_aspect { "keep" } else { "expand" }
    ));
    if config.integer_scaling && config.pixel_perfect {
        out.push_str("window/stretch/scale_mode=\"integer\"\n");
    }
    out.push('\n');

    // [rendering]
    if config.pixel_perfect {
        out.push_str("[rendering]\n\n");
        out.push_str("textures/canvas_textures/default_texture_filter=0\n");
        out.push_str("2d/snap/snap_2d_transforms_to_pixel=true\n");
        out.push_str("2d/snap/snap_2d_vertices_to_pixel=true\n");

        // Clear color in same section
        let r = config.clear_color[0] as f64 / 255.0;
        let g = config.clear_color[1] as f64 / 255.0;
        let b = config.clear_color[2] as f64 / 255.0;
        out.push_str(&format!(
            "environment/defaults/default_clear_color=Color({:.4}, {:.4}, {:.4}, 1)\n",
            r, g, b
        ));
        out.push('\n');
    } else {
        // Still write clear color
        out.push_str("[rendering]\n\n");
        let r = config.clear_color[0] as f64 / 255.0;
        let g = config.clear_color[1] as f64 / 255.0;
        let b = config.clear_color[2] as f64 / 255.0;
        out.push_str(&format!(
            "environment/defaults/default_clear_color=Color({:.4}, {:.4}, {:.4}, 1)\n",
            r, g, b
        ));
        out.push('\n');
    }

    out
}

/// Generate a minimal sandbox `.tscn` scene for testing.
pub fn generate_sandbox_tscn(config: &GodotProjectConfig) -> String {
    let mut out = String::new();

    let has_floor = config.include_floor;
    let has_camera = config.include_camera;

    // Count load_steps: 1 base + floor shape if needed
    let load_steps = 1 + if has_floor { 1 } else { 0 };

    out.push_str(&format!(
        "[gd_scene load_steps={} format=3]\n\n",
        load_steps
    ));

    // Sub-resource: WorldBoundaryShape2D for floor
    if has_floor {
        out.push_str("[sub_resource type=\"WorldBoundaryShape2D\" id=\"FloorShape_1\"]\n\n");
    }

    // Root node
    out.push_str("[node name=\"Sandbox\" type=\"Node2D\"]\n\n");

    // Camera2D
    if has_camera {
        out.push_str("[node name=\"Camera2D\" type=\"Camera2D\" parent=\".\"]\n");
        out.push_str("position_smoothing_enabled = true\n\n");
    }

    // Floor boundary
    if has_floor {
        let floor_y = (config.sprite_height as f64 / 2.0).ceil() as i32;
        out.push_str("[node name=\"FloorBoundary\" type=\"StaticBody2D\" parent=\".\"]\n");
        out.push_str(&format!("position = Vector2(0, {})\n\n", floor_y));
        out.push_str("[node name=\"CollisionShape2D\" type=\"CollisionShape2D\" parent=\"FloorBoundary\"]\n");
        out.push_str("shape = SubResource(\"FloorShape_1\")\n");
    }

    if !out.ends_with('\n') {
        out.push('\n');
    }

    out
}

/// Generate all project template files as a list of (path, bytes).
/// Used by both ZIP and folder export.
pub fn generate_project_files(config: &GodotProjectConfig) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    // project.godot
    let project_godot = generate_project_godot(config);
    files.push(("project.godot".to_string(), project_godot.into_bytes()));

    // sandbox.tscn → Scenes/sandbox.tscn
    if config.generate_sandbox {
        let sandbox_tscn = generate_sandbox_tscn(config);
        files.push(("Scenes/sandbox.tscn".to_string(), sandbox_tscn.into_bytes()));
    }

    files
}

/// The standard folder structure for a Godot project template.
pub const PROJECT_DIRECTORIES: &[&str] = &[
    ".godot/",
    "Assets/",
    "Scenes/",
    "Scripts/",
];

/// Bundle a Godot project template into a ZIP archive.
pub fn export_godot_project_zip(config: &GodotProjectConfig) -> IoResult<Vec<u8>> {
    let buf = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buf);

    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    // Create directory structure
    for dir in PROJECT_DIRECTORIES {
        zip.add_directory(*dir, options)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    }

    // Write all generated files
    for (path, data) in generate_project_files(config) {
        zip.start_file(&path, options)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        zip.write_all(&data)?;
    }

    let cursor = zip.finish()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    Ok(cursor.into_inner())
}

/// Top-level export: Sprite → ZIP bytes (sprite sheet PNG + .tscn).
pub fn export_godot_scene(
    sprite: &Sprite,
    scene_name: &str,
    resource_path: &str,
    scene_type: GodotSceneType,
    collision_shape: GodotCollisionShape,
) -> IoResult<Vec<u8>> {
    let png_filename = format!("{}.png", scene_name);
    let (png_bytes, tscn) = build_godot_assets(
        sprite, scene_name, resource_path, &png_filename, scene_type, collision_shape,
    )?;
    let tscn_filename = format!("{}.tscn", scene_name);
    export_godot_zip(&tscn, &tscn_filename, &png_bytes, &png_filename)
}

/// Export as separate files: Sprite → (PNG bytes, .tscn text string).
/// `asset_filename` is the actual PNG filename (e.g. "testSprite.png") written into the .tscn.
pub fn export_godot_scene_separate(
    sprite: &Sprite,
    scene_name: &str,
    resource_path: &str,
    asset_filename: &str,
    scene_type: GodotSceneType,
    collision_shape: GodotCollisionShape,
) -> IoResult<(Vec<u8>, String)> {
    build_godot_assets(sprite, scene_name, resource_path, asset_filename, scene_type, collision_shape)
}

// ── GDScript Template Library ────────────────────────────────────────

/// Premade GDScript behavior templates for common game patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GdScriptTemplate {
    BlankStub,
    PlatformerPlayer,
    AnimatedPlatformerPlayer,
    ModernPlatformerPlayer,
    TopDown8Way,
    TankController,
    FlappyHover,
    PingPongPlatform,
    FallingPlatform,
    PassThroughPlatform,
    HazardTrap,
    PatrolEnemy,
    ChaserEnemy,
    TurretSpawner,
    TalkableNPC,
    BasicPickup,
    HoveringItem,
    LevelDoor,
    ScreenShakeCamera,
    SquashStretch,
    AutoDestroy,
}

impl GdScriptTemplate {
    pub const ALL: &[GdScriptTemplate] = &[
        Self::BlankStub,
        Self::PlatformerPlayer,
        Self::AnimatedPlatformerPlayer,
        Self::ModernPlatformerPlayer,
        Self::TopDown8Way,
        Self::TankController,
        Self::FlappyHover,
        Self::PingPongPlatform,
        Self::FallingPlatform,
        Self::PassThroughPlatform,
        Self::HazardTrap,
        Self::PatrolEnemy,
        Self::ChaserEnemy,
        Self::TurretSpawner,
        Self::TalkableNPC,
        Self::BasicPickup,
        Self::HoveringItem,
        Self::LevelDoor,
        Self::ScreenShakeCamera,
        Self::SquashStretch,
        Self::AutoDestroy,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::BlankStub => "Blank Stub",
            Self::PlatformerPlayer => "Classic Platformer Player",
            Self::AnimatedPlatformerPlayer => "Platformer: Idle, Walk, Jump & Die",
            Self::ModernPlatformerPlayer => "Modern Platformer (Coyote + Buffer)",
            Self::TopDown8Way => "8-Way Top-Down Player",
            Self::TankController => "Tank / Asteroids Controller",
            Self::FlappyHover => "Flappy / Hover Controller",
            Self::PingPongPlatform => "Ping-Pong Moving Platform",
            Self::FallingPlatform => "Falling / Crumbling Platform",
            Self::PassThroughPlatform => "Pass-Through Platform",
            Self::HazardTrap => "Hazard / Spike Trap",
            Self::PatrolEnemy => "Patrolling Enemy",
            Self::ChaserEnemy => "Line-of-Sight Chaser",
            Self::TurretSpawner => "Turret / Spawner",
            Self::TalkableNPC => "Talkable NPC / Signpost",
            Self::BasicPickup => "Basic Pickup (Coin/Gem)",
            Self::HoveringItem => "Hovering Item (Sine Wave)",
            Self::LevelDoor => "Level Transition / Door",
            Self::ScreenShakeCamera => "Screen Shake Camera",
            Self::SquashStretch => "Squash & Stretch Animator",
            Self::AutoDestroy => "Auto-Destroy / Lifespan Timer",
        }
    }

    pub fn category(&self) -> &'static str {
        match self {
            Self::BlankStub => "Default",
            Self::PlatformerPlayer |
            Self::AnimatedPlatformerPlayer |
            Self::ModernPlatformerPlayer |
            Self::TopDown8Way |
            Self::TankController |
            Self::FlappyHover => "Player Controllers",
            Self::PingPongPlatform |
            Self::FallingPlatform |
            Self::PassThroughPlatform |
            Self::HazardTrap => "Platforms & Environment",
            Self::PatrolEnemy |
            Self::ChaserEnemy |
            Self::TurretSpawner |
            Self::TalkableNPC => "Enemies & NPCs",
            Self::BasicPickup |
            Self::HoveringItem |
            Self::LevelDoor => "Collectibles & Items",
            Self::ScreenShakeCamera |
            Self::SquashStretch |
            Self::AutoDestroy => "Game Juice / Polish",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::BlankStub => "Empty script with _ready and _process stubs",
            Self::PlatformerPlayer => "Gravity, left/right movement, and jumping",
            Self::AnimatedPlatformerPlayer => "Platformer with Idle, Walk, Jump & Die animations (matches YoSprite tags)",
            Self::ModernPlatformerPlayer => "Platformer with coyote time and jump buffering",
            Self::TopDown8Way => "8-directional movement with normalized diagonal speed",
            Self::TankController => "Rotation-based movement with forward/backward thrust",
            Self::FlappyHover => "Constant gravity with tap-to-jump impulse",
            Self::PingPongPlatform => "Travels back and forth between two points",
            Self::FallingPlatform => "Shakes and falls when stepped on, respawns after delay",
            Self::PassThroughPlatform => "One-way platform with drop-through on Down+Jump",
            Self::HazardTrap => "Reloads scene or respawns player on contact",
            Self::PatrolEnemy => "Walks and flips direction at walls or ledge edges",
            Self::ChaserEnemy => "Idle until player is detected, then pursues",
            Self::TurretSpawner => "Fires projectiles at regular intervals",
            Self::TalkableNPC => "Shows speech bubble when player interacts nearby",
            Self::BasicPickup => "Triggers signal and deletes itself on player overlap",
            Self::HoveringItem => "Bobs up and down with sine wave, collectible on touch",
            Self::LevelDoor => "Loads next scene when player enters the zone",
            Self::ScreenShakeCamera => "Camera2D with intensity-based screen shake",
            Self::SquashStretch => "Squash/stretch scale effect on impact or jump",
            Self::AutoDestroy => "Automatically deletes node after a set duration",
        }
    }
}

/// Generate a complete GDScript from a template, using `class_name` for the
/// class declaration (PascalCase). Returns ready-to-save `.gd` file content.
pub fn generate_gdscript_template(template: GdScriptTemplate, class_name: &str) -> String {
    match template {
        GdScriptTemplate::BlankStub => format!(
r#"class_name {cn}
extends CharacterBody2D


func _ready() -> void:
	pass


func _process(delta: float) -> void:
	pass
"#, cn = class_name),

        GdScriptTemplate::PlatformerPlayer => format!(
r#"class_name {cn}
extends CharacterBody2D
## Classic 2D platformer controller with gravity, horizontal movement, and jumping.

@export var speed: float = 200.0
@export var jump_velocity: float = -350.0
@export var gravity_scale: float = 1.0

var gravity: float = ProjectSettings.get_setting("physics/2d/default_gravity")


func _physics_process(delta: float) -> void:
	# Gravity
	if not is_on_floor():
		velocity.y += gravity * gravity_scale * delta

	# Jump
	if Input.is_action_just_pressed("ui_accept") and is_on_floor():
		velocity.y = jump_velocity

	# Horizontal movement
	var direction := Input.get_axis("ui_left", "ui_right")
	if direction:
		velocity.x = direction * speed
	else:
		velocity.x = move_toward(velocity.x, 0, speed)

	move_and_slide()
"#, cn = class_name),

        GdScriptTemplate::AnimatedPlatformerPlayer => format!(
r#"class_name {cn}
extends CharacterBody2D
## Platformer controller with Idle, Walk, Jump & Die animations.
## Works with YoSprite tag names: "Idle", "Walk", "Jump", "Die".
## Export your sprite with those animation tags, attach this script,
## and hit Play to see it in action.

@export var speed: float = 200.0
@export var jump_velocity: float = -350.0
@export var gravity_scale: float = 1.0

var gravity: float = ProjectSettings.get_setting("physics/2d/default_gravity")
var is_dead: bool = false

@onready var anim: AnimatedSprite2D = $AnimatedSprite2D


func _ready() -> void:
	anim.play("Idle")


func _physics_process(delta: float) -> void:
	if is_dead:
		return

	# Gravity
	if not is_on_floor():
		velocity.y += gravity * gravity_scale * delta

	# Jump
	if Input.is_action_just_pressed("ui_accept") and is_on_floor():
		velocity.y = jump_velocity

	# Horizontal movement
	var direction := Input.get_axis("ui_left", "ui_right")
	if direction:
		velocity.x = direction * speed
	else:
		velocity.x = move_toward(velocity.x, 0, speed)

	move_and_slide()
	_update_animation(direction)


func _update_animation(direction: float) -> void:
	# Flip sprite to face movement direction
	if direction > 0:
		anim.flip_h = false
	elif direction < 0:
		anim.flip_h = true

	# Pick the right animation
	if not is_on_floor():
		if anim.animation != "Jump":
			anim.play("Jump")
	elif abs(direction) > 0.01:
		if anim.animation != "Walk":
			anim.play("Walk")
	else:
		if anim.animation != "Idle":
			anim.play("Idle")


## Call this from a hazard, enemy, or Area2D signal to trigger death.
func die() -> void:
	if is_dead:
		return
	is_dead = true
	velocity = Vector2.ZERO
	anim.play("Die")
	# Wait for the death animation to finish, then reload the scene
	await anim.animation_finished
	get_tree().reload_current_scene()
"#, cn = class_name),

        GdScriptTemplate::ModernPlatformerPlayer => format!(
r#"class_name {cn}
extends CharacterBody2D
## Modern platformer with coyote time (jump after leaving edge) and
## jump buffering (jump input remembered before landing).

@export var speed: float = 200.0
@export var jump_velocity: float = -350.0
@export var coyote_time: float = 0.1
@export var jump_buffer_time: float = 0.1
@export var gravity_scale: float = 1.0

var gravity: float = ProjectSettings.get_setting("physics/2d/default_gravity")
var coyote_timer: float = 0.0
var jump_buffer_timer: float = 0.0
var was_on_floor: bool = false


func _physics_process(delta: float) -> void:
	var on_floor := is_on_floor()

	# Coyote time: allow jump briefly after walking off a ledge
	if on_floor:
		coyote_timer = coyote_time
	else:
		coyote_timer -= delta

	# Jump buffer: remember jump press just before landing
	if Input.is_action_just_pressed("ui_accept"):
		jump_buffer_timer = jump_buffer_time
	else:
		jump_buffer_timer -= delta

	# Gravity
	if not on_floor:
		velocity.y += gravity * gravity_scale * delta

	# Jump (coyote OR buffered)
	if jump_buffer_timer > 0.0 and coyote_timer > 0.0:
		velocity.y = jump_velocity
		jump_buffer_timer = 0.0
		coyote_timer = 0.0

	# Horizontal movement
	var direction := Input.get_axis("ui_left", "ui_right")
	if direction:
		velocity.x = direction * speed
	else:
		velocity.x = move_toward(velocity.x, 0, speed)

	was_on_floor = on_floor
	move_and_slide()
"#, cn = class_name),

        GdScriptTemplate::TopDown8Way => format!(
r#"class_name {cn}
extends CharacterBody2D
## 8-directional top-down movement. Diagonal speed is normalized so the
## character doesn't move faster on diagonals.

@export var speed: float = 200.0


func _physics_process(_delta: float) -> void:
	var input := Vector2(
		Input.get_axis("ui_left", "ui_right"),
		Input.get_axis("ui_up", "ui_down")
	)

	# Normalize so diagonal movement isn't faster
	if input.length() > 1.0:
		input = input.normalized()

	velocity = input * speed
	move_and_slide()
"#, cn = class_name),

        GdScriptTemplate::TankController => format!(
r#"class_name {cn}
extends CharacterBody2D
## Tank / Asteroids style controller. Left/Right rotate the body,
## Up/Down move forward/backward relative to facing direction.

@export var thrust_speed: float = 200.0
@export var rotation_speed: float = 3.0


func _physics_process(delta: float) -> void:
	# Rotation
	var turn := Input.get_axis("ui_left", "ui_right")
	rotation += turn * rotation_speed * delta

	# Thrust (forward = up relative to rotation)
	var thrust := Input.get_axis("ui_up", "ui_down")
	velocity = Vector2.UP.rotated(rotation) * (-thrust) * thrust_speed

	move_and_slide()
"#, cn = class_name),

        GdScriptTemplate::FlappyHover => format!(
r#"class_name {cn}
extends CharacterBody2D
## Flappy / hover controller. Falls constantly due to gravity,
## jumps up on each tap or click.

@export var flap_velocity: float = -250.0
@export var gravity_scale: float = 1.0

var gravity: float = ProjectSettings.get_setting("physics/2d/default_gravity")


func _physics_process(delta: float) -> void:
	velocity.y += gravity * gravity_scale * delta

	if Input.is_action_just_pressed("ui_accept"):
		velocity.y = flap_velocity

	move_and_slide()
"#, cn = class_name),

        GdScriptTemplate::PingPongPlatform => format!(
r#"class_name {cn}
extends AnimatableBody2D
## Moves back and forth between its start position and an offset point.

@export var travel: Vector2 = Vector2(0, -100)
@export var speed: float = 50.0

var start_pos: Vector2
var progress: float = 0.0
var direction: float = 1.0


func _ready() -> void:
	start_pos = global_position


func _physics_process(delta: float) -> void:
	progress += speed * direction * delta / travel.length()

	if progress >= 1.0:
		progress = 1.0
		direction = -1.0
	elif progress <= 0.0:
		progress = 0.0
		direction = 1.0

	global_position = start_pos + travel * progress
"#, cn = class_name),

        GdScriptTemplate::FallingPlatform => format!(
r#"class_name {cn}
extends AnimatableBody2D
## Shakes when the player steps on it, then falls. Respawns after a delay.

@export var shake_time: float = 0.5
@export var respawn_time: float = 3.0
@export var fall_speed: float = 400.0

var start_pos: Vector2
var timer: float = 0.0
var falling: bool = false
var waiting_respawn: bool = false
var shake_timer: float = 0.0


func _ready() -> void:
	start_pos = global_position


func _physics_process(delta: float) -> void:
	if shake_timer > 0.0:
		shake_timer -= delta
		global_position = start_pos + Vector2(randf_range(-2, 2), 0)
		if shake_timer <= 0.0:
			falling = true

	if falling:
		global_position.y += fall_speed * delta
		if global_position.y > start_pos.y + 1000:
			falling = false
			waiting_respawn = true
			timer = respawn_time
			visible = false

	if waiting_respawn:
		timer -= delta
		if timer <= 0.0:
			waiting_respawn = false
			global_position = start_pos
			visible = true


func trigger_fall() -> void:
	if not falling and not waiting_respawn and shake_timer <= 0.0:
		shake_timer = shake_time
"#, cn = class_name),

        GdScriptTemplate::PassThroughPlatform => format!(
r#"class_name {cn}
extends AnimatableBody2D
## One-way platform that lets the player drop through with Down + Jump.
## Requires a CollisionShape2D child. Uses the one-way collision property.

@export var drop_through_time: float = 0.3

var collision_shape: CollisionShape2D


func _ready() -> void:
	collision_shape = $CollisionShape2D
	collision_shape.one_way_collision = true


func _process(_delta: float) -> void:
	if Input.is_action_pressed("ui_down") and Input.is_action_just_pressed("ui_accept"):
		collision_shape.disabled = true
		await get_tree().create_timer(drop_through_time).timeout
		collision_shape.disabled = false
"#, cn = class_name),

        GdScriptTemplate::HazardTrap => format!(
r#"class_name {cn}
extends Area2D
## Reloads the current scene when the player touches this hazard.
## Requires a CollisionShape2D child.

@export var reload_scene: bool = true


func _ready() -> void:
	body_entered.connect(_on_body_entered)


func _on_body_entered(body: Node2D) -> void:
	if body.is_in_group("player"):
		if reload_scene:
			get_tree().reload_current_scene()
"#, cn = class_name),

        GdScriptTemplate::PatrolEnemy => format!(
r#"class_name {cn}
extends CharacterBody2D
## Walks in one direction and flips at walls or ledge edges.
## Add a RayCast2D child named "FloorCheck" pointing down-forward to detect edges.

@export var speed: float = 60.0
@export var gravity_scale: float = 1.0

var gravity: float = ProjectSettings.get_setting("physics/2d/default_gravity")
var direction: float = 1.0


func _physics_process(delta: float) -> void:
	if not is_on_floor():
		velocity.y += gravity * gravity_scale * delta

	velocity.x = direction * speed

	move_and_slide()

	# Flip at walls
	if is_on_wall():
		flip()

	# Flip at ledges (requires RayCast2D child named "FloorCheck")
	var floor_check := get_node_or_null("FloorCheck") as RayCast2D
	if floor_check and is_on_floor() and not floor_check.is_colliding():
		flip()


func flip() -> void:
	direction *= -1.0
	# Flip sprite visually
	var sprite := get_node_or_null("AnimatedSprite2D") as AnimatedSprite2D
	if sprite:
		sprite.flip_h = direction < 0
"#, cn = class_name),

        GdScriptTemplate::ChaserEnemy => format!(
r#"class_name {cn}
extends CharacterBody2D
## Sits idle until the player enters detection range, then chases them.

@export var speed: float = 80.0
@export var detection_radius: float = 150.0
@export var gravity_scale: float = 1.0

var gravity: float = ProjectSettings.get_setting("physics/2d/default_gravity")
var target: Node2D = null
var chasing: bool = false


func _physics_process(delta: float) -> void:
	if not is_on_floor():
		velocity.y += gravity * gravity_scale * delta

	# Find player
	if target == null:
		var players := get_tree().get_nodes_in_group("player")
		if players.size() > 0:
			target = players[0]

	# Chase logic
	if target:
		var dist := global_position.distance_to(target.global_position)
		if dist < detection_radius:
			chasing = true
		if chasing:
			var dir := (target.global_position - global_position).normalized()
			velocity.x = dir.x * speed
		else:
			velocity.x = 0.0
	else:
		velocity.x = 0.0

	move_and_slide()
"#, cn = class_name),

        GdScriptTemplate::TurretSpawner => format!(
r#"class_name {cn}
extends Node2D
## Spawns a projectile scene at regular intervals.
## Set projectile_scene to a PackedScene in the inspector.

@export var projectile_scene: PackedScene
@export var fire_rate: float = 1.5
@export var projectile_speed: float = 200.0
@export var fire_direction: Vector2 = Vector2.RIGHT

var timer: float = 0.0


func _process(delta: float) -> void:
	timer += delta
	if timer >= fire_rate:
		timer = 0.0
		fire()


func fire() -> void:
	if projectile_scene == null:
		return
	var proj := projectile_scene.instantiate() as Node2D
	get_parent().add_child(proj)
	proj.global_position = global_position
	# If the projectile has a velocity or direction property, set it
	if proj.has_method("set_direction"):
		proj.call("set_direction", fire_direction.normalized() * projectile_speed)
"#, cn = class_name),

        GdScriptTemplate::TalkableNPC => format!(
r#"class_name {cn}
extends Area2D
## Shows a speech bubble when the player is nearby and presses interact.
## Add a Label or RichTextLabel child named "SpeechBubble" (initially hidden).

@export var interact_action: String = "ui_accept"

var player_nearby: bool = false


func _ready() -> void:
	body_entered.connect(_on_body_entered)
	body_exited.connect(_on_body_exited)
	var bubble := get_node_or_null("SpeechBubble")
	if bubble:
		bubble.visible = false


func _process(_delta: float) -> void:
	if player_nearby and Input.is_action_just_pressed(interact_action):
		var bubble := get_node_or_null("SpeechBubble")
		if bubble:
			bubble.visible = not bubble.visible


func _on_body_entered(body: Node2D) -> void:
	if body.is_in_group("player"):
		player_nearby = true


func _on_body_exited(body: Node2D) -> void:
	if body.is_in_group("player"):
		player_nearby = false
		var bubble := get_node_or_null("SpeechBubble")
		if bubble:
			bubble.visible = false
"#, cn = class_name),

        GdScriptTemplate::BasicPickup => format!(
r#"class_name {cn}
extends Area2D
## Detects player overlap, emits a signal, and deletes itself.
## Requires a CollisionShape2D child.

signal collected

@export var score_value: int = 1


func _ready() -> void:
	body_entered.connect(_on_body_entered)


func _on_body_entered(body: Node2D) -> void:
	if body.is_in_group("player"):
		collected.emit()
		queue_free()
"#, cn = class_name),

        GdScriptTemplate::HoveringItem => format!(
r#"class_name {cn}
extends Area2D
## Bobs up and down with a sine wave. Collectible on player touch.
## Requires a CollisionShape2D child.

signal collected

@export var bob_height: float = 8.0
@export var bob_speed: float = 2.0
@export var score_value: int = 1

var start_y: float
var time: float = 0.0


func _ready() -> void:
	start_y = position.y
	body_entered.connect(_on_body_entered)


func _process(delta: float) -> void:
	time += delta
	position.y = start_y + sin(time * bob_speed * TAU) * bob_height


func _on_body_entered(body: Node2D) -> void:
	if body.is_in_group("player"):
		collected.emit()
		queue_free()
"#, cn = class_name),

        GdScriptTemplate::LevelDoor => format!(
r#"class_name {cn}
extends Area2D
## Loads the next scene when the player enters this zone.
## Requires a CollisionShape2D child.

@export_file("*.tscn") var next_scene_path: String = ""


func _ready() -> void:
	body_entered.connect(_on_body_entered)


func _on_body_entered(body: Node2D) -> void:
	if body.is_in_group("player") and next_scene_path != "":
		get_tree().change_scene_to_file(next_scene_path)
"#, cn = class_name),

        GdScriptTemplate::ScreenShakeCamera => format!(
r#"class_name {cn}
extends Camera2D
## Camera with a screen shake function. Call shake() from other scripts.

@export var decay_rate: float = 5.0

var shake_intensity: float = 0.0


func _process(delta: float) -> void:
	if shake_intensity > 0.0:
		offset = Vector2(
			randf_range(-shake_intensity, shake_intensity),
			randf_range(-shake_intensity, shake_intensity)
		)
		shake_intensity = lerpf(shake_intensity, 0.0, decay_rate * delta)
		if shake_intensity < 0.5:
			shake_intensity = 0.0
			offset = Vector2.ZERO


## Call this function to trigger a screen shake.
## intensity: how many pixels the camera can offset (e.g., 10.0 for strong shake).
func shake(intensity: float = 10.0) -> void:
	shake_intensity = intensity
"#, cn = class_name),

        GdScriptTemplate::SquashStretch => format!(
r#"class_name {cn}
extends Node2D
## Applies a squash-and-stretch scale effect. Attach to a sprite's parent.
## Call squash() when landing or stretch() when jumping.

@export var return_speed: float = 8.0

var target_scale: Vector2 = Vector2.ONE


func _process(delta: float) -> void:
	scale = scale.lerp(target_scale, return_speed * delta)


## Squash: flatten horizontally, widen vertically (e.g., on land).
func squash(amount: float = 0.3) -> void:
	scale = Vector2(1.0 + amount, 1.0 - amount)
	target_scale = Vector2.ONE


## Stretch: tall and narrow (e.g., on jump).
func stretch(amount: float = 0.3) -> void:
	scale = Vector2(1.0 - amount, 1.0 + amount)
	target_scale = Vector2.ONE
"#, cn = class_name),

        GdScriptTemplate::AutoDestroy => format!(
r#"class_name {cn}
extends Node2D
## Automatically deletes this node after a set duration.
## Useful for explosions, particles, or temporary effects.

@export var lifetime: float = 2.0


func _ready() -> void:
	await get_tree().create_timer(lifetime).timeout
	queue_free()
"#, cn = class_name),
    }
}

// ── Tests ───────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use yoyopix_core::{ColorMode, Sprite};

    fn make_config(
        scene_type: GodotSceneType,
        collision_shape: GodotCollisionShape,
        animations: Vec<GodotAnimation>,
    ) -> GodotExportConfig {
        GodotExportConfig {
            scene_name: "test_sprite".to_string(),
            resource_path: "res://".to_string(),
            sprite_sheet_filename: "test_sprite.png".to_string(),
            scene_type,
            collision_shape,
            sprite_width: 32,
            sprite_height: 32,
            animations,
        }
    }

    fn make_frames(count: usize, duration_ms: u32) -> Vec<GodotFrameRect> {
        (0..count).map(|i| GodotFrameRect {
            x: i as u32 * 32, y: 0, w: 32, h: 32,
            duration_ms,
        }).collect()
    }

    #[test]
    fn test_tscn_single_animation() {
        let anims = vec![GodotAnimation {
            name: "idle".to_string(),
            frames: make_frames(4, 100),
            is_looping: true,
        }];
        let config = make_config(GodotSceneType::Character, GodotCollisionShape::Rectangle, anims);
        let tscn = generate_tscn(&config);

        assert!(tscn.contains("[gd_scene load_steps="));
        assert!(tscn.contains("type=\"AtlasTexture\""));
        assert!(tscn.contains("type=\"SpriteFrames\""));
        assert!(tscn.contains("\"name\": &\"idle\""));
        assert!(tscn.contains("type=\"CharacterBody2D\""));
        assert!(tscn.contains("AnimatedSprite2D"));
    }

    #[test]
    fn test_tscn_multiple_animations() {
        let anims = vec![
            GodotAnimation { name: "idle".to_string(), frames: make_frames(4, 100), is_looping: true },
            GodotAnimation { name: "run".to_string(), frames: make_frames(6, 80), is_looping: true },
            GodotAnimation { name: "jump".to_string(), frames: make_frames(3, 120), is_looping: false },
        ];
        let config = make_config(GodotSceneType::Character, GodotCollisionShape::Capsule, anims);
        let tscn = generate_tscn(&config);

        assert!(tscn.contains("\"name\": &\"idle\""));
        assert!(tscn.contains("\"name\": &\"run\""));
        assert!(tscn.contains("\"name\": &\"jump\""));
        // 4+6+3 = 13 AtlasTextures
        let atlas_count = tscn.matches("type=\"AtlasTexture\"").count();
        assert_eq!(atlas_count, 13);
    }

    #[test]
    fn test_tscn_no_tags_default() {
        let anims = vec![GodotAnimation {
            name: "default".to_string(),
            frames: make_frames(2, 100),
            is_looping: true,
        }];
        let config = make_config(GodotSceneType::Character, GodotCollisionShape::Rectangle, anims);
        let tscn = generate_tscn(&config);
        assert!(tscn.contains("\"name\": &\"default\""));
    }

    #[test]
    fn test_tscn_scene_types() {
        let expected = [
            (GodotSceneType::Character, "CharacterBody2D"),
            (GodotSceneType::PhysicsProp, "RigidBody2D"),
            (GodotSceneType::ItemTrap, "Area2D"),
            (GodotSceneType::MovingPlatform, "AnimatableBody2D"),
            (GodotSceneType::StaticProp, "StaticBody2D"),
            (GodotSceneType::Decoration, "AnimatedSprite2D"),
        ];
        for (st, type_str) in expected {
            let anims = vec![GodotAnimation {
                name: "idle".to_string(),
                frames: make_frames(1, 100),
                is_looping: true,
            }];
            let config = make_config(st, GodotCollisionShape::None, anims);
            let tscn = generate_tscn(&config);
            assert!(tscn.contains(&format!("type=\"{}\"", type_str)),
                "Expected type=\"{}\" for {:?}", type_str, st);
        }
    }

    #[test]
    fn test_tscn_collision_shapes() {
        let cases = [
            (GodotCollisionShape::Rectangle, "RectangleShape2D"),
            (GodotCollisionShape::Capsule, "CapsuleShape2D"),
            (GodotCollisionShape::Circle, "CircleShape2D"),
        ];
        for (shape, shape_str) in cases {
            let anims = vec![GodotAnimation {
                name: "idle".to_string(),
                frames: make_frames(1, 100),
                is_looping: true,
            }];
            let config = make_config(GodotSceneType::Character, shape, anims);
            let tscn = generate_tscn(&config);
            assert!(tscn.contains(&format!("type=\"{}\"", shape_str)),
                "Expected type=\"{}\" for {:?}", shape_str, shape);
            assert!(tscn.contains("CollisionShape2D"));
        }
    }

    #[test]
    fn test_tscn_no_collision() {
        let anims = vec![GodotAnimation {
            name: "idle".to_string(),
            frames: make_frames(1, 100),
            is_looping: true,
        }];
        let config = make_config(GodotSceneType::Character, GodotCollisionShape::None, anims);
        let tscn = generate_tscn(&config);
        assert!(!tscn.contains("CollisionShape2D"));
        assert!(!tscn.contains("CollisionShape_1"));
    }

    #[test]
    fn test_tscn_decoration_no_collision() {
        let anims = vec![GodotAnimation {
            name: "idle".to_string(),
            frames: make_frames(1, 100),
            is_looping: true,
        }];
        let config = make_config(GodotSceneType::Decoration, GodotCollisionShape::Rectangle, anims);
        let tscn = generate_tscn(&config);
        // Decoration ignores collision shape
        assert!(!tscn.contains("CollisionShape2D"));
        // Root is AnimatedSprite2D, not a child
        assert!(tscn.contains("[node name=\"test_sprite\" type=\"AnimatedSprite2D\"]"));
        assert!(!tscn.contains("parent=\".\""));
    }

    #[test]
    fn test_frame_duration_mapping() {
        // Mixed durations: 100ms (3 frames), 200ms (1 frame)
        let frames = vec![
            GodotFrameRect { x: 0, y: 0, w: 32, h: 32, duration_ms: 100 },
            GodotFrameRect { x: 32, y: 0, w: 32, h: 32, duration_ms: 100 },
            GodotFrameRect { x: 64, y: 0, w: 32, h: 32, duration_ms: 200 },
            GodotFrameRect { x: 96, y: 0, w: 32, h: 32, duration_ms: 100 },
        ];
        let (speed, durations) = compute_speed_and_durations(&frames);

        // Base = 100ms (most common), speed = 1000/100 = 10.0
        assert!((speed - 10.0).abs() < 0.001);
        // Frame durations: 1.0, 1.0, 2.0, 1.0
        assert!((durations[0] - 1.0).abs() < 0.001);
        assert!((durations[1] - 1.0).abs() < 0.001);
        assert!((durations[2] - 2.0).abs() < 0.001);
        assert!((durations[3] - 1.0).abs() < 0.001);
    }

    #[test]
    fn test_zip_bundle() {
        let tscn = "test content";
        let png = vec![0u8; 100];
        let result = export_godot_zip(tscn, "test.tscn", &png, "test.png");
        assert!(result.is_ok());

        let zip_bytes = result.unwrap();
        assert!(!zip_bytes.is_empty());

        // Verify ZIP contains exactly 2 files
        let reader = std::io::Cursor::new(zip_bytes);
        let archive = zip::ZipArchive::new(reader).unwrap();
        assert_eq!(archive.len(), 2);
        let names: Vec<&str> = archive.file_names().collect();
        assert!(names.contains(&"test.tscn"));
        assert!(names.contains(&"test.png"));
    }

    #[test]
    fn test_export_godot_scene_integration() {
        let mut sprite = Sprite::new(16, 16, ColorMode::Rgba);
        // Add a second frame
        sprite.add_frame();

        let result = export_godot_scene(
            &sprite,
            "test_char",
            "res://sprites/",
            GodotSceneType::Character,
            GodotCollisionShape::Rectangle,
        );
        assert!(result.is_ok());

        let zip_bytes = result.unwrap();
        assert!(!zip_bytes.is_empty());

        // Verify ZIP contents
        let reader = std::io::Cursor::new(zip_bytes);
        let mut archive = zip::ZipArchive::new(reader).unwrap();
        assert_eq!(archive.len(), 2);

        // Check .tscn content
        let mut tscn_file = archive.by_name("test_char.tscn").unwrap();
        let mut tscn_str = String::new();
        std::io::Read::read_to_string(&mut tscn_file, &mut tscn_str).unwrap();
        assert!(tscn_str.contains("res://sprites/test_char.png"));
        assert!(tscn_str.contains("CharacterBody2D"));
        assert!(tscn_str.contains("\"name\": &\"default\""));
    }

    // ── Project Template Tests ───────────────────────────────────────

    fn make_project_config() -> GodotProjectConfig {
        GodotProjectConfig {
            project_name: "test_game".to_string(),
            resolution: GodotResolutionPreset::NHD,
            custom_width: 320,
            custom_height: 180,
            window_scale: GodotWindowScale::X3,
            pixel_perfect: true,
            integer_scaling: true,
            keep_aspect: true,
            stretch_mode: GodotStretchMode::Viewport,
            clear_color: [26, 26, 26],
            generate_sandbox: true,
            include_camera: true,
            include_floor: true,
            sprite_width: 32,
            sprite_height: 32,
        }
    }

    #[test]
    fn test_project_godot_pixel_perfect_settings() {
        let config = make_project_config();
        let godot = generate_project_godot(&config);

        assert!(godot.contains("config_version=5"));
        assert!(godot.contains("config/name=\"test_game\""));
        assert!(godot.contains("window/size/viewport_width=320"));
        assert!(godot.contains("window/size/viewport_height=180"));
        assert!(godot.contains("window/size/window_width_override=960"));
        assert!(godot.contains("window/size/window_height_override=540"));
        assert!(godot.contains("textures/canvas_textures/default_texture_filter=0"));
        assert!(godot.contains("2d/snap/snap_2d_transforms_to_pixel=true"));
        assert!(godot.contains("2d/snap/snap_2d_vertices_to_pixel=true"));
        assert!(godot.contains("window/stretch/mode=\"viewport\""));
        assert!(godot.contains("window/stretch/aspect=\"keep\""));
        assert!(godot.contains("window/stretch/scale_mode=\"integer\""));
        assert!(godot.contains("run/main_scene=\"res://Scenes/sandbox.tscn\""));
    }

    #[test]
    fn test_project_godot_no_pixel_perfect() {
        let mut config = make_project_config();
        config.pixel_perfect = false;
        config.integer_scaling = false;
        let godot = generate_project_godot(&config);

        assert!(!godot.contains("default_texture_filter=0"));
        assert!(!godot.contains("snap_2d_transforms_to_pixel"));
        assert!(!godot.contains("scale_mode=\"integer\""));
        // Clear color still present
        assert!(godot.contains("default_clear_color"));
    }

    #[test]
    fn test_project_godot_no_sandbox() {
        let mut config = make_project_config();
        config.generate_sandbox = false;
        let godot = generate_project_godot(&config);

        assert!(!godot.contains("run/main_scene"));
    }

    #[test]
    fn test_project_godot_expand_aspect() {
        let mut config = make_project_config();
        config.keep_aspect = false;
        let godot = generate_project_godot(&config);

        assert!(godot.contains("window/stretch/aspect=\"expand\""));
    }

    #[test]
    fn test_project_godot_canvas_items_stretch() {
        let mut config = make_project_config();
        config.stretch_mode = GodotStretchMode::CanvasItems;
        let godot = generate_project_godot(&config);

        assert!(godot.contains("window/stretch/mode=\"canvas_items\""));
    }

    #[test]
    fn test_project_godot_1x_scale_no_override() {
        let mut config = make_project_config();
        config.window_scale = GodotWindowScale::X1;
        let godot = generate_project_godot(&config);

        assert!(!godot.contains("window_width_override"));
        assert!(!godot.contains("window_height_override"));
    }

    #[test]
    fn test_project_godot_custom_resolution() {
        let mut config = make_project_config();
        config.resolution = GodotResolutionPreset::Custom;
        config.custom_width = 400;
        config.custom_height = 225;
        config.window_scale = GodotWindowScale::X2;
        let godot = generate_project_godot(&config);

        assert!(godot.contains("window/size/viewport_width=400"));
        assert!(godot.contains("window/size/viewport_height=225"));
        assert!(godot.contains("window/size/window_width_override=800"));
        assert!(godot.contains("window/size/window_height_override=450"));
    }

    #[test]
    fn test_sandbox_tscn_full() {
        let config = make_project_config();
        let tscn = generate_sandbox_tscn(&config);

        assert!(tscn.contains("[node name=\"Sandbox\" type=\"Node2D\"]"));
        assert!(tscn.contains("[node name=\"Camera2D\" type=\"Camera2D\" parent=\".\"]"));
        assert!(tscn.contains("position_smoothing_enabled = true"));
        assert!(tscn.contains("[node name=\"FloorBoundary\" type=\"StaticBody2D\" parent=\".\"]"));
        assert!(tscn.contains("position = Vector2(0, 16)"));
        assert!(tscn.contains("WorldBoundaryShape2D"));
        assert!(tscn.contains("shape = SubResource(\"FloorShape_1\")"));
    }

    #[test]
    fn test_sandbox_tscn_no_camera() {
        let mut config = make_project_config();
        config.include_camera = false;
        let tscn = generate_sandbox_tscn(&config);

        assert!(!tscn.contains("Camera2D"));
        assert!(tscn.contains("FloorBoundary"));
    }

    #[test]
    fn test_sandbox_tscn_no_floor() {
        let mut config = make_project_config();
        config.include_floor = false;
        let tscn = generate_sandbox_tscn(&config);

        assert!(tscn.contains("Camera2D"));
        assert!(!tscn.contains("FloorBoundary"));
        assert!(!tscn.contains("WorldBoundaryShape2D"));
    }

    #[test]
    fn test_project_zip_with_sandbox() {
        let config = make_project_config();
        let result = export_godot_project_zip(&config);
        assert!(result.is_ok());

        let zip_bytes = result.unwrap();
        let reader = std::io::Cursor::new(zip_bytes);
        let archive = zip::ZipArchive::new(reader).unwrap();

        let names: Vec<&str> = archive.file_names().collect();
        assert!(names.contains(&"project.godot"));
        assert!(names.contains(&"Scenes/sandbox.tscn"));
        assert!(names.contains(&".godot/"));
        assert!(names.contains(&"Assets/"));
        assert!(names.contains(&"Scenes/"));
        assert!(names.contains(&"Scripts/"));
    }

    #[test]
    fn test_project_zip_without_sandbox() {
        let mut config = make_project_config();
        config.generate_sandbox = false;
        let result = export_godot_project_zip(&config);
        assert!(result.is_ok());

        let zip_bytes = result.unwrap();
        let reader = std::io::Cursor::new(zip_bytes);
        let archive = zip::ZipArchive::new(reader).unwrap();

        let names: Vec<&str> = archive.file_names().collect();
        assert!(names.contains(&"project.godot"));
        assert!(!names.iter().any(|n| n.contains("sandbox")));
        // Folders still present even without sandbox
        assert!(names.contains(&"Assets/"));
        assert!(names.contains(&"Scripts/"));
    }

    #[test]
    fn test_generate_project_files() {
        let config = make_project_config();
        let files = generate_project_files(&config);

        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert!(paths.contains(&"project.godot"));
        assert!(paths.contains(&"Scenes/sandbox.tscn"));
    }

    #[test]
    fn test_resolution_preset_dimensions() {
        assert_eq!(GodotResolutionPreset::GameBoy.dimensions(), (160, 144));
        assert_eq!(GodotResolutionPreset::Nes.dimensions(), (256, 240));
        assert_eq!(GodotResolutionPreset::NHD.dimensions(), (320, 180));
        assert_eq!(GodotResolutionPreset::StandardIndie.dimensions(), (640, 360));
    }

    #[test]
    fn test_window_scale_label() {
        let label = GodotWindowScale::X3.label_with_dims(320, 180);
        assert_eq!(label, "3x (960x540)");
    }

}
