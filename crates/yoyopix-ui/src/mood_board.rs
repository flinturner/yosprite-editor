use serde::{Serialize, Deserialize};
use std::collections::HashMap;

pub type MoodBoardId = u64;
pub type NodeId = u64;
pub type EdgeId = u64;

/// Which edge of a node an arrow connects to.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Anchor {
    North,
    East,
    South,
    West,
}

impl Anchor {
    /// Board-space midpoint of this anchor on the given node.
    pub fn midpoint(self, node: &MoodBoardNode) -> (f32, f32) {
        match self {
            Anchor::North => (node.x + node.width / 2.0, node.y),
            Anchor::South => (node.x + node.width / 2.0, node.y + node.height),
            Anchor::West  => (node.x, node.y + node.height / 2.0),
            Anchor::East  => (node.x + node.width, node.y + node.height / 2.0),
        }
    }

    /// Unit direction vector pointing outward from this edge of a node.
    pub fn outward_dir(self) -> (f32, f32) {
        match self {
            Anchor::North => ( 0.0, -1.0),
            Anchor::South => ( 0.0,  1.0),
            Anchor::West  => (-1.0,  0.0),
            Anchor::East  => ( 1.0,  0.0),
        }
    }
}

/// Returns the anchor whose midpoint is closest to the given board-space point.
pub fn closest_anchor(node: &MoodBoardNode, bx: f32, by: f32) -> Anchor {
    let anchors = [Anchor::North, Anchor::East, Anchor::South, Anchor::West];
    let mut best = Anchor::North;
    let mut best_dist = f32::MAX;
    for &a in &anchors {
        let (mx, my) = a.midpoint(node);
        let d = (bx - mx) * (bx - mx) + (by - my) * (by - my);
        if d < best_dist {
            best_dist = d;
            best = a;
        }
    }
    best
}

/// A directed connection between two node anchors.
#[derive(Clone, Serialize, Deserialize)]
pub struct MoodBoardEdge {
    pub id: EdgeId,
    pub source_node: NodeId,
    pub source_anchor: Anchor,
    pub target_node: NodeId,
    pub target_anchor: Anchor,
}

/// Runtime state for an in-progress connection drag (not persisted).
#[derive(Clone)]
pub struct ConnectingState {
    pub source_node: NodeId,
    pub source_anchor: Anchor,
    /// Current board-space cursor position (for the preview line).
    pub cursor_bx: f32,
    pub cursor_by: f32,
}

/// A single mood board — infinite canvas with nodes.
#[derive(Clone, Serialize, Deserialize)]
pub struct MoodBoardState {
    pub name: String,
    pub nodes: Vec<MoodBoardNode>,
    #[serde(default)]
    pub edges: Vec<MoodBoardEdge>,
    pub camera: MoodBoardCamera,
    pub next_node_id: NodeId,
    #[serde(default = "default_edge_id")]
    pub next_edge_id: EdgeId,
    /// Undo stack for mood board operations.
    pub undo_stack: Vec<MoodBoardUndoEntry>,
    /// Redo stack for mood board operations.
    pub redo_stack: Vec<MoodBoardUndoEntry>,
    /// Runtime interaction state (not serialized).
    #[serde(skip)]
    pub interaction: MoodBoardInteraction,
}

fn default_edge_id() -> EdgeId { 1 }

impl MoodBoardState {
    pub fn new(name: String) -> Self {
        Self {
            name,
            nodes: Vec::new(),
            edges: Vec::new(),
            camera: MoodBoardCamera::default(),
            next_node_id: 1,
            next_edge_id: 1,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            interaction: MoodBoardInteraction::default(),
        }
    }

    pub fn add_node(&mut self, kind: MoodBoardNodeKind, x: f32, y: f32, width: f32, height: f32) -> NodeId {
        let id = self.next_node_id;
        self.next_node_id += 1;
        let node = MoodBoardNode {
            id,
            kind,
            x,
            y,
            width,
            height,
            color: [0.18, 0.18, 0.22, 1.0],
        };
        self.push_undo(MoodBoardUndoEntry::AddNode { node: node.clone() });
        self.nodes.push(node);
        id
    }

    pub fn find_node(&self, id: NodeId) -> Option<&MoodBoardNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn find_node_mut(&mut self, id: NodeId) -> Option<&mut MoodBoardNode> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn remove_node(&mut self, id: NodeId) -> Option<MoodBoardNode> {
        if let Some(pos) = self.nodes.iter().position(|n| n.id == id) {
            // Cascading: remove all edges referencing this node first
            let edge_ids: Vec<EdgeId> = self.edges.iter()
                .filter(|e| e.source_node == id || e.target_node == id)
                .map(|e| e.id)
                .collect();
            for eid in edge_ids {
                if let Some(epos) = self.edges.iter().position(|e| e.id == eid) {
                    let edge = self.edges.remove(epos);
                    self.push_undo(MoodBoardUndoEntry::RemoveEdge { edge });
                }
            }
            let node = self.nodes.remove(pos);
            self.push_undo(MoodBoardUndoEntry::RemoveNode { node: node.clone() });
            self.interaction.texture_cache.remove(&id);
            #[cfg(target_arch = "wasm32")]
            self.interaction.iframe_manager.remove_iframe(id);
            Some(node)
        } else {
            None
        }
    }

    /// Create a connection between two node anchors. Returns the edge ID, or None if invalid.
    pub fn add_edge(&mut self, source_node: NodeId, source_anchor: Anchor,
                    target_node: NodeId, target_anchor: Anchor) -> Option<EdgeId> {
        // Guard: no self-connections
        if source_node == target_node { return None; }
        // Guard: no duplicates
        if self.edges.iter().any(|e| {
            e.source_node == source_node && e.source_anchor == source_anchor
            && e.target_node == target_node && e.target_anchor == target_anchor
        }) {
            return None;
        }
        let id = self.next_edge_id;
        self.next_edge_id += 1;
        let edge = MoodBoardEdge { id, source_node, source_anchor, target_node, target_anchor };
        self.push_undo(MoodBoardUndoEntry::AddEdge { edge: edge.clone() });
        self.edges.push(edge);
        Some(id)
    }

    /// Remove an edge by ID. Returns the removed edge if found.
    pub fn remove_edge(&mut self, id: EdgeId) -> Option<MoodBoardEdge> {
        if let Some(pos) = self.edges.iter().position(|e| e.id == id) {
            let edge = self.edges.remove(pos);
            self.push_undo(MoodBoardUndoEntry::RemoveEdge { edge: edge.clone() });
            Some(edge)
        } else {
            None
        }
    }

    /// Snapshot a node before modifying it (for undo).
    pub fn snapshot_node(&self, id: NodeId) -> Option<MoodBoardNode> {
        self.find_node(id).cloned()
    }

    /// Push a modify undo entry after changing a node.
    pub fn push_modify_undo(&mut self, old: MoodBoardNode) {
        if let Some(new) = self.find_node(old.id).cloned() {
            self.push_undo(MoodBoardUndoEntry::ModifyNode { old, new });
        }
    }

    fn push_undo(&mut self, entry: MoodBoardUndoEntry) {
        self.redo_stack.clear();
        self.undo_stack.push(entry);
        // Limit stack size
        if self.undo_stack.len() > 200 {
            self.undo_stack.remove(0);
        }
    }

    pub fn undo(&mut self) {
        if let Some(entry) = self.undo_stack.pop() {
            match &entry {
                MoodBoardUndoEntry::AddNode { node } => {
                    // Undo add = remove
                    if let Some(pos) = self.nodes.iter().position(|n| n.id == node.id) {
                        self.nodes.remove(pos);
                        self.interaction.texture_cache.remove(&node.id);
                    }
                }
                MoodBoardUndoEntry::RemoveNode { node } => {
                    // Undo remove = add back
                    self.nodes.push(node.clone());
                }
                MoodBoardUndoEntry::ModifyNode { old, new: _ } => {
                    // Undo modify = restore old state
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.id == old.id) {
                        *n = old.clone();
                        self.interaction.texture_cache.remove(&old.id);
                    }
                }
                MoodBoardUndoEntry::AddEdge { edge } => {
                    // Undo add edge = remove it
                    if let Some(pos) = self.edges.iter().position(|e| e.id == edge.id) {
                        self.edges.remove(pos);
                    }
                }
                MoodBoardUndoEntry::RemoveEdge { edge } => {
                    // Undo remove edge = add it back
                    self.edges.push(edge.clone());
                }
            }
            self.redo_stack.push(entry);
        }
    }

    pub fn redo(&mut self) {
        if let Some(entry) = self.redo_stack.pop() {
            match &entry {
                MoodBoardUndoEntry::AddNode { node } => {
                    self.nodes.push(node.clone());
                }
                MoodBoardUndoEntry::RemoveNode { node } => {
                    if let Some(pos) = self.nodes.iter().position(|n| n.id == node.id) {
                        self.nodes.remove(pos);
                        self.interaction.texture_cache.remove(&node.id);
                    }
                }
                MoodBoardUndoEntry::ModifyNode { old: _, new } => {
                    if let Some(n) = self.nodes.iter_mut().find(|n| n.id == new.id) {
                        *n = new.clone();
                        self.interaction.texture_cache.remove(&new.id);
                    }
                }
                MoodBoardUndoEntry::AddEdge { edge } => {
                    self.edges.push(edge.clone());
                }
                MoodBoardUndoEntry::RemoveEdge { edge } => {
                    if let Some(pos) = self.edges.iter().position(|e| e.id == edge.id) {
                        self.edges.remove(pos);
                    }
                }
            }
            self.undo_stack.push(entry);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}

/// Camera state for an infinite canvas.
#[derive(Clone, Serialize, Deserialize)]
pub struct MoodBoardCamera {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for MoodBoardCamera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

impl MoodBoardCamera {
    pub fn board_to_screen(&self, bx: f32, by: f32, panel_center: egui::Pos2) -> egui::Pos2 {
        egui::pos2(
            panel_center.x + (bx - self.pan_x) * self.zoom,
            panel_center.y + (by - self.pan_y) * self.zoom,
        )
    }

    pub fn screen_to_board(&self, screen: egui::Pos2, panel_center: egui::Pos2) -> (f32, f32) {
        (
            (screen.x - panel_center.x) / self.zoom + self.pan_x,
            (screen.y - panel_center.y) / self.zoom + self.pan_y,
        )
    }

    /// Zoom toward/from a screen position, keeping the board point under cursor stable.
    pub fn zoom_at(&mut self, screen_pos: egui::Pos2, panel_center: egui::Pos2, factor: f32) {
        let (bx, by) = self.screen_to_board(screen_pos, panel_center);
        self.zoom = (self.zoom * factor).clamp(0.1, 10.0);
        self.pan_x = bx - (screen_pos.x - panel_center.x) / self.zoom;
        self.pan_y = by - (screen_pos.y - panel_center.y) / self.zoom;
    }
}

/// The type of content a node holds.
#[derive(Clone, Serialize, Deserialize)]
pub enum MoodBoardNodeKind {
    Text { content: String },
    Image { base64_png: String },
    WebPage { url: String, title: String },
}

/// A single node on the mood board canvas.
#[derive(Clone, Serialize, Deserialize)]
pub struct MoodBoardNode {
    pub id: NodeId,
    pub kind: MoodBoardNodeKind,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// RGBA background color (0.0–1.0).
    pub color: [f32; 4],
}

/// Runtime-only interaction state (not persisted).
pub struct MoodBoardInteraction {
    pub selected_node: Option<NodeId>,
    pub drag_state: Option<DragState>,
    pub editing_text: Option<NodeId>,
    pub edit_buffer: String,
    pub is_panning: bool,
    pub last_pan_pos: Option<egui::Pos2>,
    /// Snapshot of node state before a drag operation (for undo).
    pub drag_snapshot: Option<MoodBoardNode>,
    /// Cached textures for image nodes (node_id → texture handle).
    pub texture_cache: HashMap<NodeId, egui::TextureHandle>,
    /// Tracks where a press started to distinguish click from drag (screen coords).
    pub press_origin: Option<(egui::Pos2, NodeId)>,
    /// Vertical scroll offset for viewing text in State A (selected but not editing).
    pub text_view_scroll: f32,
    /// Currently selected edge (for deletion).
    pub selected_edge: Option<EdgeId>,
    /// Hovered anchor port (for drawing the connection dot).
    pub hovered_anchor: Option<(NodeId, Anchor)>,
    /// Active connection drag state.
    pub connecting: Option<ConnectingState>,
    /// Target anchor detected while dragging a connection (for snap-to-connect).
    pub connect_target_anchor: Option<(NodeId, Anchor)>,
    /// Board-space position where the context menu was opened (for placing new nodes).
    pub context_menu_board_pos: Option<(f32, f32)>,
    /// Screen-space position where the context menu was opened.
    pub context_menu_screen_pos: Option<egui::Pos2>,
    /// Manages HTML iframe overlays for WebPage nodes (WASM only).
    #[cfg(target_arch = "wasm32")]
    pub iframe_manager: crate::web_iframe::IframeManager,
}

impl Default for MoodBoardInteraction {
    fn default() -> Self {
        Self {
            selected_node: None,
            drag_state: None,
            editing_text: None,
            edit_buffer: String::new(),
            is_panning: false,
            last_pan_pos: None,
            drag_snapshot: None,
            texture_cache: HashMap::new(),
            press_origin: None,
            text_view_scroll: 0.0,
            selected_edge: None,
            hovered_anchor: None,
            connecting: None,
            connect_target_anchor: None,
            context_menu_board_pos: None,
            context_menu_screen_pos: None,
            #[cfg(target_arch = "wasm32")]
            iframe_manager: crate::web_iframe::IframeManager::new(),
        }
    }
}

impl Clone for MoodBoardInteraction {
    fn clone(&self) -> Self {
        Self {
            selected_node: self.selected_node,
            drag_state: self.drag_state.clone(),
            editing_text: self.editing_text,
            edit_buffer: self.edit_buffer.clone(),
            is_panning: self.is_panning,
            last_pan_pos: self.last_pan_pos,
            drag_snapshot: self.drag_snapshot.clone(),
            texture_cache: self.texture_cache.clone(),
            press_origin: self.press_origin,
            text_view_scroll: self.text_view_scroll,
            selected_edge: self.selected_edge,
            hovered_anchor: self.hovered_anchor,
            connecting: self.connecting.clone(),
            connect_target_anchor: self.connect_target_anchor,
            context_menu_board_pos: self.context_menu_board_pos,
            context_menu_screen_pos: self.context_menu_screen_pos,
            // IframeManager is not clonable — start fresh (DOM elements can't be cloned)
            #[cfg(target_arch = "wasm32")]
            iframe_manager: crate::web_iframe::IframeManager::new(),
        }
    }
}

/// Describes an in-progress drag operation.
#[derive(Clone)]
pub enum DragState {
    Moving {
        node_id: NodeId,
        /// Board-space offset from node origin to grab point.
        offset_x: f32,
        offset_y: f32,
    },
    Resizing {
        node_id: NodeId,
        handle: ResizeHandle,
        start_x: f32,
        start_y: f32,
        start_w: f32,
        start_h: f32,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Top,
    Bottom,
    Left,
    Right,
}

/// Undo/redo entry for mood board operations.
#[derive(Clone, Serialize, Deserialize)]
pub enum MoodBoardUndoEntry {
    AddNode { node: MoodBoardNode },
    RemoveNode { node: MoodBoardNode },
    ModifyNode { old: MoodBoardNode, new: MoodBoardNode },
    AddEdge { edge: MoodBoardEdge },
    RemoveEdge { edge: MoodBoardEdge },
}

/// Actions returned from the mood board panel to the app.
pub enum MoodBoardAction {
    AddText,
    AddImage,
    /// Paste from clipboard — reads text, detects URL, creates WebPage or Text node.
    PasteClipboard,
    SaveCanvas,
    LoadCanvas,
}

// ── Serialization ──

/// Serializable wrapper for persisting all mood boards to localStorage.
#[derive(Serialize, Deserialize)]
pub struct MoodBoardPersist {
    pub boards: Vec<(MoodBoardId, MoodBoardState)>,
    pub next_id: MoodBoardId,
}

impl MoodBoardPersist {
    pub fn from_app(
        boards: &HashMap<MoodBoardId, MoodBoardState>,
        next_id: MoodBoardId,
    ) -> Self {
        let mut entries: Vec<(MoodBoardId, MoodBoardState)> =
            boards.iter().map(|(k, v)| (*k, v.clone())).collect();
        entries.sort_by_key(|(k, _)| *k);
        Self { boards: entries, next_id }
    }

    pub fn into_app(self) -> (HashMap<MoodBoardId, MoodBoardState>, MoodBoardId) {
        let map: HashMap<MoodBoardId, MoodBoardState> =
            self.boards.into_iter().collect();
        (map, self.next_id)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn from_json(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }
}

/// Export a single mood board in Obsidian .canvas JSON format.
pub fn to_canvas_json(state: &MoodBoardState) -> String {
    // Build a simplified JSON compatible with Obsidian canvas format
    let mut nodes_json = Vec::new();
    for node in &state.nodes {
        let (type_str, content_field) = match &node.kind {
            MoodBoardNodeKind::Text { content } => {
                ("text", format!("\"text\":\"{}\"", json_escape(content)))
            }
            MoodBoardNodeKind::Image { base64_png } => {
                ("image", format!("\"data\":\"{}\"", base64_png))
            }
            MoodBoardNodeKind::WebPage { url, title } => {
                ("link", format!("\"url\":\"{}\",\"title\":\"{}\"", json_escape(url), json_escape(title)))
            }
        };
        nodes_json.push(format!(
            "{{\"id\":\"{}\",\"type\":\"{}\",\"x\":{},\"y\":{},\"width\":{},\"height\":{},{}}}",
            node.id, type_str, node.x, node.y, node.width, node.height, content_field
        ));
    }
    let mut edges_json = Vec::new();
    for edge in &state.edges {
        let from_side = match edge.source_anchor {
            Anchor::North => "top", Anchor::South => "bottom",
            Anchor::East => "right", Anchor::West => "left",
        };
        let to_side = match edge.target_anchor {
            Anchor::North => "top", Anchor::South => "bottom",
            Anchor::East => "right", Anchor::West => "left",
        };
        edges_json.push(format!(
            "{{\"id\":\"{}\",\"fromNode\":\"{}\",\"fromSide\":\"{}\",\"toNode\":\"{}\",\"toSide\":\"{}\"}}",
            edge.id, edge.source_node, from_side, edge.target_node, to_side
        ));
    }
    format!(
        "{{\"nodes\":[{}],\"edges\":[{}]}}",
        nodes_json.join(","),
        edges_json.join(",")
    )
}

/// Import a mood board from Obsidian .canvas JSON format.
pub fn from_canvas_json(json: &str, name: String) -> Option<MoodBoardState> {
    let root: serde_json::Value = serde_json::from_str(json).ok()?;

    let mut nodes = Vec::new();
    let mut max_node_id: NodeId = 0;
    if let Some(arr) = root.get("nodes").and_then(|v| v.as_array()) {
        for item in arr {
            let id = item.get("id")?.as_str()?.parse::<NodeId>().ok()?;
            let x = item.get("x")?.as_f64()? as f32;
            let y = item.get("y")?.as_f64()? as f32;
            let width = item.get("width")?.as_f64()? as f32;
            let height = item.get("height")?.as_f64()? as f32;
            let kind = match item.get("type")?.as_str()? {
                "text" => MoodBoardNodeKind::Text {
                    content: item.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                },
                "image" => MoodBoardNodeKind::Image {
                    base64_png: item.get("data").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                },
                "link" => MoodBoardNodeKind::WebPage {
                    url: item.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    title: item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                },
                _ => continue,
            };
            if id > max_node_id { max_node_id = id; }
            nodes.push(MoodBoardNode {
                id,
                kind,
                x,
                y,
                width,
                height,
                color: [0.18, 0.18, 0.22, 1.0],
            });
        }
    }

    let mut edges = Vec::new();
    let mut max_edge_id: EdgeId = 0;
    if let Some(arr) = root.get("edges").and_then(|v| v.as_array()) {
        for item in arr {
            let id = item.get("id")?.as_str()?.parse::<EdgeId>().ok()?;
            let source_node = item.get("fromNode")?.as_str()?.parse::<NodeId>().ok()?;
            let target_node = item.get("toNode")?.as_str()?.parse::<NodeId>().ok()?;
            let source_anchor = side_to_anchor(item.get("fromSide")?.as_str()?)?;
            let target_anchor = side_to_anchor(item.get("toSide")?.as_str()?)?;
            if id > max_edge_id { max_edge_id = id; }
            edges.push(MoodBoardEdge { id, source_node, source_anchor, target_node, target_anchor });
        }
    }

    Some(MoodBoardState {
        name,
        nodes,
        edges,
        camera: MoodBoardCamera::default(),
        next_node_id: max_node_id + 1,
        next_edge_id: max_edge_id + 1,
        undo_stack: Vec::new(),
        redo_stack: Vec::new(),
        interaction: MoodBoardInteraction::default(),
    })
}

fn side_to_anchor(s: &str) -> Option<Anchor> {
    match s {
        "top" => Some(Anchor::North),
        "bottom" => Some(Anchor::South),
        "left" => Some(Anchor::West),
        "right" => Some(Anchor::East),
        _ => None,
    }
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}
