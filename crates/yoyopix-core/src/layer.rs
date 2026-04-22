use indexmap::IndexMap;
use crate::blend::BlendMode;
use crate::cel::Cel;
use crate::color::Rgba;
use crate::image::Image;
use crate::layer_style::LayerStyle;
use crate::tileset::TilesetId;
use crate::types::{FrameIndex, LayerId};

/// Text alignment for multi-line or single-line text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

/// Vertical alignment within a text box.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VerticalAlign {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Common properties shared by all layer types
#[derive(Clone, Debug)]
pub struct LayerCommon {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub editable: bool,
    pub opacity: u8,
    pub blend_mode: BlendMode,
    pub style: LayerStyle,
}

impl LayerCommon {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: LayerId::next(),
            name: name.into(),
            visible: true,
            editable: true,
            opacity: 255,
            blend_mode: BlendMode::Normal,
            style: LayerStyle::default(),
        }
    }
}

/// An image layer holds cels (pixel data) at specific frames.
#[derive(Clone, Debug)]
pub struct ImageLayer {
    pub common: LayerCommon,
    pub cels: IndexMap<FrameIndex, Cel>,
    /// Whether this layer is a background layer (opaque, pinned to bottom, locked by default).
    pub is_background: bool,
}

impl ImageLayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            common: LayerCommon::new(name),
            cels: IndexMap::new(),
            is_background: false,
        }
    }
}

/// A group layer contains other layers (folders).
#[derive(Clone, Debug)]
pub struct GroupLayer {
    pub common: LayerCommon,
    pub children: Vec<LayerId>,
    /// Whether this group is expanded (showing children) in the layers panel.
    pub expanded: bool,
}

/// A tilemap layer stores a grid of tile indices that reference a tileset.
#[derive(Clone, Debug)]
pub struct TilemapLayer {
    pub common: LayerCommon,
    pub tileset_id: TilesetId,
    pub grid_width: u32,
    pub grid_height: u32,
    /// Tile index per cell (0 = empty/transparent tile)
    pub tiles: Vec<u16>,
}

impl TilemapLayer {
    pub fn new(name: impl Into<String>, tileset_id: TilesetId, grid_width: u32, grid_height: u32) -> Self {
        Self {
            common: LayerCommon::new(name),
            tileset_id,
            grid_width,
            grid_height,
            tiles: vec![0u16; (grid_width as usize) * (grid_height as usize)],
        }
    }

    /// Set the tile index at grid position (gx, gy).
    pub fn set_tile(&mut self, gx: u32, gy: u32, tile_index: u16) {
        if gx < self.grid_width && gy < self.grid_height {
            let idx = (gy as usize) * (self.grid_width as usize) + (gx as usize);
            self.tiles[idx] = tile_index;
        }
    }

    /// Get the tile index at grid position (gx, gy).
    pub fn get_tile(&self, gx: u32, gy: u32) -> u16 {
        if gx < self.grid_width && gy < self.grid_height {
            let idx = (gy as usize) * (self.grid_width as usize) + (gx as usize);
            self.tiles[idx]
        } else {
            0
        }
    }
}

/// A text layer stores editable text content and formatting (non-destructive).
#[derive(Clone, Debug)]
pub struct TextLayer {
    pub common: LayerCommon,
    pub text: String,
    pub position_x: i32,
    pub position_y: i32,
    pub font_name: String,
    /// Embedded font data for user-loaded fonts (None for bundled fonts).
    pub font_data: Option<Vec<u8>>,
    pub font_size: f32,
    pub color: Rgba,
    pub bold: bool,
    pub italic: bool,
    pub fill_mode: bool,
    pub stroke_width: u32,
    pub alignment: TextAlignment,
    pub letter_spacing: i32,
    pub line_height_multiplier: f32,
    pub anti_aliasing: bool,
    pub box_width: Option<u32>,
    pub vertical_align: VerticalAlign,
    /// Rotation in degrees (applied to the rendered text).
    pub rotation_deg: f32,
    /// Cached rasterized image. Set to None to invalidate.
    pub cached_image: Option<Image>,
}

impl TextLayer {
    pub fn new(name: impl Into<String>, x: i32, y: i32) -> Self {
        Self {
            common: LayerCommon::new(name),
            text: String::new(),
            position_x: x,
            position_y: y,
            font_name: String::new(),
            font_data: None,
            font_size: 16.0,
            color: Rgba::new(255, 255, 255, 255),
            bold: false,
            italic: false,
            fill_mode: true,
            stroke_width: 1,
            alignment: TextAlignment::Left,
            letter_spacing: 0,
            line_height_multiplier: 1.0,
            anti_aliasing: true,
            box_width: None,
            vertical_align: VerticalAlign::Top,
            rotation_deg: 0.0,
            cached_image: None,
        }
    }

    /// Invalidate the raster cache (call when any field changes).
    pub fn invalidate_cache(&mut self) {
        self.cached_image = None;
    }
}

/// Connection state of a Reference (live capture) layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceState {
    /// No active stream. User has not picked a source, or it was lost.
    Disconnected,
    /// Stream is active. Frames are being grabbed and can be composited.
    Streaming,
}

/// A Live Capture Reference layer — displays a live screen/window capture on
/// the canvas for rotoscoping / visual reference.
///
/// Holds NO pixel data itself. Frames are pulled from the browser capture
/// source (see `web_capture` in the UI crate) and composited as an overlay.
/// Never participates in undo, export, or save/load.
#[derive(Clone, Debug)]
pub struct ReferenceLayer {
    pub common: LayerCommon,
    /// Top-left canvas position (canvas px).
    pub pos_x: i32,
    pub pos_y: i32,
    /// Displayed size on the canvas (canvas px). Often differs from crop size
    /// when the user scales the reference.
    pub display_w: u32,
    pub display_h: u32,
    /// Crop region on the source stream (source px). Defaults to full source.
    pub crop_x: u32,
    pub crop_y: u32,
    pub crop_w: u32,
    pub crop_h: u32,
    /// Native source dimensions — cached so crop math survives disconnects.
    pub source_w: u32,
    pub source_h: u32,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Snap position / size to integer canvas pixels (default true for pixel art).
    pub pixel_snap: bool,
    /// Z-order hint: `true` paints the reference as an overlay above every
    /// drawing layer (the rotoscoping default — lines you draw stay visible
    /// underneath). `false` bakes it behind all drawing layers, so brush
    /// strokes on other layers appear on top of the reference ("tracing"
    /// mode). Independent of the layer's position in the Layers panel.
    pub on_top: bool,
    /// Frozen snapshot — when `Some`, display uses these pixels instead of
    /// the live stream (stream keeps streaming underneath). Dims match the
    /// crop at the time of freeze. Cleared by `unfreeze` / source change.
    pub frozen_frame: Option<crate::image::Image>,
    /// Runtime connection state. Not serialized (we never save reference layers).
    pub state: ReferenceState,
}

impl ReferenceLayer {
    /// Create a new reference layer in the Disconnected state. The caller is
    /// expected to initiate source picking and populate source_w/h + crop + state
    /// once a stream is acquired.
    pub fn new(name: impl Into<String>) -> Self {
        let mut common = LayerCommon::new(name);
        // Rotoscoping default: 50% opacity so lines drawn on top stay visible.
        common.opacity = 128;
        Self {
            common,
            pos_x: 0,
            pos_y: 0,
            display_w: 0,
            display_h: 0,
            crop_x: 0,
            crop_y: 0,
            crop_w: 0,
            crop_h: 0,
            source_w: 0,
            source_h: 0,
            flip_h: false,
            flip_v: false,
            pixel_snap: true,
            on_top: true,
            frozen_frame: None,
            state: ReferenceState::Disconnected,
        }
    }

    /// Initialize geometry once a source has been picked. Sets source dims,
    /// default full-source crop, display size = source size, and marks Streaming.
    pub fn attach_source(&mut self, source_w: u32, source_h: u32) {
        self.source_w = source_w;
        self.source_h = source_h;
        self.crop_x = 0;
        self.crop_y = 0;
        self.crop_w = source_w;
        self.crop_h = source_h;
        self.display_w = source_w;
        self.display_h = source_h;
        // A new source invalidates any prior freeze.
        self.frozen_frame = None;
        self.state = ReferenceState::Streaming;
    }
}

/// Enum-based layer types (Rust idiom instead of inheritance)
#[derive(Clone, Debug)]
pub enum Layer {
    Image(ImageLayer),
    Group(GroupLayer),
    Tilemap(TilemapLayer),
    Text(TextLayer),
    /// Live screen/window capture overlay. Non-persistent, non-exportable,
    /// non-editable with drawing tools. See `ReferenceLayer` docs.
    Reference(ReferenceLayer),
}

impl Layer {
    pub fn common(&self) -> &LayerCommon {
        match self {
            Layer::Image(l) => &l.common,
            Layer::Group(l) => &l.common,
            Layer::Tilemap(l) => &l.common,
            Layer::Text(l) => &l.common,
            Layer::Reference(l) => &l.common,
        }
    }

    pub fn common_mut(&mut self) -> &mut LayerCommon {
        match self {
            Layer::Image(l) => &mut l.common,
            Layer::Group(l) => &mut l.common,
            Layer::Tilemap(l) => &mut l.common,
            Layer::Text(l) => &mut l.common,
            Layer::Reference(l) => &mut l.common,
        }
    }

    pub fn id(&self) -> LayerId {
        self.common().id
    }

    pub fn is_visible(&self) -> bool {
        self.common().visible
    }

    /// Returns true if this is a background image layer.
    pub fn is_background(&self) -> bool {
        matches!(self, Layer::Image(img) if img.is_background)
    }

    /// Returns true if this is a live-capture reference layer (non-pixel, non-exportable).
    pub fn is_reference(&self) -> bool {
        matches!(self, Layer::Reference(_))
    }
}
