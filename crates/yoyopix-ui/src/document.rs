#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::RwLock;
use egui;
use yoyopix_core::{ColorMode, Layer, LayerId, Rgba, Sprite, Selection, SelectionRect, Image, Point, TileEditMode, TilesetId, TileFlipFlags, CelSnapshot, FrameData, FrameIndex, Transformation, render_transformed, tile_index, tile_flags, ImageLayer, Cel, TagId, TagDirection};
use yoyopix_tools::ToolLoop;
use yoyopix_render::CrtParams;
use yoyopix_algo;

use crate::panels::canvas::{CanvasViewState, OnionSkinSettings};
use crate::panels::layer_panel::LayerAction;
use crate::panels::timeline::TimelineAction;
use crate::panels::toolbar::SelectionMode;

// ──────────────────────────────────────────────────────────────────────────────
// Godot Plugin Panel State (per-document, persistent while tab is open)
// ──────────────────────────────────────────────────────────────────────────────

pub struct GodotProjectTemplateState {
    pub project_name: String,
    pub resolution_preset: usize,   // index into GodotResolutionPreset::ALL
    pub custom_width: String,       // text field, parsed to u32
    pub custom_height: String,
    pub window_scale: usize,        // index into GodotWindowScale::ALL
    pub pixel_perfect: bool,
    pub integer_scaling: bool,
    pub keep_aspect: bool,
    pub stretch_mode: usize,        // index into GodotStretchMode::ALL
    pub clear_color: [u8; 3],
    pub generate_sandbox: bool,
    pub include_camera: bool,
    pub include_floor: bool,
}

impl GodotProjectTemplateState {
    pub fn from_doc_name(name: &str) -> Self {
        let sanitized = name
            .to_lowercase()
            .replace(|c: char| !c.is_alphanumeric() && c != '_', "_");
        Self {
            project_name: sanitized,
            resolution_preset: 2,    // nHD (320x180) default
            custom_width: "320".to_string(),
            custom_height: "180".to_string(),
            window_scale: 2,         // 3x default
            pixel_perfect: true,
            integer_scaling: true,
            keep_aspect: true,
            stretch_mode: 0,         // Viewport default
            clear_color: [26, 26, 26],
            generate_sandbox: true,
            include_camera: true,
            include_floor: true,
        }
    }
}

pub struct GodotPanelState {
    pub scene_name: String,
    pub resource_path: String,
    pub scene_type: yoyopix_io::GodotSceneType,
    pub collision_shape: yoyopix_io::GodotCollisionShape,
    pub asset_filename: String,
    pub scene_filename: String,
    pub script_filename: String,
    /// Display path for asset directory (e.g. "Sprites")
    pub asset_dir_name: String,
    /// Display path for scene file (e.g. "Scenes/player.tscn")
    pub scene_dir_name: String,
    /// Display path for script file (e.g. "Scripts/sprite_0001.gd")
    pub script_dir_name: String,
    #[cfg(target_arch = "wasm32")]
    pub asset_dir_handle: Option<wasm_bindgen::JsValue>,
    #[cfg(target_arch = "wasm32")]
    pub scene_handle: Option<wasm_bindgen::JsValue>,
    #[cfg(target_arch = "wasm32")]
    pub script_handle: Option<wasm_bindgen::JsValue>,
    /// Pixel-Perfect Project Template settings
    pub project_template: GodotProjectTemplateState,
    /// GDScript template selection index (into GdScriptTemplate::ALL)
    pub script_template: usize,
    /// Editable GDScript editor content (exported as the .gd file)
    pub script_editor_text: String,
}

impl GodotPanelState {
    /// Create a new panel state pre-populated from the document name.
    pub fn from_doc_name(name: &str) -> Self {
        let sanitized = name
            .to_lowercase()
            .replace(|c: char| !c.is_alphanumeric() && c != '_', "_");
        Self {
            asset_filename: format!("{}.png", sanitized),
            scene_filename: format!("{}.tscn", sanitized),
            script_filename: format!("{}.gd", sanitized),
            scene_name: sanitized.clone(),
            resource_path: "res://".to_string(),
            scene_type: yoyopix_io::GodotSceneType::Character,
            collision_shape: yoyopix_io::GodotCollisionShape::Rectangle,
            asset_dir_name: String::new(),
            scene_dir_name: String::new(),
            script_dir_name: String::new(),
            #[cfg(target_arch = "wasm32")]
            asset_dir_handle: None,
            #[cfg(target_arch = "wasm32")]
            scene_handle: None,
            #[cfg(target_arch = "wasm32")]
            script_handle: None,
            project_template: GodotProjectTemplateState::from_doc_name(&sanitized),
            script_template: 0, // BlankStub
            script_editor_text: {
                let cn = sanitized
                    .split('_')
                    .map(|w| {
                        let mut c = w.chars();
                        match c.next() {
                            None => String::new(),
                            Some(f) => f.to_uppercase().to_string() + c.as_str(),
                        }
                    })
                    .collect::<String>();
                yoyopix_io::generate_gdscript_template(
                    yoyopix_io::GdScriptTemplate::BlankStub,
                    &cn,
                )
            },
        }
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Unified Undo System (Phase 3)
// ──────────────────────────────────────────────────────────────────────────────

/// A single undoable action. All undo types live in one enum so the undo/redo
/// stacks are a simple `Vec<UndoEntry>` with no temporal action log needed.
pub(crate) enum UndoEntry {
    /// Sparse pixel changes on a single cel (brush, flood fill, transform confirm, etc.).
    Paint {
        layer_id: LayerId,
        frame: u32,
        /// (byte_offset_in_image_data, old_rgba, new_rgba)
        changes: Vec<(usize, [u8; 4], [u8; 4])>,
        label: &'static str,
    },
    /// Selection mask changed (marquee, magic wand, select all, deselect, etc.).
    Selection {
        old: Option<Selection>,
        new: Option<Selection>,
    },
    /// Cel image/position changed (arrow-key move, drag move).
    Move {
        layer_id: LayerId,
        frame: u32,
        old_image_data: Vec<u8>,
        old_width: u32,
        old_height: u32,
        old_color_mode: ColorMode,
        old_position: Point,
        new_image_data: Vec<u8>,
        new_width: u32,
        new_height: u32,
        new_color_mode: ColorMode,
        new_position: Point,
    },
    /// Layer added or removed.
    Layer {
        kind: LayerUndoKind,
    },
    /// Tilemap grid/tile changes.
    Tilemap {
        layer_id: LayerId,
        /// Grid cell changes: (gx, gy, old_tile_id, new_tile_id)
        cell_changes: Vec<(u32, u32, u16, u16)>,
        /// Tiles added to tileset: (tileset_id, tile_index, pixel_data) — removed on undo
        added_tiles: Vec<(TilesetId, usize, Vec<u8>)>,
        /// Tiles whose pixels were modified in-place: (tileset_id, tile_index, old_data, new_data)
        modified_tiles: Vec<(TilesetId, usize, Vec<u8>, Vec<u8>)>,
    },
    /// Timeline cel operation (move, duplicate, paste, delete).
    Cel {
        changes: Vec<CelChange>,
        /// Number of frames that were auto-added (removed on undo).
        added_frames: u32,
    },
    /// Layer style changed (from Layer Style dialog).
    LayerStyleChange {
        layer_id: LayerId,
        old_style: yoyopix_core::LayerStyle,
        new_style: yoyopix_core::LayerStyle,
    },
    /// Animation tag added, removed, or edited.
    Tag {
        old_tags: Vec<yoyopix_core::Tag>,
        new_tags: Vec<yoyopix_core::Tag>,
    },
    /// Frame added or removed (timeline Add/Duplicate/Remove frame).
    Frame {
        kind: FrameUndoKind,
    },
    /// Whole-sprite replacement (Scale/Resize, Pixelate).
    SpriteReplace {
        old_sprite: Sprite,
        new_sprite: Sprite,
        label: &'static str,
    },
    /// Text layer content/settings changed.
    TextEdit {
        layer_id: LayerId,
        old_layer: Layer,
        new_layer: Layer,
    },
    /// Cels linked (share same image via Arc).
    LinkCels {
        groups: Vec<LinkUndoGroup>,
    },
    /// Cels unlinked (deep-cloned to independent images).
    UnlinkCels {
        entries: Vec<UnlinkUndoEntry>,
    },
}

/// Describes a frame-level undo operation.
pub(crate) enum FrameUndoKind {
    /// A frame was added at the end (AddFrame or DuplicateFrame).
    Added {
        frame: FrameIndex,
        prev_active: FrameIndex,
        /// Cel snapshots for redo restoration (empty for AddFrame, populated for DuplicateFrame).
        cel_snapshots: Vec<(LayerId, CelSnapshot)>,
    },
    /// One or more frames were removed. Entries stored in ascending order of original index.
    Removed {
        prev_active: FrameIndex,
        frames: Vec<RemovedFrame>,
    },
}

/// Snapshot of a removed frame for undo restoration.
pub(crate) struct RemovedFrame {
    pub frame: FrameIndex,
    pub frame_data: FrameData,
    pub cel_snapshots: Vec<(LayerId, CelSnapshot)>,
}

impl UndoEntry {
    /// Estimated memory cost in bytes (for trimming oldest entries).
    fn memory_cost(&self) -> usize {
        match self {
            UndoEntry::Paint { changes, .. } => changes.len() * (std::mem::size_of::<usize>() + 8),
            UndoEntry::Selection { old, new } => {
                let old_size = old.as_ref().map_or(0, |s| s.data_len());
                let new_size = new.as_ref().map_or(0, |s| s.data_len());
                old_size + new_size
            }
            UndoEntry::Move { old_image_data, new_image_data, .. } => {
                old_image_data.len() + new_image_data.len()
            }
            UndoEntry::Layer { .. } => 1024, // rough estimate
            UndoEntry::Tilemap { cell_changes, added_tiles, modified_tiles, .. } => {
                cell_changes.len() * 12
                    + added_tiles.iter().map(|(_, _, d)| d.len()).sum::<usize>()
                    + modified_tiles.iter().map(|(_, _, o, n)| o.len() + n.len()).sum::<usize>()
            }
            UndoEntry::Cel { changes, .. } => {
                changes.len() * 256 // rough per-cel estimate
            }
            UndoEntry::LayerStyleChange { .. } => 256, // small fixed cost
            UndoEntry::Tag { old_tags, new_tags } => {
                (old_tags.len() + new_tags.len()) * 128 // rough per-tag estimate
            }
            UndoEntry::Frame { kind } => match kind {
                FrameUndoKind::Added { cel_snapshots, .. } => {
                    32 + cel_snapshots.iter().map(|(_, s)| s.image_data.len()).sum::<usize>()
                }
                FrameUndoKind::Removed { frames, .. } => {
                    frames.iter().map(|rf| {
                        rf.cel_snapshots.iter().map(|(_, s)| s.image_data.len()).sum::<usize>() + 64
                    }).sum::<usize>()
                }
            },
            UndoEntry::SpriteReplace { old_sprite, new_sprite, .. } => {
                // Rough: width * height * 4 bytes * layers * frames, for both old and new
                let estimate = |s: &Sprite| {
                    let px = s.width() as usize * s.height() as usize * 4;
                    let layers = s.layer_order().len().max(1);
                    let frames = s.num_frames() as usize;
                    px * layers * frames
                };
                estimate(old_sprite) + estimate(new_sprite)
            }
            UndoEntry::TextEdit { .. } => 2048, // rough estimate for text layer data
            UndoEntry::LinkCels { groups } => {
                groups.iter().map(|g| {
                    g.frame_snapshots.iter()
                        .map(|(_, snap)| snap.as_ref().map_or(32, |s| s.image_data.len() + 32))
                        .sum::<usize>()
                }).sum()
            }
            UndoEntry::UnlinkCels { entries } => entries.len() * 64,
        }
    }

    /// Human-readable label for the Edit menu.
    pub(crate) fn label(&self) -> &str {
        match self {
            UndoEntry::Paint { label, .. } => label,
            UndoEntry::Selection { .. } => "Selection",
            UndoEntry::Move { .. } => "Move",
            UndoEntry::Layer { kind } => match kind {
                LayerUndoKind::Added { .. } => "Add Layer",
                LayerUndoKind::Removed { .. } => "Remove Layer",
            },
            UndoEntry::Tilemap { .. } => "Tilemap",
            UndoEntry::Cel { .. } => "Cel",
            UndoEntry::LayerStyleChange { .. } => "Layer Style",
            UndoEntry::Tag { .. } => "Tag",
            UndoEntry::Frame { kind } => match kind {
                FrameUndoKind::Added { .. } => "Add Frame",
                FrameUndoKind::Removed { .. } => "Remove Frame",
            },
            UndoEntry::SpriteReplace { label, .. } => label,
            UndoEntry::TextEdit { .. } => "Text Edit",
            UndoEntry::LinkCels { .. } => "Link Cels",
            UndoEntry::UnlinkCels { .. } => "Unlink Cels",
        }
    }
}

/// Helper: convert pixel-coordinate changes to byte-offset changes.
fn pixel_changes_to_offsets(changes: &[(u32, u32, Rgba, Rgba)], img_width: u32) -> Vec<(usize, [u8; 4], [u8; 4])> {
    changes.iter().map(|&(x, y, old, new)| {
        let offset = ((y as usize) * (img_width as usize) + (x as usize)) * 4;
        (offset, old.to_array(), new.to_array())
    }).collect()
}

/// A single cel change for undo/redo (old → new).
pub(crate) struct CelChange {
    pub layer_id: LayerId,
    pub frame: FrameIndex,
    pub old_data: Option<CelSnapshot>,
    pub new_data: Option<CelSnapshot>,
}

/// Undo data for a single layer's link operation.
pub(crate) struct LinkUndoGroup {
    pub layer_id: LayerId,
    pub _source_frame: FrameIndex,
    pub frame_snapshots: Vec<(FrameIndex, Option<CelSnapshot>)>,
}

/// Undo data for a single cel's unlink operation.
pub(crate) struct UnlinkUndoEntry {
    pub layer_id: LayerId,
    pub frame: FrameIndex,
    pub linked_group: Vec<FrameIndex>,
}

/// Clipboard for timeline cel copy/paste.
pub(crate) struct CelClipboard {
    /// Cels stored as (relative_layer_index, relative_frame, snapshot).
    pub entries: Vec<(usize, FrameIndex, CelSnapshot)>,
    /// Shape of the copied block: (num_layer_rows, num_frame_cols).
    pub shape: (usize, u32),
}

/// Unique identifier for a document.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DocId(pub u64);

pub(crate) enum LayerUndoKind {
    /// A layer was added — undo removes it, redo re-inserts it.
    Added {
        layer_id: LayerId,
        layer: Layer,
        parent_id: LayerId,
        position: usize,
        prev_active: Option<LayerId>,
    },
    /// A layer was removed — undo re-inserts it, redo removes it again.
    Removed {
        layer_id: LayerId,
        layer: Layer,
        parent_id: LayerId,
        position: usize,
        prev_active: Option<LayerId>,
    },
}

/// Maximum total memory for undo entries before oldest are trimmed.
const UNDO_MEMORY_LIMIT: usize = 64 * 1024 * 1024; // 64 MB

/// Animation playback state.
pub(crate) struct PlaybackState {
    pub playing: bool,
    /// Last frame time in seconds (from egui's monotonic clock).
    pub last_frame_time: Option<f64>,
    pub loop_mode: LoopMode,
    /// Current direction for global PingPong loop (sequence-level).
    pub ping_pong_forward: bool,
    /// When Some, playback is constrained to this tag's frame range and direction.
    /// Set when play is pressed while the active frame is inside a tag.
    pub active_tag: Option<TagId>,
    /// Ping-pong direction state for tag-constrained mode.
    pub tag_ping_pong_forward: bool,
    /// Current position index into `frame_sequence` (used in global mode).
    pub sequence_pos: usize,
    /// Pre-computed frame sequence for global playback.
    /// Reflects each tag's direction: Reverse tags play their frames in reverse,
    /// PingPong tags include one full bounce cycle, untagged frames play forward.
    pub frame_sequence: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LoopMode {
    Forward,
    Reverse,
    PingPong,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            playing: false,
            last_frame_time: None,
            loop_mode: LoopMode::Forward,
            ping_pong_forward: true,
            active_tag: None,
            tag_ping_pong_forward: true,
            sequence_pos: 0,
            frame_sequence: Vec::new(),
        }
    }
}

/// Build the ordered frame sequence for global playback, honouring each tag's
/// `direction`.  The result is a flat `Vec<FrameIndex>` where:
///
/// * **Untagged frames** appear in their natural order.
/// * **Forward-tagged** ranges appear in ascending order (same as natural).
/// * **Reverse-tagged** ranges appear in descending order.
/// * **PingPong-tagged** ranges appear as one full bounce cycle
///   (`from → to → from+1`), so the *exported* length of that segment is
///   `2 * (to - from)` frames (or 1 frame if the tag spans only 1 frame).
///
/// Overlapping or nested tags are resolved by using the tag that *starts*
/// earliest; if two tags start on the same frame the narrower one wins.
fn build_frame_sequence(sprite: &Sprite) -> Vec<u32> {
    let num_frames = sprite.num_frames() as usize;
    if num_frames == 0 {
        return Vec::new();
    }
    let mut sequence = Vec::with_capacity(num_frames + 8);
    let mut i: usize = 0;
    while i < num_frames {
        let frame = i as u32;
        // Find the tag that starts at this frame; prefer the narrowest one so
        // wide tags don't silently swallow unrelated sub-ranges.
        let tag = sprite.tags().iter()
            .filter(|t| t.from_frame == frame)
            .min_by_key(|t| t.to_frame.saturating_sub(t.from_frame));

        if let Some(tag) = tag {
            let from = tag.from_frame;
            let to = tag.to_frame.min(num_frames as u32 - 1);
            match tag.direction {
                TagDirection::Forward => {
                    for f in from..=to { sequence.push(f); }
                }
                TagDirection::Reverse => {
                    for f in (from..=to).rev() { sequence.push(f); }
                }
                TagDirection::PingPong => {
                    for f in from..=to { sequence.push(f); }
                    // Bounce back: skip the endpoints so they're not duplicated.
                    if to > from {
                        for f in (from + 1..to).rev() { sequence.push(f); }
                    }
                }
            }
            i = to as usize + 1;
        } else {
            sequence.push(frame);
            i += 1;
        }
    }
    sequence
}

/// Clipboard for copy/cut/paste operations (lives on YoYoPixApp, shared across documents).
#[derive(Clone)]
pub struct Clipboard {
    pub image: Image,
    pub mask: Option<Selection>,
}

/// Anchor point for canvas resize
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ResizeAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl ResizeAnchor {
    pub fn offset(&self, old_w: u32, old_h: u32, new_w: u32, new_h: u32) -> (i32, i32) {
        let dw = new_w as i32 - old_w as i32;
        let dh = new_h as i32 - old_h as i32;

        match self {
            ResizeAnchor::TopLeft => (0, 0),
            ResizeAnchor::Top => (dw / 2, 0),
            ResizeAnchor::TopRight => (dw, 0),
            ResizeAnchor::Left => (0, dh / 2),
            ResizeAnchor::Center => (dw / 2, dh / 2),
            ResizeAnchor::Right => (dw, dh / 2),
            ResizeAnchor::BottomLeft => (0, dh),
            ResizeAnchor::Bottom => (dw / 2, dh),
            ResizeAnchor::BottomRight => (dw, dh),
        }
    }
}

/// What the user is doing with transform handles.
#[derive(Clone, Copy, PartialEq)]
pub enum TransformDragMode {
    Move,
    ScaleTopLeft,
    ScaleTop,
    ScaleTopRight,
    ScaleRight,
    ScaleBottomRight,
    ScaleBottom,
    ScaleBottomLeft,
    ScaleLeft,
    Rotate,
    SkewTop,
    SkewRight,
    SkewBottom,
    SkewLeft,
}

/// Active transform state (like Aseprite's MovingPixelsState / PixelsMovement).
pub struct TransformState {
    /// The lifted pixel data (RGBA).
    pub floating_image: Image,
    /// Which pixels in floating_image are "real" (from selection mask).
    pub floating_mask: Selection,
    /// Affine-based transform: local_bounds + Affine2 matrix.
    /// Flips, scale, rotation, shear all encoded in the matrix.
    pub initial_transform: Transformation,
    pub current_transform: Transformation,
    /// Backup of original pixels under the selection (for cancel/restore).
    pub original_pixels: Vec<(u32, u32, Rgba)>,
    /// Current drag interaction.
    pub drag_mode: Option<TransformDragMode>,
    /// Screen position where drag started.
    pub drag_catch: Option<egui::Pos2>,
    /// Snapshot of transform at drag start.
    pub drag_start_transform: Option<Transformation>,
    /// Layer and frame this transform is on.
    pub layer_id: LayerId,
    pub frame: u32,
    /// Whether to use RotSprite (pixel-art-aware) for rotation/skew rendering.
    pub use_rotsprite: bool,
}

impl TransformState {
    /// Convenience: origin position from initial transform.
    pub fn origin_x(&self) -> i32 { self.initial_transform.canvas_origin().x as i32 }
    pub fn origin_y(&self) -> i32 { self.initial_transform.canvas_origin().y as i32 }

    /// Current translation relative to original origin.
    pub fn translate_x(&self) -> f32 {
        self.current_transform.canvas_origin().x - self.initial_transform.canvas_origin().x
    }
    pub fn translate_y(&self) -> f32 {
        self.current_transform.canvas_origin().y - self.initial_transform.canvas_origin().y
    }

    /// Current scale factors (from decomposition).
    pub fn scale_x(&self) -> f32 {
        let (sx, _, _, _) = self.current_transform.decompose();
        sx.abs()
    }
    pub fn scale_y(&self) -> f32 {
        let (_, sy, _, _) = self.current_transform.decompose();
        sy.abs()
    }

    /// Current rotation in degrees.
    pub fn rotation_deg(&self) -> f32 { self.current_transform.angle_deg() }

    /// Current shear value (from decomposition).
    pub fn skew_angle(&self) -> f32 {
        let (_, _, _, shear) = self.current_transform.decompose();
        shear
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Crop Tool State
// ──────────────────────────────────────────────────────────────────────────────

/// Aspect ratio constraint mode for the crop tool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropRatioMode {
    Unconstrained,
    Original,
    Square,
    Ratio4x5,
    Ratio5x7,
    Ratio2x3,
    Ratio16x9,
    CustomWH,
}

impl CropRatioMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unconstrained => "Ratio",
            Self::Original => "Original Ratio",
            Self::Square => "1 : 1 (Square)",
            Self::Ratio4x5 => "4 : 5 (8 : 10)",
            Self::Ratio5x7 => "5 : 7",
            Self::Ratio2x3 => "2 : 3 (4 : 6)",
            Self::Ratio16x9 => "16 : 9",
            Self::CustomWH => "W \u{00d7} H",
        }
    }

    /// Returns (w_ratio, h_ratio) or None for unconstrained/custom.
    pub fn ratio(&self) -> Option<(f64, f64)> {
        match self {
            Self::Unconstrained | Self::CustomWH | Self::Original => None,
            Self::Square => Some((1.0, 1.0)),
            Self::Ratio4x5 => Some((4.0, 5.0)),
            Self::Ratio5x7 => Some((5.0, 7.0)),
            Self::Ratio2x3 => Some((2.0, 3.0)),
            Self::Ratio16x9 => Some((16.0, 9.0)),
        }
    }

    pub const ALL: &'static [CropRatioMode] = &[
        Self::Unconstrained,
        Self::Original,
        Self::Square,
        Self::Ratio4x5,
        Self::Ratio5x7,
        Self::Ratio2x3,
        Self::Ratio16x9,
        Self::CustomWH,
    ];
}

/// Overlay grid style drawn inside the crop box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropOverlay {
    RuleOfThirds,
    Grid,
    Diagonal,
    Triangle,
    GoldenRatio,
    GoldenSpiral,
}

impl CropOverlay {
    pub fn label(&self) -> &'static str {
        match self {
            Self::RuleOfThirds => "Rule of Thirds",
            Self::Grid => "Grid",
            Self::Diagonal => "Diagonal",
            Self::Triangle => "Triangle",
            Self::GoldenRatio => "Golden Ratio",
            Self::GoldenSpiral => "Golden Spiral",
        }
    }

    pub const ALL: &'static [CropOverlay] = &[
        Self::RuleOfThirds,
        Self::Grid,
        Self::Diagonal,
        Self::Triangle,
        Self::GoldenRatio,
        Self::GoldenSpiral,
    ];
}

/// Which handle/edge/area the user is dragging during crop.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropDragKind {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
    MoveAll,
    DrawNew,
}

/// Interactive crop tool state stored on Document.
pub struct CropState {
    /// Crop rectangle in canvas pixel coordinates.
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Aspect ratio constraint.
    pub ratio_mode: CropRatioMode,
    /// Original canvas ratio (w/h) captured at enter_crop for "Original Ratio" mode.
    pub original_ratio: f64,
    /// Custom W/H strings for the "W x H" mode text fields.
    pub custom_w: String,
    pub custom_h: String,
    /// Overlay grid style.
    pub overlay: CropOverlay,
    /// Current drag interaction.
    pub drag: Option<CropDragKind>,
    pub drag_start_rect: Option<(i32, i32, u32, u32)>,
    pub drag_start_mouse: Option<(f32, f32)>,
}

impl CropState {
    /// Apply aspect ratio constraint to a width/height, keeping the larger dimension.
    pub fn constrain_to_ratio(&self, w: u32, h: u32, ratio_w: f64, ratio_h: f64) -> (u32, u32) {
        let target_ratio = ratio_w / ratio_h;
        let current_ratio = w as f64 / h.max(1) as f64;
        if current_ratio > target_ratio {
            // Too wide — shrink width
            let new_w = (h as f64 * target_ratio).round() as u32;
            (new_w.max(1), h.max(1))
        } else {
            // Too tall — shrink height
            let new_h = (w as f64 / target_ratio).round() as u32;
            (w.max(1), new_h.max(1))
        }
    }

    /// Get the effective ratio for the current mode.
    pub fn effective_ratio(&self) -> Option<(f64, f64)> {
        match self.ratio_mode {
            CropRatioMode::Original => Some((self.original_ratio, 1.0)),
            CropRatioMode::CustomWH => {
                let cw: f64 = self.custom_w.parse().unwrap_or(0.0);
                let ch: f64 = self.custom_h.parse().unwrap_or(0.0);
                if cw > 0.0 && ch > 0.0 { Some((cw, ch)) } else { None }
            }
            other => other.ratio(),
        }
    }
}

/// Per-document text editing state. Analogous to TransformState.
pub struct TextToolState {
    /// The text content being edited.
    pub text: String,
    /// Cursor position within the text (byte offset).
    pub cursor_pos: usize,
    /// Position on canvas (top-left of the text bounding box, in canvas pixel coordinates).
    pub position_x: i32,
    pub position_y: i32,
    /// Rasterized preview of the current text (updated on every text change).
    pub preview_image: Option<Image>,
    /// Cached GPU texture for the preview (avoids recreating every frame).
    pub preview_texture: Option<egui::TextureHandle>,
    /// Whether the preview_image changed and the texture needs an update.
    pub preview_dirty: bool,
    /// Font settings snapshot.
    pub font_name: String,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub fill_mode: bool,
    pub stroke_width: u32,
    pub alignment: crate::font_manager::TextAlignment,
    pub letter_spacing: i32,
    pub line_height_multiplier: f32,
    pub anti_aliasing: bool,
    pub box_width: Option<u32>,
    pub vertical_align: crate::font_manager::VerticalAlign,
    /// Cached cursor render position (relative to text image origin).
    pub cursor_render_x: f32,
    pub cursor_render_y_top: f32,
    pub cursor_render_y_bottom: f32,
    /// Whether we are currently dragging the text box.
    pub dragging: bool,
    pub drag_start_screen: Option<egui::Pos2>,
    pub drag_start_position: Option<(i32, i32)>,
    /// Layer and frame this text is on (frozen when entering text mode).
    pub layer_id: LayerId,
    pub frame: u32,
    /// If editing an existing TextLayer, its ID. None = creating a new text layer.
    pub editing_text_layer: Option<LayerId>,
}

/// Per-document state. Each open file/sprite gets one of these.
pub struct Document {
    pub id: DocId,
    pub name: String,
    pub sprite: Sprite,
    pub canvas_view: CanvasViewState,
    pub tool_loop: Option<ToolLoop>,
    pub tool_loops_mirror: Vec<ToolLoop>,
    pub bg_tool_loop: Option<ToolLoop>,
    pub bg_tool_loops_mirror: Vec<ToolLoop>,
    pub bg_stroke_finished: bool,
    pub needs_recomposite: bool,
    pub canvas_texture: Option<egui::TextureHandle>,
    // Unified undo/redo stacks (replaces 6 separate stacks + action logs)
    pub(crate) undo_stack: Vec<UndoEntry>,
    pub(crate) redo_stack: Vec<UndoEntry>,
    pub(crate) undo_memory: usize,
    pub(crate) undo_memory_limit: usize,
    #[cfg(not(target_arch = "wasm32"))]
    pub file_path: Option<PathBuf>,
    #[cfg(target_arch = "wasm32")]
    pub file_handle: Option<wasm_bindgen::JsValue>,
    #[cfg(target_arch = "wasm32")]
    pub file_name: Option<String>,
    pub stroke_finished: bool,
    pub(crate) playback: PlaybackState,
    pub onion_skin: OnionSkinSettings,
    pub selection: Option<Selection>,
    pub last_selection: Option<Selection>,
    pub tiled_mode: bool,
    pub show_pixel_grid: bool,
    /// Configurable grid cell size for "Stop at Grid" feature.
    pub grid_cell_width: u32,
    pub grid_cell_height: u32,
    pub crt_enabled: bool,
    pub crt_params: CrtParams,
    pub primary_tile: usize,
    pub secondary_tile: usize,
    /// Per-tile flip flags: only selected/used tiles carry flip state.
    pub tile_flips: HashMap<usize, TileFlipFlags>,
    pub tile_edit_mode: TileEditMode,
    pub dirty: bool,
    // Timeline cel clipboard (separate from pixel clipboard)
    pub(crate) cel_clipboard: Option<CelClipboard>,
    // Scratch surface for pixel drawing on tilemap layers
    pub tilemap_scratch: Option<Image>,
    pub(crate) tilemap_scratch_original: Option<Image>,
    // Per-doc dialog state
    pub(crate) show_resize_canvas_dialog: bool,
    pub(crate) resize_canvas_width: u32,
    pub(crate) resize_canvas_height: u32,
    pub(crate) resize_canvas_anchor: ResizeAnchor,
    pub(crate) show_scale_dialog: bool,
    pub(crate) scale_width: u32,
    pub(crate) scale_height: u32,
    /// Active transform state (Ctrl+T).
    pub transform: Option<TransformState>,
    /// Active text editing state (Text tool).
    pub text_state: Option<TextToolState>,
    /// Active crop tool state.
    pub crop_state: Option<CropState>,
    /// Pre-stroke image snapshot for robust symmetry undo.
    /// Captured at stroke start, diffed on commit to catch ALL pixel changes
    /// (primary + all mirror loops) regardless of tool loop change tracking.
    pub(crate) pre_stroke_snapshot: Option<Vec<u8>>,
    /// Timeline panel interaction state (cel selection, drag, etc.).
    pub timeline_state: crate::panels::timeline::TimelinePanelState,
    // Layer Style dialog state
    pub(crate) show_layer_style_dialog: bool,
    pub(crate) layer_style_editing: Option<yoyopix_core::LayerStyle>,
    pub(crate) layer_style_target_layer: Option<LayerId>,
    pub(crate) layer_style_original: Option<yoyopix_core::LayerStyle>,
    pub(crate) layer_style_selected_effect: usize,
    // Godot plugin panel state (per-doc, persists while tab is open)
    pub godot_panel: GodotPanelState,
}

impl Document {
    pub fn new(id: DocId, name: String, sprite: Sprite) -> Self {
        let godot_panel = GodotPanelState::from_doc_name(&name);
        Self {
            id,
            name,
            sprite,
            canvas_view: CanvasViewState::default(),
            tool_loop: None,
            tool_loops_mirror: Vec::new(),
            bg_tool_loop: None,
            bg_tool_loops_mirror: Vec::new(),
            bg_stroke_finished: false,
            needs_recomposite: true,
            canvas_texture: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_memory: 0,
            undo_memory_limit: UNDO_MEMORY_LIMIT,
            #[cfg(not(target_arch = "wasm32"))]
            file_path: None,
            #[cfg(target_arch = "wasm32")]
            file_handle: None,
            #[cfg(target_arch = "wasm32")]
            file_name: None,
            stroke_finished: false,
            playback: PlaybackState::default(),
            onion_skin: OnionSkinSettings::default(),
            selection: None,
            last_selection: None,
            tiled_mode: false,
            show_pixel_grid: false,
            grid_cell_width: 16,
            grid_cell_height: 16,
            crt_enabled: false,
            crt_params: CrtParams::default(),
            primary_tile: 0,
            secondary_tile: 0,
            tile_flips: HashMap::new(),
            tile_edit_mode: TileEditMode::Auto,
            dirty: false,
            cel_clipboard: None,
            tilemap_scratch: None,
            tilemap_scratch_original: None,
            show_resize_canvas_dialog: false,
            resize_canvas_width: 64,
            resize_canvas_height: 64,
            resize_canvas_anchor: ResizeAnchor::default(),
            show_scale_dialog: false,
            scale_width: 64,
            scale_height: 64,
            transform: None,
            text_state: None,
            crop_state: None,
            pre_stroke_snapshot: None,
            timeline_state: crate::panels::timeline::TimelinePanelState::default(),
            show_layer_style_dialog: false,
            layer_style_editing: None,
            layer_style_target_layer: None,
            layer_style_original: None,
            layer_style_selected_effect: 0,
            godot_panel,
        }
    }

    pub fn active_layer_id(&self) -> Option<LayerId> { self.sprite.active_layer_id() }
    pub fn active_frame(&self) -> u32 { self.sprite.active_frame() }

    /// Document title for display in tabs.
    pub fn title(&self) -> String {
        let name = self.display_name();
        if self.dirty { format!("{}*", name) } else { name }
    }

    /// Display name for the save warning dialog (no dirty marker).
    pub fn display_name(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.file_path.as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| self.name.clone())
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.file_name.clone().unwrap_or_else(|| self.name.clone())
        }
    }

    /// Whether this document has a saved file association (for Save vs Save As).
    pub fn has_file(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        { self.file_path.is_some() }
        #[cfg(target_arch = "wasm32")]
        { self.file_handle.is_some() }
    }

    // ── Unified undo/redo ──────────────────────────────────────────────────

    /// Push an undo entry, clearing the redo stack.
    pub(crate) fn push_undo(&mut self, entry: UndoEntry) {
        self.undo_memory += entry.memory_cost();
        self.undo_stack.push(entry);
        // New action branches history — discard redo
        self.undo_memory -= self.redo_stack.iter().map(|e| e.memory_cost()).sum::<usize>();
        self.redo_stack.clear();
        self.trim_undo();
    }

    /// Trim oldest undo entries if memory exceeds limit.
    fn trim_undo(&mut self) {
        while self.undo_memory > self.undo_memory_limit && self.undo_stack.len() > 1 {
            let removed = self.undo_stack.remove(0);
            self.undo_memory -= removed.memory_cost();
        }
    }

    /// Snapshot all cels on a given frame across all image layers.
    fn snapshot_frame_cels(&self, frame: FrameIndex) -> Vec<(LayerId, CelSnapshot)> {
        let mut snapshots = Vec::new();
        for lid in self.sprite.layer_order() {
            if matches!(self.sprite.get_layer(lid), Some(Layer::Image(_))) {
                if let Some(snap) = self.sprite.snapshot_cel(lid, frame) {
                    snapshots.push((lid, snap));
                }
            }
        }
        snapshots
    }

    pub fn can_undo(&self) -> bool { !self.undo_stack.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo_stack.is_empty() }

    pub fn undo_description(&self) -> Option<&str> {
        self.undo_stack.last().map(|e| e.label())
    }
    pub fn redo_description(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label())
    }

    pub fn do_undo(&mut self) {
        // Cancel any active transform first — restores original pixels to canvas
        // so the undo entry (which records selection state) applies cleanly.
        self.cancel_transform();

        let entry = match self.undo_stack.pop() {
            Some(e) => e,
            None => return,
        };
        self.undo_memory -= entry.memory_cost();
        self.apply_undo(&entry);
        self.undo_memory += entry.memory_cost();
        self.redo_stack.push(entry);
        self.needs_recomposite = true;
    }

    pub fn do_redo(&mut self) {
        // Cancel any active transform first — same reason as do_undo.
        self.cancel_transform();

        let entry = match self.redo_stack.pop() {
            Some(e) => e,
            None => return,
        };
        self.undo_memory -= entry.memory_cost();
        self.apply_redo(&entry);
        self.undo_memory += entry.memory_cost();
        self.undo_stack.push(entry);
        self.needs_recomposite = true;
    }

    /// Apply an undo entry (reverse the action).
    fn apply_undo(&mut self, entry: &UndoEntry) {
        match entry {
            UndoEntry::Paint { layer_id, frame, changes, .. } => {
                let cel = match self.sprite.get_cel(*layer_id, *frame) { Some(c) => c, None => return };
                let img_ref = cel.image.clone();
                let mut img = img_ref.write().unwrap();
                let data = img.data_mut();
                for &(offset, old, _new) in changes {
                    if offset + 4 <= data.len() {
                        data[offset..offset + 4].copy_from_slice(&old);
                    }
                }
            }
            UndoEntry::Selection { old, .. } => {
                self.selection = old.clone();
            }
            UndoEntry::Move { layer_id, frame, old_image_data, old_width, old_height, old_color_mode, old_position, .. } => {
                let mut restored = Image::new(*old_width, *old_height, *old_color_mode);
                restored.data_mut().copy_from_slice(old_image_data);
                let cel = match self.sprite.get_cel_mut(*layer_id, *frame) { Some(c) => c, None => return };
                cel.position = *old_position;
                cel.image = Arc::new(RwLock::new(restored));
            }
            UndoEntry::Layer { kind } => {
                match kind {
                    LayerUndoKind::Added { prev_active, layer_id, .. } => {
                        self.sprite.remove_layer_raw(*layer_id);
                        if let Some(id) = prev_active { self.sprite.set_active_layer(*id); }
                    }
                    LayerUndoKind::Removed { layer_id: _, layer, parent_id, position, prev_active } => {
                        self.sprite.restore_layer(layer.clone(), *parent_id, *position);
                        if let Some(id) = prev_active { self.sprite.set_active_layer(*id); }
                    }
                }
            }
            UndoEntry::Tilemap { layer_id, cell_changes, added_tiles, modified_tiles } => {
                if let Some(layer) = self.sprite.get_layer_mut(*layer_id) {
                    if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                        for &(gx, gy, old_tile, _new_tile) in cell_changes {
                            tm.set_tile(gx, gy, old_tile);
                        }
                    }
                }
                for &(ts_id, tile_idx, _) in added_tiles.iter().rev() {
                    if let Some(ts) = self.sprite.get_tileset_mut(ts_id) {
                        if tile_idx < ts.tile_count() { ts.remove_tile(tile_idx); }
                    }
                }
                for &(ts_id, tile_idx, ref old_data, ref _new_data) in modified_tiles {
                    if let Some(ts) = self.sprite.get_tileset_mut(ts_id) {
                        if let Some(tile_img) = ts.get_tile_mut(tile_idx) {
                            let dst = tile_img.data_mut();
                            let len = dst.len().min(old_data.len());
                            dst[..len].copy_from_slice(&old_data[..len]);
                        }
                    }
                }
            }
            UndoEntry::Cel { changes, added_frames } => {
                for change in changes {
                    if let Some(ref old_snap) = change.old_data {
                        self.sprite.restore_cel_from_snapshot(change.layer_id, change.frame, old_snap);
                    } else {
                        let img = Image::new(self.sprite.width(), self.sprite.height(), self.sprite.color_mode());
                        let cel = yoyopix_core::Cel::new(change.frame, img);
                        self.sprite.set_cel(change.layer_id, change.frame, cel);
                    }
                }
                for _ in 0..*added_frames {
                    let last = self.sprite.num_frames().saturating_sub(1);
                    if last > 0 { self.sprite.remove_frame(last); }
                }
                self.dirty = true;
            }
            UndoEntry::LayerStyleChange { layer_id, old_style, .. } => {
                if let Some(layer) = self.sprite.get_layer_mut(*layer_id) {
                    layer.common_mut().style = old_style.clone();
                }
            }
            UndoEntry::Tag { old_tags, .. } => {
                self.sprite.set_tags(old_tags.clone());
            }
            UndoEntry::Frame { kind } => {
                match kind {
                    FrameUndoKind::Added { frame, prev_active, .. } => {
                        // Undo adding a frame = remove it (it was appended at the end)
                        self.sprite.remove_frame(*frame);
                        self.sprite.set_active_frame(*prev_active);
                    }
                    FrameUndoKind::Removed { prev_active, frames } => {
                        // Undo removing frames = re-insert them in ascending order
                        for rf in frames {
                            self.sprite.insert_frame_at(rf.frame, rf.frame_data.clone());
                            for (lid, snap) in &rf.cel_snapshots {
                                self.sprite.restore_cel_from_snapshot(*lid, rf.frame, snap);
                            }
                        }
                        self.sprite.set_active_frame(*prev_active);
                    }
                }
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::TextEdit { layer_id, old_layer, .. } => {
                if let Some(l) = self.sprite.get_layer_mut(*layer_id) { *l = old_layer.clone(); }
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::SpriteReplace { old_sprite, .. } => {
                self.sprite = old_sprite.clone();
                self.canvas_texture = None;
                self.selection = None;
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::LinkCels { groups } => {
                // Undo link: restore each cel to its old state.
                for group in groups {
                    for (frame, old_snap) in &group.frame_snapshots {
                        if let Some(snap) = old_snap {
                            self.sprite.restore_cel_from_snapshot(group.layer_id, *frame, snap);
                        } else {
                            self.sprite.remove_cel(group.layer_id, *frame);
                        }
                    }
                }
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::UnlinkCels { entries } => {
                // Undo unlink: re-link the cels.
                // Collect unique link groups to avoid re-linking the same group multiple times.
                let mut done: Vec<(LayerId, Vec<FrameIndex>)> = Vec::new();
                for entry in entries {
                    let already = done.iter().any(|(lid, frames)| {
                        *lid == entry.layer_id && frames.contains(&entry.frame)
                    });
                    if !already {
                        self.sprite.link_cels(entry.layer_id, &entry.linked_group);
                        done.push((entry.layer_id, entry.linked_group.clone()));
                    }
                }
                self.needs_recomposite = true;
                self.dirty = true;
            }
        }
    }

    /// Apply a redo entry (re-apply the action).
    fn apply_redo(&mut self, entry: &UndoEntry) {
        match entry {
            UndoEntry::Paint { layer_id, frame, changes, .. } => {
                let cel = match self.sprite.get_cel(*layer_id, *frame) { Some(c) => c, None => return };
                let img_ref = cel.image.clone();
                let mut img = img_ref.write().unwrap();
                let data = img.data_mut();
                for &(offset, _old, new) in changes {
                    if offset + 4 <= data.len() {
                        data[offset..offset + 4].copy_from_slice(&new);
                    }
                }
            }
            UndoEntry::Selection { new, .. } => {
                self.selection = new.clone();
            }
            UndoEntry::Move { layer_id, frame, new_image_data, new_width, new_height, new_color_mode, new_position, .. } => {
                let mut restored = Image::new(*new_width, *new_height, *new_color_mode);
                restored.data_mut().copy_from_slice(new_image_data);
                let cel = match self.sprite.get_cel_mut(*layer_id, *frame) { Some(c) => c, None => return };
                cel.position = *new_position;
                cel.image = Arc::new(RwLock::new(restored));
            }
            UndoEntry::Layer { kind } => {
                match kind {
                    LayerUndoKind::Added { layer, parent_id, position, .. } => {
                        self.sprite.restore_layer(layer.clone(), *parent_id, *position);
                    }
                    LayerUndoKind::Removed { layer_id, prev_active, .. } => {
                        self.sprite.remove_layer_raw(*layer_id);
                        if let Some(id) = prev_active { self.sprite.set_active_layer(*id); }
                    }
                }
            }
            UndoEntry::Tilemap { layer_id, cell_changes, added_tiles, modified_tiles } => {
                if let Some(layer) = self.sprite.get_layer_mut(*layer_id) {
                    if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                        for &(gx, gy, _old_tile, new_tile) in cell_changes {
                            tm.set_tile(gx, gy, new_tile);
                        }
                    }
                }
                for &(ts_id, _tile_idx, ref pixel_data) in added_tiles {
                    if let Some(ts) = self.sprite.get_tileset_mut(ts_id) {
                        let mut tile_img = Image::new(ts.tile_width, ts.tile_height, ColorMode::Rgba);
                        let dst = tile_img.data_mut();
                        let len = dst.len().min(pixel_data.len());
                        dst[..len].copy_from_slice(&pixel_data[..len]);
                        ts.add_tile(tile_img);
                    }
                }
                for &(ts_id, tile_idx, ref _old_data, ref new_data) in modified_tiles {
                    if let Some(ts) = self.sprite.get_tileset_mut(ts_id) {
                        if let Some(tile_img) = ts.get_tile_mut(tile_idx) {
                            let dst = tile_img.data_mut();
                            let len = dst.len().min(new_data.len());
                            dst[..len].copy_from_slice(&new_data[..len]);
                        }
                    }
                }
            }
            UndoEntry::Cel { changes, added_frames } => {
                for _ in 0..*added_frames { self.sprite.add_frame(); }
                for change in changes {
                    if let Some(ref new_snap) = change.new_data {
                        self.sprite.restore_cel_from_snapshot(change.layer_id, change.frame, new_snap);
                    } else {
                        let img = Image::new(self.sprite.width(), self.sprite.height(), self.sprite.color_mode());
                        let cel = yoyopix_core::Cel::new(change.frame, img);
                        self.sprite.set_cel(change.layer_id, change.frame, cel);
                    }
                }
                self.dirty = true;
            }
            UndoEntry::LayerStyleChange { layer_id, new_style, .. } => {
                if let Some(layer) = self.sprite.get_layer_mut(*layer_id) {
                    layer.common_mut().style = new_style.clone();
                }
            }
            UndoEntry::Tag { new_tags, .. } => {
                self.sprite.set_tags(new_tags.clone());
            }
            UndoEntry::Frame { kind } => {
                match kind {
                    FrameUndoKind::Added { frame, cel_snapshots, .. } => {
                        // Redo adding a frame = add it back at the end
                        let new_frame = self.sprite.add_frame();
                        // Restore cel data if this was a DuplicateFrame
                        for (lid, snap) in cel_snapshots {
                            self.sprite.restore_cel_from_snapshot(*lid, new_frame, snap);
                        }
                        self.sprite.set_active_frame(*frame);
                    }
                    FrameUndoKind::Removed { frames, .. } => {
                        // Redo removing frames = remove them again in reverse order (highest first)
                        for rf in frames.iter().rev() {
                            self.sprite.remove_frame(rf.frame);
                        }
                    }
                }
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::TextEdit { layer_id, new_layer, .. } => {
                if let Some(l) = self.sprite.get_layer_mut(*layer_id) { *l = new_layer.clone(); }
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::SpriteReplace { new_sprite, .. } => {
                self.sprite = new_sprite.clone();
                self.canvas_texture = None;
                self.selection = None;
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::LinkCels { groups } => {
                // Redo link: re-establish Arc sharing.
                for group in groups {
                    let frames: Vec<FrameIndex> = group.frame_snapshots.iter().map(|(f, _)| *f).collect();
                    self.sprite.link_cels(group.layer_id, &frames);
                }
                self.needs_recomposite = true;
                self.dirty = true;
            }
            UndoEntry::UnlinkCels { entries } => {
                // Redo unlink: deep-clone each cel's image.
                for entry in entries {
                    self.sprite.unlink_cel(entry.layer_id, entry.frame);
                }
                self.needs_recomposite = true;
                self.dirty = true;
            }
        }
    }

    // ── Layer Style dialog confirm/cancel ──

    pub fn confirm_layer_style(&mut self) {
        if let (Some(target_id), Some(original), Some(editing)) = (
            self.layer_style_target_layer,
            self.layer_style_original.take(),
            self.layer_style_editing.take(),
        ) {
            // Style is already applied to the layer (from live preview).
            // Push an undo entry.
            self.push_undo(UndoEntry::LayerStyleChange {
                layer_id: target_id,
                old_style: original,
                new_style: editing,
            });
            self.dirty = true;
        }
        self.show_layer_style_dialog = false;
        self.layer_style_target_layer = None;
        self.needs_recomposite = true;
    }

    pub fn cancel_layer_style(&mut self) {
        // Restore the original style
        if let (Some(target_id), Some(original)) = (
            self.layer_style_target_layer,
            self.layer_style_original.take(),
        ) {
            if let Some(layer) = self.sprite.get_layer_mut(target_id) {
                layer.common_mut().style = original;
            }
        }
        self.show_layer_style_dialog = false;
        self.layer_style_target_layer = None;
        self.layer_style_editing = None;
        self.needs_recomposite = true;
    }

    pub fn do_flood_fill(&mut self, x: i32, y: i32, fill_color: Rgba, tolerance: u8, contiguous: bool, four_connected: bool, grid_size: Option<(u32, u32)>, refer_visible: bool) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return; }
        }
        self.sprite.ensure_cel(layer_id, frame);
        let palette = self.sprite.palette().clone();

        // Composite BEFORE taking the write lock on the cel image — composite_frame_for_export
        // takes read locks on all cels, which would deadlock on single-threaded WASM if we
        // already hold a write lock on the active cel.
        let composite = if refer_visible {
            Some(yoyopix_render::composite_frame_for_export(&self.sprite, frame))
        } else { None };

        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        let w = img.width();
        let h = img.height();

        let fill_rgba = fill_color.to_array();
        let pixels_to_fill = {
            let pal = &palette;
            let get_px = |px: u32, py: u32| -> [u8; 4] {
                if let Some(ref comp) = composite {
                    comp.get_pixel_rgba(px, py).to_array()
                } else {
                    img.get_pixel_rgba_with_palette(px, py, pal).to_array()
                }
            };
            if contiguous {
                yoyopix_algo::flood_fill(x, y, w, h, fill_rgba, tolerance, four_connected, grid_size, get_px)
            } else {
                yoyopix_algo::fill_all_matching(x, y, w, h, fill_rgba, tolerance, get_px)
            }
        };
        if pixels_to_fill.is_empty() { return; }

        let mut changes = Vec::with_capacity(pixels_to_fill.len());
        for (fx, fy) in &pixels_to_fill {
            let ux = *fx as u32;
            let uy = *fy as u32;
            // Selection masking: skip pixels outside selection
            if let Some(ref sel) = self.selection {
                if !sel.is_selected(ux, uy) {
                    continue;
                }
            }
            let old = img.get_pixel_rgba_with_palette(ux, uy, &palette);
            changes.push((ux, uy, old, fill_color));
            img.set_pixel_rgba_with_palette(ux, uy, fill_color, &palette);
        }

        self.push_undo(UndoEntry::Paint {
            layer_id, frame,
            changes: pixel_changes_to_offsets(&changes, w),
            label: "Flood Fill",
        });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn do_gradient(&mut self, x1: i32, y1: i32, x2: i32, y2: i32,
        fg_color: Rgba, bg_color: Rgba,
        gradient_shape: crate::panels::toolbar::GradientShape,
        dither_pattern: crate::panels::toolbar::DitherPattern,
        tolerance: u8, contiguous: bool, four_connected: bool, grid_size: Option<(u32, u32)>, refer_visible: bool,
    ) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return; }
        }
        self.sprite.ensure_cel(layer_id, frame);
        let palette = self.sprite.palette().clone();

        // Composite BEFORE taking the write lock — see do_flood_fill comment.
        let composite = if refer_visible {
            Some(yoyopix_render::composite_frame_for_export(&self.sprite, frame))
        } else { None };

        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        let w = img.width();
        let h = img.height();

        let color1 = fg_color.to_array();
        let color2 = bg_color.to_array();

        // Build color mask: which pixels the gradient should apply to.
        // Only mask when tolerance > 0 (user explicitly wants to gradient-fill a color region).
        // Default gradient behavior = fill entire canvas/selection with no masking.
        let color_mask: Option<Vec<bool>> = if tolerance > 0 {
            // Use flood fill from the drag-start point to find matching region
            let get_px = |px: u32, py: u32| -> [u8; 4] {
                if let Some(ref comp) = composite {
                    comp.get_pixel_rgba(px, py).to_array()
                } else {
                    img.get_pixel_rgba_with_palette(px, py, &palette).to_array()
                }
            };
            let matching_pixels = if contiguous {
                // Use the start color at (x1,y1) to find connected region
                yoyopix_algo::magic_wand_select(x1, y1, w, h, tolerance, four_connected, grid_size, get_px)
            } else {
                yoyopix_algo::select_all_matching(x1, y1, w, h, tolerance, get_px)
            };
            if matching_pixels.is_empty() { return; }
            let mut mask = vec![false; (w as usize) * (h as usize)];
            for (mx, my) in matching_pixels {
                if mx >= 0 && my >= 0 && mx < w as i32 && my < h as i32 {
                    mask[(my as usize) * (w as usize) + (mx as usize)] = true;
                }
            }
            Some(mask)
        } else {
            None // No masking — gradient fills entire canvas
        };

        use crate::panels::toolbar::GradientShape;
        let gradient_pixels = match gradient_shape {
            GradientShape::Linear => yoyopix_algo::linear_gradient_fill(
                x1, y1, x2, y2, 0, 0, w, h, color1, color2, dither_pattern
            ),
            GradientShape::Radial => yoyopix_algo::radial_gradient_fill(
                x1, y1, x2, y2, 0, 0, w, h, color1, color2, dither_pattern
            ),
        };

        if gradient_pixels.is_empty() { return; }

        let mut changes = Vec::with_capacity(gradient_pixels.len());
        for (gx, gy, new_rgba) in gradient_pixels {
            if gx < 0 || gy < 0 || gx >= w as i32 || gy >= h as i32 {
                continue;
            }
            let ux = gx as u32;
            let uy = gy as u32;
            // Color mask: skip pixels outside the matched region
            if let Some(ref mask) = color_mask {
                if !mask[(uy as usize) * (w as usize) + (ux as usize)] {
                    continue;
                }
            }
            // Selection masking: skip pixels outside selection
            if let Some(ref sel) = self.selection {
                if !sel.is_selected(ux, uy) {
                    continue;
                }
            }
            let old = img.get_pixel_rgba(ux, uy);
            let new_color = Rgba::new(new_rgba[0], new_rgba[1], new_rgba[2], new_rgba[3]);
            if old != new_color {
                changes.push((ux, uy, old, new_color));
                img.set_pixel_rgba(ux, uy, new_color);
            }
        }

        if changes.is_empty() { return; }

        self.push_undo(UndoEntry::Paint {
            layer_id, frame,
            changes: pixel_changes_to_offsets(&changes, w),
            label: "Gradient",
        });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn transform_flip_horizontal(&mut self) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        img.flip_horizontal();
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn transform_flip_vertical(&mut self) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        img.flip_vertical();
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn transform_rotate_90_cw(&mut self) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let rotated = img_ref.read().unwrap().rotate_90_cw();
        *img_ref.write().unwrap() = rotated;
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn transform_rotate_90_ccw(&mut self) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let rotated = img_ref.read().unwrap().rotate_90_ccw();
        *img_ref.write().unwrap() = rotated;
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn transform_rotate_180(&mut self) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        img.rotate_180();
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn do_rect_select(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, mode: SelectionMode) {
        let w = self.sprite.width();
        let h = self.sprite.height();
        let mut new_sel = Selection::new(w, h);
        new_sel.select_rect(x1, y1, x2, y2);
        self.push_selection_undo();
        self.apply_selection_mode(new_sel, mode);
        self.needs_recomposite = true;
    }

    pub fn do_ellipse_select(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, mode: SelectionMode) {
        let w = self.sprite.width();
        let h = self.sprite.height();
        let mut new_sel = Selection::new(w, h);
        new_sel.select_ellipse(x1, y1, x2, y2);
        self.push_selection_undo();
        self.apply_selection_mode(new_sel, mode);
        self.needs_recomposite = true;
    }

    pub fn do_lasso_select(&mut self, vertices: &[(i32, i32)], mode: SelectionMode) {
        if vertices.len() < 3 { return; }
        let w = self.sprite.width();
        let h = self.sprite.height();

        // Clamp vertices to canvas bounds to prevent capacity overflow in polygon_fill
        // (off-canvas coords from screen_to_canvas can span millions of scanlines)
        let clamped: Vec<(i32, i32)> = vertices.iter().map(|&(vx, vy)| {
            (vx.max(0).min(w as i32 - 1), vy.max(0).min(h as i32 - 1))
        }).collect();
        let vertices = &clamped[..];

        // Compute bounding box for a bounded selection
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for &(vx, vy) in vertices {
            if vx < min_x { min_x = vx; }
            if vy < min_y { min_y = vy; }
            if vx > max_x { max_x = vx; }
            if vy > max_y { max_y = vy; }
        }
        if min_x > max_x || min_y > max_y { return; }

        let sel_w = (max_x - min_x + 1) as u32;
        let sel_h = (max_y - min_y + 1) as u32;
        let mut new_sel = Selection::new_bounded(
            yoyopix_core::SelectionRect::new(min_x, min_y, sel_w, sel_h)
        );

        // Fill the polygon interior
        let filled = yoyopix_algo::polygon_fill(vertices);
        for (px, py) in filled {
            new_sel.set(px as u32, py as u32, true);
        }
        // Also select outline pixels so the border is included
        let outline = yoyopix_algo::polygon_outline(vertices);
        for (px, py) in outline {
            new_sel.set(px as u32, py as u32, true);
        }

        self.push_selection_undo();
        self.apply_selection_mode(new_sel, mode);
        self.needs_recomposite = true;
    }

    pub fn do_magic_wand(&mut self, x: i32, y: i32, mode: SelectionMode, tolerance: u8, contiguous: bool, four_connected: bool, grid_size: Option<(u32, u32)>, refer_visible: bool) {
        let (w, h, pixels) = {
            let frame = self.active_frame();

            // When refer_visible, composite all visible layers for boundary detection
            let composite = if refer_visible {
                Some(yoyopix_render::composite_frame_for_export(&self.sprite, frame))
            } else { None };

            let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
            let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
            let img = cel.image.read().unwrap();
            let w = if let Some(ref c) = composite { c.width() } else { img.width() };
            let h = if let Some(ref c) = composite { c.height() } else { img.height() };

            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                return;
            }

            let pixels = {
                let palette = self.sprite.palette();
                let get_px = |px: u32, py: u32| -> [u8; 4] {
                    if let Some(ref comp) = composite {
                        comp.get_pixel_rgba(px, py).to_array()
                    } else {
                        img.get_pixel_rgba_with_palette(px, py, palette).to_array()
                    }
                };
                if contiguous {
                    yoyopix_algo::magic_wand_select(x, y, w, h, tolerance, four_connected, grid_size, get_px)
                } else {
                    yoyopix_algo::select_all_matching(x, y, w, h, tolerance, get_px)
                }
            };
            (w, h, pixels)
        }; // img and cel dropped here

        if pixels.is_empty() {
            return;
        }

        let mut new_sel = Selection::new(w, h);
        for (px, py) in pixels {
            if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                new_sel.set(px as u32, py as u32, true);
            }
        }

        self.push_selection_undo();
        self.apply_selection_mode(new_sel, mode);
        self.needs_recomposite = true;
    }

    /// Save current selection state for undo before any selection-changing operation.
    /// After modifying self.selection, call `seal_selection_undo()` to record the new state.
    fn push_selection_undo(&mut self) {
        self.push_undo(UndoEntry::Selection {
            old: self.selection.clone(),
            new: None, // sealed by seal_selection_undo()
        });
    }

    /// Patch the most recent Selection undo entry with the new selection state.
    /// Must be called after every push_selection_undo + selection mutation.
    fn seal_selection_undo(&mut self) {
        if let Some(UndoEntry::Selection { new, .. }) = self.undo_stack.last_mut() {
            *new = self.selection.clone();
        }
    }

    fn apply_selection_mode(&mut self, new_sel: Selection, mode: SelectionMode) {
        match mode {
            SelectionMode::Replace => {
                self.selection = Some(new_sel);
            }
            SelectionMode::Add => {
                if let Some(ref mut existing) = self.selection {
                    existing.union_with(&new_sel);
                } else {
                    self.selection = Some(new_sel);
                }
            }
            SelectionMode::Subtract => {
                if let Some(ref mut existing) = self.selection {
                    existing.subtract(&new_sel);
                    if existing.is_empty() {
                        self.selection = None;
                    }
                }
            }
            SelectionMode::Intersect => {
                if let Some(ref mut existing) = self.selection {
                    existing.intersect_with(&new_sel);
                    if existing.is_empty() {
                        self.selection = None;
                    }
                }
            }
        }
        self.seal_selection_undo();
    }

    pub fn select_all(&mut self) {
        self.push_selection_undo();
        let w = self.sprite.width();
        let h = self.sprite.height();
        let mut sel = Selection::new(w, h);
        sel.select_all();
        self.selection = Some(sel);
        self.seal_selection_undo();
        self.needs_recomposite = true;
    }

    pub fn deselect_all(&mut self) {
        self.push_selection_undo();
        self.last_selection = self.selection.clone();
        self.selection = None;
        self.seal_selection_undo();
        self.needs_recomposite = true;
    }

    pub fn reselect(&mut self) {
        if let Some(sel) = self.last_selection.take() {
            self.push_selection_undo();
            self.selection = Some(sel);
            self.seal_selection_undo();
            self.needs_recomposite = true;
        }
    }

    pub fn invert_selection(&mut self) {
        self.push_selection_undo();
        let w = self.sprite.width();
        let h = self.sprite.height();
        if let Some(ref mut sel) = self.selection {
            // Expand to full canvas so inversion covers all pixels,
            // not just the current (possibly shrunk) bounds.
            sel.reserve(SelectionRect { x: 0, y: 0, w, h });
            sel.invert();
        } else {
            let mut sel = Selection::new(w, h);
            sel.select_all();
            self.selection = Some(sel);
        }
        self.seal_selection_undo();
        self.needs_recomposite = true;
    }

    pub fn do_copy(&self) -> Option<Clipboard> {
        // If transform is active, copy the floating pixels (they've been lifted off the canvas)
        if let Some(ref ts) = self.transform {
            return Some(Clipboard {
                image: ts.floating_image.clone(),
                mask: Some(ts.floating_mask.clone()),
            });
        }

        let layer_id = self.active_layer_id()?;
        let frame = self.active_frame();
        let cel = self.sprite.get_cel(layer_id, frame)?;
        let img = cel.image.read().unwrap();
        let w = img.width();
        let h = img.height();

        if let Some(ref sel) = self.selection {
            let bounds = sel.bounds()?;

            let (min_x, min_y, max_x, max_y) = bounds;
            let copy_w = max_x - min_x + 1;
            let copy_h = max_y - min_y + 1;

            let mut copy_img = Image::new(copy_w, copy_h, ColorMode::Rgba);
            let copy_data = copy_img.data_mut();

            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if sel.is_selected(x, y) {
                        let src_off = ((y as usize) * (w as usize) + (x as usize)) * 4;
                        let dst_x = x - min_x;
                        let dst_y = y - min_y;
                        let dst_off = ((dst_y as usize) * (copy_w as usize) + (dst_x as usize)) * 4;

                        let src_data = img.data();
                        copy_data[dst_off..dst_off + 4].copy_from_slice(&src_data[src_off..src_off + 4]);
                    }
                }
            }

            let mut copy_mask = Selection::new(copy_w, copy_h);
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if sel.is_selected(x, y) {
                        copy_mask.set(x - min_x, y - min_y, true);
                    }
                }
            }

            Some(Clipboard {
                image: copy_img,
                mask: Some(copy_mask),
            })
        } else {
            let mut copy_img = Image::new(w, h, ColorMode::Rgba);
            copy_img.data_mut().copy_from_slice(img.data());
            Some(Clipboard {
                image: copy_img,
                mask: None,
            })
        }
    }

    pub fn do_cut(&mut self) -> Option<Clipboard> {
        let clipboard = self.do_copy();

        // If transform is active, cut means "take the floating pixels and discard the transform"
        if self.transform.is_some() {
            self.cancel_transform();
            self.needs_recomposite = true;
            self.dirty = true;
            return clipboard;
        }

        let layer_id = match self.active_layer_id() { Some(id) => id, None => return clipboard };
        let frame = self.active_frame();

        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return clipboard; }
        }

        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return clipboard };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        let w = img.width();

        let mut changes = Vec::new();

        if let Some(ref sel) = self.selection {
            for y in 0..sel.height() {
                for x in 0..sel.width() {
                    if sel.is_selected(x, y) && x < img.width() && y < img.height() {
                        let old = img.get_pixel_rgba(x, y);
                        if old.a != 0 {
                            changes.push((x, y, old, Rgba::TRANSPARENT));
                            img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
                        }
                    }
                }
            }
        } else {
            for y in 0..img.height() {
                for x in 0..img.width() {
                    let old = img.get_pixel_rgba(x, y);
                    if old.a != 0 {
                        changes.push((x, y, old, Rgba::TRANSPARENT));
                        img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
                    }
                }
            }
        }

        if !changes.is_empty() {
            self.push_undo(UndoEntry::Paint {
                layer_id, frame,
                changes: pixel_changes_to_offsets(&changes, w),
                label: "Cut",
            });
        }

        self.needs_recomposite = true;
        self.dirty = true;
        clipboard
    }

    pub fn do_paste(&mut self, clipboard: &Clipboard) {

        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();

        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return; }
        }

        // Confirm any existing transform before pasting
        let had_transform = self.transform.is_some();
        if had_transform {
            self.confirm_transform();
        }

        let dest_w = self.sprite.width();
        let dest_h = self.sprite.height();

        let src_w = clipboard.image.width();
        let src_h = clipboard.image.height();

        // Center the paste on the canvas
        let paste_x = (dest_w as i32 - src_w as i32) / 2;
        let paste_y = (dest_h as i32 - src_h as i32) / 2;

        // Build the floating mask from clipboard mask or full rect
        let floating_mask = if let Some(ref mask) = clipboard.mask {
            mask.clone()
        } else {
            let mut m = Selection::new(src_w, src_h);
            m.select_rect(0, 0, (src_w as i32) - 1, (src_h as i32) - 1);
            m
        };

        // Save selection state before clearing it (skip if already None to avoid extra undo steps)
        if self.selection.is_some() {
            self.push_selection_undo();
        }

        // Paste enters transform mode directly — no pixels are painted on canvas.
        // original_pixels is empty because there's nothing to restore on cancel.
        let xform = Transformation::from_pixel_rect(paste_x, paste_y, src_w, src_h);
        self.transform = Some(TransformState {
            floating_image: clipboard.image.clone(),
            floating_mask,
            initial_transform: xform.clone(),
            current_transform: xform,
            original_pixels: Vec::new(),
            drag_mode: None,
            drag_catch: None,
            drag_start_transform: None,
            layer_id,
            frame,
            use_rotsprite: true,
        });

        // Clear selection — the transform handles replace the selection preview
        self.selection = None;
        self.seal_selection_undo();

        self.needs_recomposite = true;
    }

    pub(crate) fn do_resize_canvas(&mut self, new_width: u32, new_height: u32, anchor: ResizeAnchor) {
        let old_w = self.sprite.width();
        let old_h = self.sprite.height();
        let (offset_x, offset_y) = anchor.offset(old_w, old_h, new_width, new_height);
        self.sprite.resize_canvas(new_width, new_height, offset_x, offset_y);
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_memory = 0;
        self.needs_recomposite = true;
        self.canvas_texture = None;
        self.selection = None;
        self.dirty = true;
    }

    // ── Crop Tool ──────────────────────────────────────────────────────────

    /// Enter crop mode: create a crop box covering the full canvas.
    pub fn enter_crop(&mut self) {
        let w = self.sprite.width();
        let h = self.sprite.height();
        self.crop_state = Some(CropState {
            x: 0,
            y: 0,
            w,
            h,
            ratio_mode: CropRatioMode::Unconstrained,
            original_ratio: w as f64 / h.max(1) as f64,
            custom_w: w.to_string(),
            custom_h: h.to_string(),
            overlay: CropOverlay::RuleOfThirds,
            drag: None,
            drag_start_rect: None,
            drag_start_mouse: None,
        });
    }

    /// Confirm crop: apply the crop rectangle and push undo.
    pub fn confirm_crop(&mut self) {
        if let Some(cs) = self.crop_state.take() {
            if cs.w > 0 && cs.h > 0 {
                let old_sprite = self.sprite.clone();
                let cx = cs.x.max(0) as u32;
                let cy = cs.y.max(0) as u32;
                self.sprite.crop(cx, cy, cs.w, cs.h);
                self.push_undo(UndoEntry::SpriteReplace {
                    old_sprite,
                    new_sprite: self.sprite.clone(),
                    label: "Crop",
                });
                self.needs_recomposite = true;
                self.canvas_texture = None;
                self.selection = None;
                self.dirty = true;
            }
        }
    }

    /// Cancel crop: discard the crop box, no changes to canvas.
    pub fn cancel_crop(&mut self) {
        self.crop_state = None;
    }

    pub fn do_crop_to_selection(&mut self) {
        if let Some(ref sel) = self.selection {
            if let Some((min_x, min_y, max_x, max_y)) = sel.bounds() {
                let crop_w = max_x - min_x + 1;
                let crop_h = max_y - min_y + 1;
                let old_sprite = self.sprite.clone();
                self.sprite.crop(min_x, min_y, crop_w, crop_h);
                self.push_undo(UndoEntry::SpriteReplace {
                    old_sprite,
                    new_sprite: self.sprite.clone(),
                    label: "Crop to Selection",
                });
                self.needs_recomposite = true;
                self.canvas_texture = None;
                self.selection = None;
                self.dirty = true;
            }
        }
    }

    pub fn do_scale(&mut self, new_width: u32, new_height: u32) {
        self.sprite.scale(new_width, new_height);
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.undo_memory = 0;
        self.needs_recomposite = true;
        self.canvas_texture = None;
        self.selection = None;
        self.dirty = true;
    }

    pub fn do_tile_place(&mut self, x: i32, y: i32, tile_index: usize) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let layer = match self.sprite.get_layer(layer_id) {
            Some(l) => l,
            None => return,
        };
        let tilemap = match layer {
            yoyopix_core::Layer::Tilemap(tm) => tm,
            _ => return,
        };
        let tileset_id = tilemap.tileset_id;
        let (tile_w, tile_h) = match self.sprite.get_tileset(tileset_id) {
            Some(ts) => (ts.tile_width, ts.tile_height),
            None => return,
        };
        if x < 0 || y < 0 { return; }
        let gx = x as u32 / tile_w;
        let gy = y as u32 / tile_h;
        // Read old tile before mutating
        let old_tile = tilemap.get_tile(gx, gy);
        let new_tile = tile_index as u16;
        if old_tile == new_tile { return; }
        if let Some(layer) = self.sprite.get_layer_mut(layer_id) {
            if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                tm.set_tile(gx, gy, new_tile);
            }
        }
        self.push_undo(UndoEntry::Tilemap {
            layer_id,
            cell_changes: vec![(gx, gy, old_tile, new_tile)],
            added_tiles: vec![],
            modified_tiles: vec![],
        });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Place tiles at multiple grid cells in a single undo entry.
    /// `cells` are (gx, gy) pairs in grid coordinates.
    pub fn do_tile_place_batch(&mut self, cells: &[(i32, i32)], tile_index: usize) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let layer = match self.sprite.get_layer(layer_id) {
            Some(l) => l,
            None => return,
        };
        let tilemap = match layer {
            yoyopix_core::Layer::Tilemap(tm) => tm,
            _ => return,
        };
        let gw = tilemap.grid_width;
        let gh = tilemap.grid_height;
        let new_tile = tile_index as u16;

        // Collect changes, skipping out-of-bounds and no-ops
        let mut cell_changes: Vec<(u32, u32, u16, u16)> = Vec::new();
        for &(gx, gy) in cells {
            if gx < 0 || gy < 0 { continue; }
            let gx_u = gx as u32;
            let gy_u = gy as u32;
            if gx_u >= gw || gy_u >= gh { continue; }
            let old_tile = tilemap.get_tile(gx_u, gy_u);
            if old_tile == new_tile { continue; }
            cell_changes.push((gx_u, gy_u, old_tile, new_tile));
        }

        if cell_changes.is_empty() { return; }

        // Apply
        if let Some(layer) = self.sprite.get_layer_mut(layer_id) {
            if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                for &(gx, gy, _, nt) in &cell_changes {
                    tm.set_tile(gx, gy, nt);
                }
            }
        }

        self.push_undo(UndoEntry::Tilemap {
            layer_id,
            cell_changes,
            added_tiles: vec![],
            modified_tiles: vec![],
        });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Flood fill on tile grid: replace all connected cells with the same tile as (gx, gy)
    /// with `fill_tile`.
    pub fn do_tile_flood_fill(&mut self, gx: i32, gy: i32, fill_tile: usize) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let layer = match self.sprite.get_layer(layer_id) {
            Some(l) => l,
            None => return,
        };
        let tilemap = match layer {
            yoyopix_core::Layer::Tilemap(tm) => tm,
            _ => return,
        };
        if gx < 0 || gy < 0 { return; }
        let gx_u = gx as u32;
        let gy_u = gy as u32;
        if gx_u >= tilemap.grid_width || gy_u >= tilemap.grid_height { return; }

        let fill = fill_tile as u16;
        let target_color = (fill as u32).to_le_bytes();
        let gw = tilemap.grid_width;

        // Snapshot tile indices for get_pixel closure
        let tiles_snapshot: Vec<u16> = tilemap.tiles.clone();

        let filled_cells = yoyopix_algo::flood_fill(
            gx, gy,
            tilemap.grid_width, tilemap.grid_height,
            target_color,
            0, // exact tile match for tilemap flood fill
            true, // 4-connected for tile grid
            None, // no sub-grid for tilemap fill
            |cx, cy| {
                let idx = (cy as usize) * (gw as usize) + (cx as usize);
                (tiles_snapshot[idx] as u32).to_le_bytes()
            },
        );

        if filled_cells.is_empty() { return; }

        let mut cell_changes: Vec<(u32, u32, u16, u16)> = Vec::with_capacity(filled_cells.len());
        for (fx, fy) in filled_cells {
            let fx_u = fx as u32;
            let fy_u = fy as u32;
            let old = tiles_snapshot[(fy_u as usize) * (gw as usize) + (fx_u as usize)];
            cell_changes.push((fx_u, fy_u, old, fill));
        }

        if let Some(layer) = self.sprite.get_layer_mut(layer_id) {
            if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                for &(fx, fy, _, new) in &cell_changes {
                    tm.set_tile(fx, fy, new);
                }
            }
        }

        self.push_undo(UndoEntry::Tilemap {
            layer_id,
            cell_changes,
            added_tiles: vec![],
            modified_tiles: vec![],
        });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Read raw packed tile value at grid cell (gx, gy). Includes flip flags.
    pub fn tile_at_grid_raw(&self, gx: i32, gy: i32) -> Option<u16> {
        let layer_id = self.active_layer_id()?;
        let layer = self.sprite.get_layer(layer_id)?;
        let tilemap = match layer {
            yoyopix_core::Layer::Tilemap(tm) => tm,
            _ => return None,
        };
        if gx < 0 || gy < 0 { return None; }
        let gx_u = gx as u32;
        let gy_u = gy as u32;
        if gx_u >= tilemap.grid_width || gy_u >= tilemap.grid_height { return None; }
        Some(tilemap.get_tile(gx_u, gy_u))
    }

    /// Read tile index at grid cell (gx, gy), stripping flip flags.
    pub fn tile_at_grid(&self, gx: i32, gy: i32) -> Option<usize> {
        self.tile_at_grid_raw(gx, gy).map(|raw| tile_index(raw))
    }

    /// Get the flip flags for a specific tile index (returns default/no-flip if not set).
    pub fn tile_flip(&self, tile_idx: usize) -> TileFlipFlags {
        self.tile_flips.get(&tile_idx).copied().unwrap_or_default()
    }

    /// Create a scratch surface by compositing the active tilemap layer into a flat image.
    /// Call this before starting a pixel stroke on a tilemap layer.
    pub fn create_tilemap_scratch(&mut self) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let layer = match self.sprite.get_layer(layer_id) { Some(l) => l, None => return };
        let tilemap = match layer {
            yoyopix_core::Layer::Tilemap(tm) => tm,
            _ => return,
        };
        let ts = match self.sprite.get_tileset(tilemap.tileset_id) {
            Some(t) => t,
            None => return,
        };
        let w = self.sprite.width();
        let h = self.sprite.height();
        let mut scratch = Image::new(w, h, yoyopix_core::ColorMode::Rgba);
        let tw = ts.tile_width;
        let th = ts.tile_height;
        for gy in 0..tilemap.grid_height {
            for gx in 0..tilemap.grid_width {
                let packed = tilemap.get_tile(gx, gy);
                let idx = tile_index(packed);
                if idx == 0 { continue; }
                let flags = tile_flags(packed);
                if let Some(tile_img) = ts.get_tile(idx) {
                    let ox = gx * tw;
                    let oy = gy * th;
                    for py in 0..th {
                        for px in 0..tw {
                            // Apply flip flags to source coordinates
                            let mut src_x = px;
                            let mut src_y = py;
                            if flags.flip_d && tw == th {
                                std::mem::swap(&mut src_x, &mut src_y);
                            }
                            if flags.flip_h { src_x = tw - 1 - src_x; }
                            if flags.flip_v { src_y = th - 1 - src_y; }
                            let dx = ox + px;
                            let dy = oy + py;
                            if dx < w && dy < h {
                                let c = tile_img.get_pixel_rgba(src_x, src_y);
                                if c.a > 0 {
                                    scratch.set_pixel_rgba(dx, dy, c);
                                }
                            }
                        }
                    }
                }
            }
        }
        self.tilemap_scratch_original = Some(scratch.clone());
        self.tilemap_scratch = Some(scratch);
    }

    /// After a pixel stroke on a tilemap layer, diff the scratch surface
    /// against the original and apply changes using the active edit mode.
    pub fn finish_tilemap_stroke(&mut self) {
        let original = match self.tilemap_scratch_original.take() {
            Some(o) => o,
            None => { self.tilemap_scratch = None; return; }
        };
        let scratch = match self.tilemap_scratch.take() {
            Some(s) => s,
            None => return,
        };
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let layer = match self.sprite.get_layer(layer_id) { Some(l) => l, None => return };
        let tilemap = match layer {
            yoyopix_core::Layer::Tilemap(tm) => tm,
            _ => return,
        };
        let tileset_id = tilemap.tileset_id;
        let ts = match self.sprite.get_tileset(tileset_id) {
            Some(t) => t,
            None => return,
        };
        let tw = ts.tile_width;
        let th = ts.tile_height;
        let grid_w = tilemap.grid_width;
        let grid_h = tilemap.grid_height;
        let w = scratch.width();
        let h = scratch.height();

        // Diff scratch vs original — group changed pixels by grid cell
        // For each cell, collect the modified pixel data
        let mut affected_cells: std::collections::HashMap<(u32, u32), Vec<(u32, u32, Rgba)>> = std::collections::HashMap::new();
        for y in 0..h {
            for x in 0..w {
                let old_px = original.get_pixel_rgba(x, y);
                let new_px = scratch.get_pixel_rgba(x, y);
                if old_px != new_px {
                    let gx = x / tw;
                    let gy = y / th;
                    if gx < grid_w && gy < grid_h {
                        let local_x = x % tw;
                        let local_y = y % th;
                        affected_cells.entry((gx, gy)).or_default().push((local_x, local_y, new_px));
                    }
                }
            }
        }

        if affected_cells.is_empty() { return; }

        let edit_mode = self.tile_edit_mode;
        let mut undo_cell_changes: Vec<(u32, u32, u16, u16)> = Vec::new();
        let mut undo_added_tiles: Vec<(TilesetId, usize, Vec<u8>)> = Vec::new();
        let mut undo_modified_tiles: Vec<(TilesetId, usize, Vec<u8>, Vec<u8>)> = Vec::new();

        for ((gx, gy), pixel_changes) in &affected_cells {
            // Get current tile ID for this cell
            let layer = match self.sprite.get_layer(layer_id) { Some(l) => l, None => continue };
            let tilemap = match layer {
                yoyopix_core::Layer::Tilemap(tm) => tm,
                _ => continue,
            };
            let current_tile_id = tilemap.get_tile(*gx, *gy) as usize;
            let ts = match self.sprite.get_tileset(tileset_id) { Some(t) => t, None => continue };

            match edit_mode {
                TileEditMode::Manual => {
                    // Edit tile in-place (skip empty tile 0)
                    if current_tile_id == 0 { continue; }
                    let ts_mut = match self.sprite.get_tileset_mut(tileset_id) { Some(t) => t, None => continue };
                    if let Some(tile_img) = ts_mut.get_tile_mut(current_tile_id) {
                        let old_data = tile_img.data().to_vec();
                        for &(lx, ly, new_color) in pixel_changes {
                            tile_img.set_pixel_rgba(lx, ly, new_color);
                        }
                        let new_data = tile_img.data().to_vec();
                        undo_modified_tiles.push((tileset_id, current_tile_id, old_data, new_data));
                    }
                }
                TileEditMode::Auto => {
                    // Clone tile, apply changes, search for match or create new
                    let base_tile = if current_tile_id > 0 {
                        ts.get_tile(current_tile_id).cloned()
                    } else {
                        Some(Image::new(tw, th, yoyopix_core::ColorMode::Rgba))
                    };
                    let mut modified = match base_tile {
                        Some(t) => t,
                        None => continue,
                    };
                    for &(lx, ly, new_color) in pixel_changes {
                        modified.set_pixel_rgba(lx, ly, new_color);
                    }
                    let modified_data = modified.data().to_vec();

                    // Search for existing matching tile
                    let ts = match self.sprite.get_tileset(tileset_id) { Some(t) => t, None => continue };
                    let matching_idx = ts.find_matching_tile(&modified_data);
                    let target_tile = match matching_idx {
                        Some(idx) => idx,
                        None => {
                            // Add new tile
                            let ts_mut = match self.sprite.get_tileset_mut(tileset_id) { Some(t) => t, None => continue };
                            let new_idx = ts_mut.add_tile(modified);
                            undo_added_tiles.push((tileset_id, new_idx, modified_data));
                            new_idx
                        }
                    };
                    if target_tile != current_tile_id {
                        // Update cell
                        if let Some(layer) = self.sprite.get_layer_mut(layer_id) {
                            if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                                tm.set_tile(*gx, *gy, target_tile as u16);
                            }
                        }
                        undo_cell_changes.push((*gx, *gy, current_tile_id as u16, target_tile as u16));
                    }
                }
                TileEditMode::Stack => {
                    // Always create new tile copy
                    let base_tile = if current_tile_id > 0 {
                        ts.get_tile(current_tile_id).cloned()
                    } else {
                        Some(Image::new(tw, th, yoyopix_core::ColorMode::Rgba))
                    };
                    let mut modified = match base_tile {
                        Some(t) => t,
                        None => continue,
                    };
                    for &(lx, ly, new_color) in pixel_changes {
                        modified.set_pixel_rgba(lx, ly, new_color);
                    }
                    let modified_data = modified.data().to_vec();
                    let ts_mut = match self.sprite.get_tileset_mut(tileset_id) { Some(t) => t, None => continue };
                    let new_idx = ts_mut.add_tile(modified);
                    undo_added_tiles.push((tileset_id, new_idx, modified_data));
                    if let Some(layer) = self.sprite.get_layer_mut(layer_id) {
                        if let yoyopix_core::Layer::Tilemap(ref mut tm) = layer {
                            tm.set_tile(*gx, *gy, new_idx as u16);
                        }
                    }
                    undo_cell_changes.push((*gx, *gy, current_tile_id as u16, new_idx as u16));
                }
            }
        }

        // Push undo entry
        if !undo_cell_changes.is_empty() || !undo_modified_tiles.is_empty() {
            self.push_undo(UndoEntry::Tilemap {
                layer_id,
                cell_changes: undo_cell_changes,
                added_tiles: undo_added_tiles,
                modified_tiles: undo_modified_tiles,
            });
        }
        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn do_move_content(&mut self, dx: i32, dy: i32) {
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();

        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return; }
        }

        if let Some(ref sel) = self.selection {
            // Move selected pixels: read them out, clear originals, write at offset
            let bounds = match sel.bounds() {
                Some(b) => b,
                None => return,
            };

            self.sprite.ensure_cel(layer_id, frame);
            let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
            let img_ref = cel.image.clone();
            let mut img = img_ref.write().unwrap();
            let w = img.width();
            let h = img.height();

            let (min_x, min_y, max_x, max_y) = bounds;

            // Collect selected pixels
            let mut pixels: Vec<(u32, u32, Rgba)> = Vec::new();
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if sel.is_selected(x, y) && x < w && y < h {
                        let color = img.get_pixel_rgba(x, y);
                        if color.a != 0 {
                            pixels.push((x, y, color));
                        }
                    }
                }
            }

            if pixels.is_empty() { return; }

            let mut changes = Vec::new();

            // Clear original positions
            for &(x, y, color) in &pixels {
                changes.push((x, y, color, Rgba::TRANSPARENT));
                img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
            }

            // Write at new positions
            for &(x, y, color) in &pixels {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h {
                    let nx = nx as u32;
                    let ny = ny as u32;
                    let old = img.get_pixel_rgba(nx, ny);
                    changes.push((nx, ny, old, color));
                    img.set_pixel_rgba(nx, ny, color);
                }
            }

            // Build undo entry and new selection before mutating self
            let undo_entry = if !changes.is_empty() {
                Some(UndoEntry::Paint {
                    layer_id, frame,
                    changes: pixel_changes_to_offsets(&changes, w),
                    label: "Move Selection",
                })
            } else { None };

            // Shift selection mask
            let mut new_sel = Selection::new(w, h);
            for y in 0..sel.height() {
                for x in 0..sel.width() {
                    if sel.is_selected(x, y) {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0 && ny >= 0 && (nx as u32) < w && (ny as u32) < h {
                            new_sel.set(nx as u32, ny as u32, true);
                        }
                    }
                }
            }
            self.selection = Some(new_sel);

            // Push undo after selection borrow is released
            if let Some(entry) = undo_entry {
                self.push_undo(entry);
            }
        } else {
            // No selection: expand image to cover both shifted content and canvas,
            // then change cel.position. Preserves off-screen content.
            self.sprite.ensure_cel(layer_id, frame);
            let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
            let old_pos = cel.position;
            let img_ref = cel.image.clone();
            let old_img = img_ref.read().unwrap();
            let old_w = old_img.width();
            let old_h = old_img.height();
            let color_mode = old_img.color_mode();

            // Save old state for move undo
            let old_image_data = old_img.data().to_vec();

            // Calculate new position after move
            let new_pos_x = old_pos.x + dx;
            let new_pos_y = old_pos.y + dy;

            // Calculate bounds covering both shifted content and canvas
            let canvas_w = self.sprite.width() as i32;
            let canvas_h = self.sprite.height() as i32;
            let content_right = new_pos_x + old_w as i32;
            let content_bottom = new_pos_y + old_h as i32;

            let new_origin_x = new_pos_x.min(0);
            let new_origin_y = new_pos_y.min(0);
            let new_extent_x = content_right.max(canvas_w);
            let new_extent_y = content_bottom.max(canvas_h);

            let new_w = (new_extent_x - new_origin_x) as u32;
            let new_h = (new_extent_y - new_origin_y) as u32;

            // Create expanded image and copy pixels at their new positions
            let mut new_img = Image::new(new_w, new_h, color_mode);
            let copy_offset_x = (new_pos_x - new_origin_x) as u32;
            let copy_offset_y = (new_pos_y - new_origin_y) as u32;

            for y in 0..old_h {
                for x in 0..old_w {
                    let color = old_img.get_pixel_rgba(x, y);
                    if color.a != 0 {
                        new_img.set_pixel_rgba(x + copy_offset_x, y + copy_offset_y, color);
                    }
                }
            }

            drop(old_img);

            let new_position = Point::new(new_origin_x, new_origin_y);
            let new_image_data = new_img.data().to_vec();

            // Replace the cel's image and position
            let cel = self.sprite.get_cel_mut(layer_id, frame).unwrap();
            cel.position = new_position;
            cel.image = Arc::new(RwLock::new(new_img));

            // Push move undo with both old and new state
            self.push_undo(UndoEntry::Move {
                layer_id,
                frame,
                old_image_data,
                old_width: old_w,
                old_height: old_h,
                old_color_mode: color_mode,
                old_position: old_pos,
                new_image_data,
                new_width: new_w,
                new_height: new_h,
                new_color_mode: color_mode,
                new_position,
            });
        }

        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Enter transform mode: lift selected pixels into floating buffer.
    /// If no selection, select the cel bounds of non-transparent pixels.
    pub fn enter_transform(&mut self) {
        // Don't enter if already transforming
        if self.transform.is_some() { return; }

        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();

        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return; }
        }

        self.sprite.ensure_cel(layer_id, frame);
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        let w = img.width();
        let h = img.height();

        // Save selection for undo before entering transform
        self.push_selection_undo();

        // If no selection, create one from non-transparent pixel bounds
        if self.selection.is_none() {
            let mut min_x = w;
            let mut min_y = h;
            let mut max_x = 0u32;
            let mut max_y = 0u32;
            for y in 0..h {
                for x in 0..w {
                    if img.get_pixel_rgba(x, y).a != 0 {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }
            if min_x > max_x { return; } // Completely empty cel
            let mut sel = Selection::new(w, h);
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    sel.set(x, y, true);
                }
            }
            self.selection = Some(sel);
        }

        self.seal_selection_undo();

        let sel = self.selection.as_ref().unwrap();
        let bounds = match sel.bounds() {
            Some(b) => b,
            None => return,
        };
        let (min_x, min_y, max_x, max_y) = bounds;
        let float_w = max_x - min_x + 1;
        let float_h = max_y - min_y + 1;

        // Extract selected pixels into floating image
        let mut floating = Image::new(float_w, float_h, img.color_mode());
        let mut floating_mask = Selection::new(float_w, float_h);
        let mut original_pixels = Vec::new();

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                if sel.is_selected(x, y) && x < w && y < h {
                    let color = img.get_pixel_rgba(x, y);
                    let fx = x - min_x;
                    let fy = y - min_y;
                    floating.set_pixel_rgba(fx, fy, color);
                    floating_mask.set(fx, fy, true);
                    original_pixels.push((x, y, color));
                    // Clear on canvas
                    img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
                }
            }
        }

        if original_pixels.is_empty() { return; }

        let xform = Transformation::from_pixel_rect(min_x as i32, min_y as i32, float_w, float_h);
        self.transform = Some(TransformState {
            floating_image: floating,
            floating_mask,
            initial_transform: xform.clone(),
            current_transform: xform,
            original_pixels,
            drag_mode: None,
            drag_catch: None,
            drag_start_transform: None,
            layer_id,
            frame,
            use_rotsprite: true,
        });

        // Clear selection — transform handles replace the selection preview
        // (matches do_paste behavior; prevents stale selection from interfering)
        self.selection = None;
        self.seal_selection_undo();

        self.needs_recomposite = true;
    }

    /// Confirm transform: composite floating pixels at transformed position.
    pub fn confirm_transform(&mut self) {
        let ts = match self.transform.take() {
            Some(ts) => ts,
            None => return,
        };

        let layer_id = ts.layer_id;
        let frame = ts.frame;

        self.sprite.ensure_cel(layer_id, frame);
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        let canvas_w = img.width();
        let canvas_h = img.height();

        let mut changes = Vec::new();

        // Render the transform via the shared ExtraCel rasterizer
        if let Some(extra) = render_transformed(
            &ts.floating_image, &ts.floating_mask, &ts.current_transform,
            canvas_w, canvas_h, ts.use_rotsprite,
        ) {
            // Stamp ExtraCel pixels onto the canvas, recording changes for undo
            let ew = extra.image.width();
            let eh = extra.image.height();
            for oy in 0..eh {
                let cy = extra.y + oy as i32;
                if cy < 0 || (cy as u32) >= canvas_h { continue; }
                for ox in 0..ew {
                    let cx = extra.x + ox as i32;
                    if cx < 0 || (cx as u32) >= canvas_w { continue; }
                    let color = extra.image.get_pixel_rgba(ox, oy);
                    if color.a != 0 {
                        let old = img.get_pixel_rgba(cx as u32, cy as u32);
                        changes.push((cx as u32, cy as u32, old, color));
                        img.set_pixel_rgba(cx as u32, cy as u32, color);
                    }
                }
            }
        }

        // Rebuild selection from the stamped pixels so the user retains a
        // selection after confirming (matches Aseprite behavior).  The
        // selection undo was already pushed by do_paste / enter_transform.
        if !changes.is_empty() {
            let mut sel = Selection::new(canvas_w, canvas_h);
            for &(x, y, _, _) in &changes {
                sel.set(x, y, true);
            }
            sel.shrink();
            self.selection = Some(sel);
        } else {
            self.selection = None;
        }

        // Record undo including the original pixel clearing + new placement
        if !changes.is_empty() || !ts.original_pixels.is_empty() {
            let mut all_changes = Vec::new();
            // The original pixels were cleared when entering transform
            for &(x, y, color) in &ts.original_pixels {
                all_changes.push((x, y, color, Rgba::TRANSPARENT));
            }
            all_changes.extend(changes);
            self.push_undo(UndoEntry::Paint {
                layer_id, frame,
                changes: pixel_changes_to_offsets(&all_changes, canvas_w),
                label: "Transform",
            });
        }

        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Cancel transform: restore original pixels, clear transform state.
    pub fn cancel_transform(&mut self) {
        let ts = match self.transform.take() {
            Some(ts) => ts,
            None => return,
        };

        let layer_id = ts.layer_id;
        let frame = ts.frame;

        self.sprite.ensure_cel(layer_id, frame);
        if let Some(cel) = self.sprite.get_cel(layer_id, frame) {
            let img_ref = cel.image.clone();
            let mut img = img_ref.write().unwrap();
            for &(x, y, color) in &ts.original_pixels {
                if x < img.width() && y < img.height() {
                    img.set_pixel_rgba(x, y, color);
                }
            }
        }

        self.needs_recomposite = true;
    }

    /// Discard transform: delete the floating pixels (don't restore them) and clear transform state.
    pub fn discard_transform(&mut self) {
        let ts = match self.transform.take() {
            Some(ts) => ts,
            None => return,
        };

        // Record undo for the cleared pixels so the deletion can be undone
        let layer_id = ts.layer_id;
        let frame = ts.frame;
        if !ts.original_pixels.is_empty() {
            if let Some(cel) = self.sprite.get_cel(layer_id, frame) {
                let img = cel.image.read().unwrap();
                let w = img.width();
                drop(img);
                let changes: Vec<_> = ts.original_pixels.iter()
                    .map(|&(x, y, color)| (x, y, color, Rgba::TRANSPARENT))
                    .collect();
                self.push_undo(UndoEntry::Paint {
                    layer_id, frame,
                    changes: pixel_changes_to_offsets(&changes, w),
                    label: "Delete",
                });
            }
        }

        self.selection = None;
        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Flip floating pixels horizontally during transform.
    pub fn transform_flip_h(&mut self) {
        if let Some(ref mut ts) = self.transform {
            let pivot = ts.current_transform.pivot();
            ts.current_transform.flip_h_around(pivot);
            self.needs_recomposite = true;
        }
    }

    /// Flip floating pixels vertically during transform.
    pub fn transform_flip_v(&mut self) {
        if let Some(ref mut ts) = self.transform {
            let pivot = ts.current_transform.pivot();
            ts.current_transform.flip_v_around(pivot);
            self.needs_recomposite = true;
        }
    }

    /// Delete selected content (clear to transparent).
    pub fn delete_selection(&mut self) {
        if self.transform.is_some() { return; } // Don't delete during transform

        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();

        if let Some(layer) = self.sprite.get_layer(layer_id) {
            if !layer.common().editable || !layer.is_visible() { return; }
        }

        let sel = match self.selection.as_ref() {
            Some(s) => s,
            None => return,
        };

        self.sprite.ensure_cel(layer_id, frame);
        let cel = match self.sprite.get_cel(layer_id, frame) { Some(c) => c, None => return };
        let img_ref = cel.image.clone();
        let mut img = img_ref.write().unwrap();
        let w = img.width();

        let mut changes = Vec::new();
        for y in 0..sel.height().min(img.height()) {
            for x in 0..sel.width().min(img.width()) {
                if sel.is_selected(x, y) {
                    let old = img.get_pixel_rgba(x, y);
                    if old.a != 0 {
                        changes.push((x, y, old, Rgba::TRANSPARENT));
                        img.set_pixel_rgba(x, y, Rgba::TRANSPARENT);
                    }
                }
            }
        }

        if !changes.is_empty() {
            self.push_undo(UndoEntry::Paint {
                layer_id, frame,
                changes: pixel_changes_to_offsets(&changes, w),
                label: "Delete Selection",
            });
        }

        self.needs_recomposite = true;
        self.dirty = true;
    }

    pub fn commit_stroke(&mut self, active_tool: crate::panels::toolbar::ActiveTool) {
        // Consume tool loop changes (clears them from the loops)
        let mut tl_changes = Vec::new();
        if let Some(mut tl) = self.tool_loop.take() {
            tl_changes.extend(tl.take_changes());
        }
        for tl in &mut self.tool_loops_mirror {
            tl_changes.extend(tl.take_changes());
        }

        // If we have a pre-stroke snapshot, diff it against the current image
        // to reliably capture ALL pixel changes (primary + all symmetry mirrors).
        // This is more robust than relying on individual tool loop change records.
        let snapshot = self.pre_stroke_snapshot.take();
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();

        let changes = if let Some(ref before) = snapshot {
            // Diff snapshot against current image to find all changed pixels
            if let Some(cel) = self.sprite.get_cel(layer_id, frame) {
                let img = cel.image.read().unwrap();
                let data = img.data();
                let w = img.width() as usize;
                if before.len() == data.len() {
                    let mut diff_changes: Vec<(usize, [u8; 4], [u8; 4])> = Vec::new();
                    let len = data.len();
                    let mut i = 0;
                    while i + 4 <= len {
                        if before[i..i+4] != data[i..i+4] {
                            let mut old = [0u8; 4];
                            let mut new = [0u8; 4];
                            old.copy_from_slice(&before[i..i+4]);
                            new.copy_from_slice(&data[i..i+4]);
                            diff_changes.push((i, old, new));
                        }
                        i += 4;
                    }
                    let _ = w; // suppress unused warning
                    diff_changes
                } else {
                    // Size mismatch — fall back to tool loop changes
                    pixel_changes_to_offsets(&tl_changes, self.sprite.width())
                }
            } else {
                pixel_changes_to_offsets(&tl_changes, self.sprite.width())
            }
        } else {
            // No snapshot — fall back to tool loop changes (non-symmetry case)
            pixel_changes_to_offsets(&tl_changes, self.sprite.width())
        };

        if !changes.is_empty() {
            use crate::panels::toolbar::ActiveTool;
            let label = match active_tool {
                ActiveTool::Pencil => "Pencil",
                ActiveTool::Eraser => "Erase",
                ActiveTool::Line => "Line",
                ActiveTool::Curve => "Curve",
                ActiveTool::Rectangle => "Rectangle",
                ActiveTool::Ellipse => "Ellipse",
                ActiveTool::Contour => "Contour",
                ActiveTool::Polygon => "Polygon",
                ActiveTool::Blur => "Blur",
                ActiveTool::Jumble => "Jumble",
                ActiveTool::CloneStamp => "Clone Stamp",
                _ => "Paint",
            };
            self.push_undo(UndoEntry::Paint {
                layer_id, frame,
                changes,
                label,
            });
            self.dirty = true;
        }
    }

    pub fn commit_bg_stroke(&mut self, active_tool: crate::panels::toolbar::ActiveTool) {
        // Consume tool loop changes
        let mut tl_changes = Vec::new();
        if let Some(mut tl) = self.bg_tool_loop.take() {
            tl_changes.extend(tl.take_changes());
        }
        for tl in &mut self.bg_tool_loops_mirror {
            tl_changes.extend(tl.take_changes());
        }

        // Use pre-stroke snapshot if available (same approach as commit_stroke)
        let snapshot = self.pre_stroke_snapshot.take();
        let layer_id = match self.active_layer_id() { Some(id) => id, None => return };
        let frame = self.active_frame();

        let changes = if let Some(ref before) = snapshot {
            if let Some(cel) = self.sprite.get_cel(layer_id, frame) {
                let img = cel.image.read().unwrap();
                let data = img.data();
                if before.len() == data.len() {
                    let mut diff_changes: Vec<(usize, [u8; 4], [u8; 4])> = Vec::new();
                    let len = data.len();
                    let mut i = 0;
                    while i + 4 <= len {
                        if before[i..i+4] != data[i..i+4] {
                            let mut old = [0u8; 4];
                            let mut new = [0u8; 4];
                            old.copy_from_slice(&before[i..i+4]);
                            new.copy_from_slice(&data[i..i+4]);
                            diff_changes.push((i, old, new));
                        }
                        i += 4;
                    }
                    diff_changes
                } else {
                    pixel_changes_to_offsets(&tl_changes, self.sprite.width())
                }
            } else {
                pixel_changes_to_offsets(&tl_changes, self.sprite.width())
            }
        } else {
            pixel_changes_to_offsets(&tl_changes, self.sprite.width())
        };

        if !changes.is_empty() {
            use crate::panels::toolbar::ActiveTool;
            let label = match active_tool {
                ActiveTool::Pencil => "Pencil (BG)",
                ActiveTool::Eraser => "Erase (BG)",
                ActiveTool::Line => "Line (BG)",
                ActiveTool::Rectangle => "Rectangle (BG)",
                ActiveTool::Ellipse => "Ellipse (BG)",
                _ => "Paint (BG)",
            };
            self.push_undo(UndoEntry::Paint {
                layer_id, frame,
                changes,
                label,
            });
            self.dirty = true;
        }
    }

    pub fn tick_playback(&mut self, ctx: &egui::Context) {
        if !self.playback.playing || self.sprite.num_frames() <= 1 {
            return;
        }

        let now = ctx.input(|i| i.time);
        let frame = self.active_frame();
        let duration_ms = self.sprite.frame_data(frame)
            .map(|fd| fd.duration_ms)
            .unwrap_or(100);
        let duration_secs = duration_ms as f64 / 1000.0;

        let should_advance = if let Some(last) = self.playback.last_frame_time {
            now - last >= duration_secs
        } else {
            true
        };

        if should_advance {
            self.playback.last_frame_time = Some(now);

            let next_frame = if let Some(tag_id) = self.playback.active_tag {
                // ── Tag-constrained playback ──────────────────────────────────
                // Clone what we need so we don't hold a borrow on self.sprite.
                let tag_info = self.sprite.tags().iter()
                    .find(|t| t.id == tag_id)
                    .map(|t| (t.direction, t.from_frame, t.to_frame));

                if let Some((direction, from, to)) = tag_info {
                    // Clamp current frame to the tag range in case the user
                    // scrubbed outside it while playing.
                    let f = frame.max(from).min(to);
                    match direction {
                        TagDirection::Forward => {
                            if f >= to { from } else { f + 1 }
                        }
                        TagDirection::Reverse => {
                            if f <= from { to } else { f - 1 }
                        }
                        TagDirection::PingPong => {
                            if self.playback.tag_ping_pong_forward {
                                if f >= to {
                                    self.playback.tag_ping_pong_forward = false;
                                    // Don't duplicate the endpoint — step back.
                                    to.saturating_sub(1).max(from)
                                } else {
                                    f + 1
                                }
                            } else {
                                if f <= from {
                                    self.playback.tag_ping_pong_forward = true;
                                    (from + 1).min(to)
                                } else {
                                    f - 1
                                }
                            }
                        }
                    }
                } else {
                    // Tag was deleted while playing — fall back to global mode.
                    self.playback.active_tag = None;
                    self.playback.frame_sequence = build_frame_sequence(&self.sprite);
                    let pos = self.playback.frame_sequence.iter()
                        .position(|&f| f == frame)
                        .unwrap_or(0);
                    self.playback.sequence_pos = pos;
                    frame // stay on current frame this tick
                }
            } else {
                // ── Global playback with per-tag directions ───────────────────
                // Lazily build the sequence if it's empty (e.g. first tick
                // after tags were edited).
                if self.playback.frame_sequence.is_empty() {
                    self.playback.frame_sequence = build_frame_sequence(&self.sprite);
                    let pos = self.playback.frame_sequence.iter()
                        .position(|&f| f == frame)
                        .unwrap_or(0);
                    self.playback.sequence_pos = pos;
                }

                let seq_len = self.playback.frame_sequence.len();
                if seq_len == 0 {
                    ctx.request_repaint();
                    return;
                }

                // Clamp sequence_pos in case the sequence shrank (tag deleted).
                let pos = self.playback.sequence_pos.min(seq_len - 1);

                let next_pos = match self.playback.loop_mode {
                    LoopMode::Forward => {
                        if pos + 1 >= seq_len { 0 } else { pos + 1 }
                    }
                    LoopMode::Reverse => {
                        if pos == 0 { seq_len - 1 } else { pos - 1 }
                    }
                    LoopMode::PingPong => {
                        if self.playback.ping_pong_forward {
                            if pos + 1 >= seq_len {
                                self.playback.ping_pong_forward = false;
                                seq_len.saturating_sub(2)
                            } else {
                                pos + 1
                            }
                        } else {
                            if pos == 0 {
                                self.playback.ping_pong_forward = true;
                                1.min(seq_len - 1)
                            } else {
                                pos - 1
                            }
                        }
                    }
                };

                self.playback.sequence_pos = next_pos;
                self.playback.frame_sequence[next_pos]
            };

            self.sprite.set_active_frame(next_frame);
            self.needs_recomposite = true;
        }

        ctx.request_repaint();
    }

    pub fn toggle_playback(&mut self) {
        self.playback.playing = !self.playback.playing;
        if self.playback.playing {
            self.playback.last_frame_time = None;

            let frame = self.active_frame();
            // Find the tag that contains the current frame.  If multiple tags
            // overlap, prefer the narrowest one (most specific intent).
            let maybe_tag = self.sprite.tags_at_frame(frame).into_iter()
                .min_by_key(|t| t.to_frame.saturating_sub(t.from_frame))
                .map(|t| (t.id, t.direction, t.from_frame, t.to_frame));

            if let Some((tag_id, direction, from, to)) = maybe_tag {
                // ── Tag-constrained mode ──────────────────────────────────────
                self.playback.active_tag = Some(tag_id);
                // Initialise ping-pong direction based on where we are in the
                // tag and which direction the tag plays.
                self.playback.tag_ping_pong_forward = match direction {
                    TagDirection::Reverse => false,
                    _ => true,
                };
                // Snap to the tag boundary that matches the direction if the
                // current frame is somehow outside the range.
                let clamped = frame.max(from).min(to);
                if clamped != frame {
                    self.sprite.set_active_frame(clamped);
                    self.needs_recomposite = true;
                }
            } else {
                // ── Global mode with per-tag directions ───────────────────────
                self.playback.active_tag = None;
                self.playback.ping_pong_forward = true;
                self.playback.frame_sequence = build_frame_sequence(&self.sprite);
                // Seek sequence_pos to the entry that shows the current frame.
                let pos = self.playback.frame_sequence.iter()
                    .position(|&f| f == frame)
                    .unwrap_or(0);
                self.playback.sequence_pos = pos;
            }
        }
    }

    /// Stop playback and return to frame 0.
    pub fn stop_playback(&mut self) {
        self.playback.playing = false;
        self.playback.active_tag = None;
        self.sprite.set_active_frame(0);
        self.needs_recomposite = true;
    }

    pub fn process_layer_actions(&mut self, actions: Vec<LayerAction>, _active_tool: &mut crate::panels::toolbar::ActiveTool) {
        for action in actions {
            match action {
                LayerAction::Select(id) => {
                    self.sprite.set_active_layer(id);
                    self.needs_recomposite = true;
                }
                LayerAction::Add => {
                    let prev_active = self.sprite.active_layer_id();
                    let count = self.sprite.image_layer_count() + 1;
                    let new_id = self.sprite.add_image_layer(format!("Layer {}", count));
                    // Find where the new layer was inserted
                    let parent_id = self.sprite.find_parent(new_id).unwrap_or(self.sprite.root_group_id());
                    let position = if let Some(Layer::Group(g)) = self.sprite.get_layer(parent_id) {
                        g.children.iter().position(|&c| c == new_id).unwrap_or(0)
                    } else { 0 };
                    let layer = self.sprite.get_layer(new_id).unwrap().clone();
                    self.push_undo(UndoEntry::Layer {
                        kind: LayerUndoKind::Added { layer_id: new_id, layer, parent_id, position, prev_active },
                    });
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::AddGroup => {
                    let prev_active = self.sprite.active_layer_id();
                    let count = self.sprite.root_children().iter()
                        .filter(|id| matches!(self.sprite.get_layer(**id), Some(yoyopix_core::Layer::Group(_))))
                        .count() + 1;
                    let new_id = self.sprite.add_group_layer(format!("Group {}", count));
                    let parent_id = self.sprite.find_parent(new_id).unwrap_or(self.sprite.root_group_id());
                    let position = if let Some(Layer::Group(g)) = self.sprite.get_layer(parent_id) {
                        g.children.iter().position(|&c| c == new_id).unwrap_or(0)
                    } else { 0 };
                    let layer = self.sprite.get_layer(new_id).unwrap().clone();
                    self.push_undo(UndoEntry::Layer {
                        kind: LayerUndoKind::Added { layer_id: new_id, layer, parent_id, position, prev_active },
                    });
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::Remove(id) => {
                    let prev_active = self.sprite.active_layer_id();
                    let parent_id = self.sprite.find_parent(id).unwrap_or(self.sprite.root_group_id());
                    let position = if let Some(Layer::Group(g)) = self.sprite.get_layer(parent_id) {
                        g.children.iter().position(|&c| c == id).unwrap_or(0)
                    } else { 0 };
                    if let Some(layer) = self.sprite.get_layer(id) {
                        let layer = layer.clone();
                        self.push_undo(UndoEntry::Layer {
                            kind: LayerUndoKind::Removed { layer_id: id, layer, parent_id, position, prev_active },
                        });
                    }
                    self.sprite.remove_layer(id);
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::RemoveMultiple(ids) => {
                    for id in &ids {
                        let prev_active = self.sprite.active_layer_id();
                        let parent_id = self.sprite.find_parent(*id).unwrap_or(self.sprite.root_group_id());
                        let position = if let Some(Layer::Group(g)) = self.sprite.get_layer(parent_id) {
                            g.children.iter().position(|&c| c == *id).unwrap_or(0)
                        } else { 0 };
                        if let Some(layer) = self.sprite.get_layer(*id) {
                            let layer = layer.clone();
                            self.push_undo(UndoEntry::Layer {
                                kind: LayerUndoKind::Removed { layer_id: *id, layer, parent_id, position, prev_active },
                            });
                        }
                        self.sprite.remove_layer(*id);
                    }
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::Duplicate(id) => {
                    self.sprite.duplicate_layer(id);
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::DuplicateMultiple(ids) => {
                    for id in ids {
                        self.sprite.duplicate_layer(id);
                    }
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::MoveUp(id) => {
                    if self.sprite.move_layer_up(id) {
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::MoveDown(id) => {
                    if self.sprite.move_layer_down(id) {
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::MoveToPosition(id, pos) => {
                    if self.sprite.move_layer_to_position(id, pos) {
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::MergeDown(id) => {
                    let frame = self.active_frame();
                    if self.sprite.merge_layer_down(id, frame) {
                        // Merged layer removed — clear all undo (offsets may be invalid)
                        self.undo_stack.clear();
                        self.redo_stack.clear();
                        self.undo_memory = 0;
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::MergeVisible => {
                    let frame = self.active_frame();
                    if self.sprite.merge_visible(frame) {
                        self.undo_stack.clear();
                        self.redo_stack.clear();
                        self.undo_memory = 0;
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::FlattenImage => {
                    let frame = self.active_frame();
                    if self.sprite.flatten_image(frame) {
                        self.undo_stack.clear();
                        self.redo_stack.clear();
                        self.undo_memory = 0;
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::ToggleVisibility(id) => {
                    if let Some(layer) = self.sprite.get_layer_mut(id) {
                        let v = !layer.common().visible;
                        layer.common_mut().visible = v;
                        self.needs_recomposite = true;
                    }
                }
                LayerAction::ToggleLock(id) => {
                    if let Some(layer) = self.sprite.get_layer_mut(id) {
                        let e = !layer.common().editable;
                        layer.common_mut().editable = e;
                    }
                }
                LayerAction::SetOpacity(id, opacity) => {
                    if let Some(layer) = self.sprite.get_layer_mut(id) {
                        layer.common_mut().opacity = opacity;
                        self.needs_recomposite = true;
                    }
                }
                LayerAction::SetBlendMode(id, mode) => {
                    if let Some(layer) = self.sprite.get_layer_mut(id) {
                        layer.common_mut().blend_mode = mode;
                        self.needs_recomposite = true;
                    }
                }
                LayerAction::Rename(id, name) => {
                    if let Some(layer) = self.sprite.get_layer_mut(id) {
                        layer.common_mut().name = name;
                    }
                }
                LayerAction::GroupFromLayers(layer_ids, name) => {
                    // Create new group above the topmost selected layer
                    let group_id = self.sprite.add_group_layer(&name);
                    // Move each selected layer into the new group (maintaining order)
                    for (i, &lid) in layer_ids.iter().enumerate() {
                        self.sprite.move_to_group(lid, group_id, i);
                    }
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                LayerAction::ToggleExpand(id) => {
                    if let Some(Layer::Group(g)) = self.sprite.get_layer_mut(id) {
                        g.expanded = !g.expanded;
                    }
                }
                LayerAction::MoveToGroup(layer_id, group_id, pos) => {
                    if self.sprite.move_to_group(layer_id, group_id, pos) {
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::UngroupLayers(group_id) => {
                    if self.sprite.ungroup(group_id) {
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::ConvertToBackground(id) => {
                    if self.sprite.convert_to_background(id) {
                        self.undo_stack.clear();
                        self.redo_stack.clear();
                        self.undo_memory = 0;
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                LayerAction::ConvertToLayer(id) => {
                    // Check if it's a tilemap or a background layer
                    let is_tilemap = matches!(self.sprite.get_layer(id), Some(yoyopix_core::Layer::Tilemap(_)));
                    let converted = if is_tilemap {
                        self.sprite.convert_tilemap_to_image(id).is_some()
                    } else {
                        self.sprite.convert_background_to_layer(id)
                    };
                    if converted {
                        self.undo_stack.clear();
                        self.redo_stack.clear();
                        self.undo_memory = 0;
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                // These are handled at app level, not document level
                LayerAction::QuickExportPng
                | LayerAction::ExportAs
                | LayerAction::CopyLayers(_)
                | LayerAction::PasteLayers
                | LayerAction::AddTilemap
                | LayerAction::ConvertToTilemap(_) => {}
                LayerAction::EditLayerStyle(id) => {
                    // Snapshot current style for Cancel and start editing
                    let current_style = self.sprite.get_layer(id)
                        .map(|l| l.common().style.clone())
                        .unwrap_or_default();
                    self.layer_style_target_layer = Some(id);
                    self.layer_style_original = Some(current_style.clone());
                    self.layer_style_editing = Some(current_style);
                    self.layer_style_selected_effect = 0;
                    self.show_layer_style_dialog = true;
                }
                LayerAction::AddTextLayer => {
                    // Handled in app.rs (requires text tool interaction)
                }
                LayerAction::EditTextLayer(_id) => {
                    // Handled in app.rs (requires text tool state)
                }
                LayerAction::ReconnectReferenceLayer(_id) => {
                    // Handled in app.rs (requires WASM web_capture + spawn_local)
                }
                LayerAction::ConvertReferenceToImage(_id) => {
                    // Handled in app.rs (requires WASM web_capture + snapshot helper)
                }
                LayerAction::RasterizeTextLayer(id) => {
                    // Rasterize text layer → image layer (destructive)
                    let old_layer = self.sprite.get_layer(id).cloned();
                    if let Some(Layer::Text(ref tl)) = old_layer {
                        let name = tl.common.name.clone();
                        let opacity = tl.common.opacity;
                        let blend_mode = tl.common.blend_mode;
                        let visible = tl.common.visible;
                        let style = tl.common.style.clone();
                        let pos_x = tl.position_x;
                        let pos_y = tl.position_y;
                        let cached = tl.cached_image.clone();

                        // Replace the text layer with an image layer
                        let w = self.sprite.width();
                        let h = self.sprite.height();
                        let num_frames = self.sprite.num_frames();
                        if let Some(layer) = self.sprite.get_layer_mut(id) {
                            let mut img_layer = ImageLayer::new(&name);
                            img_layer.common.id = id; // preserve the layer ID
                            img_layer.common.opacity = opacity;
                            img_layer.common.blend_mode = blend_mode;
                            img_layer.common.visible = visible;
                            img_layer.common.style = style;

                            // Create a canvas-sized cel with the rasterized text composited on
                            for frame in 0..num_frames {
                                let mut image = Image::new(w, h, ColorMode::Rgba);
                                if let Some(ref rast) = cached {
                                    // Composite text image at its position
                                    for py in 0..rast.height() {
                                        for px in 0..rast.width() {
                                            let src = rast.get_pixel_rgba(px, py);
                                            if src.a == 0 { continue; }
                                            let cx = px as i32 + pos_x;
                                            let cy = py as i32 + pos_y;
                                            if cx >= 0 && cy >= 0 && (cx as u32) < w && (cy as u32) < h {
                                                image.set_pixel_rgba(cx as u32, cy as u32, src);
                                            }
                                        }
                                    }
                                }
                                let cel = Cel::new(frame, image);
                                img_layer.cels.insert(frame, cel);
                            }

                            *layer = Layer::Image(img_layer);
                        }

                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
            }
        }
    }

    pub fn process_timeline_actions(&mut self, actions: Vec<TimelineAction>) {
        for action in actions {
            match action {
                TimelineAction::SelectFrame(f) => {
                    self.sprite.set_active_frame(f);
                    self.needs_recomposite = true;
                }
                TimelineAction::SelectLayerFrame(lid, f) => {
                    self.sprite.set_active_layer(lid);
                    self.sprite.set_active_frame(f);
                    self.needs_recomposite = true;
                }
                TimelineAction::AddFrame => {
                    let prev_active = self.sprite.active_frame();
                    let new_frame = self.sprite.add_frame();
                    self.sprite.set_active_frame(new_frame);
                    self.push_undo(UndoEntry::Frame {
                        kind: FrameUndoKind::Added {
                            frame: new_frame,
                            prev_active,
                            cel_snapshots: vec![],
                        },
                    });
                    self.needs_recomposite = true;
                    self.dirty = true;
                }
                TimelineAction::DuplicateFrame(f) => {
                    let prev_active = self.sprite.active_frame();
                    if let Some(new_frame) = self.sprite.duplicate_frame(f) {
                        // Snapshot the duplicated frame's cels for redo
                        let cel_snapshots = self.snapshot_frame_cels(new_frame);
                        self.sprite.set_active_frame(new_frame);
                        self.push_undo(UndoEntry::Frame {
                            kind: FrameUndoKind::Added {
                                frame: new_frame,
                                prev_active,
                                cel_snapshots,
                            },
                        });
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                TimelineAction::RemoveFrame(f) => {
                    let prev_active = self.sprite.active_frame();
                    // Snapshot cels before removal
                    let frame_data = self.sprite.frame_data(f).cloned().unwrap_or_default();
                    let cel_snapshots = self.snapshot_frame_cels(f);
                    if self.sprite.remove_frame(f) {
                        self.push_undo(UndoEntry::Frame {
                            kind: FrameUndoKind::Removed {
                                prev_active,
                                frames: vec![RemovedFrame { frame: f, frame_data, cel_snapshots }],
                            },
                        });
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                TimelineAction::RemoveFrames(mut frames) => {
                    // Remove frames in reverse order (highest first) to avoid index shifting.
                    frames.sort_unstable();
                    frames.dedup();
                    // Can't remove all frames — must keep at least 1.
                    while frames.len() >= self.sprite.num_frames() as usize {
                        frames.pop(); // drop highest frame to ensure at least 1 remains
                    }
                    if !frames.is_empty() {
                        let prev_active = self.sprite.active_frame();
                        // Snapshot all frames before any removal (indices are still valid)
                        let mut removed: Vec<RemovedFrame> = frames.iter().map(|&f| {
                            let frame_data = self.sprite.frame_data(f).cloned().unwrap_or_default();
                            let cel_snapshots = self.snapshot_frame_cels(f);
                            RemovedFrame { frame: f, frame_data, cel_snapshots }
                        }).collect();
                        // Remove in reverse order
                        for &f in frames.iter().rev() {
                            self.sprite.remove_frame(f);
                        }
                        // Ensure ascending order for undo restoration
                        removed.sort_by_key(|rf| rf.frame);
                        self.push_undo(UndoEntry::Frame {
                            kind: FrameUndoKind::Removed { prev_active, frames: removed },
                        });
                        // Clear selection since frame indices shifted.
                        self.timeline_state.cel_selection.clear();
                        self.needs_recomposite = true;
                        self.dirty = true;
                    }
                }
                TimelineAction::AddTag(name, from, to, direction, color) => {
                    let old_tags = self.sprite.tags().to_vec();
                    let tag_id = self.sprite.add_tag(name, from, to);
                    if let Some(tag) = self.sprite.get_tag_mut(tag_id) {
                        tag.direction = direction;
                        tag.color = color;
                    }
                    let new_tags = self.sprite.tags().to_vec();
                    self.push_undo(UndoEntry::Tag { old_tags, new_tags });
                    self.playback.frame_sequence.clear();
                    self.dirty = true;
                }
                TimelineAction::RemoveTag(id) => {
                    let old_tags = self.sprite.tags().to_vec();
                    // If we were constrained to this tag, release it.
                    if self.playback.active_tag == Some(id) {
                        self.playback.active_tag = None;
                    }
                    self.sprite.remove_tag(id);
                    let new_tags = self.sprite.tags().to_vec();
                    self.push_undo(UndoEntry::Tag { old_tags, new_tags });
                    self.playback.frame_sequence.clear();
                    self.dirty = true;
                }
                TimelineAction::RenameTag(id, name) => {
                    let old_tags = self.sprite.tags().to_vec();
                    if let Some(tag) = self.sprite.get_tag_mut(id) {
                        tag.name = name;
                        let new_tags = self.sprite.tags().to_vec();
                        self.push_undo(UndoEntry::Tag { old_tags, new_tags });
                        self.dirty = true;
                    }
                }
                TimelineAction::SetTagColor(id, color) => {
                    let old_tags = self.sprite.tags().to_vec();
                    if let Some(tag) = self.sprite.get_tag_mut(id) {
                        tag.color = color;
                        let new_tags = self.sprite.tags().to_vec();
                        self.push_undo(UndoEntry::Tag { old_tags, new_tags });
                        self.dirty = true;
                    }
                }
                TimelineAction::SetTagDirection(id, direction) => {
                    let old_tags = self.sprite.tags().to_vec();
                    if let Some(tag) = self.sprite.get_tag_mut(id) {
                        tag.direction = direction;
                        let new_tags = self.sprite.tags().to_vec();
                        self.push_undo(UndoEntry::Tag { old_tags, new_tags });
                        // Rebuild the global sequence to reflect the new direction.
                        self.playback.frame_sequence.clear();
                        self.dirty = true;
                    }
                }
                TimelineAction::UpdateTag { id, name, from_frame, to_frame, direction, color } => {
                    let old_tags = self.sprite.tags().to_vec();
                    if let Some(tag) = self.sprite.get_tag_mut(id) {
                        tag.name = name;
                        tag.from_frame = from_frame;
                        tag.to_frame = to_frame;
                        tag.direction = direction;
                        tag.color = color;
                        let new_tags = self.sprite.tags().to_vec();
                        self.push_undo(UndoEntry::Tag { old_tags, new_tags });
                        self.playback.frame_sequence.clear();
                        self.dirty = true;
                    }
                }
                TimelineAction::MoveCels { source_cels, delta_layer, delta_frame, duplicate } => {
                    self.do_move_cels(&source_cels, delta_layer, delta_frame, duplicate);
                }
                TimelineAction::DeleteCels => {
                    self.delete_timeline_cels();
                }
                TimelineAction::LinkCels => {
                    self.link_timeline_cels();
                }
                TimelineAction::UnlinkCels => {
                    self.unlink_timeline_cels();
                }
                TimelineAction::CopyCels => {
                    self.copy_timeline_cels();
                }
                TimelineAction::CutCels => {
                    self.cut_timeline_cels();
                }
                TimelineAction::PasteCels => {
                    self.paste_timeline_cels();
                    self.timeline_state.copied_cel_coords.clear();
                }
            }
        }
    }

    /// Move or duplicate a set of cels by a delta offset in the timeline grid.
    fn do_move_cels(
        &mut self,
        source_cels: &[crate::panels::timeline::CelCoord],
        delta_layer: i32,
        delta_frame: i32,
        duplicate: bool,
    ) {
        use crate::panels::timeline::CelCoord;

        // Build visible layer order (top-first, matching timeline display).
        let children = self.sprite.root_children();
        let visible_layers: Vec<LayerId> = children.iter().rev().copied().collect();

        // Build list of (source, destination) pairs.
        let mut moves: Vec<(CelCoord, CelCoord)> = Vec::new();
        let mut max_dest_frame: FrameIndex = self.sprite.num_frames().saturating_sub(1);

        for &src in source_cels {
            let src_li = match visible_layers.iter().position(|&id| id == src.layer_id) {
                Some(i) => i,
                None => continue,
            };
            let dest_li = src_li as i32 + delta_layer;
            let dest_frame = src.frame as i32 + delta_frame;

            // Clamp layer to valid range.
            if dest_li < 0 || dest_li >= visible_layers.len() as i32 {
                continue;
            }
            if dest_frame < 0 {
                continue;
            }

            let dest = CelCoord {
                layer_id: visible_layers[dest_li as usize],
                frame: dest_frame as FrameIndex,
            };
            if dest.frame > max_dest_frame {
                max_dest_frame = dest.frame;
            }
            moves.push((src, dest));
        }

        if moves.is_empty() {
            return;
        }

        // Auto-expand frames if destinations exceed current frame count.
        let mut added_frames = 0u32;
        while max_dest_frame >= self.sprite.num_frames() {
            self.sprite.add_frame();
            added_frames += 1;
        }

        // Snapshot all affected cells (sources and destinations) for undo.
        let mut changes: Vec<CelChange> = Vec::new();

        // Collect all unique affected coordinates.
        let mut affected_set: HashSet<(LayerId, FrameIndex)> = HashSet::new();
        for (src, dest) in &moves {
            affected_set.insert((src.layer_id, src.frame));
            affected_set.insert((dest.layer_id, dest.frame));
        }
        let affected: Vec<(LayerId, FrameIndex)> = affected_set.into_iter().collect();

        // Snapshot old state for all affected cells.
        let old_snaps: Vec<(LayerId, FrameIndex, Option<CelSnapshot>)> = affected.iter()
            .map(|&(lid, f)| (lid, f, self.sprite.snapshot_cel(lid, f)))
            .collect();

        // Read all source cel data before modifying anything.
        let source_data: Vec<(CelCoord, CelCoord, Option<CelSnapshot>)> = moves.iter()
            .map(|(src, dest)| (*src, *dest, self.sprite.snapshot_cel(src.layer_id, src.frame)))
            .collect();

        // If not duplicating, clear source cels first (to avoid overwrite issues when
        // source and dest overlap). We do this by collecting all source coords that
        // are NOT also destinations.
        if !duplicate {
            let dest_set: HashSet<(LayerId, FrameIndex)> = moves.iter()
                .map(|(_, d)| (d.layer_id, d.frame))
                .collect();
            for (src, _) in &moves {
                if !dest_set.contains(&(src.layer_id, src.frame)) {
                    // Clear to transparent.
                    let img = yoyopix_core::Image::new(
                        self.sprite.width(), self.sprite.height(), self.sprite.color_mode(),
                    );
                    let cel = yoyopix_core::Cel::new(src.frame, img);
                    self.sprite.set_cel(src.layer_id, src.frame, cel);
                }
            }
        }

        // Write source data to destinations.
        for (_, dest, snap_opt) in &source_data {
            if let Some(snap) = snap_opt {
                self.sprite.restore_cel_from_snapshot(dest.layer_id, dest.frame, snap);
            }
        }

        // Build undo changes: record old and new state for each affected cell.
        for (lid, f, old_snap) in old_snaps {
            let new_snap = self.sprite.snapshot_cel(lid, f);
            changes.push(CelChange {
                layer_id: lid,
                frame: f,
                old_data: old_snap,
                new_data: new_snap,
            });
        }

        // Push undo entry.
        self.push_undo(UndoEntry::Cel { changes, added_frames });

        // Update selection to the new positions.
        self.timeline_state.cel_selection.selected.clear();
        for (_, dest) in &moves {
            self.timeline_state.cel_selection.selected.insert(*dest);
        }
        if let Some((_, dest)) = moves.first() {
            self.timeline_state.cel_selection.anchor = Some(*dest);
        }

        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Delete (clear to transparent) the currently selected timeline cels.
    pub fn delete_timeline_cels(&mut self) {
        let sel = &self.timeline_state.cel_selection;
        if sel.is_empty() { return; }

        let coords: Vec<crate::panels::timeline::CelCoord> = sel.selected.iter().copied().collect();

        // Snapshot all selected cels for undo, then clear them.
        let mut changes: Vec<CelChange> = Vec::new();

        for &coord in &coords {
            let old_snap = self.sprite.snapshot_cel(coord.layer_id, coord.frame);

            // Replace with a transparent image.
            let img = yoyopix_core::Image::new(
                self.sprite.width(), self.sprite.height(), self.sprite.color_mode(),
            );
            let cel = yoyopix_core::Cel::new(coord.frame, img);
            self.sprite.set_cel(coord.layer_id, coord.frame, cel);

            let new_snap = self.sprite.snapshot_cel(coord.layer_id, coord.frame);
            changes.push(CelChange {
                layer_id: coord.layer_id,
                frame: coord.frame,
                old_data: old_snap,
                new_data: new_snap,
            });
        }

        // Push undo entry.
        self.push_undo(UndoEntry::Cel { changes, added_frames: 0 });

        // Clear selection after delete.
        self.timeline_state.cel_selection.clear();

        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Link the currently selected timeline cels (share same image per layer).
    pub fn link_timeline_cels(&mut self) {
        use std::collections::HashMap;

        let sel = &self.timeline_state.cel_selection;
        if sel.is_empty() { return; }

        // Group selected coords by layer_id.
        let mut by_layer: HashMap<LayerId, Vec<FrameIndex>> = HashMap::new();
        for coord in &sel.selected {
            by_layer.entry(coord.layer_id).or_default().push(coord.frame);
        }

        let mut groups: Vec<LinkUndoGroup> = Vec::new();

        for (layer_id, mut frames) in by_layer {
            if frames.len() < 2 { continue; }
            // Only operate on image layers.
            if !matches!(self.sprite.get_layer(layer_id), Some(yoyopix_core::Layer::Image(_))) {
                continue;
            }
            frames.sort_unstable();

            // Find the source frame (leftmost non-empty).
            let source_frame = match frames.iter().find(|&&f| {
                self.sprite.get_cel(layer_id, f)
                    .map(|c| !c.image.read().unwrap().is_empty())
                    .unwrap_or(false)
            }) {
                Some(&f) => f,
                None => continue, // all empty, skip
            };

            // Snapshot old cels.
            let frame_snapshots: Vec<(FrameIndex, Option<CelSnapshot>)> = frames.iter()
                .map(|&f| (f, self.sprite.snapshot_cel(layer_id, f)))
                .collect();

            // Perform the link.
            self.sprite.link_cels(layer_id, &frames);

            groups.push(LinkUndoGroup { layer_id, _source_frame: source_frame, frame_snapshots });
        }

        if groups.is_empty() { return; }

        self.push_undo(UndoEntry::LinkCels { groups });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Unlink the currently selected linked cels (deep-clone to independent images).
    pub fn unlink_timeline_cels(&mut self) {
        let sel = &self.timeline_state.cel_selection;
        if sel.is_empty() { return; }

        let coords: Vec<crate::panels::timeline::CelCoord> = sel.selected.iter().copied().collect();
        let mut entries: Vec<UnlinkUndoEntry> = Vec::new();

        for coord in &coords {
            if !self.sprite.is_cel_linked(coord.layer_id, coord.frame) {
                continue;
            }
            let linked_group = self.sprite.linked_group_frames(coord.layer_id, coord.frame);
            self.sprite.unlink_cel(coord.layer_id, coord.frame);
            entries.push(UnlinkUndoEntry {
                layer_id: coord.layer_id,
                frame: coord.frame,
                linked_group,
            });
        }

        if entries.is_empty() { return; }

        self.push_undo(UndoEntry::UnlinkCels { entries });
        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Copy the currently selected timeline cels to the cel clipboard.
    pub fn copy_timeline_cels(&mut self) {
        let sel = &self.timeline_state.cel_selection;
        if sel.is_empty() { return; }

        let children = self.sprite.root_children();
        let visible_layers: Vec<LayerId> = children.iter().rev().copied().collect();

        // Find bounding box of selection in (layer_index, frame) space.
        let mut min_li = usize::MAX;
        let mut min_f = FrameIndex::MAX;
        let mut max_li = 0usize;
        let mut max_f: FrameIndex = 0;

        for coord in &sel.selected {
            if let Some(li) = visible_layers.iter().position(|&id| id == coord.layer_id) {
                min_li = min_li.min(li);
                max_li = max_li.max(li);
            }
            min_f = min_f.min(coord.frame);
            max_f = max_f.max(coord.frame);
        }

        if min_li > max_li { return; }

        let mut entries = Vec::new();
        for coord in &sel.selected {
            if let Some(li) = visible_layers.iter().position(|&id| id == coord.layer_id) {
                if let Some(snap) = self.sprite.snapshot_cel(coord.layer_id, coord.frame) {
                    entries.push((li - min_li, coord.frame - min_f, snap));
                }
            }
        }

        let shape = (max_li - min_li + 1, max_f - min_f + 1);
        self.cel_clipboard = Some(CelClipboard { entries, shape });

        // Store copied coords for dashed-border visual feedback in timeline.
        self.timeline_state.copied_cel_coords = self.timeline_state.cel_selection.selected.clone();
    }

    /// Cut the currently selected timeline cels (copy + delete).
    pub fn cut_timeline_cels(&mut self) {
        self.copy_timeline_cels();
        self.delete_timeline_cels();
    }

    /// Paste timeline cels from the cel clipboard at the current active cel position.
    pub fn paste_timeline_cels(&mut self) {
        use crate::panels::timeline::CelCoord;

        let clipboard = match &self.cel_clipboard {
            Some(c) => c,
            None => return,
        };

        let children = self.sprite.root_children();
        let visible_layers: Vec<LayerId> = children.iter().rev().copied().collect();

        let anchor_lid = match self.sprite.active_layer_id() {
            Some(id) => id,
            None => return,
        };
        let anchor_li = match visible_layers.iter().position(|&id| id == anchor_lid) {
            Some(i) => i,
            None => return,
        };
        let anchor_f = self.sprite.active_frame();

        // Determine max destination frame to know if we need to auto-expand.
        let max_dest_frame = anchor_f + clipboard.shape.1.saturating_sub(1);
        let mut added_frames = 0u32;
        while max_dest_frame >= self.sprite.num_frames() + added_frames {
            self.sprite.add_frame();
            added_frames += 1;
        }

        // Collect all destination coords for undo snapshotting.
        let mut affected: HashSet<(LayerId, FrameIndex)> = HashSet::new();
        for &(rel_li, rel_f, _) in &clipboard.entries {
            let dest_li = anchor_li + rel_li;
            let dest_f = anchor_f + rel_f;
            if dest_li < visible_layers.len() {
                affected.insert((visible_layers[dest_li], dest_f));
            }
        }

        // Snapshot old state.
        let old_snaps: Vec<(LayerId, FrameIndex, Option<CelSnapshot>)> = affected.iter()
            .map(|&(lid, f)| (lid, f, self.sprite.snapshot_cel(lid, f)))
            .collect();

        // Write clipboard data to destinations.
        let mut pasted_coords = Vec::new();
        for (rel_li, rel_f, snap) in &clipboard.entries {
            let dest_li = anchor_li + rel_li;
            let dest_f = anchor_f + rel_f;
            if dest_li < visible_layers.len() {
                let dest_lid = visible_layers[dest_li];
                self.sprite.restore_cel_from_snapshot(dest_lid, dest_f, snap);
                pasted_coords.push(CelCoord { layer_id: dest_lid, frame: dest_f });
            }
        }

        // Build undo changes.
        let mut changes: Vec<CelChange> = Vec::new();
        for (lid, f, old_snap) in old_snaps {
            let new_snap = self.sprite.snapshot_cel(lid, f);
            changes.push(CelChange {
                layer_id: lid,
                frame: f,
                old_data: old_snap,
                new_data: new_snap,
            });
        }

        self.push_undo(UndoEntry::Cel { changes, added_frames });

        // Update selection to pasted positions.
        self.timeline_state.cel_selection.selected.clear();
        for coord in &pasted_coords {
            self.timeline_state.cel_selection.selected.insert(*coord);
        }
        if let Some(first) = pasted_coords.first() {
            self.timeline_state.cel_selection.anchor = Some(*first);
        }

        // Clear clipboard visual feedback (dashed border) after paste.
        self.timeline_state.copied_cel_coords.clear();

        self.needs_recomposite = true;
        self.dirty = true;
    }

    // -----------------------------------------------------------------------
    // Text tool
    // -----------------------------------------------------------------------

    /// Begin text editing at the given canvas position.
    pub fn start_text(
        &mut self,
        x: i32,
        y: i32,
        font_name: &str,
        settings: &crate::font_manager::TextToolSettings,
    ) {
        let layer_id = match self.active_layer_id() {
            Some(id) => id,
            None => return,
        };
        let frame = self.active_frame();

        self.text_state = Some(TextToolState {
            text: String::new(),
            cursor_pos: 0,
            position_x: x,
            position_y: y,
            preview_image: None,
            preview_texture: None,
            preview_dirty: false,
            font_name: font_name.to_string(),
            font_size: settings.font_size,
            bold: settings.bold,
            italic: settings.italic,
            fill_mode: settings.fill_mode,
            stroke_width: settings.stroke_width,
            alignment: settings.alignment,
            letter_spacing: settings.letter_spacing,
            line_height_multiplier: settings.line_height_multiplier,
            anti_aliasing: settings.anti_aliasing,
            box_width: settings.box_width,
            vertical_align: settings.vertical_align,
            cursor_render_x: 0.0,
            cursor_render_y_top: 0.0,
            cursor_render_y_bottom: 16.0,
            dragging: false,
            drag_start_screen: None,
            drag_start_position: None,
            layer_id,
            frame,
            editing_text_layer: None,
        });

        self.needs_recomposite = true;
    }

    /// Enter text editing mode on an existing TextLayer.
    pub fn start_text_layer_edit(&mut self, text_layer_id: LayerId) {
        let (text, pos_x, pos_y, font_name, font_size, color, bold, italic,
             fill_mode, stroke_width, alignment, letter_spacing, line_height_multiplier,
             anti_aliasing, box_width, vertical_align) = {
            match self.sprite.get_layer(text_layer_id) {
                Some(Layer::Text(tl)) => (
                    tl.text.clone(), tl.position_x, tl.position_y,
                    tl.font_name.clone(), tl.font_size, tl.color,
                    tl.bold, tl.italic, tl.fill_mode, tl.stroke_width,
                    tl.alignment, tl.letter_spacing, tl.line_height_multiplier,
                    tl.anti_aliasing, tl.box_width, tl.vertical_align,
                ),
                _ => return,
            }
        };

        let frame = self.active_frame();

        // Drop any existing text editing state cleanly (frees GPU texture)
        if let Some(mut old_ts) = self.text_state.take() {
            old_ts.preview_texture = None; // explicitly release GPU texture before drop
        }

        // Clear the text layer's raster cache so compositor doesn't double-render
        if let Some(Layer::Text(ref mut tl)) = self.sprite.get_layer_mut(text_layer_id) {
            tl.cached_image = None;
        }

        self.sprite.set_active_layer(text_layer_id);

        let cursor_end = text.len();
        self.text_state = Some(TextToolState {
            text,
            cursor_pos: cursor_end, // cursor at end of existing text
            position_x: pos_x,
            position_y: pos_y,
            preview_image: None,
            preview_texture: None,
            preview_dirty: false,
            font_name,
            font_size,
            bold,
            italic,
            fill_mode,
            stroke_width,
            alignment,
            letter_spacing,
            line_height_multiplier,
            anti_aliasing,
            box_width,
            vertical_align,
            cursor_render_x: 0.0,
            cursor_render_y_top: 0.0,
            cursor_render_y_bottom: 16.0,
            dragging: false,
            drag_start_screen: None,
            drag_start_position: None,
            layer_id: text_layer_id,
            frame,
            editing_text_layer: Some(text_layer_id),
        });

        self.needs_recomposite = true;
    }

    /// Commit (confirm) text: update the TextLayer or create a new one.
    pub fn commit_text(&mut self, fg_color: Rgba) {
        let mut ts = match self.text_state.take() {
            Some(ts) => ts,
            None => return,
        };
        // Release GPU texture before we consume the state
        ts.preview_texture = None;

        // Skip if empty text
        if ts.text.is_empty() {
            // If we were editing an existing text layer, restore its cache
            // (it was cleared when we started editing)
            self.needs_recomposite = true;
            return;
        }

        if let Some(text_layer_id) = ts.editing_text_layer {
            // Snapshot old state for undo
            let old_layer = self.sprite.get_layer(text_layer_id).cloned();

            // Update existing TextLayer from editing state
            if let Some(Layer::Text(ref mut tl)) = self.sprite.get_layer_mut(text_layer_id) {
                tl.text = ts.text;
                tl.position_x = ts.position_x;
                tl.position_y = ts.position_y;
                tl.font_name = ts.font_name;
                tl.font_size = ts.font_size;
                tl.color = fg_color;
                tl.bold = ts.bold;
                tl.italic = ts.italic;
                tl.fill_mode = ts.fill_mode;
                tl.stroke_width = ts.stroke_width;
                tl.alignment = ts.alignment;
                tl.letter_spacing = ts.letter_spacing;
                tl.line_height_multiplier = ts.line_height_multiplier;
                tl.anti_aliasing = ts.anti_aliasing;
                tl.box_width = ts.box_width;
                tl.vertical_align = ts.vertical_align;
                // Use the preview if available, otherwise invalidate to trigger re-raster
                if ts.preview_image.is_some() {
                    tl.cached_image = ts.preview_image;
                } else {
                    tl.invalidate_cache();
                }
                // Auto-name from text content
                let auto_name = if tl.text.len() > 20 {
                    let end = tl.text.char_indices().nth(20).map_or(tl.text.len(), |(i, _)| i);
                    format!("{}...", &tl.text[..end])
                } else {
                    tl.text.clone()
                };
                tl.common.name = auto_name;
            }

            // Record undo
            if let (Some(old), Some(new)) = (old_layer, self.sprite.get_layer(text_layer_id).cloned()) {
                self.push_undo(UndoEntry::TextEdit {
                    layer_id: text_layer_id,
                    old_layer: old,
                    new_layer: new,
                });
            }
        } else {
            // Create a new TextLayer
            let auto_name = if ts.text.len() > 20 {
                let end = ts.text.char_indices().nth(20).map_or(ts.text.len(), |(i, _)| i);
                format!("{}...", &ts.text[..end])
            } else {
                ts.text.clone()
            };
            let new_id = self.sprite.add_text_layer(&auto_name, ts.position_x, ts.position_y);
            if let Some(Layer::Text(ref mut tl)) = self.sprite.get_layer_mut(new_id) {
                tl.text = ts.text;
                tl.font_name = ts.font_name;
                tl.font_size = ts.font_size;
                tl.color = fg_color;
                tl.bold = ts.bold;
                tl.italic = ts.italic;
                tl.fill_mode = ts.fill_mode;
                tl.stroke_width = ts.stroke_width;
                tl.alignment = ts.alignment;
                tl.letter_spacing = ts.letter_spacing;
                tl.line_height_multiplier = ts.line_height_multiplier;
                tl.anti_aliasing = ts.anti_aliasing;
                tl.box_width = ts.box_width;
                tl.vertical_align = ts.vertical_align;
                tl.cached_image = ts.preview_image;
            }
        }

        self.needs_recomposite = true;
        self.dirty = true;
    }

    /// Cancel text editing without committing.
    pub fn cancel_text(&mut self) {
        // Release GPU texture before dropping
        if let Some(ref mut ts) = self.text_state {
            ts.preview_texture = None;
        }
        self.text_state = None;
        self.needs_recomposite = true;
    }

    /// Ensure all visible text layers have their raster caches populated.
    /// Called before compositing when `needs_recomposite` is true.
    pub fn populate_text_layer_caches(&mut self, font_manager: &crate::font_manager::FontManager) {
        let layer_ids: Vec<LayerId> = self.sprite.layer_order();
        for lid in layer_ids {
            let needs_raster = if let Some(Layer::Text(tl)) = self.sprite.get_layer(lid) {
                tl.cached_image.is_none() && !tl.text.is_empty() && tl.common.visible
            } else {
                false
            };
            if !needs_raster { continue; }

            // Extract data needed for rasterization
            let (text, font_name, font_data_opt, font_size, color, fill_mode, stroke_width,
                 bold, italic, alignment, letter_spacing, lh_mult, aa, box_w, v_align, rotation_deg) = {
                if let Some(Layer::Text(tl)) = self.sprite.get_layer(lid) {
                    (tl.text.clone(), tl.font_name.clone(), tl.font_data.clone(),
                     tl.font_size, tl.color, tl.fill_mode, tl.stroke_width,
                     tl.bold, tl.italic, tl.alignment, tl.letter_spacing,
                     tl.line_height_multiplier, tl.anti_aliasing, tl.box_width, tl.vertical_align,
                     tl.rotation_deg)
                } else { continue; }
            };

            // Resolve font data: try by name from font_manager, fall back to embedded
            let resolved_data = font_manager.fonts.iter()
                .find(|f| f.name == font_name)
                .map(|f| f.data.clone())
                .or(font_data_opt);

            if let Some(data) = resolved_data {
                let mut img = crate::font_manager::rasterize_text(
                    &data, &text, font_size, color,
                    fill_mode, stroke_width, bold, italic,
                    alignment, letter_spacing, lh_mult, aa,
                    box_w, v_align,
                );

                // Apply rotation if non-zero
                if rotation_deg.abs() > 0.01 {
                    if let Some(ref src_img) = img {
                        let w = src_img.width();
                        let h = src_img.height();
                        let angle_rad = rotation_deg.to_radians();
                        // Compute rotated bounding box
                        let cos_a = angle_rad.cos().abs();
                        let sin_a = angle_rad.sin().abs();
                        let rot_w = (w as f32 * cos_a + h as f32 * sin_a).ceil() as u32;
                        let rot_h = (w as f32 * sin_a + h as f32 * cos_a).ceil() as u32;
                        let mut rotated = Image::new(rot_w, rot_h, ColorMode::Rgba);
                        // Center of source and destination
                        let cx_src = w as f32 / 2.0;
                        let cy_src = h as f32 / 2.0;
                        let cx_dst = rot_w as f32 / 2.0;
                        let cy_dst = rot_h as f32 / 2.0;
                        let cos_neg = (-angle_rad).cos();
                        let sin_neg = (-angle_rad).sin();
                        // Inverse-transform each destination pixel to find source pixel
                        for dy in 0..rot_h {
                            for dx in 0..rot_w {
                                let rx = dx as f32 - cx_dst;
                                let ry = dy as f32 - cy_dst;
                                let sx = rx * cos_neg - ry * sin_neg + cx_src;
                                let sy = rx * sin_neg + ry * cos_neg + cy_src;
                                let sxi = sx.floor() as i32;
                                let syi = sy.floor() as i32;
                                if sxi >= 0 && syi >= 0 && (sxi as u32) < w && (syi as u32) < h {
                                    let pixel = src_img.get_pixel_rgba(sxi as u32, syi as u32);
                                    if pixel.a > 0 {
                                        rotated.set_pixel_rgba(dx, dy, pixel);
                                    }
                                }
                            }
                        }
                        img = Some(rotated);
                    }
                }

                if let Some(Layer::Text(ref mut tl)) = self.sprite.get_layer_mut(lid) {
                    tl.cached_image = img;
                }
            }
        }
    }
}

/// Alpha-over compositing: place `src` on top of `dst` (straight alpha).
fn alpha_over(src: Rgba, dst: Rgba) -> Rgba {
    if src.a == 0 {
        return dst;
    }
    if src.a == 255 || dst.a == 0 {
        return src;
    }

    let sa = src.a as u32;
    let da = dst.a as u32;
    let out_a = sa + da * (255 - sa) / 255;
    if out_a == 0 {
        return Rgba::TRANSPARENT;
    }
    let r = (src.r as u32 * sa + dst.r as u32 * da * (255 - sa) / 255) / out_a;
    let g = (src.g as u32 * sa + dst.g as u32 * da * (255 - sa) / 255) / out_a;
    let b = (src.b as u32 * sa + dst.b as u32 * da * (255 - sa) / 255) / out_a;
    Rgba::new(r as u8, g as u8, b as u8, out_a as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paste_while_transform_active_has_pixels() {
        // Create a 16x16 document
        let mut doc = Document::new(DocId(1), "test".to_string(),
            Sprite::new(16, 16, ColorMode::Rgba));

        // Add an editable layer (default Background layer is locked)
        let layer_id = doc.sprite.add_image_layer("Layer 1");
        doc.sprite.set_active_layer(layer_id);
        let frame = doc.active_frame();
        doc.sprite.ensure_cel(layer_id, frame);
        {
            let cel = doc.sprite.get_cel(layer_id, frame).unwrap();
            let mut img = cel.image.write().unwrap();
            for y in 4..=5 {
                for x in 4..=5 {
                    img.set_pixel_rgba(x, y, Rgba::new(255, 0, 0, 255));
                }
            }
        }

        // Make a selection around (4,4)-(5,5)
        let mut sel = Selection::new(16, 16);
        sel.select_rect(4, 4, 5, 5);
        doc.selection = Some(sel);

        // Copy (returns clipboard instead of storing on doc)
        let clipboard = doc.do_copy();
        assert!(clipboard.is_some(), "clipboard should have content after copy");
        let clipboard = clipboard.unwrap();

        // First paste — enters transform mode
        doc.do_paste(&clipboard);
        assert!(doc.transform.is_some(), "first paste should create transform");
        {
            let ts = doc.transform.as_ref().unwrap();
            assert_eq!(ts.floating_image.width(), 2, "floating image should be 2px wide");
            assert_eq!(ts.floating_image.height(), 2, "floating image should be 2px tall");
            let px = ts.floating_image.get_pixel_rgba(0, 0);
            assert!(px.a > 0, "first paste: floating image pixel (0,0) should be non-transparent, got a={}", px.a);
        }

        // Verify clipboard still intact before second paste
        {
            let px = clipboard.image.get_pixel_rgba(0, 0);
            assert!(px.a > 0, "clipboard should still have pixels before second paste, got a={}", px.a);
        }

        // Second paste — while already in transform mode
        // This should: confirm first transform (composite to canvas), then create new transform
        doc.do_paste(&clipboard);
        assert!(doc.transform.is_some(), "second paste should create new transform");

        // Verify the CONFIRMED first paste wrote pixels to the canvas
        {
            let cel = doc.sprite.get_cel(layer_id, frame).unwrap();
            let img = cel.image.read().unwrap();
            // The first paste was centered at (dest_w - src_w)/2 = (16-2)/2 = 7
            let confirmed_px = img.get_pixel_rgba(7, 7);
            assert!(confirmed_px.a > 0,
                "first paste should have been confirmed to canvas at (7,7), got a={}", confirmed_px.a);
        }

        // Verify the second paste's floating image has pixels
        {
            let ts = doc.transform.as_ref().unwrap();
            assert_eq!(ts.floating_image.width(), 2, "second paste floating image should be 2px wide");
            assert_eq!(ts.floating_image.height(), 2, "second paste floating image should be 2px tall");
            let px = ts.floating_image.get_pixel_rgba(0, 0);
            assert!(px.a > 0, "second paste: floating image pixel (0,0) should be non-transparent, got a={}", px.a);
            assert_eq!(px.r, 255, "second paste: pixel should be red");

            // Verify all 4 pixels in the 2x2 floating image
            for fy in 0..2u32 {
                for fx in 0..2u32 {
                    let p = ts.floating_image.get_pixel_rgba(fx, fy);
                    assert!(p.a > 0, "second paste: pixel ({},{}) should be non-transparent", fx, fy);
                }
            }

            // Verify the mask allows all pixels
            for fy in 0..2u32 {
                for fx in 0..2u32 {
                    assert!(ts.floating_mask.is_selected(fx, fy),
                        "second paste: mask should select pixel ({},{})", fx, fy);
                }
            }
        }

        // Verify clipboard is still intact after second paste
        {
            let px = clipboard.image.get_pixel_rgba(0, 0);
            assert!(px.a > 0, "clipboard should still have pixels after second paste");
        }
    }

    #[test]
    fn test_paste_third_time_while_transform() {
        // Triple-paste: verify the pattern holds for 3+ pastes
        let mut doc = Document::new(DocId(2), "test3".to_string(),
            Sprite::new(16, 16, ColorMode::Rgba));
        let layer_id = doc.sprite.add_image_layer("Layer 1");
        doc.sprite.set_active_layer(layer_id);
        let frame = doc.active_frame();
        doc.sprite.ensure_cel(layer_id, frame);
        {
            let cel = doc.sprite.get_cel(layer_id, frame).unwrap();
            let mut img = cel.image.write().unwrap();
            for y in 2..=4 {
                for x in 2..=4 {
                    img.set_pixel_rgba(x, y, Rgba::new(0, 255, 0, 255));
                }
            }
        }
        let mut sel = Selection::new(16, 16);
        sel.select_rect(2, 2, 4, 4);
        doc.selection = Some(sel);
        let clipboard = doc.do_copy().unwrap();

        // Three consecutive pastes
        doc.do_paste(&clipboard); // 1st
        doc.do_paste(&clipboard); // 2nd (confirms 1st)
        doc.do_paste(&clipboard); // 3rd (confirms 2nd)

        assert!(doc.transform.is_some(), "should still have transform after 3rd paste");
        let ts = doc.transform.as_ref().unwrap();
        let px = ts.floating_image.get_pixel_rgba(0, 0);
        assert_eq!(px.g, 255, "3rd paste floating image should have green pixels");
        assert!(px.a > 0, "3rd paste should have non-transparent pixels");
    }

    #[test]
    fn test_enter_transform_lifts_pixels() {
        // Simulate: draw pixels, create selection, click inside selection to enter transform
        let mut doc = Document::new(DocId(10), "test_enter".to_string(),
            Sprite::new(16, 16, ColorMode::Rgba));
        let layer_id = doc.sprite.add_image_layer("Layer 1");
        doc.sprite.set_active_layer(layer_id);
        let frame = doc.active_frame();
        doc.sprite.ensure_cel(layer_id, frame);

        let red = Rgba::new(255, 0, 0, 255);
        // Draw a 3x3 red block at (5,5)-(7,7)
        {
            let cel = doc.sprite.get_cel(layer_id, frame).unwrap();
            let mut img = cel.image.write().unwrap();
            for y in 5..=7 {
                for x in 5..=7 {
                    img.set_pixel_rgba(x, y, red);
                }
            }
        }

        // Create a rect selection covering the block
        let mut sel = Selection::new(16, 16);
        sel.select_rect(5, 5, 7, 7);
        doc.selection = Some(sel);

        // Enter transform (simulates clicking inside selection)
        doc.enter_transform();

        // Verify transform was created
        assert!(doc.transform.is_some(), "enter_transform should create TransformState");

        let ts = doc.transform.as_ref().unwrap();

        // Verify floating image dimensions
        assert_eq!(ts.floating_image.width(), 3, "floating image width");
        assert_eq!(ts.floating_image.height(), 3, "floating image height");

        // Verify floating image has the red pixels
        for fy in 0..3u32 {
            for fx in 0..3u32 {
                let p = ts.floating_image.get_pixel_rgba(fx, fy);
                assert_eq!(p, red, "floating pixel ({},{}) should be red", fx, fy);
            }
        }

        // Verify floating mask allows all pixels
        for fy in 0..3u32 {
            for fx in 0..3u32 {
                assert!(ts.floating_mask.is_selected(fx, fy),
                    "mask should select pixel ({},{})", fx, fy);
            }
        }

        // Verify original pixels were cleared from canvas
        {
            let cel = doc.sprite.get_cel(layer_id, frame).unwrap();
            let img = cel.image.read().unwrap();
            for y in 5..=7 {
                for x in 5..=7 {
                    let p = img.get_pixel_rgba(x, y);
                    assert_eq!(p.a, 0, "canvas pixel ({},{}) should be transparent after lift", x, y);
                }
            }
        }

        // Verify ExtraCel renders the floating pixels back
        let extra = yoyopix_core::render_transformed(
            &ts.floating_image, &ts.floating_mask, &ts.current_transform,
            16, 16, ts.use_rotsprite,
        );
        assert!(extra.is_some(), "render_transformed should produce ExtraCel");
        let extra = extra.unwrap();
        assert_eq!(extra.x, 5, "ExtraCel x");
        assert_eq!(extra.y, 5, "ExtraCel y");
        assert_eq!(extra.image.width(), 3, "ExtraCel width");
        assert_eq!(extra.image.height(), 3, "ExtraCel height");

        // Verify ExtraCel pixels are red
        for ey in 0..3u32 {
            for ex in 0..3u32 {
                let p = extra.image.get_pixel_rgba(ex, ey);
                assert_eq!(p, red, "ExtraCel pixel ({},{}) should be red", ex, ey);
            }
        }
    }
}
