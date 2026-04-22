#![allow(dead_code)] // These structs will be used as handlers are extracted

use egui;
use yoyopix_core::{Rgba, Sprite, FrameIndex, LayerId, Selection};
use yoyopix_tools::ToolLoop;
use crate::panels::toolbar::{ActiveTool, BrushShape, SymmetryMode, SelectionMode, GradientShape, DitherPattern};
use crate::document::TransformState;
use super::{CanvasViewState, DisplayGeometry};

/// Immutable context for a single frame of canvas interaction.
pub(crate) struct CanvasContext<'a> {
    pub ctx: &'a egui::Context,
    pub response: &'a egui::Response,
    pub panel_rect: egui::Rect,
    pub geom: &'a DisplayGeometry,
    pub sprite: &'a Sprite,
    pub active_tool: ActiveTool,
    pub active_layer_id: Option<LayerId>,
    pub current_frame: FrameIndex,
    pub fg_color: Rgba,
    pub bg_color: Rgba,
    pub symmetry: SymmetryMode,
    pub selection: Option<&'a Selection>,
    pub alt_eyedropper: bool,
    pub brush_size: u32,
    pub brush_shape: BrushShape,
    pub gradient_shape: GradientShape,
    pub dither_pattern: DitherPattern,
    pub primary_tile: usize,
    pub secondary_tile: usize,
    pub show_tileset_sidebar: bool,
}

/// Mutable state that mode handlers can modify.
pub(crate) struct CanvasMut<'a> {
    pub view: &'a mut CanvasViewState,
    pub tool_loop: &'a mut Option<ToolLoop>,
    pub tool_loops_mirror: &'a mut Vec<ToolLoop>,
    pub bg_tool_loop: &'a mut Option<ToolLoop>,
    pub bg_tool_loops_mirror: &'a mut Vec<ToolLoop>,
    pub transform: &'a mut Option<TransformState>,
    pub text_state: &'a mut Option<crate::document::TextToolState>,
    pub needs_recomposite: &'a mut bool,
    pub stroke_finished: &'a mut bool,
    pub bg_stroke_finished: &'a mut bool,
    pub selection_mode: &'a mut SelectionMode,
    pub tilemap_scratch: &'a mut Option<yoyopix_core::Image>,
}
