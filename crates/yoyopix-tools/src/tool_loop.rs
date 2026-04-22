use std::collections::HashSet;
use yoyopix_core::{Point, Rgba};
use yoyopix_core::selection::Selection;
use crate::controller::Controller;
use crate::intertwine::{Intertwine, AsLines};
use crate::point_shape::PointShape;
use crate::ink::Ink;

/// A pixel change record: (x, y, old_color, new_color)
pub type PixelChange = (u32, u32, Rgba, Rgba);

/// Input event types that drive the tool loop.
pub enum InputEvent {
    Press(Point),
    Move(Point),
    Release(Point),
    /// Directly supply both endpoints, bypassing the controller's start tracking.
    /// Used for center-expand mode (Ctrl) where p0 and p1 are pre-computed.
    TwoPoints(Point, Point),
    /// Like TwoPoints but commits (finalizes) the stroke.
    TwoPointsRelease(Point, Point),
    /// Supply four control points for bezier preview (no commit).
    FourPoints(Point, Point, Point, Point),
    /// Supply four control points and commit (finalize) the stroke.
    FourPointsRelease(Point, Point, Point, Point),
    /// Supply a dynamic list of points for polygon preview (no commit).
    MultiPoints(Vec<Point>),
    /// Supply a dynamic list of points and commit (finalize) the stroke.
    MultiPointsRelease(Vec<Point>),
}

/// Whether the tool draws incrementally or previews then commits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TracePolicy {
    /// Accumulate strokes as mouse moves (pencil, eraser).
    Accumulate,
    /// Preview shape while dragging, commit on release (line, rect, ellipse).
    Preview,
}

/// Streaming pixel-perfect filter that removes L-shaped corner artifacts.
///
/// Maintains the full filtered stroke path. Each new pixel is checked against
/// the last two in the path — if they form a 90-degree corner (L-shape), the
/// middle pixel is dropped. This produces clean 8-connected diagonal lines.
struct PixelPerfectFilter {
    final_pixels: Vec<Point>,
}

impl PixelPerfectFilter {
    fn new() -> Self {
        Self { final_pixels: Vec::new() }
    }

    /// Feed a new pixel from the Bresenham stream. Returns true if the last
    /// pixel in `final_pixels` was replaced (i.e. an L-shape was detected and
    /// the canvas needs a full redraw from backup).
    fn add_pixel(&mut self, p: Point) -> bool {
        // Deduplicate consecutive identical points
        if self.final_pixels.last() == Some(&p) {
            return false;
        }

        if self.final_pixels.len() < 2 {
            self.final_pixels.push(p);
            return false;
        }

        let len = self.final_pixels.len();
        let a = self.final_pixels[len - 2];
        let b = self.final_pixels[len - 1];
        let c = p;

        if is_l_shape(a, b, c) {
            // Replace B with C — the middle pixel is the corner artifact
            self.final_pixels[len - 1] = c;
            true // signal that a pixel was removed
        } else {
            self.final_pixels.push(c);
            false
        }
    }
}

/// Check if three points form an L-shape (corner artifact).
/// A and C are diagonal, B is the 90-degree bridge between them.
fn is_l_shape(a: Point, b: Point, c: Point) -> bool {
    let dx_ac = (c.x - a.x).abs();
    let dy_ac = (c.y - a.y).abs();
    if dx_ac != 1 || dy_ac != 1 {
        return false;
    }
    // B shares one coordinate with A and the other with C (the corner)
    (b.x == a.x && b.y == c.y) || (b.x == c.x && b.y == a.y)
}

/// Orchestrates a full drawing stroke from press to release.
/// Composes Controller + Intertwine + PointShape + Ink.
pub struct ToolLoop {
    controller: Box<dyn Controller>,
    intertwine: Box<dyn Intertwine>,
    point_shape: Box<dyn PointShape>,
    ink: Box<dyn Ink>,
    brush_size: u32,
    fg_color: Rgba,
    trace_policy: TracePolicy,
    changes: Vec<PixelChange>,
    /// Backup of image data for Preview mode (restored between moves).
    backup: Option<Vec<u8>>,
    active: bool,
    /// When set, only pixels inside this selection mask are affected.
    selection_mask: Option<Selection>,
    /// Pixel-perfect streaming filter (active when pixel_perfect=true and brush_size=1).
    pp_filter: Option<PixelPerfectFilter>,
    /// Whether this tool loop manages its own backup. Mirror loops set this to false
    /// so they don't clobber the main loop's rendering when restoring.
    manages_backup: bool,
    /// When Some, tracks which pixels have been painted this stroke.
    /// Prevents applying ink to the same pixel twice within one stroke.
    touched_pixels: Option<HashSet<(u32, u32)>>,
}

impl ToolLoop {
    pub fn new(
        controller: Box<dyn Controller>,
        intertwine: Box<dyn Intertwine>,
        point_shape: Box<dyn PointShape>,
        ink: Box<dyn Ink>,
        brush_size: u32,
        fg_color: Rgba,
        trace_policy: TracePolicy,
        pixel_perfect: bool,
    ) -> Self {
        // Pixel-perfect only works with 1px brush in Accumulate mode
        let pp_active = pixel_perfect
            && brush_size == 1
            && trace_policy == TracePolicy::Accumulate;
        let touched_pixels = if ink.once_per_stroke() {
            Some(HashSet::new())
        } else {
            None
        };
        Self {
            controller,
            intertwine,
            point_shape,
            ink,
            brush_size,
            fg_color,
            trace_policy,
            changes: Vec::new(),
            backup: None,
            active: false,
            selection_mask: None,
            pp_filter: if pp_active { Some(PixelPerfectFilter::new()) } else { None },
            manages_backup: true,
            touched_pixels,
        }
    }

    /// Set the selection mask. Only pixels inside the mask will be affected.
    pub fn set_selection_mask(&mut self, mask: Option<Selection>) {
        self.selection_mask = mask;
    }

    /// Set whether this tool loop manages its own backup. Mirror loops should
    /// set this to false so the main loop's backup/restore cycle isn't clobbered.
    pub fn set_manages_backup(&mut self, v: bool) {
        self.manages_backup = v;
    }

    /// Restore the backup image if one exists. Used by the canvas to coordinate
    /// multiple tool loops (main + mirrors) sharing the same target image.
    pub fn restore_backup(&self, target: &mut yoyopix_core::Image) {
        if let Some(ref backup) = self.backup {
            target.data_mut().copy_from_slice(backup);
        }
    }

    /// Clear the touched-pixel set (if active). Called before full repaints
    /// from backup so every pixel in the replayed path gets painted.
    fn clear_touched(&mut self) {
        if let Some(ref mut touched) = self.touched_pixels {
            touched.clear();
        }
    }

    /// Apply ink to a single expanded point, respecting selection mask and
    /// per-stroke uniqueness. Returns true if a pixel was changed.
    fn try_apply_ink(&mut self, ep: Point, target: &mut yoyopix_core::Image) -> bool {
        // Selection mask check
        if let Some(ref sel) = self.selection_mask {
            if ep.x < 0 || ep.y < 0 || !sel.is_selected(ep.x as u32, ep.y as u32) {
                return false;
            }
        }
        // Per-stroke uniqueness check
        if let Some(ref mut touched) = self.touched_pixels {
            if ep.x >= 0 && ep.y >= 0 {
                if !touched.insert((ep.x as u32, ep.y as u32)) {
                    return false;
                }
            }
        }
        // Apply ink
        if let Some(change) = self.ink.apply(ep, self.fg_color, target) {
            self.changes.push(change);
            true
        } else {
            false
        }
    }

    /// Process an input event. Writes directly to the provided image.
    /// Returns true if any pixels were changed (canvas needs redraw).
    pub fn process_event(&mut self, event: InputEvent, target: &mut yoyopix_core::Image) -> bool {
        match self.trace_policy {
            TracePolicy::Accumulate => self.process_accumulate(event, target),
            TracePolicy::Preview => self.process_preview(event, target),
        }
    }

    fn process_accumulate(&mut self, event: InputEvent, target: &mut yoyopix_core::Image) -> bool {
        if self.pp_filter.is_some() {
            return self.process_accumulate_pp(event, target);
        }

        let points = match event {
            InputEvent::Press(pos) => {
                self.active = true;
                self.controller.on_press(pos)
            }
            InputEvent::Move(pos) => self.controller.on_move(pos),
            InputEvent::Release(pos) => {
                self.active = false;
                self.controller.on_release(pos)
            }
            InputEvent::TwoPoints(p0, p1) => vec![p0, p1],
            InputEvent::TwoPointsRelease(p0, p1) => {
                self.active = false;
                vec![p0, p1]
            }
            InputEvent::FourPoints(p0, p1, p2, p3) => vec![p0, p1, p2, p3],
            InputEvent::FourPointsRelease(p0, p1, p2, p3) => {
                self.active = false;
                vec![p0, p1, p2, p3]
            }
            InputEvent::MultiPoints(pts) => pts,
            InputEvent::MultiPointsRelease(pts) => {
                self.active = false;
                pts
            }
        };

        let path = self.intertwine.intertwine(&points);
        let mut changed = false;
        for p in path {
            let expanded = self.point_shape.expand(p, self.brush_size);
            for ep in expanded {
                if self.try_apply_ink(ep, target) {
                    changed = true;
                }
            }
        }
        changed
    }

    /// Pixel-perfect accumulate mode: uses a backup + full redraw approach.
    /// On each input event, new Bresenham pixels are fed through the streaming
    /// pixel-perfect filter. If any L-shape is detected (a pixel was removed),
    /// the canvas is restored from backup and the entire filtered path is
    /// repainted. This prevents "holes" from erasing pixels on the live canvas.
    fn process_accumulate_pp(&mut self, event: InputEvent, target: &mut yoyopix_core::Image) -> bool {
        let is_press = matches!(event, InputEvent::Press(_));
        let do_backup = self.manages_backup;

        let points = match event {
            InputEvent::Press(pos) => {
                self.active = true;
                if do_backup {
                    // Save backup of the canvas before the stroke begins
                    self.backup = Some(target.data().to_vec());
                }
                self.controller.on_press(pos)
            }
            InputEvent::Move(pos) => self.controller.on_move(pos),
            InputEvent::Release(pos) => {
                self.active = false;
                self.controller.on_release(pos)
            }
            InputEvent::TwoPoints(p0, p1) => vec![p0, p1],
            InputEvent::TwoPointsRelease(p0, p1) => {
                self.active = false;
                vec![p0, p1]
            }
            InputEvent::FourPoints(p0, p1, p2, p3) => vec![p0, p1, p2, p3],
            InputEvent::FourPointsRelease(p0, p1, p2, p3) => {
                self.active = false;
                vec![p0, p1, p2, p3]
            }
            InputEvent::MultiPoints(pts) => pts,
            InputEvent::MultiPointsRelease(pts) => {
                self.active = false;
                pts
            }
        };

        // Generate Bresenham pixels for this segment
        let segment_pixels = AsLines.intertwine(&points);

        // Feed each pixel through the streaming filter and clone the result
        // so the filter borrow is released before we call &mut self methods.
        let (any_removed, all_pixels) = {
            let filter = self.pp_filter.as_mut().unwrap();
            let mut removed = false;
            for p in &segment_pixels {
                if filter.add_pixel(*p) {
                    removed = true;
                }
            }
            (removed, filter.final_pixels.clone())
        };

        if !do_backup {
            // Mirror loop: the main loop may restore from backup at any time,
            // erasing our previously accumulated pixels. Always do a full repaint
            // of our entire filtered path to stay in sync.
            self.changes.clear();
            self.clear_touched();
            for p in &all_pixels {
                let expanded = self.point_shape.expand(*p, self.brush_size);
                for ep in expanded {
                    self.try_apply_ink(ep, target);
                }
            }
        } else if any_removed || is_press {
            // An L-shape was removed — restore backup and repaint everything
            if let Some(ref backup) = self.backup {
                target.data_mut().copy_from_slice(backup);
            }
            self.changes.clear();
            self.clear_touched();

            // Repaint the entire filtered path
            for p in &all_pixels {
                let expanded = self.point_shape.expand(*p, self.brush_size);
                for ep in expanded {
                    self.try_apply_ink(ep, target);
                }
            }
        } else {
            // No L-shape removed — just paint the new segment pixels incrementally.
            for p in &segment_pixels {
                let expanded = self.point_shape.expand(*p, self.brush_size);
                for ep in expanded {
                    self.try_apply_ink(ep, target);
                }
            }
        }

        // On release, clear PP state and backup
        if !self.active && do_backup {
            self.backup = None;
        }

        !segment_pixels.is_empty()
    }

    fn process_preview(&mut self, event: InputEvent, target: &mut yoyopix_core::Image) -> bool {
        // Helper: only save/restore backup if this loop manages its own backup.
        // Mirror loops set manages_backup=false so they draw on top of the main
        // loop's rendering instead of each clobbering the others.
        let do_backup = self.manages_backup;

        match event {
            InputEvent::Press(pos) => {
                self.active = true;
                if do_backup {
                    self.backup = Some(target.data().to_vec());
                }
                self.changes.clear();
                let points = self.controller.on_press(pos);
                self.apply_shape(&points, target);
                true
            }
            InputEvent::Move(pos) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                let points = self.controller.on_move(pos);
                self.apply_shape(&points, target);
                true
            }
            InputEvent::Release(pos) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                let points = self.controller.on_release(pos);
                self.apply_shape(&points, target);
                self.active = false;
                if do_backup {
                    self.backup = None;
                }
                true
            }
            InputEvent::TwoPoints(p0, p1) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                self.apply_shape(&[p0, p1], target);
                true
            }
            InputEvent::TwoPointsRelease(p0, p1) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                self.apply_shape(&[p0, p1], target);
                self.active = false;
                if do_backup {
                    self.backup = None;
                }
                true
            }
            InputEvent::FourPoints(p0, p1, p2, p3) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                self.apply_shape(&[p0, p1, p2, p3], target);
                true
            }
            InputEvent::FourPointsRelease(p0, p1, p2, p3) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                self.apply_shape(&[p0, p1, p2, p3], target);
                self.active = false;
                if do_backup {
                    self.backup = None;
                }
                true
            }
            InputEvent::MultiPoints(ref pts) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                self.apply_shape(pts, target);
                true
            }
            InputEvent::MultiPointsRelease(ref pts) => {
                if do_backup {
                    if let Some(ref backup) = self.backup {
                        target.data_mut().copy_from_slice(backup);
                    }
                }
                self.changes.clear();
                self.clear_touched();
                self.apply_shape(pts, target);
                self.active = false;
                if do_backup {
                    self.backup = None;
                }
                true
            }
        }
    }

    fn apply_shape(&mut self, points: &[Point], target: &mut yoyopix_core::Image) {
        let path = self.intertwine.intertwine(points);
        for p in path {
            let expanded = self.point_shape.expand(p, self.brush_size);
            for ep in expanded {
                self.try_apply_ink(ep, target);
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Cancel the stroke: restore the backup image and deactivate without
    /// recording any changes. Used when the user aborts mid-stroke (e.g. Esc).
    pub fn cancel(mut self, target: &mut yoyopix_core::Image) {
        if let Some(ref backup) = self.backup {
            target.data_mut().copy_from_slice(backup);
        }
        self.active = false;
        self.backup = None;
    }

    /// Finalize the stroke and return all pixel changes (for undo).
    pub fn finish(self) -> Vec<PixelChange> {
        self.changes
    }

    /// Take the changes without consuming self.
    pub fn take_changes(&mut self) -> Vec<PixelChange> {
        std::mem::take(&mut self.changes)
    }
}
