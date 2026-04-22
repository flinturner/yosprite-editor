use yoyopix_core::Point;

/// Generates canvas points from raw input events.
pub trait Controller: Send {
    /// Called on mouse press. Returns initial point(s).
    fn on_press(&mut self, pos: Point) -> Vec<Point>;

    /// Called on mouse move while pressed. Returns updated point(s).
    fn on_move(&mut self, pos: Point) -> Vec<Point>;

    /// Called on mouse release. Returns final point(s).
    fn on_release(&mut self, pos: Point) -> Vec<Point>;
}

/// Freehand controller: emits every mouse position as-is.
pub struct FreehandController {
    last_pos: Option<Point>,
}

impl FreehandController {
    pub fn new() -> Self {
        Self { last_pos: None }
    }
}

impl Controller for FreehandController {
    fn on_press(&mut self, pos: Point) -> Vec<Point> {
        self.last_pos = Some(pos);
        vec![pos]
    }

    fn on_move(&mut self, pos: Point) -> Vec<Point> {
        let result = if let Some(last) = self.last_pos {
            vec![last, pos]
        } else {
            vec![pos]
        };
        self.last_pos = Some(pos);
        result
    }

    fn on_release(&mut self, pos: Point) -> Vec<Point> {
        self.last_pos = None;
        vec![pos]
    }
}

/// Two-points controller: tracks start point and current endpoint.
/// Used for line, rectangle, ellipse tools.
pub struct TwoPointsController {
    start: Option<Point>,
}

impl TwoPointsController {
    pub fn new() -> Self {
        Self { start: None }
    }
}

impl Controller for TwoPointsController {
    fn on_press(&mut self, pos: Point) -> Vec<Point> {
        self.start = Some(pos);
        vec![pos, pos]
    }

    fn on_move(&mut self, pos: Point) -> Vec<Point> {
        if let Some(start) = self.start {
            vec![start, pos]
        } else {
            vec![pos, pos]
        }
    }

    fn on_release(&mut self, pos: Point) -> Vec<Point> {
        let start = self.start.take().unwrap_or(pos);
        vec![start, pos]
    }
}

/// Path controller: accumulates ALL points during a drag stroke.
/// Returns the full accumulated path on every event.
/// Designed for TracePolicy::Preview where the intertwine needs the
/// complete path to compute a closed polygon fill.
pub struct PathController {
    path: Vec<Point>,
}

impl PathController {
    pub fn new() -> Self {
        Self { path: Vec::new() }
    }
}

impl Controller for PathController {
    fn on_press(&mut self, pos: Point) -> Vec<Point> {
        self.path.clear();
        self.path.push(pos);
        self.path.clone()
    }

    fn on_move(&mut self, pos: Point) -> Vec<Point> {
        if self.path.last() != Some(&pos) {
            self.path.push(pos);
        }
        self.path.clone()
    }

    fn on_release(&mut self, pos: Point) -> Vec<Point> {
        if self.path.last() != Some(&pos) {
            self.path.push(pos);
        }
        let result = self.path.clone();
        self.path.clear();
        result
    }
}
