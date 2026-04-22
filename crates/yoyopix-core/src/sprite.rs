use indexmap::IndexMap;
use crate::cel::{Cel, ImageRef};
use crate::color::ColorMode;
use crate::image::Image;
use crate::layer::{GroupLayer, ImageLayer, Layer, LayerCommon, ReferenceLayer, TextLayer, TilemapLayer};
use crate::palette::Palette;
use crate::tag::{Tag, TagId};
use crate::tileset::{Tileset, TilesetId};
use crate::types::{FrameIndex, LayerId, Point};

/// Snapshot of a cel's image data (for undo / clipboard).
#[derive(Clone, Debug)]
pub struct CelSnapshot {
    pub image_data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub color_mode: ColorMode,
    pub position: Point,
    pub opacity: u8,
}

/// Per-frame metadata
#[derive(Clone, Debug)]
pub struct FrameData {
    pub duration_ms: u32,
}

impl Default for FrameData {
    fn default() -> Self {
        Self { duration_ms: 100 }
    }
}

/// Top-level sprite container. This is the document model.
#[derive(Clone, Debug)]
pub struct Sprite {
    width: u32,
    height: u32,
    color_mode: ColorMode,

    /// All layers stored flat, keyed by LayerId.
    layers: IndexMap<LayerId, Layer>,

    /// Root group that contains all top-level layers.
    root_group_id: LayerId,

    /// Currently active layer for editing.
    active_layer_id: Option<LayerId>,

    /// Frame metadata (durations). Length = number of frames.
    frames: Vec<FrameData>,

    /// Currently active frame for editing.
    active_frame: FrameIndex,

    /// Palette (single palette for now)
    palette: Palette,

    /// Animation tags (named frame ranges).
    tags: Vec<Tag>,

    /// Tilesets for tilemap layers.
    tilesets: Vec<Tileset>,
}

impl Sprite {
    /// Create a new sprite with a single empty frame and a single background layer.
    pub fn new(width: u32, height: u32, color_mode: ColorMode) -> Self {
        let mut layers = IndexMap::new();

        // Create root group
        let root_common = LayerCommon::new("Root");
        let root_id = root_common.id;
        let mut root = GroupLayer {
            common: root_common,
            children: Vec::new(),
            expanded: true,
        };

        // Create default background layer (locked by default) with a white cel at frame 0
        let mut bg_layer = ImageLayer::new("Background");
        bg_layer.common.editable = false;
        let bg_id = bg_layer.common.id;

        let bg_image = Image::new_with_color(width, height, crate::color::Rgba::WHITE);
        let cel = Cel::new(0, bg_image);
        bg_layer.cels.insert(0, cel);

        root.children.push(bg_id);
        layers.insert(root_id, Layer::Group(root));
        layers.insert(bg_id, Layer::Image(bg_layer));

        Self {
            width,
            height,
            color_mode,
            layers,
            root_group_id: root_id,
            active_layer_id: Some(bg_id),
            frames: vec![FrameData::default()],
            active_frame: 0,
            palette: Palette::default_256(),
            tags: Vec::new(),
            tilesets: Vec::new(),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn color_mode(&self) -> ColorMode {
        self.color_mode
    }

    pub fn num_frames(&self) -> u32 {
        self.frames.len() as u32
    }

    pub fn active_frame(&self) -> FrameIndex {
        self.active_frame
    }

    pub fn set_active_frame(&mut self, frame: FrameIndex) {
        if frame < self.num_frames() {
            self.active_frame = frame;
        }
    }

    pub fn frame_data(&self, frame: FrameIndex) -> Option<&FrameData> {
        self.frames.get(frame as usize)
    }

    pub fn frame_data_mut(&mut self, frame: FrameIndex) -> Option<&mut FrameData> {
        self.frames.get_mut(frame as usize)
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn palette_mut(&mut self) -> &mut Palette {
        &mut self.palette
    }

    // -- Tags --

    /// Get all animation tags.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// Replace all tags at once (used by undo/redo).
    pub fn set_tags(&mut self, tags: Vec<Tag>) {
        self.tags = tags;
    }

    /// Get a mutable reference to a tag by ID.
    pub fn get_tag_mut(&mut self, id: TagId) -> Option<&mut Tag> {
        self.tags.iter_mut().find(|t| t.id == id)
    }

    /// Add a new tag. Returns its ID.
    pub fn add_tag(&mut self, name: impl Into<String>, from_frame: FrameIndex, to_frame: FrameIndex) -> TagId {
        let tag = Tag::new(name, from_frame, to_frame);
        let id = tag.id;
        self.tags.push(tag);
        id
    }

    /// Remove a tag by ID. Returns true if removed.
    pub fn remove_tag(&mut self, id: TagId) -> bool {
        if let Some(pos) = self.tags.iter().position(|t| t.id == id) {
            self.tags.remove(pos);
            true
        } else {
            false
        }
    }

    /// Get tags that contain the given frame.
    pub fn tags_at_frame(&self, frame: FrameIndex) -> Vec<&Tag> {
        self.tags.iter().filter(|t| t.contains_frame(frame)).collect()
    }

    // -- Active layer --

    pub fn active_layer_id(&self) -> Option<LayerId> {
        self.active_layer_id
    }

    pub fn set_active_layer(&mut self, id: LayerId) {
        if self.layers.contains_key(&id) && id != self.root_group_id {
            self.active_layer_id = Some(id);
        }
    }

    // -- Layer access --

    pub fn get_layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.get(&id)
    }

    pub fn get_layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.get_mut(&id)
    }

    pub fn root_group_id(&self) -> LayerId {
        self.root_group_id
    }

    /// Return the direct children of the root group (top-level layers).
    pub fn root_children(&self) -> Vec<LayerId> {
        if let Some(Layer::Group(g)) = self.layers.get(&self.root_group_id) {
            g.children.clone()
        } else {
            Vec::new()
        }
    }

    /// Return layer IDs in rendering order (bottom to top), via DFS from root group.
    pub fn layer_order(&self) -> Vec<LayerId> {
        let mut order = Vec::new();
        self.collect_layer_order(self.root_group_id, &mut order);
        order
    }

    fn collect_layer_order(&self, group_id: LayerId, order: &mut Vec<LayerId>) {
        if let Some(Layer::Group(g)) = self.layers.get(&group_id) {
            for &child_id in &g.children {
                order.push(child_id);
                if let Some(Layer::Group(_)) = self.layers.get(&child_id) {
                    self.collect_layer_order(child_id, order);
                }
            }
        }
    }

    /// Get the first (and for now, only) image layer ID.
    pub fn first_image_layer_id(&self) -> Option<LayerId> {
        self.layer_order().into_iter().find(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        })
    }

    /// Count image layers (excludes root group and other groups)
    pub fn image_layer_count(&self) -> usize {
        self.layers.values().filter(|l| matches!(l, Layer::Image(_))).count()
    }

    // -- Layer management --

    /// Add a new empty image layer above the active layer.
    /// Returns the new layer's ID.
    pub fn add_image_layer(&mut self, name: impl Into<String>) -> LayerId {
        let mut new_layer = ImageLayer::new(name);
        let new_id = new_layer.common.id;

        // Create a transparent cel at every existing frame
        for frame_idx in 0..self.num_frames() {
            let image = Image::new(self.width, self.height, self.color_mode);
            let cel = Cel::new(frame_idx, image);
            new_layer.cels.insert(frame_idx, cel);
        }

        self.layers.insert(new_id, Layer::Image(new_layer));

        // Insert above active layer in root group
        if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
            if let Some(active_id) = self.active_layer_id {
                if let Some(pos) = root.children.iter().position(|&id| id == active_id) {
                    root.children.insert(pos + 1, new_id);
                } else {
                    root.children.push(new_id);
                }
            } else {
                root.children.push(new_id);
            }
        }

        self.active_layer_id = Some(new_id);
        new_id
    }

    /// Add a new empty group layer above the active layer.
    /// Returns the new layer's ID.
    pub fn add_group_layer(&mut self, name: impl Into<String>) -> LayerId {
        let common = LayerCommon::new(name);
        let new_id = common.id;
        let group = GroupLayer {
            common,
            children: Vec::new(),
            expanded: true,
        };

        self.layers.insert(new_id, Layer::Group(group));

        // Insert above active layer in root group
        if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
            if let Some(active_id) = self.active_layer_id {
                if let Some(pos) = root.children.iter().position(|&id| id == active_id) {
                    root.children.insert(pos + 1, new_id);
                } else {
                    root.children.push(new_id);
                }
            } else {
                root.children.push(new_id);
            }
        }

        new_id
    }

    /// Remove a layer by ID. Cannot remove the last image layer or locked layers.
    /// Returns true if the layer was removed.
    pub fn remove_layer(&mut self, id: LayerId) -> bool {
        // Don't remove root group
        if id == self.root_group_id {
            return false;
        }

        // Don't remove locked layers
        if let Some(layer) = self.layers.get(&id) {
            if !layer.common().editable {
                return false;
            }
        }

        // Don't remove the last image layer
        if matches!(self.layers.get(&id), Some(Layer::Image(_))) {
            if self.image_layer_count() <= 1 {
                return false;
            }
        }

        // Remove from parent group's children (works for any nesting level)
        self.remove_from_parent(id);

        // If removing a group, also remove its children recursively
        if let Some(Layer::Group(g)) = self.layers.get(&id) {
            let children = g.children.clone();
            for child_id in children {
                // Remove child from flat map (don't call remove_layer to avoid
                // editable/count checks on nested children during group deletion)
                self.layers.swap_remove(&child_id);
            }
        }

        // Remove from flat map
        self.layers.swap_remove(&id);

        // If we removed the active layer, select another
        if self.active_layer_id == Some(id) {
            self.active_layer_id = self.first_image_layer_id();
        }

        true
    }

    /// Duplicate a layer. Returns the new layer's ID or None if source not found.
    pub fn duplicate_layer(&mut self, id: LayerId) -> Option<LayerId> {
        let layer = self.layers.get(&id)?.clone();
        match layer {
            Layer::Image(src) => {
                let mut new_layer = ImageLayer::new(format!("{} copy", src.common.name));
                // Copy cels (deep clone: each gets its own image)
                for (&frame, cel) in &src.cels {
                    let img_data = cel.image.read().unwrap();
                    let mut new_img = Image::new(img_data.width(), img_data.height(), img_data.color_mode());
                    new_img.data_mut().copy_from_slice(img_data.data());
                    let new_cel = Cel::new(frame, new_img);
                    new_layer.cels.insert(frame, new_cel);
                }
                let new_id = new_layer.common.id;
                self.layers.insert(new_id, Layer::Image(new_layer));

                // Insert above source in root group
                if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
                    if let Some(pos) = root.children.iter().position(|&cid| cid == id) {
                        root.children.insert(pos + 1, new_id);
                    } else {
                        root.children.push(new_id);
                    }
                }

                self.active_layer_id = Some(new_id);
                Some(new_id)
            }
            Layer::Text(src) => {
                let mut new_tl = src.clone();
                new_tl.common = LayerCommon::new(format!("{} copy", src.common.name));
                new_tl.cached_image = None;
                let new_id = new_tl.common.id;
                self.layers.insert(new_id, Layer::Text(new_tl));
                if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
                    if let Some(pos) = root.children.iter().position(|&cid| cid == id) {
                        root.children.insert(pos + 1, new_id);
                    } else {
                        root.children.push(new_id);
                    }
                }
                self.active_layer_id = Some(new_id);
                Some(new_id)
            }
            Layer::Group(_) | Layer::Tilemap(_) => None, // Group/tilemap duplication not supported yet
            Layer::Reference(_) => None, // Reference layers are never duplicated (live stream)
        }
    }

    /// Move a layer up (towards the top / later in render order) within its parent group.
    /// Returns true if the layer was moved.
    pub fn move_layer_up(&mut self, id: LayerId) -> bool {
        let parent_id = self.find_parent(id).unwrap_or(self.root_group_id);
        if let Some(Layer::Group(parent)) = self.layers.get_mut(&parent_id) {
            if let Some(pos) = parent.children.iter().position(|&cid| cid == id) {
                if pos + 1 < parent.children.len() {
                    parent.children.swap(pos, pos + 1);
                    return true;
                }
            }
        }
        false
    }

    /// Move a layer down (towards the bottom / earlier in render order) within its parent group.
    /// Returns true if the layer was moved.
    pub fn move_layer_down(&mut self, id: LayerId) -> bool {
        let parent_id = self.find_parent(id).unwrap_or(self.root_group_id);
        if let Some(Layer::Group(parent)) = self.layers.get_mut(&parent_id) {
            if let Some(pos) = parent.children.iter().position(|&cid| cid == id) {
                if pos > 0 {
                    parent.children.swap(pos, pos - 1);
                    return true;
                }
            }
        }
        false
    }

    /// Move a layer to a specific position within its parent group's children list.
    /// `new_pos` is the index in the parent's children (0 = bottom).
    /// Returns true if the layer was moved.
    pub fn move_layer_to_position(&mut self, id: LayerId, new_pos: usize) -> bool {
        let parent_id = self.find_parent(id).unwrap_or(self.root_group_id);
        if let Some(Layer::Group(parent)) = self.layers.get_mut(&parent_id) {
            if let Some(old_pos) = parent.children.iter().position(|&cid| cid == id) {
                if old_pos == new_pos { return false; }
                let removed = parent.children.remove(old_pos);
                let insert_pos = new_pos.min(parent.children.len());
                parent.children.insert(insert_pos, removed);
                return true;
            }
        }
        false
    }

    // -- Group/nesting operations --

    /// Find the parent group of a layer. Returns None if the layer is not found
    /// or if the layer is the root group itself.
    pub fn find_parent(&self, layer_id: LayerId) -> Option<LayerId> {
        if layer_id == self.root_group_id {
            return None;
        }
        self.find_parent_recursive(self.root_group_id, layer_id)
    }

    fn find_parent_recursive(&self, group_id: LayerId, target_id: LayerId) -> Option<LayerId> {
        if let Some(Layer::Group(g)) = self.layers.get(&group_id) {
            for &child_id in &g.children {
                if child_id == target_id {
                    return Some(group_id);
                }
                if let Some(Layer::Group(_)) = self.layers.get(&child_id) {
                    if let Some(found) = self.find_parent_recursive(child_id, target_id) {
                        return Some(found);
                    }
                }
            }
        }
        None
    }

    /// Remove a layer from its parent group's children list.
    /// Returns true if the layer was found and removed from a parent.
    pub fn remove_from_parent(&mut self, layer_id: LayerId) -> bool {
        let parent_id = match self.find_parent(layer_id) {
            Some(id) => id,
            None => return false,
        };
        if let Some(Layer::Group(g)) = self.layers.get_mut(&parent_id) {
            g.children.retain(|&id| id != layer_id);
            return true;
        }
        false
    }

    /// Re-insert a previously removed layer into the layer map and parent group at a specific position.
    /// Used by the layer undo system to restore deleted layers.
    pub fn restore_layer(&mut self, layer: Layer, parent_id: LayerId, position: usize) {
        let id = layer.common().id;
        self.layers.insert(id, layer);
        if let Some(Layer::Group(g)) = self.layers.get_mut(&parent_id) {
            let pos = position.min(g.children.len());
            g.children.insert(pos, id);
        }
    }

    /// Remove a layer and return it along with its parent ID and position, without any
    /// safety checks (last-layer, locked, etc.). Used by the layer undo system.
    pub fn remove_layer_raw(&mut self, id: LayerId) -> Option<(Layer, LayerId, usize)> {
        let parent_id = self.find_parent(id)?;
        let position = if let Some(Layer::Group(g)) = self.layers.get(&parent_id) {
            g.children.iter().position(|&c| c == id).unwrap_or(0)
        } else {
            0
        };
        self.remove_from_parent(id);
        let layer = self.layers.swap_remove(&id)?;
        // If we removed the active layer, select another
        if self.active_layer_id == Some(id) {
            self.active_layer_id = self.first_image_layer_id();
        }
        Some((layer, parent_id, position))
    }

    /// Check if `ancestor_id` is an ancestor of `descendant_id` in the layer tree.
    pub fn is_ancestor_of(&self, ancestor_id: LayerId, descendant_id: LayerId) -> bool {
        if ancestor_id == descendant_id {
            return true;
        }
        if let Some(Layer::Group(g)) = self.layers.get(&ancestor_id) {
            for &child_id in &g.children {
                if self.is_ancestor_of(child_id, descendant_id) {
                    return true;
                }
            }
        }
        false
    }

    /// Move a layer into a target group at a specific position.
    /// Validates that the move won't create a cycle (can't move a group into its own descendants).
    /// Returns true if the move was performed.
    pub fn move_to_group(&mut self, layer_id: LayerId, target_group_id: LayerId, position: usize) -> bool {
        // Can't move root group
        if layer_id == self.root_group_id {
            return false;
        }
        // Target must be a group
        if !matches!(self.layers.get(&target_group_id), Some(Layer::Group(_))) {
            return false;
        }
        // Cycle check: can't move a layer into itself or its descendants
        if self.is_ancestor_of(layer_id, target_group_id) {
            return false;
        }
        // Remove from current parent
        if !self.remove_from_parent(layer_id) {
            return false;
        }
        // Insert into target group
        if let Some(Layer::Group(g)) = self.layers.get_mut(&target_group_id) {
            let pos = position.min(g.children.len());
            g.children.insert(pos, layer_id);
            return true;
        }
        false
    }

    /// Dissolve a group: move its children to the group's parent, then remove the empty group.
    /// Returns true if successful.
    pub fn ungroup(&mut self, group_id: LayerId) -> bool {
        // Can't ungroup root
        if group_id == self.root_group_id {
            return false;
        }
        // Must be a group
        let children = match self.layers.get(&group_id) {
            Some(Layer::Group(g)) => g.children.clone(),
            _ => return false,
        };
        // Find parent
        let parent_id = match self.find_parent(group_id) {
            Some(id) => id,
            None => return false,
        };
        // Find position of group in parent
        let group_pos = if let Some(Layer::Group(parent)) = self.layers.get(&parent_id) {
            parent.children.iter().position(|&id| id == group_id)
        } else {
            None
        };
        let group_pos = match group_pos {
            Some(p) => p,
            None => return false,
        };
        // Remove group from parent and insert children in its place
        if let Some(Layer::Group(parent)) = self.layers.get_mut(&parent_id) {
            parent.children.remove(group_pos);
            for (i, child_id) in children.iter().enumerate() {
                parent.children.insert(group_pos + i, *child_id);
            }
        }
        // Remove the group layer itself
        self.layers.swap_remove(&group_id);
        // If active layer was the group, select first child or first image layer
        if self.active_layer_id == Some(group_id) {
            self.active_layer_id = children.first().copied().or_else(|| self.first_image_layer_id());
        }
        true
    }

    /// Build a flat display list for the layers panel UI.
    /// Returns (layer_id, depth) tuples in top-to-bottom display order.
    /// Collapsed groups' children are omitted.
    pub fn display_list(&self) -> Vec<(LayerId, usize)> {
        let mut list = Vec::new();
        self.build_display_list(self.root_group_id, 0, &mut list);
        list
    }

    fn build_display_list(&self, group_id: LayerId, depth: usize, list: &mut Vec<(LayerId, usize)>) {
        if let Some(Layer::Group(g)) = self.layers.get(&group_id) {
            // Iterate in reverse so top-most layer is first (display top-to-bottom)
            for &child_id in g.children.iter().rev() {
                list.push((child_id, depth));
                // If child is an expanded group, recurse — children appear below parent
                if let Some(Layer::Group(child_g)) = self.layers.get(&child_id) {
                    if child_g.expanded {
                        self.build_display_list(child_id, depth + 1, list);
                    }
                }
            }
        }
    }

    /// Return layer IDs in rendering order (bottom to top), skipping children of hidden groups.
    /// Use this for compositing so hidden groups properly hide their children.
    pub fn visible_layer_order(&self) -> Vec<LayerId> {
        let mut order = Vec::new();
        self.collect_visible_layer_order(self.root_group_id, &mut order);
        order
    }

    fn collect_visible_layer_order(&self, group_id: LayerId, order: &mut Vec<LayerId>) {
        if let Some(Layer::Group(g)) = self.layers.get(&group_id) {
            for &child_id in &g.children {
                let child = match self.layers.get(&child_id) {
                    Some(l) => l,
                    None => continue,
                };
                if !child.is_visible() {
                    continue;
                }
                order.push(child_id);
                if let Some(Layer::Group(_)) = self.layers.get(&child_id) {
                    self.collect_visible_layer_order(child_id, order);
                }
            }
        }
    }

    /// Merge a layer down onto the layer below it.
    /// The source layer is removed and its pixels are composited onto the target.
    /// Returns true if merge was performed.
    pub fn merge_layer_down(&mut self, id: LayerId, frame: FrameIndex) -> bool {
        // Find position in parent group
        let parent_id = self.find_parent(id).unwrap_or(self.root_group_id);
        let pos = if let Some(Layer::Group(parent)) = self.layers.get(&parent_id) {
            parent.children.iter().position(|&cid| cid == id)
        } else {
            None
        };

        let pos = match pos {
            Some(p) if p > 0 => p,
            _ => return false,
        };

        let below_id = if let Some(Layer::Group(parent)) = self.layers.get(&parent_id) {
            parent.children[pos - 1]
        } else {
            return false;
        };

        // Both must be image layers
        if !matches!(self.layers.get(&id), Some(Layer::Image(_)))
            || !matches!(self.layers.get(&below_id), Some(Layer::Image(_)))
        {
            return false;
        }

        // Read source pixel data
        let src_data = if let Some(cel) = self.get_cel(id, frame) {
            let img = cel.image.read().unwrap();
            Some(img.data().to_vec())
        } else {
            None
        };

        // Composite source onto target
        if let Some(src_data) = src_data {
            self.ensure_cel(below_id, frame);
            if let Some(cel) = self.get_cel(below_id, frame) {
                let mut img = cel.image.write().unwrap();
                let w = img.width() as usize;
                let h = img.height() as usize;
                let dst = img.data_mut();
                for y in 0..h {
                    for x in 0..w {
                        let off = (y * w + x) * 4;
                        let sa = src_data[off + 3] as u16;
                        if sa == 0 { continue; }
                        if sa == 255 {
                            dst[off..off + 4].copy_from_slice(&src_data[off..off + 4]);
                        } else {
                            let da = dst[off + 3] as u16;
                            let inv_sa = 255 - sa;
                            let out_a = sa + da * inv_sa / 255;
                            if out_a == 0 { continue; }
                            for c in 0..3 {
                                let sc = src_data[off + c] as u16;
                                let dc = dst[off + c] as u16;
                                dst[off + c] = ((sc * sa + dc * da * inv_sa / 255) / out_a).min(255) as u8;
                            }
                            dst[off + 3] = out_a.min(255) as u8;
                        }
                    }
                }
            }
        }

        // Remove source layer
        self.remove_layer(id);
        self.active_layer_id = Some(below_id);
        true
    }

    /// Merge all visible layers into one. Removes all other layers.
    /// Returns true if successful.
    pub fn merge_visible(&mut self, frame: FrameIndex) -> bool {
        let visible_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            if let Some(layer) = self.layers.get(id) {
                layer.common().visible && matches!(layer, Layer::Image(_))
            } else {
                false
            }
        }).collect();

        if visible_ids.len() < 2 { return false; }

        // Composite visible layers bottom-to-top
        let mut merged = Image::new(self.width, self.height, self.color_mode);
        for &lid in &visible_ids {
            if let Some(cel) = self.get_cel(lid, frame) {
                let src = cel.image.read().unwrap();
                let src_data = src.data();
                let dst_data = merged.data_mut();
                let w = self.width as usize;
                let h = self.height as usize;
                for y in 0..h {
                    for x in 0..w {
                        let off = (y * w + x) * 4;
                        let sa = src_data[off + 3] as u16;
                        if sa == 0 { continue; }
                        if sa == 255 {
                            dst_data[off..off + 4].copy_from_slice(&src_data[off..off + 4]);
                        } else {
                            let da = dst_data[off + 3] as u16;
                            let inv_sa = 255 - sa;
                            let out_a = sa + da * inv_sa / 255;
                            if out_a == 0 { continue; }
                            for c in 0..3 {
                                let sc = src_data[off + c] as u16;
                                let dc = dst_data[off + c] as u16;
                                dst_data[off + c] = ((sc * sa + dc * da * inv_sa / 255) / out_a).min(255) as u8;
                            }
                            dst_data[off + 3] = out_a.min(255) as u8;
                        }
                    }
                }
            }
        }

        // Keep the bottom visible layer, replace its image, remove the rest
        let keep_id = visible_ids[0];
        let cel = Cel::new(frame, merged);
        self.set_cel(keep_id, frame, cel);

        // Also copy cels from other frames that exist on the kept layer (keep them)
        // Remove the other visible layers
        for &lid in &visible_ids[1..] {
            // Remove from parent group's children
            self.remove_from_parent(lid);
            self.layers.swap_remove(&lid);
        }

        // Update active layer
        self.active_layer_id = Some(keep_id);

        // Rename the kept layer
        if let Some(layer) = self.layers.get_mut(&keep_id) {
            layer.common_mut().name = "Merged".to_string();
        }

        true
    }

    /// Flatten all layers into one (like Photoshop's Flatten Image).
    /// All layers are composited and replaced by a single layer.
    /// Returns true if successful.
    pub fn flatten_image(&mut self, frame: FrameIndex) -> bool {
        let all_image_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        if all_image_ids.is_empty() { return false; }

        // Composite all layers (visible ones contribute pixels)
        let mut merged = Image::new_with_color(self.width, self.height, crate::color::Rgba::WHITE);
        for &lid in &all_image_ids {
            if let Some(layer) = self.layers.get(&lid) {
                if !layer.common().visible { continue; }
            }
            if let Some(cel) = self.get_cel(lid, frame) {
                let src = cel.image.read().unwrap();
                let src_data = src.data();
                let dst_data = merged.data_mut();
                let w = self.width as usize;
                let h = self.height as usize;
                for y in 0..h {
                    for x in 0..w {
                        let off = (y * w + x) * 4;
                        let sa = src_data[off + 3] as u16;
                        if sa == 0 { continue; }
                        if sa == 255 {
                            dst_data[off..off + 4].copy_from_slice(&src_data[off..off + 4]);
                        } else {
                            let da = dst_data[off + 3] as u16;
                            let inv_sa = 255 - sa;
                            let out_a = sa + da * inv_sa / 255;
                            if out_a == 0 { continue; }
                            for c in 0..3 {
                                let sc = src_data[off + c] as u16;
                                let dc = dst_data[off + c] as u16;
                                dst_data[off + c] = ((sc * sa + dc * da * inv_sa / 255) / out_a).min(255) as u8;
                            }
                            dst_data[off + 3] = out_a.min(255) as u8;
                        }
                    }
                }
            }
        }

        // Keep the first layer, remove the rest
        let keep_id = all_image_ids[0];
        let cel = Cel::new(frame, merged);
        self.set_cel(keep_id, frame, cel);

        // Remove all other image layers and all group layers
        let to_remove: Vec<LayerId> = all_image_ids[1..].to_vec();
        for lid in to_remove {
            self.remove_from_parent(lid);
            self.layers.swap_remove(&lid);
        }

        // Also remove group layers (except root)
        let group_ids: Vec<LayerId> = self.layers.keys()
            .filter(|&&id| id != self.root_group_id && matches!(self.layers.get(&id), Some(Layer::Group(_))))
            .copied()
            .collect();
        for gid in group_ids {
            self.remove_from_parent(gid);
            self.layers.swap_remove(&gid);
        }

        // Update active layer and rename
        self.active_layer_id = Some(keep_id);
        if let Some(layer) = self.layers.get_mut(&keep_id) {
            layer.common_mut().name = "Background".to_string();
            layer.common_mut().visible = true;
            if let Layer::Image(img) = layer {
                img.is_background = true;
            }
        }

        true
    }

    // -- Frame management --

    /// Add a new frame at the end. Creates empty cels for all image layers.
    /// Returns the index of the new frame.
    pub fn add_frame(&mut self) -> FrameIndex {
        let new_frame = self.num_frames();
        self.frames.push(FrameData::default());

        // Create transparent cels for all image layers
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            let image = Image::new(self.width, self.height, self.color_mode);
            let cel = Cel::new(new_frame, image);
            self.set_cel(lid, new_frame, cel);
        }

        new_frame
    }

    /// Duplicate a frame, copying all cel data. Returns the new frame index.
    pub fn duplicate_frame(&mut self, source_frame: FrameIndex) -> Option<FrameIndex> {
        if source_frame >= self.num_frames() {
            return None;
        }

        let new_frame = self.num_frames();
        let source_data = self.frames.get(source_frame as usize)?.clone();
        self.frames.push(source_data);

        // Copy cels from source frame
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(src_cel) = self.get_cel(lid, source_frame) {
                let src_img = src_cel.image.read().unwrap();
                let mut new_img = Image::new(src_img.width(), src_img.height(), src_img.color_mode());
                new_img.data_mut().copy_from_slice(src_img.data());
                drop(src_img);
                let new_cel = Cel::new(new_frame, new_img);
                self.set_cel(lid, new_frame, new_cel);
            } else {
                let image = Image::new(self.width, self.height, self.color_mode);
                let cel = Cel::new(new_frame, image);
                self.set_cel(lid, new_frame, cel);
            }
        }

        Some(new_frame)
    }

    /// Remove a frame. Cannot remove the last frame.
    /// Returns true if frame was removed.
    pub fn remove_frame(&mut self, frame: FrameIndex) -> bool {
        if self.num_frames() <= 1 || frame >= self.num_frames() {
            return false;
        }

        self.frames.remove(frame as usize);

        // Remove cels at this frame and renumber cels above it
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(Layer::Image(img_layer)) = self.layers.get_mut(&lid) {
                // Remove the cel at the deleted frame
                img_layer.cels.swap_remove(&frame);

                // Renumber cels above the deleted frame
                let mut renumbered = IndexMap::new();
                for (&f, cel) in img_layer.cels.iter() {
                    if f > frame {
                        let mut new_cel = cel.clone();
                        new_cel.frame = f - 1;
                        renumbered.insert(f - 1, new_cel);
                    } else {
                        renumbered.insert(f, cel.clone());
                    }
                }
                img_layer.cels = renumbered;
            }
        }

        // Adjust active frame
        if self.active_frame >= self.num_frames() {
            self.active_frame = self.num_frames() - 1;
        }

        true
    }

    /// Insert a frame at a specific position, shifting all cels at positions >= `frame` up by 1.
    /// Used by undo to restore a previously removed frame.
    pub fn insert_frame_at(&mut self, frame: FrameIndex, frame_data: FrameData) {
        self.frames.insert(frame as usize, frame_data);

        // Renumber cels: shift all cels at positions >= frame up by 1
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(Layer::Image(img_layer)) = self.layers.get_mut(&lid) {
                let mut renumbered = IndexMap::new();
                // Process in descending order to avoid key collisions
                let entries: Vec<_> = img_layer.cels.iter().map(|(&f, c)| (f, c.clone())).collect();
                for (f, cel) in entries.into_iter().rev() {
                    if f >= frame {
                        let mut new_cel = cel;
                        new_cel.frame = f + 1;
                        renumbered.insert(f + 1, new_cel);
                    } else {
                        renumbered.insert(f, cel);
                    }
                }
                // Sort by frame index so iteration order is correct
                renumbered.sort_keys();
                img_layer.cels = renumbered;
            }
        }
    }

    // -- Tileset management --

    pub fn tilesets(&self) -> &[Tileset] {
        &self.tilesets
    }

    pub fn add_tileset(&mut self, name: impl Into<String>, tile_w: u32, tile_h: u32) -> TilesetId {
        let ts = Tileset::new(name, tile_w, tile_h);
        let id = ts.id;
        self.tilesets.push(ts);
        id
    }

    pub fn get_tileset(&self, id: TilesetId) -> Option<&Tileset> {
        self.tilesets.iter().find(|t| t.id == id)
    }

    pub fn get_tileset_mut(&mut self, id: TilesetId) -> Option<&mut Tileset> {
        self.tilesets.iter_mut().find(|t| t.id == id)
    }

    /// Add a tilemap layer referencing a tileset.
    pub fn add_tilemap_layer(&mut self, name: impl Into<String>, tileset_id: TilesetId) -> LayerId {
        let ts = match self.get_tileset(tileset_id) {
            Some(t) => t,
            None => return LayerId(0), // Invalid
        };
        let grid_w = self.width / ts.tile_width;
        let grid_h = self.height / ts.tile_height;
        let tl = TilemapLayer::new(name, tileset_id, grid_w.max(1), grid_h.max(1));
        let new_id = tl.common.id;
        self.layers.insert(new_id, Layer::Tilemap(tl));

        // Insert above active layer in root group
        if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
            if let Some(active_id) = self.active_layer_id {
                if let Some(pos) = root.children.iter().position(|&id| id == active_id) {
                    root.children.insert(pos + 1, new_id);
                } else {
                    root.children.push(new_id);
                }
            } else {
                root.children.push(new_id);
            }
        }

        self.active_layer_id = Some(new_id);
        new_id
    }

    /// Add a new text layer above the active layer.
    pub fn add_text_layer(&mut self, name: impl Into<String>, x: i32, y: i32) -> LayerId {
        let tl = TextLayer::new(name, x, y);
        let new_id = tl.common.id;
        self.layers.insert(new_id, Layer::Text(tl));

        // Insert above active layer in root group
        if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
            if let Some(active_id) = self.active_layer_id {
                if let Some(pos) = root.children.iter().position(|&id| id == active_id) {
                    root.children.insert(pos + 1, new_id);
                } else {
                    root.children.push(new_id);
                }
            } else {
                root.children.push(new_id);
            }
        }

        self.active_layer_id = Some(new_id);
        new_id
    }

    /// Add a new Reference (live-capture) layer. Starts Disconnected; the caller
    /// is expected to attach a source via `ReferenceLayer::attach_source()` after
    /// the browser picker resolves.
    ///
    /// Reference layers are session-only — they are excluded from save/export.
    pub fn add_reference_layer(&mut self, name: impl Into<String>) -> LayerId {
        let rl = ReferenceLayer::new(name);
        let new_id = rl.common.id;
        self.layers.insert(new_id, Layer::Reference(rl));

        // Insert above active layer in root group (matches add_text_layer behavior).
        if let Some(Layer::Group(root)) = self.layers.get_mut(&self.root_group_id) {
            if let Some(active_id) = self.active_layer_id {
                if let Some(pos) = root.children.iter().position(|&id| id == active_id) {
                    root.children.insert(pos + 1, new_id);
                } else {
                    root.children.push(new_id);
                }
            } else {
                root.children.push(new_id);
            }
        }

        self.active_layer_id = Some(new_id);
        new_id
    }

    /// Find the first (and in v1, only) reference layer in this sprite.
    pub fn find_reference_layer(&self) -> Option<LayerId> {
        self.layer_order()
            .into_iter()
            .find(|id| matches!(self.get_layer(*id), Some(Layer::Reference(_))))
    }

    // -- Layer type conversion --

    /// Convert an image layer to a background layer (opaque, locked, pinned to bottom).
    pub fn convert_to_background(&mut self, layer_id: LayerId) -> bool {
        if let Some(Layer::Image(img)) = self.layers.get_mut(&layer_id) {
            if img.is_background {
                return false; // already a background
            }
            img.is_background = true;
            img.common.editable = false;
        } else {
            return false;
        }
        // Move to bottom of parent group (position 0)
        if let Some(parent_id) = self.find_parent(layer_id) {
            if let Some(Layer::Group(g)) = self.layers.get_mut(&parent_id) {
                g.children.retain(|&id| id != layer_id);
                g.children.insert(0, layer_id);
            }
        }
        true
    }

    /// Convert a background layer back to a regular image layer.
    pub fn convert_background_to_layer(&mut self, layer_id: LayerId) -> bool {
        if let Some(Layer::Image(img)) = self.layers.get_mut(&layer_id) {
            if !img.is_background {
                return false;
            }
            img.is_background = false;
            img.common.editable = true;
            true
        } else {
            false
        }
    }

    /// Convert an image layer to a tilemap layer by chunking and deduplicating.
    /// Returns the new tilemap layer's ID, or None on failure.
    pub fn convert_image_to_tilemap(&mut self, layer_id: LayerId, tile_w: u32, tile_h: u32) -> Option<LayerId> {
        // Read layer properties and cel image
        let (name, visible, opacity, blend_mode, image_data) = {
            let layer = self.layers.get(&layer_id)?;
            let img_layer = match layer {
                Layer::Image(l) => l,
                _ => return None,
            };
            let common = &img_layer.common;
            let cel = img_layer.cels.get(&self.active_frame)?;
            let img = cel.image.read().unwrap();
            (
                common.name.clone(),
                common.visible,
                common.opacity,
                common.blend_mode,
                img.clone(),
            )
        };

        // Create tileset and chunk the image
        let grid_w = (self.width / tile_w).max(1);
        let grid_h = (self.height / tile_h).max(1);

        let mut tileset = Tileset::new(&name, tile_w, tile_h);

        let mut tile_indices = vec![0u16; (grid_w as usize) * (grid_h as usize)];
        for gy in 0..grid_h {
            for gx in 0..grid_w {
                let chunk = image_data.crop(gx * tile_w, gy * tile_h, tile_w, tile_h);
                let idx = tileset.find_or_add_tile(chunk) as u16;
                tile_indices[(gy as usize) * (grid_w as usize) + (gx as usize)] = idx;
            }
        }

        let tileset_id = tileset.id;
        self.tilesets.push(tileset);

        // Find position in parent before removing old layer
        let parent_id = self.find_parent(layer_id)?;
        let position = if let Some(Layer::Group(g)) = self.layers.get(&parent_id) {
            g.children.iter().position(|&c| c == layer_id).unwrap_or(0)
        } else {
            0
        };

        // Remove old image layer
        self.remove_from_parent(layer_id);
        self.layers.swap_remove(&layer_id);

        // Create tilemap layer
        let mut tl = TilemapLayer::new(&name, tileset_id, grid_w, grid_h);
        tl.tiles = tile_indices;
        tl.common.visible = visible;
        tl.common.opacity = opacity;
        tl.common.blend_mode = blend_mode;

        let new_id = tl.common.id;
        self.layers.insert(new_id, Layer::Tilemap(tl));

        // Insert at same position in parent
        if let Some(Layer::Group(g)) = self.layers.get_mut(&parent_id) {
            let pos = position.min(g.children.len());
            g.children.insert(pos, new_id);
        }

        self.active_layer_id = Some(new_id);
        Some(new_id)
    }

    /// Convert a tilemap layer to a regular image layer by rasterizing.
    /// Returns the new image layer's ID, or None on failure.
    pub fn convert_tilemap_to_image(&mut self, layer_id: LayerId) -> Option<LayerId> {
        // Read tilemap data and rasterize
        let (name, visible, opacity, blend_mode, rasterized) = {
            let layer = self.layers.get(&layer_id)?;
            let tm = match layer {
                Layer::Tilemap(t) => t,
                _ => return None,
            };
            let common = &tm.common;
            let ts = self.tilesets.iter().find(|t| t.id == tm.tileset_id)?;

            let mut img = Image::new(self.width, self.height, ColorMode::Rgba);
            let tw = ts.tile_width;
            let th = ts.tile_height;

            for gy in 0..tm.grid_height {
                for gx in 0..tm.grid_width {
                    let tile_idx = tm.get_tile(gx, gy) as usize;
                    if tile_idx == 0 { continue; }
                    let tile_img = match ts.get_tile(tile_idx) {
                        Some(t) => t,
                        None => continue,
                    };
                    // Blit tile pixels onto output image
                    let ox = gx * tw;
                    let oy = gy * th;
                    for ty in 0..th {
                        for tx in 0..tw {
                            let px = ox + tx;
                            let py = oy + ty;
                            if px < self.width && py < self.height {
                                let color = tile_img.get_pixel_rgba(tx, ty);
                                if color.a > 0 {
                                    img.set_pixel_rgba(px, py, color);
                                }
                            }
                        }
                    }
                }
            }

            (
                common.name.clone(),
                common.visible,
                common.opacity,
                common.blend_mode,
                img,
            )
        };

        // Find position in parent
        let parent_id = self.find_parent(layer_id)?;
        let position = if let Some(Layer::Group(g)) = self.layers.get(&parent_id) {
            g.children.iter().position(|&c| c == layer_id).unwrap_or(0)
        } else {
            0
        };

        // Remove old tilemap layer
        self.remove_from_parent(layer_id);
        self.layers.swap_remove(&layer_id);

        // Create new image layer with cel at every frame
        let mut new_layer = ImageLayer::new(&name);
        new_layer.common.visible = visible;
        new_layer.common.opacity = opacity;
        new_layer.common.blend_mode = blend_mode;

        // Add cel for each frame (all share the same rasterized image for simplicity)
        for frame in 0..self.num_frames() {
            let cel = Cel::new(frame, rasterized.clone());
            new_layer.cels.insert(frame, cel);
        }

        let new_id = new_layer.common.id;
        self.layers.insert(new_id, Layer::Image(new_layer));

        // Insert at same position in parent
        if let Some(Layer::Group(g)) = self.layers.get_mut(&parent_id) {
            let pos = position.min(g.children.len());
            g.children.insert(pos, new_id);
        }

        self.active_layer_id = Some(new_id);
        Some(new_id)
    }

    // -- Color mode conversion --

    /// Convert the entire sprite to a new color mode.
    pub fn convert_color_mode(&mut self, new_mode: ColorMode) {
        if self.color_mode == new_mode {
            return;
        }

        let palette = self.palette.clone();

        // Convert all cels in all image layers
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(Layer::Image(img_layer)) = self.layers.get_mut(&lid) {
                for (_, cel) in img_layer.cels.iter_mut() {
                    let old_img = cel.image.read().unwrap();
                    let new_img = convert_image(&old_img, new_mode, &palette);
                    drop(old_img);
                    *cel.image.write().unwrap() = new_img;
                }
            }
        }

        // For RGBA → Indexed, set transparent index
        if new_mode == ColorMode::Indexed {
            self.palette.set_transparent_index(Some(0));
        }

        self.color_mode = new_mode;
    }

    pub fn set_color_mode_raw(&mut self, mode: ColorMode) {
        self.color_mode = mode;
    }

    // -- Cel access --

    pub fn get_cel(&self, layer_id: LayerId, frame: FrameIndex) -> Option<&Cel> {
        match self.layers.get(&layer_id)? {
            Layer::Image(l) => l.cels.get(&frame),
            Layer::Group(_) | Layer::Tilemap(_) | Layer::Text(_) | Layer::Reference(_) => None,
        }
    }

    pub fn get_cel_mut(&mut self, layer_id: LayerId, frame: FrameIndex) -> Option<&mut Cel> {
        match self.layers.get_mut(&layer_id)? {
            Layer::Image(l) => l.cels.get_mut(&frame),
            Layer::Group(_) | Layer::Tilemap(_) | Layer::Text(_) | Layer::Reference(_) => None,
        }
    }

    pub fn set_cel(&mut self, layer_id: LayerId, frame: FrameIndex, cel: Cel) {
        if let Some(Layer::Image(l)) = self.layers.get_mut(&layer_id) {
            l.cels.insert(frame, cel);
        }
    }

    /// Ensure a cel exists at the given layer+frame. If not, create one with a transparent image.
    pub fn ensure_cel(&mut self, layer_id: LayerId, frame: FrameIndex) {
        if self.get_cel(layer_id, frame).is_none() {
            let image = Image::new(self.width, self.height, self.color_mode);
            let cel = Cel::new(frame, image);
            self.set_cel(layer_id, frame, cel);
        }
    }

    // -- Cel snapshot / move --

    /// Snapshot a cel's image data for undo purposes.
    pub fn snapshot_cel(&self, layer_id: LayerId, frame: FrameIndex) -> Option<CelSnapshot> {
        let cel = self.get_cel(layer_id, frame)?;
        let img = cel.image.read().unwrap();
        Some(CelSnapshot {
            image_data: img.data().to_vec(),
            width: img.width(),
            height: img.height(),
            color_mode: img.color_mode(),
            position: cel.position,
            opacity: cel.opacity,
        })
    }

    /// Restore a cel from a snapshot. Creates a new Cel with fresh image data.
    pub fn restore_cel_from_snapshot(&mut self, layer_id: LayerId, frame: FrameIndex, snap: &CelSnapshot) {
        let mut img = Image::new(snap.width, snap.height, snap.color_mode);
        img.data_mut().copy_from_slice(&snap.image_data);
        let mut cel = Cel::new(frame, img);
        cel.position = snap.position;
        cel.opacity = snap.opacity;
        self.set_cel(layer_id, frame, cel);
    }

    /// Clear a cel slot (remove the cel from the layer).
    pub fn remove_cel(&mut self, layer_id: LayerId, frame: FrameIndex) {
        if let Some(Layer::Image(l)) = self.layers.get_mut(&layer_id) {
            l.cels.swap_remove(&frame);
        }
    }

    /// Link multiple cels on a single layer so they share the same image.
    /// Uses the leftmost non-empty cel as the source image.
    pub fn link_cels(&mut self, layer_id: LayerId, frames: &[FrameIndex]) {
        if frames.len() < 2 { return; }

        // Find the source: leftmost non-empty cel.
        let mut sorted = frames.to_vec();
        sorted.sort_unstable();

        let source_image = {
            let layer = match self.layers.get(&layer_id) {
                Some(Layer::Image(l)) => l,
                _ => return,
            };
            let mut found: Option<ImageRef> = None;
            for &f in &sorted {
                if let Some(cel) = layer.cels.get(&f) {
                    if !cel.image.read().unwrap().is_empty() {
                        found = Some(cel.image.clone());
                        break;
                    }
                }
            }
            match found {
                Some(img) => img,
                None => return, // all empty, no-op
            }
        };

        // Link all frames to the source image.
        let layer = match self.layers.get_mut(&layer_id) {
            Some(Layer::Image(l)) => l,
            _ => return,
        };
        for &f in &sorted {
            let (pos, opacity) = layer.cels.get(&f)
                .map(|c| (c.position, c.opacity))
                .unwrap_or((Point::default(), 255));
            let mut linked = Cel::new_linked(f, source_image.clone());
            linked.position = pos;
            linked.opacity = opacity;
            layer.cels.insert(f, linked);
        }
    }

    /// Unlink a single cel by deep-cloning its image into a new independent Arc.
    pub fn unlink_cel(&mut self, layer_id: LayerId, frame: FrameIndex) {
        let layer = match self.layers.get_mut(&layer_id) {
            Some(Layer::Image(l)) => l,
            _ => return,
        };
        let cel = match layer.cels.get(&frame) {
            Some(c) => c,
            None => return,
        };
        let img_clone = cel.image.read().unwrap().clone();
        let pos = cel.position;
        let opacity = cel.opacity;
        let mut new_cel = Cel::new(frame, img_clone);
        new_cel.position = pos;
        new_cel.opacity = opacity;
        layer.cels.insert(frame, new_cel);
    }

    /// Check if a cel is linked to any other cel on the same layer.
    pub fn is_cel_linked(&self, layer_id: LayerId, frame: FrameIndex) -> bool {
        let layer = match self.layers.get(&layer_id) {
            Some(Layer::Image(l)) => l,
            _ => return false,
        };
        let cel = match layer.cels.get(&frame) {
            Some(c) => c,
            None => return false,
        };
        layer.cels.iter().any(|(&f, other)| f != frame && cel.is_linked_to(other))
    }

    /// Return all frame indices on the given layer that share the same Arc as the cel at `frame`.
    pub fn linked_group_frames(&self, layer_id: LayerId, frame: FrameIndex) -> Vec<FrameIndex> {
        let layer = match self.layers.get(&layer_id) {
            Some(Layer::Image(l)) => l,
            _ => return Vec::new(),
        };
        let cel = match layer.cels.get(&frame) {
            Some(c) => c,
            None => return Vec::new(),
        };
        let mut group: Vec<FrameIndex> = layer.cels.iter()
            .filter(|(_, other)| cel.is_linked_to(other))
            .map(|(&f, _)| f)
            .collect();
        group.sort_unstable();
        group
    }

    // -- Canvas operations --

    /// Resize the canvas to new dimensions.
    /// Content is positioned at (offset_x, offset_y) in the new canvas.
    pub fn resize_canvas(&mut self, new_width: u32, new_height: u32, offset_x: i32, offset_y: i32) {
        if new_width == 0 || new_height == 0 {
            return;
        }

        // Resize all cels in all image layers
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(Layer::Image(img_layer)) = self.layers.get_mut(&lid) {
                for (_, cel) in img_layer.cels.iter_mut() {
                    // Combine the cel's existing position with the resize offset
                    // so content lands at the correct spot in the new full-canvas image.
                    let combined_ox = cel.position.x + offset_x;
                    let combined_oy = cel.position.y + offset_y;

                    let old_img = cel.image.read().unwrap();
                    let new_img = old_img.resize_canvas(new_width, new_height, combined_ox, combined_oy);
                    drop(old_img);
                    *cel.image.write().unwrap() = new_img;

                    // Image now covers the full canvas, so position resets to origin.
                    cel.position.x = 0;
                    cel.position.y = 0;
                }
            }
        }

        self.width = new_width;
        self.height = new_height;
    }

    /// Crop the sprite to the given rectangle (canvas coordinates).
    pub fn crop(&mut self, x: u32, y: u32, crop_width: u32, crop_height: u32) {
        if crop_width == 0 || crop_height == 0 {
            return;
        }

        let cx = x as i32;
        let cy = y as i32;
        let cw = crop_width as i32;
        let ch = crop_height as i32;

        // Crop all cels in all image layers
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(Layer::Image(img_layer)) = self.layers.get_mut(&lid) {
                for (_, cel) in img_layer.cels.iter_mut() {
                    let px = cel.position.x;
                    let py = cel.position.y;
                    let old_img = cel.image.read().unwrap();
                    let iw = old_img.width() as i32;
                    let ih = old_img.height() as i32;

                    // Intersection of cel area and crop rectangle in canvas space
                    let left = px.max(cx);
                    let top = py.max(cy);
                    let right = (px + iw).min(cx + cw);
                    let bottom = (py + ih).min(cy + ch);

                    if left >= right || top >= bottom {
                        // No overlap — replace with 1x1 transparent image
                        let cm = old_img.color_mode();
                        drop(old_img);
                        *cel.image.write().unwrap() = Image::new(1, 1, cm);
                        cel.position.x = 0;
                        cel.position.y = 0;
                    } else {
                        // Crop using image-local coordinates
                        let img_x = (left - px) as u32;
                        let img_y = (top - py) as u32;
                        let img_w = (right - left) as u32;
                        let img_h = (bottom - top) as u32;
                        let new_img = old_img.crop(img_x, img_y, img_w, img_h);
                        drop(old_img);
                        *cel.image.write().unwrap() = new_img;

                        // Position relative to the new canvas origin
                        cel.position.x = left - cx;
                        cel.position.y = top - cy;
                    }
                }
            }
        }

        self.width = crop_width;
        self.height = crop_height;
    }

    /// Scale the entire sprite using nearest neighbor interpolation.
    pub fn scale(&mut self, new_width: u32, new_height: u32) {
        if new_width == 0 || new_height == 0 {
            return;
        }

        let scale_x = new_width as f32 / self.width as f32;
        let scale_y = new_height as f32 / self.height as f32;

        // Scale all cels in all image layers
        let image_layer_ids: Vec<LayerId> = self.layer_order().into_iter().filter(|id| {
            matches!(self.layers.get(id), Some(Layer::Image(_)))
        }).collect();

        for lid in image_layer_ids {
            if let Some(Layer::Image(img_layer)) = self.layers.get_mut(&lid) {
                for (_, cel) in img_layer.cels.iter_mut() {
                    let old_img = cel.image.read().unwrap();
                    let new_img = old_img.scale_nearest(new_width, new_height);
                    drop(old_img);
                    *cel.image.write().unwrap() = new_img;

                    // Scale cel position
                    cel.position.x = (cel.position.x as f32 * scale_x).round() as i32;
                    cel.position.y = (cel.position.y as f32 * scale_y).round() as i32;
                }
            }
        }

        self.width = new_width;
        self.height = new_height;
    }
}

/// Convert an image from one color mode to another.
fn convert_image(src: &Image, new_mode: ColorMode, palette: &Palette) -> Image {
    let w = src.width();
    let h = src.height();
    let old_mode = src.color_mode();

    if old_mode == new_mode {
        return src.clone();
    }

    let mut dst = Image::new(w, h, new_mode);

    match (old_mode, new_mode) {
        (ColorMode::Rgba, ColorMode::Grayscale) => {
            for y in 0..h {
                for x in 0..w {
                    let c = src.get_pixel_rgba(x, y);
                    let v = crate::image::rgba_to_gray(c);
                    dst.set_pixel_grayscale(x, y, v, c.a);
                }
            }
        }
        (ColorMode::Rgba, ColorMode::Indexed) => {
            for y in 0..h {
                for x in 0..w {
                    let c = src.get_pixel_rgba(x, y);
                    if c.a == 0 {
                        dst.set_pixel_indexed(x, y, palette.transparent_index().unwrap_or(0));
                    } else {
                        dst.set_pixel_indexed(x, y, palette.find_closest_color(c));
                    }
                }
            }
        }
        (ColorMode::Grayscale, ColorMode::Rgba) => {
            for y in 0..h {
                for x in 0..w {
                    let (v, a) = src.get_pixel_grayscale(x, y);
                    dst.set_pixel_rgba(x, y, crate::color::Rgba::new(v, v, v, a));
                }
            }
        }
        (ColorMode::Grayscale, ColorMode::Indexed) => {
            for y in 0..h {
                for x in 0..w {
                    let (v, a) = src.get_pixel_grayscale(x, y);
                    if a == 0 {
                        dst.set_pixel_indexed(x, y, palette.transparent_index().unwrap_or(0));
                    } else {
                        let c = crate::color::Rgba::new(v, v, v, a);
                        dst.set_pixel_indexed(x, y, palette.find_closest_color(c));
                    }
                }
            }
        }
        (ColorMode::Indexed, ColorMode::Rgba) => {
            for y in 0..h {
                for x in 0..w {
                    let c = src.get_pixel_rgba_with_palette(x, y, palette);
                    dst.set_pixel_rgba(x, y, c);
                }
            }
        }
        (ColorMode::Indexed, ColorMode::Grayscale) => {
            for y in 0..h {
                for x in 0..w {
                    let c = src.get_pixel_rgba_with_palette(x, y, palette);
                    let v = crate::image::rgba_to_gray(c);
                    dst.set_pixel_grayscale(x, y, v, c.a);
                }
            }
        }
        _ => {} // same mode already handled
    }

    dst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_sprite_has_one_frame_one_layer() {
        let sprite = Sprite::new(32, 32, ColorMode::Rgba);
        assert_eq!(sprite.width(), 32);
        assert_eq!(sprite.height(), 32);
        assert_eq!(sprite.num_frames(), 1);
        assert!(sprite.first_image_layer_id().is_some());
        assert!(sprite.active_layer_id().is_some());
    }

    #[test]
    fn can_access_cel() {
        let sprite = Sprite::new(16, 16, ColorMode::Rgba);
        let layer_id = sprite.first_image_layer_id().unwrap();
        let cel = sprite.get_cel(layer_id, 0);
        assert!(cel.is_some());
    }

    #[test]
    fn add_and_remove_layer() {
        let mut sprite = Sprite::new(16, 16, ColorMode::Rgba);
        assert_eq!(sprite.image_layer_count(), 1);

        let new_id = sprite.add_image_layer("Layer 2");
        assert_eq!(sprite.image_layer_count(), 2);
        assert_eq!(sprite.active_layer_id(), Some(new_id));

        // Can't remove last layer
        let bg_id = sprite.first_image_layer_id().unwrap();
        assert!(sprite.remove_layer(new_id));
        assert_eq!(sprite.image_layer_count(), 1);
        assert_eq!(sprite.active_layer_id(), Some(bg_id));

        // Can't remove the last one
        assert!(!sprite.remove_layer(bg_id));
    }

    #[test]
    fn move_layer_ordering() {
        let mut sprite = Sprite::new(8, 8, ColorMode::Rgba);
        let bg_id = sprite.first_image_layer_id().unwrap();
        let l2 = sprite.add_image_layer("Layer 2");
        let l3 = sprite.add_image_layer("Layer 3");

        // Order should be: bg, l2, l3
        let order = sprite.root_children();
        assert_eq!(order, vec![bg_id, l2, l3]);

        // Move l2 up (swap with l3)
        assert!(sprite.move_layer_up(l2));
        let order = sprite.root_children();
        assert_eq!(order, vec![bg_id, l3, l2]);

        // Move l2 down (swap back)
        assert!(sprite.move_layer_down(l2));
        let order = sprite.root_children();
        assert_eq!(order, vec![bg_id, l2, l3]);
    }

    #[test]
    fn add_and_remove_frames() {
        let mut sprite = Sprite::new(8, 8, ColorMode::Rgba);
        assert_eq!(sprite.num_frames(), 1);

        let f1 = sprite.add_frame();
        assert_eq!(f1, 1);
        assert_eq!(sprite.num_frames(), 2);

        // Can remove frame
        assert!(sprite.remove_frame(1));
        assert_eq!(sprite.num_frames(), 1);

        // Can't remove last frame
        assert!(!sprite.remove_frame(0));
    }

    #[test]
    fn duplicate_frame() {
        let mut sprite = Sprite::new(8, 8, ColorMode::Rgba);
        let layer_id = sprite.first_image_layer_id().unwrap();

        // Paint a pixel on frame 0
        {
            let cel = sprite.get_cel(layer_id, 0).unwrap();
            let mut img = cel.image.write().unwrap();
            img.set_pixel_rgba(0, 0, crate::color::Rgba::rgb(255, 0, 0));
        }

        let new_frame = sprite.duplicate_frame(0).unwrap();
        assert_eq!(new_frame, 1);

        // Verify the pixel was copied
        let cel = sprite.get_cel(layer_id, 1).unwrap();
        let img = cel.image.read().unwrap();
        assert_eq!(img.get_pixel_rgba(0, 0), crate::color::Rgba::rgb(255, 0, 0));
    }

    #[test]
    fn duplicate_layer() {
        let mut sprite = Sprite::new(8, 8, ColorMode::Rgba);
        let bg_id = sprite.first_image_layer_id().unwrap();

        let dup_id = sprite.duplicate_layer(bg_id).unwrap();
        assert_eq!(sprite.image_layer_count(), 2);
        assert_ne!(bg_id, dup_id);

        // Verify the duplicate has its own image data
        let bg_cel = sprite.get_cel(bg_id, 0).unwrap();
        let dup_cel = sprite.get_cel(dup_id, 0).unwrap();
        assert!(!bg_cel.is_linked_to(dup_cel));
    }
}
