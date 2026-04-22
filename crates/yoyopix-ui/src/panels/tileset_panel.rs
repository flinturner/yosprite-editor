use egui;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use yoyopix_core::{Sprite, Layer};

/// Actions the tileset panel can request from the app.
pub enum TilesetAction {
    SelectTilePrimary(usize),
    SelectTileSecondary(usize),
    AddTile,
    RemoveTile(usize),
    RemoveMultipleTiles(Vec<usize>),
}

/// Persistent state for the tileset panel.
#[derive(Default)]
pub struct TilesetPanelState {
    /// Multi-selected tile indices (for bulk operations like delete).
    pub selected_tiles: Vec<usize>,
    /// Tile texture cache: maps (TilesetId.0, tile_index) to a TextureHandle.
    pub tile_textures: HashMap<(u64, usize), egui::TextureHandle>,
    /// Hash of each tile's pixel data, used to detect when textures need refresh.
    tile_data_hashes: HashMap<(u64, usize), u64>,
}

impl TilesetPanelState {
    /// Get or update a tile's cached texture. Returns the TextureId if available.
    pub fn get_tile_texture(
        &mut self,
        ctx: &egui::Context,
        tileset_id: u64,
        tile_idx: usize,
        tile_data: &[u8],
        tile_w: u32,
        tile_h: u32,
    ) -> egui::TextureId {
        let key = (tileset_id, tile_idx);

        // Check if texture needs update via data hash
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        tile_data.hash(&mut hasher);
        let current_hash = hasher.finish();

        let needs_update = self.tile_data_hashes.get(&key) != Some(&current_hash);

        if needs_update || !self.tile_textures.contains_key(&key) {
            let pixel_count = (tile_w * tile_h) as usize;
            let mut pixels = Vec::with_capacity(pixel_count);
            for i in 0..pixel_count {
                let off = i * 4;
                if off + 3 < tile_data.len() {
                    pixels.push(egui::Color32::from_rgba_unmultiplied(
                        tile_data[off], tile_data[off + 1],
                        tile_data[off + 2], tile_data[off + 3],
                    ));
                } else {
                    pixels.push(egui::Color32::TRANSPARENT);
                }
            }
            let color_image = egui::ColorImage {
                size: [tile_w as usize, tile_h as usize],
                source_size: egui::vec2(tile_w as f32, tile_h as f32),
                pixels,
            };
            let tex_name = format!("tile_{}_{}", tileset_id, tile_idx);
            let texture = ctx.load_texture(tex_name, color_image, egui::TextureOptions::NEAREST);
            self.tile_textures.insert(key, texture);
            self.tile_data_hashes.insert(key, current_hash);
        }

        self.tile_textures[&key].id()
    }

    /// Remove cached textures for tiles that no longer exist.
    pub fn prune_textures(&mut self, tileset_id: u64, tile_count: usize) {
        self.tile_textures.retain(|&(ts_id, idx), _| ts_id != tileset_id || idx < tile_count);
        self.tile_data_hashes.retain(|&(ts_id, idx), _| ts_id != tileset_id || idx < tile_count);
    }
}

/// Draw the tileset panel. Returns an optional action.
pub fn tileset_panel(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    sprite: &Sprite,
    primary_tile: &mut usize,
    secondary_tile: &mut usize,
    state: &mut TilesetPanelState,
) -> Option<TilesetAction> {
    let mut action: Option<TilesetAction> = None;

    // Check if the active layer is a tilemap layer.
    let active_id = match sprite.active_layer_id() {
        Some(id) => id,
        None => {
            ui.label("No tilemap layer selected");
            return None;
        }
    };

    let layer = match sprite.get_layer(active_id) {
        Some(l) => l,
        None => {
            ui.label("No tilemap layer selected");
            return None;
        }
    };

    let tilemap = match layer {
        Layer::Tilemap(tm) => tm,
        _ => {
            ui.label("Select a tilemap layer to see tiles.");
            return None;
        }
    };

    let tileset_id = tilemap.tileset_id;

    let tileset = match sprite.get_tileset(tileset_id) {
        Some(ts) => ts,
        None => {
            ui.colored_label(egui::Color32::RED, "Tileset not found!");
            return None;
        }
    };

    let tile_w = tileset.tile_width;
    let tile_h = tileset.tile_height;
    let tile_count = tileset.tile_count();
    let ts_id_val = tileset_id.0;

    // Prune stale texture cache entries
    state.prune_textures(ts_id_val, tile_count);

    // Tile dimensions info + add/remove buttons
    ui.horizontal(|ui: &mut egui::Ui| {
        ui.label(format!("{}x{} | {}", tile_w, tile_h, tile_count));

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_remove = *primary_tile > 0 && *primary_tile < tile_count;
            if ui.add_enabled(can_remove, egui::Button::new("\u{2212}").min_size(egui::vec2(20.0, 18.0)))
                .on_hover_text(if can_remove { format!("Remove tile {}", *primary_tile) } else { "Cannot remove tile 0".to_string() })
                .clicked()
            {
                action = Some(TilesetAction::RemoveTile(*primary_tile));
            }
            if ui.button("+").on_hover_text("Add empty tile").clicked() {
                action = Some(TilesetAction::AddTile);
            }
        });
    });

    // Scale tiles for display
    let display_size = 32.0_f32.max((tile_w.max(tile_h) as f32).min(64.0));
    let display_w = display_size;
    let display_h = display_size * (tile_h as f32 / tile_w as f32);

    // Calculate columns
    let avail_width = ui.available_width();
    let spacing = ui.spacing().item_spacing.x;
    let cols = ((avail_width + spacing) / (display_w + spacing))
        .floor()
        .max(1.0) as usize;

    // Tile grid
    egui::ScrollArea::vertical()
        .id_salt("tileset_tile_grid")
        .auto_shrink([false, true])
        .max_height(150.0)
        .drag_to_scroll(false)
        .show(ui, |ui: &mut egui::Ui| {
            let mut idx = 0;
            while idx < tile_count {
                ui.horizontal(|ui: &mut egui::Ui| {
                    for _ in 0..cols {
                        if idx >= tile_count {
                            break;
                        }

                        let this_idx = idx;
                        let tile_image = tileset.get_tile(this_idx);

                        let (rect, response) = ui.allocate_exact_size(
                            egui::vec2(display_w, display_h),
                            egui::Sense::click(),
                        );

                        // Click handling: left-click = primary / multi-select, right-click = secondary
                        if response.clicked() {
                            let modifiers = ui.input(|i| i.modifiers);
                            if modifiers.ctrl || modifiers.command {
                                // Toggle in multi-selection
                                if let Some(pos) = state.selected_tiles.iter().position(|&t| t == this_idx) {
                                    state.selected_tiles.remove(pos);
                                } else {
                                    state.selected_tiles.push(this_idx);
                                }
                            } else if modifiers.shift && !state.selected_tiles.is_empty() {
                                // Range select
                                let anchor = *state.selected_tiles.last().unwrap_or(&0);
                                let start = anchor.min(this_idx);
                                let end = anchor.max(this_idx);
                                state.selected_tiles.clear();
                                for i in start..=end {
                                    if i < tile_count {
                                        state.selected_tiles.push(i);
                                    }
                                }
                            } else {
                                // Plain left click: set primary tile, clear multi-selection
                                state.selected_tiles.clear();
                                *primary_tile = this_idx;
                                action = Some(TilesetAction::SelectTilePrimary(this_idx));
                            }
                        }

                        if response.secondary_clicked() {
                            *secondary_tile = this_idx;
                            action = Some(TilesetAction::SelectTileSecondary(this_idx));
                        }

                        // Render tile
                        if ui.is_rect_visible(rect) {
                            let painter = ui.painter_at(rect);

                            // Checkerboard background
                            let check_size = 4.0;
                            let cols_check = (display_w / check_size).ceil() as usize;
                            let rows_check = (display_h / check_size).ceil() as usize;
                            for cy in 0..rows_check {
                                for cx in 0..cols_check {
                                    let dark = (cx + cy) % 2 == 0;
                                    let col = if dark {
                                        egui::Color32::from_gray(180)
                                    } else {
                                        egui::Color32::from_gray(220)
                                    };
                                    let check_rect = egui::Rect::from_min_size(
                                        rect.min + egui::vec2(
                                            cx as f32 * check_size,
                                            cy as f32 * check_size,
                                        ),
                                        egui::vec2(check_size, check_size),
                                    )
                                    .intersect(rect);
                                    painter.rect_filled(check_rect, 0.0, col);
                                }
                            }

                            // Draw tile via cached texture
                            if let Some(img) = tile_image {
                                let tex_id = state.get_tile_texture(
                                    ctx, ts_id_val, this_idx, img.data(), tile_w, tile_h,
                                );
                                let uv = egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                );
                                painter.image(tex_id, rect, uv, egui::Color32::WHITE);
                            }

                            // Selection highlight — use unclipped painter so strokes aren't cut off
                            let is_primary = *primary_tile == this_idx;
                            let is_secondary = *secondary_tile == this_idx;
                            let is_multi_selected = state.selected_tiles.contains(&this_idx);

                            // Tinted overlay for multi-selected tiles
                            if is_multi_selected {
                                ui.painter().rect_filled(
                                    rect,
                                    0.0,
                                    egui::Color32::from_rgba_unmultiplied(255, 165, 0, 80),
                                );
                            }

                            let stroke_color = if is_primary {
                                egui::Color32::YELLOW
                            } else if is_secondary {
                                egui::Color32::from_rgb(100, 180, 255)
                            } else if is_multi_selected {
                                egui::Color32::from_rgb(255, 165, 0)
                            } else {
                                ui.visuals().widgets.noninteractive.bg_stroke.color
                            };
                            let stroke_width = if is_primary || is_secondary || is_multi_selected {
                                2.0
                            } else {
                                1.0
                            };
                            ui.painter().rect_stroke(
                                rect,
                                0.0,
                                egui::Stroke::new(stroke_width, stroke_color),
                                egui::StrokeKind::Outside,
                            );
                        }

                        let hover = if this_idx == *primary_tile && this_idx == *secondary_tile {
                            format!("Tile {} (L+R)", this_idx)
                        } else if this_idx == *primary_tile {
                            format!("Tile {} (L)", this_idx)
                        } else if this_idx == *secondary_tile {
                            format!("Tile {} (R)", this_idx)
                        } else {
                            format!("Tile {}", this_idx)
                        };
                        response.on_hover_text(hover);

                        idx += 1;
                    }
                });
            }
        });

    // Bulk delete UI (shown when multi-selection active)
    if !state.selected_tiles.is_empty() {
        ui.horizontal(|ui| {
            let deletable: Vec<usize> = state.selected_tiles.iter().copied().filter(|&t| t > 0).collect();
            let can_delete = !deletable.is_empty();
            if ui.add_enabled(can_delete, egui::Button::new("Delete Selected"))
                .on_hover_text(format!("{} selected (tile 0 protected)", state.selected_tiles.len()))
                .clicked()
            {
                let mut to_delete = deletable;
                to_delete.sort_unstable();
                to_delete.dedup();
                action = Some(TilesetAction::RemoveMultipleTiles(to_delete));
                state.selected_tiles.clear();
            }
            if ui.small_button("Clear").on_hover_text("Clear multi-selection").clicked() {
                state.selected_tiles.clear();
            }
        });
    }

    // Clamp primary/secondary tiles if out of range
    if *primary_tile >= tile_count && tile_count > 0 {
        *primary_tile = tile_count - 1;
    }
    if *secondary_tile >= tile_count && tile_count > 0 {
        *secondary_tile = tile_count - 1;
    }

    action
}
