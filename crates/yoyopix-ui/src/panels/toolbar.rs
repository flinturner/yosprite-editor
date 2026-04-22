use egui;
pub use yoyopix_tools::InkType;
pub use yoyopix_algo::{GradientShape, DitherPattern};

/// Which tool is currently active
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ActiveTool {
    Move,
    Crop,
    Pencil,
    Eraser,
    Line,
    Curve,
    Rectangle,
    FilledRect,
    Ellipse,
    FilledEllipse,
    FloodFill,
    Eyedropper,
    Gradient,
    Spray,
    Contour,
    Polygon,
    RectSelect,
    EllipseSelect,
    MagicWand,
    Lasso,
    PolygonalLasso,
    MagneticLasso,
    CloneStamp,
    Text,
    Blur,
    Jumble,
}

impl ActiveTool {
    pub fn label(&self) -> &str {
        match self {
            ActiveTool::Move => "Move",
            ActiveTool::Crop => "Crop",
            ActiveTool::Pencil => "Pencil",
            ActiveTool::Eraser => "Eraser",
            ActiveTool::Line => "Line",
            ActiveTool::Curve => "Curve",
            ActiveTool::Rectangle => "Rectangle",
            ActiveTool::FilledRect => "Filled Rectangle",
            ActiveTool::Ellipse => "Ellipse",
            ActiveTool::FilledEllipse => "Filled Ellipse",
            ActiveTool::FloodFill => "Paint Bucket",
            ActiveTool::Eyedropper => "Eyedropper",
            ActiveTool::Gradient => "Gradient",
            ActiveTool::Spray => "Spray",
            ActiveTool::Contour => "Contour",
            ActiveTool::Polygon => "Polygon",
            ActiveTool::RectSelect => "Rect Marquee",
            ActiveTool::EllipseSelect => "Ellipse Marquee",
            ActiveTool::MagicWand => "Magic Wand",
            ActiveTool::Lasso => "Lasso",
            ActiveTool::PolygonalLasso => "Polygonal Lasso",
            ActiveTool::MagneticLasso => "Magnetic Lasso",
            ActiveTool::CloneStamp => "Clone Stamp",
            ActiveTool::Text => "Text",
            ActiveTool::Blur => "Blur",
            ActiveTool::Jumble => "Jumble",
        }
    }

    pub fn shortcut(&self) -> &str {
        match self {
            ActiveTool::Move => "V",
            ActiveTool::Crop => "C",
            ActiveTool::Pencil => "B",
            ActiveTool::Eraser => "E",
            ActiveTool::Line => "L",
            ActiveTool::Curve => "Shift+L",
            ActiveTool::Rectangle => "U",
            ActiveTool::FilledRect => "Shift+U",
            ActiveTool::Ellipse => "O",
            ActiveTool::FilledEllipse => "Shift+O",
            ActiveTool::FloodFill => "K",
            ActiveTool::Eyedropper => "I",
            ActiveTool::Gradient => "G",
            ActiveTool::Spray => "Shift+B",
            ActiveTool::Contour => "D",
            ActiveTool::Polygon => "Shift+D",
            ActiveTool::RectSelect => "M",
            ActiveTool::EllipseSelect => "Shift+M",
            ActiveTool::MagicWand => "W",
            ActiveTool::Lasso => "J",
            ActiveTool::PolygonalLasso => "Shift+J",
            ActiveTool::MagneticLasso => "Alt+J",
            ActiveTool::CloneStamp => "S",
            ActiveTool::Text => "T",
            ActiveTool::Blur => "R",
            ActiveTool::Jumble => "Shift+R",
        }
    }
}

/// Which brush shape is selected
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BrushShape {
    Circle,
    Square,
    Custom,
}

/// Symmetry drawing mode
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SymmetryMode {
    #[default]
    None,
    Horizontal,
    Vertical,
    Both,
}

impl SymmetryMode {
    pub fn label(&self) -> &str {
        match self {
            SymmetryMode::None => "Off",
            SymmetryMode::Horizontal => "H",
            SymmetryMode::Vertical => "V",
            SymmetryMode::Both => "H+V",
        }
    }
}

// ---------------------------------------------------------------------------
// Sub-tool mode enums
// ---------------------------------------------------------------------------

/// Sub-tool mode for the marquee (selection) tool
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MarqueeMode {
    #[default]
    Rectangular,
    Elliptical,
}

/// How a new selection interacts with an existing one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SelectionMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl SelectionMode {
    pub fn label(&self) -> &str {
        match self {
            SelectionMode::Replace   => "Replace",
            SelectionMode::Add       => "Add",
            SelectionMode::Subtract  => "Subtract",
            SelectionMode::Intersect => "Intersect",
        }
    }

    pub fn tooltip(&self) -> &str {
        match self {
            SelectionMode::Replace   => "New selection replaces existing",
            SelectionMode::Add       => "Add to selection (Shift)",
            SelectionMode::Subtract  => "Subtract from selection (Right-click drag)",
            SelectionMode::Intersect => "Intersect with selection (Ctrl+Shift)",
        }
    }
}

/// Sub-tool mode for the lasso tool
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LassoMode {
    #[default]
    Freehand,
    Polygonal,
    Magnetic,
}

/// Sub-tool mode for the contour group (contour/polygon)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ContourMode {
    #[default]
    Contour,
    Polygon,
}

/// Sub-tool mode for the draw group (pencil/spray)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DrawMode {
    #[default]
    Pencil,
    Spray,
}

/// Sub-tool mode for the fill group (paint bucket/gradient)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FillMode {
    #[default]
    PaintBucket,
    Gradient,
}

/// Sub-tool mode for the line group (line/curve)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LineMode {
    #[default]
    Line,
    Curve,
}

/// Sub-tool mode for the blur group (blur/jumble)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BlurMode {
    #[default]
    Blur,
    Jumble,
}

/// Sub-tool mode for the shape group (rect/filled rect/ellipse/filled ellipse)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ShapeMode {
    #[default]
    Rectangle,
    FilledRect,
    Ellipse,
    FilledEllipse,
}

/// Pixel connectivity mode for flood-fill / magic-wand algorithms.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PixelConnectivity {
    #[default]
    FourConnected,
    EightConnected,
}

/// Settings shared by Paint Bucket, Magic Wand, and Gradient tools.
#[derive(Clone, Debug)]
pub struct FillSettings {
    pub contiguous: bool,
    pub tolerance: u8,
    pub connectivity: PixelConnectivity,
    pub stop_at_grid: bool,
    pub refer_visible: bool,
}

impl Default for FillSettings {
    fn default() -> Self {
        Self {
            contiguous: true,
            tolerance: 1,
            connectivity: PixelConnectivity::default(),
            stop_at_grid: false,
            refer_visible: false,
        }
    }
}

// ===========================================================================
// Procedural icon drawing
// ===========================================================================

const TOOL_ICON_SIZE: f32 = 24.0;
const MENU_ICON_SIZE: f32 = 16.0;

// ---------------------------------------------------------------------------
// Dashed line utilities (reused by marquee & lasso icons)
// ---------------------------------------------------------------------------

/// Draw a dashed line between two points.
fn draw_dashed_line(
    painter: &egui::Painter,
    from: egui::Pos2,
    to: egui::Pos2,
    width: f32,
    dash: f32,
    gap: f32,
    color: egui::Color32,
) {
    let diff = to - from;
    let total_len = diff.length();
    if total_len < 0.1 {
        return;
    }
    let dir = diff / total_len;
    let stroke = egui::Stroke::new(width, color);
    let mut dist = 0.0;
    let mut drawing = true;
    while dist < total_len {
        if drawing {
            let seg_len = dash.min(total_len - dist);
            let start = from + dir * dist;
            let end = from + dir * (dist + seg_len);
            painter.line_segment([start, end], stroke);
            dist += seg_len;
        } else {
            dist += gap;
        }
        drawing = !drawing;
    }
}

/// Draw a dashed polyline (connected points).
fn draw_dashed_polyline(
    painter: &egui::Painter,
    points: &[egui::Pos2],
    width: f32,
    dash: f32,
    gap: f32,
    color: egui::Color32,
) {
    if points.len() < 2 {
        return;
    }
    let stroke = egui::Stroke::new(width, color);
    let mut drawing = true;
    let mut current_budget = dash;

    for i in 0..points.len() - 1 {
        let from = points[i];
        let to = points[i + 1];
        let diff = to - from;
        let seg_len = diff.length();
        if seg_len < 0.01 {
            continue;
        }
        let dir = diff / seg_len;
        let mut dist = 0.0;
        while dist < seg_len {
            let avail = seg_len - dist;
            let use_len = current_budget.min(avail);
            if drawing {
                let start = from + dir * dist;
                let end = from + dir * (dist + use_len);
                painter.line_segment([start, end], stroke);
            }
            dist += use_len;
            current_budget -= use_len;
            if current_budget <= 0.01 {
                drawing = !drawing;
                current_budget = if drawing { dash } else { gap };
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Individual tool icon painters
// ---------------------------------------------------------------------------

/// Move tool: 4-way arrow crosshair
fn paint_move_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.06, color);
    let arm = s * 0.38;
    let arrow = s * 0.12;

    // Cross lines
    painter.line_segment([egui::pos2(cx, cy - arm), egui::pos2(cx, cy + arm)], stroke);
    painter.line_segment([egui::pos2(cx - arm, cy), egui::pos2(cx + arm, cy)], stroke);

    // Up arrow
    painter.line_segment([egui::pos2(cx, cy - arm), egui::pos2(cx - arrow, cy - arm + arrow)], stroke);
    painter.line_segment([egui::pos2(cx, cy - arm), egui::pos2(cx + arrow, cy - arm + arrow)], stroke);
    // Down arrow
    painter.line_segment([egui::pos2(cx, cy + arm), egui::pos2(cx - arrow, cy + arm - arrow)], stroke);
    painter.line_segment([egui::pos2(cx, cy + arm), egui::pos2(cx + arrow, cy + arm - arrow)], stroke);
    // Left arrow
    painter.line_segment([egui::pos2(cx - arm, cy), egui::pos2(cx - arm + arrow, cy - arrow)], stroke);
    painter.line_segment([egui::pos2(cx - arm, cy), egui::pos2(cx - arm + arrow, cy + arrow)], stroke);
    // Right arrow
    painter.line_segment([egui::pos2(cx + arm, cy), egui::pos2(cx + arm - arrow, cy - arrow)], stroke);
    painter.line_segment([egui::pos2(cx + arm, cy), egui::pos2(cx + arm - arrow, cy + arrow)], stroke);
}

/// Crop tool: two overlapping L-brackets forming a frame, with diagonal slash
fn paint_crop_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let f = s / 24.0;

    // Helper: position in 24×24 viewbox → screen
    let p = |x: f32, y: f32| -> egui::Pos2 {
        egui::pos2(rect.min.x + x * f, rect.min.y + y * f)
    };

    let thick = egui::Stroke::new(2.2 * f, color);
    let diag_stroke = egui::Stroke::new(1.5 * f, color);

    // L-bracket 1: left edge + bottom edge (with handle extensions)
    // Left edge: x=7, from y=3 (above square) down to y=18 (bottom of square)
    painter.line_segment([p(7.0, 3.0), p(7.0, 18.0)], thick);
    // Bottom edge: y=18, from x=7 (left of square) right to x=21 (past right)
    painter.line_segment([p(7.0, 18.0), p(21.0, 18.0)], thick);

    // L-bracket 2: top edge + right edge (with handle extensions)
    // Top edge: y=7, from x=3 (past left) right to x=17 (right of square)
    painter.line_segment([p(3.0, 7.0), p(17.0, 7.0)], thick);
    // Right edge: x=17, from y=7 (top of square) down to y=21 (below square)
    painter.line_segment([p(17.0, 7.0), p(17.0, 21.0)], thick);

    // Diagonal slash from lower-left to upper-right
    painter.line_segment([p(4.0, 20.0), p(20.0, 4.0)], diag_stroke);
}

/// Rect Marquee: dashed rectangle
fn paint_rect_marquee_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let inset = rect.width() * 0.12;
    let inner = rect.shrink(inset);
    let sw = 1.5;
    let dash = 3.0;
    let gap = 2.0;
    draw_dashed_line(painter, inner.left_top(), inner.right_top(), sw, dash, gap, color);
    draw_dashed_line(painter, inner.right_top(), inner.right_bottom(), sw, dash, gap, color);
    draw_dashed_line(painter, inner.right_bottom(), inner.left_bottom(), sw, dash, gap, color);
    draw_dashed_line(painter, inner.left_bottom(), inner.left_top(), sw, dash, gap, color);
}

/// Ellipse Marquee: dashed ellipse
fn paint_ellipse_marquee_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let inset = rect.width() * 0.08;
    let inner = rect.shrink(inset);
    let cx = inner.center().x;
    let cy = inner.center().y;
    let rx = inner.width() / 2.0;
    let ry = inner.height() / 2.0;
    let n = 64;
    let points: Vec<egui::Pos2> = (0..=n)
        .map(|i| {
            let t = (i as f32 / n as f32) * std::f32::consts::TAU;
            egui::pos2(cx + rx * t.cos(), cy + ry * t.sin())
        })
        .collect();
    draw_dashed_polyline(painter, &points, 1.5, 3.0, 2.0, color);
}

/// Lasso tool: freehand dashed lasso loop
fn paint_lasso_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    // Irregular freehand loop
    let points = vec![
        egui::pos2(cx + s * 0.05, cy - s * 0.35),
        egui::pos2(cx + s * 0.30, cy - s * 0.25),
        egui::pos2(cx + s * 0.38, cy - s * 0.05),
        egui::pos2(cx + s * 0.30, cy + s * 0.20),
        egui::pos2(cx + s * 0.10, cy + s * 0.35),
        egui::pos2(cx - s * 0.15, cy + s * 0.30),
        egui::pos2(cx - s * 0.35, cy + s * 0.10),
        egui::pos2(cx - s * 0.30, cy - s * 0.15),
        egui::pos2(cx - s * 0.15, cy - s * 0.30),
        egui::pos2(cx + s * 0.05, cy - s * 0.35),
    ];
    draw_dashed_polyline(painter, &points, s * 0.06, s * 0.12, s * 0.08, color);
}

/// Polygonal Lasso: angular dashed polygon
fn paint_polygonal_lasso_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let points = vec![
        egui::pos2(cx - s * 0.10, cy - s * 0.35),
        egui::pos2(cx + s * 0.35, cy - s * 0.15),
        egui::pos2(cx + s * 0.20, cy + s * 0.30),
        egui::pos2(cx - s * 0.15, cy + s * 0.35),
        egui::pos2(cx - s * 0.35, cy + s * 0.05),
        egui::pos2(cx - s * 0.10, cy - s * 0.35),
    ];
    draw_dashed_polyline(painter, &points, s * 0.06, s * 0.12, s * 0.08, color);
}

/// Magnetic Lasso: angular polygon with dots at vertices
fn paint_magnetic_lasso_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let verts = vec![
        egui::pos2(cx - s * 0.10, cy - s * 0.35),
        egui::pos2(cx + s * 0.35, cy - s * 0.15),
        egui::pos2(cx + s * 0.20, cy + s * 0.30),
        egui::pos2(cx - s * 0.15, cy + s * 0.35),
        egui::pos2(cx - s * 0.35, cy + s * 0.05),
    ];
    let mut closed = verts.clone();
    closed.push(verts[0]);
    draw_dashed_polyline(painter, &closed, s * 0.06, s * 0.12, s * 0.08, color);
    // Anchor dots at vertices
    let dot_r = s * 0.05;
    for v in &verts {
        painter.rect_filled(
            egui::Rect::from_center_size(*v, egui::vec2(dot_r * 2.0, dot_r * 2.0)),
            0.0,
            color,
        );
    }
}

/// Magic Wand: angled wand with sparkles
fn paint_magic_wand_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let f = s / 24.0;

    // Transform SVG 24×24 viewbox coord → screen, rotated 45° so tip points upper-right
    let pt = |svg_x: f32, svg_y: f32| -> egui::Pos2 {
        let dx = svg_x - 12.0;
        let dy = svg_y - 12.0;
        let c = std::f32::consts::FRAC_1_SQRT_2;
        egui::pos2(cx + (dx * c - dy * c) * f, cy + (dx * c + dy * c) * f)
    };

    let hw: f32 = 1.3; // half-width of wand body

    // Tapered tip (filled triangle)
    painter.add(egui::Shape::convex_polygon(
        vec![pt(12.0, 6.5), pt(12.0 - hw, 9.0), pt(12.0 + hw, 9.0)],
        color,
        egui::Stroke::NONE,
    ));

    // Wand body (filled rectangle)
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(12.0 - hw, 9.0),
            pt(12.0 + hw, 9.0),
            pt(12.0 + hw, 21.0),
            pt(12.0 - hw, 21.0),
        ],
        color,
        egui::Stroke::NONE,
    ));

    // Grip band line
    painter.line_segment(
        [pt(12.0 - hw - 0.5, 11.0), pt(12.0 + hw + 0.5, 11.0)],
        egui::Stroke::new(1.0 * f, color),
    );

    // Sparkle star near tip
    let tip_screen = pt(12.0, 6.5);
    let scx = tip_screen.x - 2.5 * f;
    let scy = tip_screen.y - 2.5 * f;

    let arm = 3.5 * f;
    let diag = arm * 0.55;
    let main_stroke = egui::Stroke::new(1.3 * f, color);
    let diag_stroke = egui::Stroke::new(0.8 * f, color);

    // Cross arms (vertical + horizontal)
    painter.line_segment([egui::pos2(scx, scy - arm), egui::pos2(scx, scy + arm)], main_stroke);
    painter.line_segment([egui::pos2(scx - arm, scy), egui::pos2(scx + arm, scy)], main_stroke);
    // Diagonal arms (thinner)
    painter.line_segment([egui::pos2(scx - diag, scy - diag), egui::pos2(scx + diag, scy + diag)], diag_stroke);
    painter.line_segment([egui::pos2(scx + diag, scy - diag), egui::pos2(scx - diag, scy + diag)], diag_stroke);
    // Center dot
    painter.circle_filled(egui::pos2(scx, scy), 1.2 * f, color);
}

/// Pencil tool: angled pencil with filled tip, body outline, ferrule & eraser
fn paint_pencil_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let f = s / 24.0;

    // Transform SVG 24×24 viewbox coord → screen, rotated 45° so tip points lower-left
    let pt = |svg_x: f32, svg_y: f32| -> egui::Pos2 {
        let dx = svg_x - 12.0;
        let dy = svg_y - 12.0;
        let c = std::f32::consts::FRAC_1_SQRT_2;
        egui::pos2(cx + (dx * c - dy * c) * f, cy + (dx * c + dy * c) * f)
    };

    let stroke = egui::Stroke::new(1.5 * f, color);

    // Filled graphite tip (triangle)
    painter.add(egui::Shape::convex_polygon(
        vec![pt(9.5, 17.0), pt(12.0, 21.5), pt(14.5, 17.0)],
        color,
        egui::Stroke::NONE,
    ));

    // Body outline (rectangle)
    painter.add(egui::Shape::convex_polygon(
        vec![pt(9.5, 5.0), pt(14.5, 5.0), pt(14.5, 17.0), pt(9.5, 17.0)],
        egui::Color32::TRANSPARENT,
        stroke,
    ));

    // Ferrule line
    painter.line_segment([pt(9.5, 15.0), pt(14.5, 15.0)], stroke);

    // Eraser band line
    painter.line_segment([pt(9.5, 7.0), pt(14.5, 7.0)], stroke);

    // Eraser cap (rounded curve, approximated with segments)
    let cap = [
        pt(9.5, 5.0),
        pt(9.5, 3.8),
        pt(10.5, 3.0),
        pt(12.0, 2.7),
        pt(13.5, 3.0),
        pt(14.5, 3.8),
        pt(14.5, 5.0),
    ];
    for i in 0..cap.len() - 1 {
        painter.line_segment([cap[i], cap[i + 1]], stroke);
    }
}

/// Spray tool: spray can with dots
fn paint_spray_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.05, color);

    // Can body
    let can_top = cy + s * 0.05;
    let can_bot = cy + s * 0.40;
    let can_l = cx - s * 0.20;
    let can_r = cx + s * 0.10;
    painter.rect_stroke(
        egui::Rect::from_min_max(egui::pos2(can_l, can_top), egui::pos2(can_r, can_bot)),
        s * 0.03,
        stroke,
        egui::StrokeKind::Outside,
    );

    // Nozzle top
    let noz_l = cx - s * 0.10;
    let noz_r = cx + s * 0.00;
    let noz_top = cy - s * 0.05;
    painter.rect_stroke(
        egui::Rect::from_min_max(egui::pos2(noz_l, noz_top), egui::pos2(noz_r, can_top)),
        0.0,
        stroke,
        egui::StrokeKind::Outside,
    );

    // Spray dots (upper right area)
    let dot_r = s * 0.035;
    let dots = [
        (0.20, -0.20), (0.30, -0.10), (0.35, -0.25),
        (0.25, -0.35), (0.15, -0.30), (0.30, -0.40),
    ];
    for (dx, dy) in &dots {
        painter.circle_stroke(
            egui::pos2(cx + s * dx, cy + s * dy),
            dot_r,
            stroke,
        );
    }
}

/// Clone Stamp: rubber stamp
fn paint_clone_stamp_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.06, color);

    // Handle (top loop)
    let n = 20;
    let handle_cx = cx;
    let handle_cy = cy - s * 0.15;
    let handle_rx = s * 0.15;
    let handle_ry = s * 0.18;
    let points: Vec<egui::Pos2> = (0..=n)
        .map(|i| {
            let t = std::f32::consts::PI * (i as f32 / n as f32); // top half
            egui::pos2(handle_cx + handle_rx * t.cos(), handle_cy - handle_ry * t.sin())
        })
        .collect();
    for i in 0..points.len() - 1 {
        painter.line_segment([points[i], points[i + 1]], stroke);
    }

    // Neck
    painter.line_segment([
        egui::pos2(cx - s * 0.08, cy - s * 0.15),
        egui::pos2(cx - s * 0.08, cy + s * 0.05),
    ], stroke);
    painter.line_segment([
        egui::pos2(cx + s * 0.08, cy - s * 0.15),
        egui::pos2(cx + s * 0.08, cy + s * 0.05),
    ], stroke);

    // Stamp pad (bottom rectangle)
    let pad_top = cy + s * 0.05;
    let pad_bot = cy + s * 0.20;
    let pad_l = cx - s * 0.30;
    let pad_r = cx + s * 0.30;
    painter.rect_stroke(
        egui::Rect::from_min_max(egui::pos2(pad_l, pad_top), egui::pos2(pad_r, pad_bot)),
        s * 0.03,
        stroke,
        egui::StrokeKind::Outside,
    );

    // Base line
    let base_y = cy + s * 0.35;
    painter.line_segment([egui::pos2(pad_l, base_y), egui::pos2(pad_r, base_y)], stroke);
}

/// Eraser tool: rectangular eraser block at an angle
fn paint_eraser_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.06, color);

    // Eraser body — tilted rectangle
    let cos = 0.866_f32; // ~30 degrees
    let sin = 0.5_f32;
    let hw = s * 0.28; // half width
    let hh = s * 0.18; // half height

    let corners = [
        egui::pos2(cx + hw * cos - hh * sin, cy - hw * sin - hh * cos),
        egui::pos2(cx + hw * cos + hh * sin, cy - hw * sin + hh * cos),
        egui::pos2(cx - hw * cos + hh * sin, cy + hw * sin + hh * cos),
        egui::pos2(cx - hw * cos - hh * sin, cy + hw * sin - hh * cos),
    ];
    for i in 0..4 {
        painter.line_segment([corners[i], corners[(i + 1) % 4]], stroke);
    }

    // Divider line across the middle (eraser tip vs body)
    let mid_t = 0.35;
    let m1 = egui::pos2(
        corners[3].x + (corners[0].x - corners[3].x) * mid_t,
        corners[3].y + (corners[0].y - corners[3].y) * mid_t,
    );
    let m2 = egui::pos2(
        corners[2].x + (corners[1].x - corners[2].x) * mid_t,
        corners[2].y + (corners[1].y - corners[2].y) * mid_t,
    );
    painter.line_segment([m1, m2], stroke);

    // Eraser crumbs (small dashes below)
    let crumb_y = cy + s * 0.35;
    let thin = egui::Stroke::new(s * 0.05, color);
    painter.line_segment([egui::pos2(cx - s * 0.25, crumb_y), egui::pos2(cx - s * 0.15, crumb_y)], thin);
    painter.line_segment([egui::pos2(cx - s * 0.05, crumb_y), egui::pos2(cx + s * 0.05, crumb_y)], thin);
}

/// Paint Bucket: tilted bucket with paint drip
fn paint_fill_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.06, color);

    // Bucket body (tilted trapezoid)
    let tl = egui::pos2(cx - s * 0.25, cy - s * 0.15);
    let tr = egui::pos2(cx + s * 0.15, cy - s * 0.30);
    let br = egui::pos2(cx + s * 0.25, cy + s * 0.15);
    let bl = egui::pos2(cx - s * 0.15, cy + s * 0.25);
    painter.line_segment([tl, tr], stroke);
    painter.line_segment([tr, br], stroke);
    painter.line_segment([br, bl], stroke);
    painter.line_segment([bl, tl], stroke);

    // Handle (arc on top)
    let h_l = egui::pos2(cx - s * 0.10, cy - s * 0.15);
    let h_t = egui::pos2(cx + s * 0.05, cy - s * 0.35);
    let h_r = egui::pos2(cx + s * 0.15, cy - s * 0.25);
    painter.line_segment([h_l, h_t], stroke);
    painter.line_segment([h_t, h_r], stroke);

    // Paint drip (teardrop)
    let drip_top = egui::pos2(cx + s * 0.30, cy + s * 0.10);
    let drip_bot = egui::pos2(cx + s * 0.30, cy + s * 0.35);
    let drip_l = egui::pos2(cx + s * 0.24, cy + s * 0.28);
    let drip_r = egui::pos2(cx + s * 0.36, cy + s * 0.28);
    painter.line_segment([drip_top, drip_r], stroke);
    painter.line_segment([drip_top, drip_l], stroke);
    // Bottom curve
    let n = 8;
    for i in 0..n {
        let t0 = std::f32::consts::PI * (i as f32 / n as f32);
        let t1 = std::f32::consts::PI * ((i + 1) as f32 / n as f32);
        let p0 = egui::pos2(
            drip_bot.x + (drip_r.x - drip_bot.x) * t0.cos() * 0.8,
            drip_bot.y - (drip_bot.y - drip_r.y) * t0.sin(),
        );
        let p1 = egui::pos2(
            drip_bot.x + (drip_r.x - drip_bot.x) * t1.cos() * 0.8,
            drip_bot.y - (drip_bot.y - drip_r.y) * t1.sin(),
        );
        painter.line_segment([p0, p1], stroke);
    }
}

/// Gradient: checkerboard fade pattern (left dense → right sparse)
fn paint_gradient_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let inset = s * 0.10;
    let inner = rect.shrink(inset);
    let stroke = egui::Stroke::new(s * 0.04, color);

    // Outline
    painter.rect_stroke(inner, 0.0, stroke, egui::StrokeKind::Outside);

    // Fill with a dithered gradient: columns from left to right, decreasing fill
    let cols = 8;
    let rows = 6;
    let cell_w = inner.width() / cols as f32;
    let cell_h = inner.height() / rows as f32;
    for col in 0..cols {
        let fill_prob = 1.0 - (col as f32 / (cols - 1) as f32);
        for row in 0..rows {
            // Checkerboard dither: fill cell if (col+row) pattern meets probability
            let checker = ((col + row) % 2 == 0) || (fill_prob > 0.7);
            let extra = fill_prob > 0.3 && (col + row) % 3 == 0;
            if (checker && fill_prob > 0.15) || extra {
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(inner.min.x + col as f32 * cell_w, inner.min.y + row as f32 * cell_h),
                    egui::vec2(cell_w, cell_h),
                );
                painter.rect_filled(cell_rect, 0.0, color);
            }
        }
    }
}

/// Eyedropper: pipette/dropper
pub fn paint_eyedropper_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let f = s / 24.0;

    // Transform SVG 24×24 viewbox coord → screen, rotated 45° so tip points lower-left
    let pt = |svg_x: f32, svg_y: f32| -> egui::Pos2 {
        let dx = svg_x - 12.0;
        let dy = svg_y - 12.0;
        let c = std::f32::consts::FRAC_1_SQRT_2;
        egui::pos2(cx + (dx * c - dy * c) * f, cy + (dx * c + dy * c) * f)
    };

    let stroke = egui::Stroke::new(1.5 * f, color);
    let bw: f32 = 1.5; // half-width of body

    // Filled tip (triangle)
    painter.add(egui::Shape::convex_polygon(
        vec![pt(12.0, 21.5), pt(12.0 - bw, 17.5), pt(12.0 + bw, 17.5)],
        color,
        egui::Stroke::NONE,
    ));

    // Body barrel (filled rect, extends up into bulb circle for seamless join)
    painter.add(egui::Shape::convex_polygon(
        vec![
            pt(12.0 - bw, 17.5),
            pt(12.0 + bw, 17.5),
            pt(12.0 + bw, 9.0),
            pt(12.0 - bw, 9.0),
        ],
        color,
        egui::Stroke::NONE,
    ));

    // Collar band
    painter.line_segment(
        [pt(12.0 - bw - 0.5, 16.0), pt(12.0 + bw + 0.5, 16.0)],
        egui::Stroke::new(1.0 * f, color),
    );

    // Bulb (circle outline — bottom overlaps body top for seamless connection)
    let bulb_center = pt(12.0, 6.0);
    painter.circle_stroke(bulb_center, 3.2 * f, stroke);
}

/// Line tool: diagonal line with endpoints
fn paint_line_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let inset = s * 0.15;
    let stroke = egui::Stroke::new(s * 0.07, color);
    let p1 = egui::pos2(rect.min.x + inset, rect.max.y - inset);
    let p2 = egui::pos2(rect.max.x - inset, rect.min.y + inset);
    painter.line_segment([p1, p2], stroke);
    // Endpoint dots
    let dot_r = s * 0.05;
    painter.circle_filled(p1, dot_r, color);
    painter.circle_filled(p2, dot_r, color);
}

/// Curve tool: S-curve / bezier with control points
fn paint_curve_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let stroke = egui::Stroke::new(s * 0.06, color);

    let p0 = egui::pos2(rect.min.x + s * 0.12, rect.max.y - s * 0.20);
    let p3 = egui::pos2(rect.max.x - s * 0.12, rect.min.y + s * 0.20);
    // S-curve via cubic bezier approximation
    let cp1 = egui::pos2(rect.min.x + s * 0.60, rect.max.y - s * 0.50);
    let cp2 = egui::pos2(rect.max.x - s * 0.60, rect.min.y + s * 0.50);

    let n = 20;
    let mut prev = p0;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let mt = 1.0 - t;
        let x = mt * mt * mt * p0.x + 3.0 * mt * mt * t * cp1.x + 3.0 * mt * t * t * cp2.x + t * t * t * p3.x;
        let y = mt * mt * mt * p0.y + 3.0 * mt * mt * t * cp1.y + 3.0 * mt * t * t * cp2.y + t * t * t * p3.y;
        let curr = egui::pos2(x, y);
        painter.line_segment([prev, curr], stroke);
        prev = curr;
    }
    // Endpoint dots
    let dot_r = s * 0.05;
    painter.circle_filled(p0, dot_r, color);
    painter.circle_filled(p3, dot_r, color);
}

/// Rectangle tool: outline rectangle (solid stroke)
fn paint_rect_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let inset = s * 0.15;
    let stroke = egui::Stroke::new(s * 0.06, color);
    painter.rect_stroke(rect.shrink(inset), 0.0, stroke, egui::StrokeKind::Outside);
}

/// Filled Rectangle tool
fn paint_filled_rect_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let inset = s * 0.15;
    painter.rect_filled(rect.shrink(inset), 0.0, color);
}

/// Ellipse tool: outline ellipse (solid stroke)
fn paint_ellipse_tool_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let inset = s * 0.12;
    let inner = rect.shrink(inset);
    let stroke = egui::Stroke::new(s * 0.06, color);
    painter.circle_stroke(inner.center(), inner.width().min(inner.height()) / 2.0, stroke);
}

/// Filled Ellipse tool
fn paint_filled_ellipse_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let inset = s * 0.12;
    let inner = rect.shrink(inset);
    painter.circle_filled(inner.center(), inner.width().min(inner.height()) / 2.0, color);
}

/// Contour tool: pen nib / fountain pen
fn paint_contour_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.06, color);

    // Pen nib shape — pointed at bottom, widens at top
    let tip = egui::pos2(cx, cy + s * 0.35);
    let left = egui::pos2(cx - s * 0.20, cy - s * 0.15);
    let right = egui::pos2(cx + s * 0.20, cy - s * 0.15);
    let top_left = egui::pos2(cx - s * 0.15, cy - s * 0.35);
    let top_right = egui::pos2(cx + s * 0.15, cy - s * 0.35);

    painter.line_segment([tip, left], stroke);
    painter.line_segment([tip, right], stroke);
    painter.line_segment([left, top_left], stroke);
    painter.line_segment([right, top_right], stroke);
    painter.line_segment([top_left, top_right], stroke);

    // Center slit
    painter.line_segment([tip, egui::pos2(cx, cy - s * 0.10)], stroke);
}

/// Polygon tool: filled pentagon placeholder
fn paint_polygon_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let r = s * 0.35;
    let stroke = egui::Stroke::new(s * 0.06, color);

    // Pentagon vertices
    let mut pts = Vec::new();
    for i in 0..5 {
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 5.0;
        pts.push(egui::pos2(cx + r * angle.cos(), cy + r * angle.sin()));
    }

    let fill_color = color.linear_multiply(0.2);
    painter.add(egui::Shape::convex_polygon(pts, fill_color, stroke));
}

/// Text tool: letter "T"
fn paint_text_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let s = rect.width();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let stroke = egui::Stroke::new(s * 0.08, color);

    // Horizontal bar of T
    let bar_y = cy - s * 0.30;
    painter.line_segment([
        egui::pos2(cx - s * 0.30, bar_y),
        egui::pos2(cx + s * 0.30, bar_y),
    ], stroke);
    // Vertical stem of T
    painter.line_segment([
        egui::pos2(cx, bar_y),
        egui::pos2(cx, cy + s * 0.35),
    ], stroke);
    // Serifs
    let serif = egui::Stroke::new(s * 0.05, color);
    painter.line_segment([
        egui::pos2(cx - s * 0.10, cy + s * 0.35),
        egui::pos2(cx + s * 0.10, cy + s * 0.35),
    ], serif);
}

/// Blur tool icon: water droplet / teardrop shape
fn paint_blur_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let s = rect.width().min(rect.height());

    // Teardrop: pointed top, round bottom
    let top = egui::pos2(cx, cy - s * 0.38);
    let ctrl_left = egui::pos2(cx - s * 0.35, cy + s * 0.05);
    let ctrl_right = egui::pos2(cx + s * 0.35, cy + s * 0.05);
    let bottom = egui::pos2(cx, cy + s * 0.38);

    // Build droplet using a series of points approximating a teardrop
    let steps = 16;
    let mut points = Vec::with_capacity(steps * 2 + 1);

    // Left side: top → bottom via cubic bezier approx
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let it = 1.0 - t;
        let px = it * it * it * top.x + 3.0 * it * it * t * ctrl_left.x + 3.0 * it * t * t * bottom.x + t * t * t * bottom.x;
        let py = it * it * it * top.y + 3.0 * it * it * t * ctrl_left.y + 3.0 * it * t * t * bottom.y + t * t * t * bottom.y;
        points.push(egui::pos2(px, py));
    }
    // Right side: bottom → top via cubic bezier approx
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let it = 1.0 - t;
        let px = it * it * it * bottom.x + 3.0 * it * it * t * ctrl_right.x + 3.0 * it * t * t * top.x + t * t * t * top.x;
        let py = it * it * it * bottom.y + 3.0 * it * it * t * ctrl_right.y + 3.0 * it * t * t * top.y + t * t * t * top.y;
        points.push(egui::pos2(px, py));
    }

    let stroke = egui::Stroke::new(s * 0.08, color);
    painter.add(egui::Shape::closed_line(points, stroke));
}

/// Jumble tool icon: four scattered dots with crossing arrows
fn paint_jumble_icon(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let cx = rect.center().x;
    let cy = rect.center().y;
    let s = rect.width().min(rect.height());
    let stroke = egui::Stroke::new(s * 0.07, color);

    // Two crossing arrows forming an X
    // Arrow 1: top-left → bottom-right
    let tl = egui::pos2(cx - s * 0.30, cy - s * 0.30);
    let br = egui::pos2(cx + s * 0.30, cy + s * 0.30);
    painter.line_segment([tl, br], stroke);
    // Arrowhead at bottom-right
    painter.line_segment([br, egui::pos2(br.x - s * 0.12, br.y)], stroke);
    painter.line_segment([br, egui::pos2(br.x, br.y - s * 0.12)], stroke);

    // Arrow 2: top-right → bottom-left
    let tr = egui::pos2(cx + s * 0.30, cy - s * 0.30);
    let bl = egui::pos2(cx - s * 0.30, cy + s * 0.30);
    painter.line_segment([tr, bl], stroke);
    // Arrowhead at bottom-left
    painter.line_segment([bl, egui::pos2(bl.x + s * 0.12, bl.y)], stroke);
    painter.line_segment([bl, egui::pos2(bl.x, bl.y - s * 0.12)], stroke);

    // Scatter dots at corners to suggest randomness
    let dot_r = s * 0.04;
    painter.circle_filled(egui::pos2(cx - s * 0.15, cy - s * 0.05), dot_r, color);
    painter.circle_filled(egui::pos2(cx + s * 0.10, cy + s * 0.15), dot_r, color);
    painter.circle_filled(egui::pos2(cx + s * 0.18, cy - s * 0.18), dot_r, color);
    painter.circle_filled(egui::pos2(cx - s * 0.08, cy + s * 0.20), dot_r, color);
}

// ---------------------------------------------------------------------------
// Icon dispatcher
// ---------------------------------------------------------------------------

/// Paint the procedural icon for a tool. Returns true if an icon was painted.
fn paint_tool_icon(painter: &egui::Painter, rect: egui::Rect, tool: ActiveTool, color: egui::Color32) -> bool {
    match tool {
        ActiveTool::Move => { paint_move_icon(painter, rect, color); true }
        ActiveTool::Crop => { paint_crop_icon(painter, rect, color); true }
        ActiveTool::RectSelect => { paint_rect_marquee_icon(painter, rect, color); true }
        ActiveTool::EllipseSelect => { paint_ellipse_marquee_icon(painter, rect, color); true }
        ActiveTool::Lasso => { paint_lasso_icon(painter, rect, color); true }
        ActiveTool::PolygonalLasso => { paint_polygonal_lasso_icon(painter, rect, color); true }
        ActiveTool::MagneticLasso => { paint_magnetic_lasso_icon(painter, rect, color); true }
        ActiveTool::MagicWand => { paint_magic_wand_icon(painter, rect, color); true }
        ActiveTool::Pencil => { paint_pencil_icon(painter, rect, color); true }
        ActiveTool::Spray => { paint_spray_icon(painter, rect, color); true }
        ActiveTool::CloneStamp => { paint_clone_stamp_icon(painter, rect, color); true }
        ActiveTool::Eraser => { paint_eraser_icon(painter, rect, color); true }
        ActiveTool::FloodFill => { paint_fill_icon(painter, rect, color); true }
        ActiveTool::Gradient => { paint_gradient_icon(painter, rect, color); true }
        ActiveTool::Eyedropper => { paint_eyedropper_icon(painter, rect, color); true }
        ActiveTool::Line => { paint_line_icon(painter, rect, color); true }
        ActiveTool::Curve => { paint_curve_icon(painter, rect, color); true }
        ActiveTool::Rectangle => { paint_rect_icon(painter, rect, color); true }
        ActiveTool::FilledRect => { paint_filled_rect_icon(painter, rect, color); true }
        ActiveTool::Ellipse => { paint_ellipse_tool_icon(painter, rect, color); true }
        ActiveTool::FilledEllipse => { paint_filled_ellipse_icon(painter, rect, color); true }
        ActiveTool::Contour => { paint_contour_icon(painter, rect, color); true }
        ActiveTool::Polygon => { paint_polygon_icon(painter, rect, color); true }
        ActiveTool::Text => { paint_text_icon(painter, rect, color); true }
        ActiveTool::Blur => { paint_blur_icon(painter, rect, color); true }
        ActiveTool::Jumble => { paint_jumble_icon(painter, rect, color); true }
    }
}

/// Draw a small triangle in the bottom-right corner indicating sub-tools exist.
fn paint_submenu_triangle(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let size = 4.0;
    let br = rect.right_bottom() - egui::vec2(2.0, 2.0);
    let points = vec![
        br,
        br - egui::vec2(size, 0.0),
        br - egui::vec2(0.0, size),
    ];
    painter.add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
}

// ===========================================================================
// Icon button widgets
// ===========================================================================

/// A Photoshop-style icon-only tool button.
fn tool_icon_button(
    ui: &mut egui::Ui,
    tool: ActiveTool,
    selected: bool,
    icon_size: f32,
    has_submenu: bool,
) -> egui::Response {
    let padding = 4.0;
    let total = icon_size + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(total, total),
        egui::Sense::click(),
    );

    if ui.is_rect_visible(rect) {
        let rounding = ui.visuals().widgets.active.corner_radius;
        if selected {
            ui.painter().rect_filled(rect, rounding, ui.visuals().selection.bg_fill);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, rounding, ui.visuals().widgets.hovered.bg_fill);
        }

        let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(icon_size, icon_size));
        let color = if selected {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().text_color()
        };
        paint_tool_icon(ui.painter(), icon_rect, tool, color);

        if has_submenu {
            paint_submenu_triangle(ui.painter(), rect, color);
        }
    }

    let tooltip = format!("{} ({})", tool.label(), tool.shortcut());
    response.on_hover_text(tooltip)
}

/// A context menu row with inline procedural icon + tool name + shortcut key.
fn tool_context_menu_row(
    ui: &mut egui::Ui,
    tool: ActiveTool,
    is_current: bool,
) -> bool {
    let icon_size = MENU_ICON_SIZE;
    let padding = 4.0;
    let color = ui.visuals().text_color();

    let name = tool.label();
    let shortcut = tool.shortcut();

    let name_galley = ui.painter().layout_no_wrap(
        name.to_owned(),
        egui::FontId::default(),
        color,
    );
    let shortcut_galley = ui.painter().layout_no_wrap(
        shortcut.to_owned(),
        egui::FontId::proportional(11.0),
        ui.visuals().weak_text_color(),
    );

    let text_height = name_galley.size().y;
    let row_height = icon_size.max(text_height) + padding * 2.0;
    let shortcut_gap = 24.0;
    let desired_width = padding + icon_size + padding + name_galley.size().x + shortcut_gap + shortcut_galley.size().x + padding;

    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(desired_width.max(200.0), row_height),
        egui::Sense::click(),
    );

    if ui.is_rect_visible(rect) {
        let rounding = ui.visuals().widgets.active.corner_radius;
        if is_current {
            ui.painter().rect_filled(rect, rounding, ui.visuals().selection.bg_fill);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, rounding, ui.visuals().widgets.hovered.bg_fill);
        }

        let item_color = if is_current {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().text_color()
        };

        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + padding, rect.center().y - icon_size / 2.0),
            egui::vec2(icon_size, icon_size),
        );
        paint_tool_icon(ui.painter(), icon_rect, tool, item_color);

        let name_pos = egui::pos2(
            icon_rect.max.x + padding,
            rect.center().y - text_height / 2.0,
        );
        ui.painter().galley(name_pos, name_galley, item_color);

        let shortcut_pos = egui::pos2(
            rect.max.x - padding - shortcut_galley.size().x,
            rect.center().y - shortcut_galley.size().y / 2.0,
        );
        let shortcut_color = if is_current {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().weak_text_color()
        };
        ui.painter().galley(shortcut_pos, shortcut_galley, shortcut_color);
    }

    response.clicked()
}

// ===========================================================================
// Main toolbar panel
// ===========================================================================

/// Draw the toolbar panel on the left side.
/// Photoshop-style: icon-only buttons, right-click for sub-tools.
pub fn toolbar_panel(
    ui: &mut egui::Ui,
    active_tool: &mut ActiveTool,
    marquee_mode: &mut MarqueeMode,
    lasso_mode: &mut LassoMode,
    draw_mode: &mut DrawMode,
    fill_mode: &mut FillMode,
    line_mode: &mut LineMode,
    shape_mode: &mut ShapeMode,
    contour_mode: &mut ContourMode,
    blur_mode: &mut BlurMode,
) {
    ui.vertical(|ui| {
        // Slot 1: Move
        {
            let tool = ActiveTool::Move;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

        // Slot 2: Crop
        {
            let tool = ActiveTool::Crop;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

        // Slot 3: Marquee (Rect/Ellipse)
        {
            let marquee_tool = match *marquee_mode {
                MarqueeMode::Rectangular => ActiveTool::RectSelect,
                MarqueeMode::Elliptical => ActiveTool::EllipseSelect,
            };
            let selected = *active_tool == ActiveTool::RectSelect || *active_tool == ActiveTool::EllipseSelect;
            let response = tool_icon_button(ui, marquee_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = marquee_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::RectSelect, *marquee_mode == MarqueeMode::Rectangular) {
                    *marquee_mode = MarqueeMode::Rectangular;
                    *active_tool = ActiveTool::RectSelect;
                }
                if tool_context_menu_row(ui, ActiveTool::EllipseSelect, *marquee_mode == MarqueeMode::Elliptical) {
                    *marquee_mode = MarqueeMode::Elliptical;
                    *active_tool = ActiveTool::EllipseSelect;
                }
            });
        }

        // Slot 3: Lasso (Freehand/Polygonal/Magnetic)
        {
            let lasso_tool = match *lasso_mode {
                LassoMode::Freehand => ActiveTool::Lasso,
                LassoMode::Polygonal => ActiveTool::PolygonalLasso,
                LassoMode::Magnetic => ActiveTool::MagneticLasso,
            };
            let selected = matches!(*active_tool, ActiveTool::Lasso | ActiveTool::PolygonalLasso | ActiveTool::MagneticLasso);
            let response = tool_icon_button(ui, lasso_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = lasso_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::Lasso, *lasso_mode == LassoMode::Freehand) {
                    *lasso_mode = LassoMode::Freehand;
                    *active_tool = ActiveTool::Lasso;
                }
                if tool_context_menu_row(ui, ActiveTool::PolygonalLasso, *lasso_mode == LassoMode::Polygonal) {
                    *lasso_mode = LassoMode::Polygonal;
                    *active_tool = ActiveTool::PolygonalLasso;
                }
                if tool_context_menu_row(ui, ActiveTool::MagneticLasso, *lasso_mode == LassoMode::Magnetic) {
                    *lasso_mode = LassoMode::Magnetic;
                    *active_tool = ActiveTool::MagneticLasso;
                }
            });
        }

        // Slot 4: Magic Wand
        {
            let tool = ActiveTool::MagicWand;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

        ui.add_space(4.0);

        // Slot 5: Draw group (Pencil/Spray)
        {
            let draw_tool = match *draw_mode {
                DrawMode::Pencil => ActiveTool::Pencil,
                DrawMode::Spray => ActiveTool::Spray,
            };
            let selected = matches!(*active_tool, ActiveTool::Pencil | ActiveTool::Spray);
            let response = tool_icon_button(ui, draw_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = draw_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::Pencil, *draw_mode == DrawMode::Pencil) {
                    *draw_mode = DrawMode::Pencil;
                    *active_tool = ActiveTool::Pencil;
                }
                if tool_context_menu_row(ui, ActiveTool::Spray, *draw_mode == DrawMode::Spray) {
                    *draw_mode = DrawMode::Spray;
                    *active_tool = ActiveTool::Spray;
                }
            });
        }

        // Slot 6: Clone Stamp
        {
            let tool = ActiveTool::CloneStamp;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

        // Slot 7: Blur group (Blur/Jumble)
        {
            let blur_tool = match *blur_mode {
                BlurMode::Blur => ActiveTool::Blur,
                BlurMode::Jumble => ActiveTool::Jumble,
            };
            let selected = matches!(*active_tool, ActiveTool::Blur | ActiveTool::Jumble);
            let response = tool_icon_button(ui, blur_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = blur_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::Blur, *blur_mode == BlurMode::Blur) {
                    *blur_mode = BlurMode::Blur;
                    *active_tool = ActiveTool::Blur;
                }
                if tool_context_menu_row(ui, ActiveTool::Jumble, *blur_mode == BlurMode::Jumble) {
                    *blur_mode = BlurMode::Jumble;
                    *active_tool = ActiveTool::Jumble;
                }
            });
        }

        // Slot 8: Eraser
        {
            let tool = ActiveTool::Eraser;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

        ui.add_space(4.0);

        // Slot 8: Fill group (PaintBucket/Gradient)
        {
            let fill_tool = match *fill_mode {
                FillMode::PaintBucket => ActiveTool::FloodFill,
                FillMode::Gradient => ActiveTool::Gradient,
            };
            let selected = matches!(*active_tool, ActiveTool::FloodFill | ActiveTool::Gradient);
            let response = tool_icon_button(ui, fill_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = fill_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::FloodFill, *fill_mode == FillMode::PaintBucket) {
                    *fill_mode = FillMode::PaintBucket;
                    *active_tool = ActiveTool::FloodFill;
                }
                if tool_context_menu_row(ui, ActiveTool::Gradient, *fill_mode == FillMode::Gradient) {
                    *fill_mode = FillMode::Gradient;
                    *active_tool = ActiveTool::Gradient;
                }
            });
        }

        // Slot 9: Line group (Line/Curve)
        {
            let line_tool = match *line_mode {
                LineMode::Line => ActiveTool::Line,
                LineMode::Curve => ActiveTool::Curve,
            };
            let selected = matches!(*active_tool, ActiveTool::Line | ActiveTool::Curve);
            let response = tool_icon_button(ui, line_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = line_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::Line, *line_mode == LineMode::Line) {
                    *line_mode = LineMode::Line;
                    *active_tool = ActiveTool::Line;
                }
                if tool_context_menu_row(ui, ActiveTool::Curve, *line_mode == LineMode::Curve) {
                    *line_mode = LineMode::Curve;
                    *active_tool = ActiveTool::Curve;
                }
            });
        }

        // Slot 10: Shape group (Rect/FilledRect/Ellipse/FilledEllipse)
        {
            let shape_tool = match *shape_mode {
                ShapeMode::Rectangle => ActiveTool::Rectangle,
                ShapeMode::FilledRect => ActiveTool::FilledRect,
                ShapeMode::Ellipse => ActiveTool::Ellipse,
                ShapeMode::FilledEllipse => ActiveTool::FilledEllipse,
            };
            let selected = matches!(*active_tool, ActiveTool::Rectangle | ActiveTool::FilledRect | ActiveTool::Ellipse | ActiveTool::FilledEllipse);
            let response = tool_icon_button(ui, shape_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = shape_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::Rectangle, *shape_mode == ShapeMode::Rectangle) {
                    *shape_mode = ShapeMode::Rectangle;
                    *active_tool = ActiveTool::Rectangle;
                }
                if tool_context_menu_row(ui, ActiveTool::FilledRect, *shape_mode == ShapeMode::FilledRect) {
                    *shape_mode = ShapeMode::FilledRect;
                    *active_tool = ActiveTool::FilledRect;
                }
                if tool_context_menu_row(ui, ActiveTool::Ellipse, *shape_mode == ShapeMode::Ellipse) {
                    *shape_mode = ShapeMode::Ellipse;
                    *active_tool = ActiveTool::Ellipse;
                }
                if tool_context_menu_row(ui, ActiveTool::FilledEllipse, *shape_mode == ShapeMode::FilledEllipse) {
                    *shape_mode = ShapeMode::FilledEllipse;
                    *active_tool = ActiveTool::FilledEllipse;
                }
            });
        }

        ui.add_space(4.0);

        // Slot 11: Eyedropper
        {
            let tool = ActiveTool::Eyedropper;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

        // Slot 12: Contour group (Contour / Polygon)
        {
            let contour_tool = match *contour_mode {
                ContourMode::Contour => ActiveTool::Contour,
                ContourMode::Polygon => ActiveTool::Polygon,
            };
            let selected = matches!(*active_tool, ActiveTool::Contour | ActiveTool::Polygon);
            let response = tool_icon_button(ui, contour_tool, selected, TOOL_ICON_SIZE, true);
            if response.clicked() {
                *active_tool = contour_tool;
            }
            response.context_menu(|ui| {
                if tool_context_menu_row(ui, ActiveTool::Contour, *contour_mode == ContourMode::Contour) {
                    *contour_mode = ContourMode::Contour;
                    *active_tool = ActiveTool::Contour;
                }
                if tool_context_menu_row(ui, ActiveTool::Polygon, *contour_mode == ContourMode::Polygon) {
                    *contour_mode = ContourMode::Polygon;
                    *active_tool = ActiveTool::Polygon;
                }
            });
        }

        // Slot 13: Text
        {
            let tool = ActiveTool::Text;
            let selected = *active_tool == tool;
            let response = tool_icon_button(ui, tool, selected, TOOL_ICON_SIZE, false);
            if response.clicked() {
                *active_tool = tool;
            }
        }

    });
}
