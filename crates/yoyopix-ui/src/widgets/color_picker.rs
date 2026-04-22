use egui;

/// Convert HSV to RGB. h: 0..360, s: 0..1, v: 0..1. Returns [r, g, b] in 0..1.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    if s <= 0.0 {
        return [v, v, v];
    }

    let h = ((h % 360.0) + 360.0) % 360.0;
    let h = h / 60.0;
    let i = h.floor() as u32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));

    match i % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Convert RGB (0..1 each) to HSV. Returns [h (0..360), s (0..1), v (0..1)].
/// Note: When s=0 or v=0, hue is undefined; returns 0.0 for hue in those cases.
pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;

    let v = max;
    let s = if max > 0.0 { d / max } else { 0.0 };

    let h = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / d) % 6.0)
    } else if (max - g).abs() < 1e-6 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };

    let h = ((h % 360.0) + 360.0) % 360.0;

    [h, s, v]
}

/// Draw a Saturation-Value square for the given hue.
/// Returns true if the value changed.
pub fn sv_square(ui: &mut egui::Ui, size: f32, hue: f32, sat: &mut f32, val: &mut f32) -> bool {
    let desired_size = egui::vec2(size, size);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click_and_drag());

    let mut changed = false;

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let new_s = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let new_v = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
            *sat = new_s;
            *val = new_v;
            changed = true;
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let mut mesh = egui::Mesh::default();

        let subdivs: usize = 16;
        let step = 1.0 / subdivs as f32;

        // Create vertices: (subdivs+1) x (subdivs+1) grid
        for iy in 0..=subdivs {
            let v_val = 1.0 - iy as f32 * step;
            for ix in 0..=subdivs {
                let s_val = ix as f32 * step;
                let [r, g, b] = hsv_to_rgb(hue, s_val, v_val);
                let color = egui::Color32::from_rgb(
                    (r * 255.0) as u8,
                    (g * 255.0) as u8,
                    (b * 255.0) as u8,
                );
                let pos = egui::pos2(
                    rect.left() + s_val * rect.width(),
                    rect.top() + (1.0 - v_val) * rect.height(),
                );
                mesh.vertices.push(egui::epaint::Vertex {
                    pos,
                    uv: egui::epaint::WHITE_UV,
                    color,
                });
            }
        }

        // Create triangles
        let cols = subdivs + 1;
        for iy in 0..subdivs {
            for ix in 0..subdivs {
                let i = (iy * cols + ix) as u32;
                let c = cols as u32;
                mesh.indices.push(i);
                mesh.indices.push(i + 1);
                mesh.indices.push(i + c);

                mesh.indices.push(i + 1);
                mesh.indices.push(i + c + 1);
                mesh.indices.push(i + c);
            }
        }

        painter.add(egui::Shape::mesh(mesh));

        // Draw crosshair circle at current (S, V) position
        let cx = rect.left() + *sat * rect.width();
        let cy = rect.top() + (1.0 - *val) * rect.height();
        let crosshair_pos = egui::pos2(cx, cy);
        let radius = 5.0;
        painter.circle_stroke(crosshair_pos, radius + 1.0, egui::Stroke::new(1.5, egui::Color32::BLACK));
        painter.circle_stroke(crosshair_pos, radius, egui::Stroke::new(1.5, egui::Color32::WHITE));
    }

    changed
}

/// Draw a vertical hue bar.
/// Returns true if the hue changed.
pub fn hue_bar_vertical(ui: &mut egui::Ui, width: f32, height: f32, hue: &mut f32) -> bool {
    let desired_size = egui::vec2(width, height);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click_and_drag());

    let mut changed = false;

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let new_hue = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0) * 360.0;
            *hue = new_hue;
            changed = true;
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let mut mesh = egui::Mesh::default();

        // 7 hue stops: R->Y->G->C->B->M->R
        let hue_stops: [(f32, [u8; 3]); 7] = [
            (0.0,   [255, 0,   0  ]),
            (60.0,  [255, 255, 0  ]),
            (120.0, [0,   255, 0  ]),
            (180.0, [0,   255, 255]),
            (240.0, [0,   0,   255]),
            (300.0, [255, 0,   255]),
            (360.0, [255, 0,   0  ]),
        ];

        for (i, &(h, [r, g, b])) in hue_stops.iter().enumerate() {
            let t = h / 360.0;
            let y = rect.top() + t * rect.height();
            let color = egui::Color32::from_rgb(r, g, b);

            // Left vertex
            mesh.vertices.push(egui::epaint::Vertex {
                pos: egui::pos2(rect.left(), y),
                uv: egui::epaint::WHITE_UV,
                color,
            });
            // Right vertex
            mesh.vertices.push(egui::epaint::Vertex {
                pos: egui::pos2(rect.right(), y),
                uv: egui::epaint::WHITE_UV,
                color,
            });

            if i > 0 {
                let base = (i as u32 - 1) * 2;
                mesh.indices.push(base);
                mesh.indices.push(base + 1);
                mesh.indices.push(base + 2);

                mesh.indices.push(base + 1);
                mesh.indices.push(base + 3);
                mesh.indices.push(base + 2);
            }
        }

        painter.add(egui::Shape::mesh(mesh));

        // Draw marker line at current hue
        let marker_y = rect.top() + (*hue / 360.0).clamp(0.0, 1.0) * rect.height();
        painter.line_segment(
            [egui::pos2(rect.left() - 2.0, marker_y), egui::pos2(rect.right() + 2.0, marker_y)],
            egui::Stroke::new(1.0, egui::Color32::BLACK),
        );
        painter.line_segment(
            [egui::pos2(rect.left() - 1.0, marker_y), egui::pos2(rect.right() + 1.0, marker_y)],
            egui::Stroke::new(2.0, egui::Color32::WHITE),
        );
    }

    changed
}

/// Draw a horizontal alpha bar with checkerboard background.
/// Returns true if the alpha changed.
pub fn alpha_bar_horizontal(ui: &mut egui::Ui, width: f32, height: f32, color_rgb: [f32; 3], alpha: &mut f32) -> bool {
    let desired_size = egui::vec2(width, height);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click_and_drag());

    let mut changed = false;

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let new_alpha = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            *alpha = new_alpha;
            changed = true;
        }
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();

        // Draw checkerboard background
        let check_size: f32 = 4.0;
        let light = egui::Color32::from_gray(200);
        let dark = egui::Color32::from_gray(150);

        let mut y = rect.top();
        let mut row = 0;
        while y < rect.bottom() {
            let mut x = rect.left();
            let mut col = 0;
            while x < rect.right() {
                let check_rect = egui::Rect::from_min_size(
                    egui::pos2(x, y),
                    egui::vec2(
                        check_size.min(rect.right() - x),
                        check_size.min(rect.bottom() - y),
                    ),
                );
                let color = if (row + col) % 2 == 0 { light } else { dark };
                painter.rect_filled(check_rect, 0.0, color);
                x += check_size;
                col += 1;
            }
            y += check_size;
            row += 1;
        }

        // Draw gradient from transparent to full color
        let mut mesh = egui::Mesh::default();

        let r = (color_rgb[0] * 255.0) as u8;
        let g = (color_rgb[1] * 255.0) as u8;
        let b = (color_rgb[2] * 255.0) as u8;

        let transparent = egui::Color32::from_rgba_unmultiplied(r, g, b, 0);
        let opaque = egui::Color32::from_rgba_unmultiplied(r, g, b, 255);

        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.left_top(),
            uv: egui::epaint::WHITE_UV,
            color: transparent,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.right_top(),
            uv: egui::epaint::WHITE_UV,
            color: opaque,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.right_bottom(),
            uv: egui::epaint::WHITE_UV,
            color: opaque,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.left_bottom(),
            uv: egui::epaint::WHITE_UV,
            color: transparent,
        });

        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);

        painter.add(egui::Shape::mesh(mesh));

        // Draw marker line at current alpha
        let marker_x = rect.left() + *alpha * rect.width();
        painter.line_segment(
            [egui::pos2(marker_x, rect.top() - 2.0), egui::pos2(marker_x, rect.bottom() + 2.0)],
            egui::Stroke::new(1.0, egui::Color32::BLACK),
        );
        painter.line_segment(
            [egui::pos2(marker_x, rect.top() - 1.0), egui::pos2(marker_x, rect.bottom() + 1.0)],
            egui::Stroke::new(2.0, egui::Color32::WHITE),
        );
    }

    changed
}

/// Convert a color [r,g,b,a] (0..1 each) to hex string (#RRGGBB or #RRGGBBAA).
pub fn color_to_hex(color: [f32; 4]) -> String {
    let r = (color[0] * 255.0).round() as u8;
    let g = (color[1] * 255.0).round() as u8;
    let b = (color[2] * 255.0).round() as u8;
    let a = (color[3] * 255.0).round() as u8;
    if a == 255 {
        format!("#{:02X}{:02X}{:02X}", r, g, b)
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", r, g, b, a)
    }
}

// --- HSV Triangle Color Picker (Krita-style) ---

#[derive(Clone, Copy, Default, PartialEq)]
enum HueTriangleDrag {
    #[default]
    None,
    DragHue,
    DragSV,
}

/// Draw a Krita-style HSV triangle: outer hue ring + inner SV triangle.
/// `size` is the total diameter. `hue`: 0..360, `sat`/`val`: 0..1.
/// Returns true if any value changed.
pub fn hue_triangle(
    ui: &mut egui::Ui,
    size: f32,
    hue: &mut f32,
    sat: &mut f32,
    val: &mut f32,
) -> bool {
    let desired_size = egui::vec2(size, size);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click_and_drag());
    let mut changed = false;

    let center = rect.center();
    let total_radius = size / 2.0;
    let ring_width = (size * 0.075).max(4.0);
    let outer_radius = total_radius;
    let inner_radius = total_radius - ring_width;
    let tri_radius = inner_radius * 0.96;

    // Fixed triangle vertices (do not rotate with hue).
    // Black vertex at top, white at bottom-left, color at bottom-right.
    let fixed_angle = std::f32::consts::FRAC_PI_2; // 90 degrees = pointing up
    let black_vtx = egui::pos2(
        center.x + fixed_angle.cos() * tri_radius,
        center.y - fixed_angle.sin() * tri_radius,
    );
    let white_vtx = egui::pos2(
        center.x + (fixed_angle + std::f32::consts::TAU / 3.0).cos() * tri_radius,
        center.y - (fixed_angle + std::f32::consts::TAU / 3.0).sin() * tri_radius,
    );
    let color_vtx = egui::pos2(
        center.x + (fixed_angle + 2.0 * std::f32::consts::TAU / 3.0).cos() * tri_radius,
        center.y - (fixed_angle + 2.0 * std::f32::consts::TAU / 3.0).sin() * tri_radius,
    );
    let hue_rad = hue.to_radians();

    // --- Interaction ---
    let drag_id = ui.id().with("hue_tri_drag");
    let mut drag_mode: HueTriangleDrag = ui.memory_mut(|m| {
        *m.data.get_temp_mut_or_default::<HueTriangleDrag>(drag_id)
    });

    if response.drag_started() {
        if let Some(pos) = response.interact_pointer_pos() {
            let dist = ((pos.x - center.x).powi(2) + (pos.y - center.y).powi(2)).sqrt();
            if dist >= inner_radius && dist <= outer_radius {
                drag_mode = HueTriangleDrag::DragHue;
            } else if point_in_triangle(pos, color_vtx, black_vtx, white_vtx) {
                drag_mode = HueTriangleDrag::DragSV;
            }
        }
    }

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            match drag_mode {
                HueTriangleDrag::DragHue => {
                    let dx = pos.x - center.x;
                    let dy = -(pos.y - center.y);
                    let mut new_hue = dy.atan2(dx).to_degrees();
                    if new_hue < 0.0 { new_hue += 360.0; }
                    *hue = new_hue;
                    changed = true;
                }
                HueTriangleDrag::DragSV => {
                    let (s_new, v_new) = pos_to_sv(pos, color_vtx, black_vtx, white_vtx);
                    *sat = s_new;
                    *val = v_new;
                    changed = true;
                }
                HueTriangleDrag::None => {
                    // Single click: detect region and apply
                    if response.clicked() {
                        if let Some(click_pos) = response.interact_pointer_pos() {
                            let dist = ((click_pos.x - center.x).powi(2) + (click_pos.y - center.y).powi(2)).sqrt();
                            if dist >= inner_radius && dist <= outer_radius {
                                let dx = click_pos.x - center.x;
                                let dy = -(click_pos.y - center.y);
                                let mut new_hue = dy.atan2(dx).to_degrees();
                                if new_hue < 0.0 { new_hue += 360.0; }
                                *hue = new_hue;
                                changed = true;
                            } else if point_in_triangle(click_pos, color_vtx, black_vtx, white_vtx) {
                                let (s_new, v_new) = pos_to_sv(click_pos, color_vtx, black_vtx, white_vtx);
                                *sat = s_new;
                                *val = v_new;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }

    if !response.dragged() {
        drag_mode = HueTriangleDrag::None;
    }

    ui.memory_mut(|m| m.data.insert_temp(drag_id, drag_mode));

    // --- Rendering ---
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();

        // Dark circle background behind triangle
        painter.circle_filled(center, inner_radius, egui::Color32::from_gray(40));

        // Hue ring
        draw_hue_ring(painter, center, inner_radius, outer_radius);

        // SV triangle
        draw_sv_triangle(painter, *hue, color_vtx, black_vtx, white_vtx);

        // Hue indicator on ring
        let ring_mid = (inner_radius + outer_radius) / 2.0;
        let indicator_pos = egui::pos2(
            center.x + hue_rad.cos() * ring_mid,
            center.y - hue_rad.sin() * ring_mid,
        );
        painter.circle_stroke(indicator_pos, 5.0, egui::Stroke::new(2.0, egui::Color32::BLACK));
        painter.circle_stroke(indicator_pos, 4.0, egui::Stroke::new(1.5, egui::Color32::WHITE));

        // SV cursor in triangle
        let cursor_pos = sv_to_pos(*sat, *val, color_vtx, black_vtx, white_vtx);
        painter.circle_stroke(cursor_pos, 6.0, egui::Stroke::new(1.5, egui::Color32::BLACK));
        painter.circle_stroke(cursor_pos, 5.0, egui::Stroke::new(1.5, egui::Color32::WHITE));
    }

    changed
}

/// Draw the hue ring as a mesh of angular segments.
fn draw_hue_ring(painter: &egui::Painter, center: egui::Pos2, inner_r: f32, outer_r: f32) {
    let num_segments: usize = 64;
    let mut mesh = egui::Mesh::default();

    for i in 0..=num_segments {
        let angle = i as f32 * std::f32::consts::TAU / num_segments as f32;
        let hue_deg = angle.to_degrees() % 360.0;
        let [r, g, b] = hsv_to_rgb(hue_deg, 1.0, 1.0);
        let color = egui::Color32::from_rgb(
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
        );

        // Inner vertex
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(center.x + angle.cos() * inner_r, center.y - angle.sin() * inner_r),
            uv: egui::epaint::WHITE_UV,
            color,
        });
        // Outer vertex
        mesh.vertices.push(egui::epaint::Vertex {
            pos: egui::pos2(center.x + angle.cos() * outer_r, center.y - angle.sin() * outer_r),
            uv: egui::epaint::WHITE_UV,
            color,
        });

        if i > 0 {
            let base = ((i - 1) * 2) as u32;
            // Two triangles per segment quad
            mesh.indices.push(base);
            mesh.indices.push(base + 1);
            mesh.indices.push(base + 2);

            mesh.indices.push(base + 1);
            mesh.indices.push(base + 3);
            mesh.indices.push(base + 2);
        }
    }

    painter.add(egui::Shape::mesh(mesh));
}

/// Draw the SV triangle with barycentric subdivision for smooth gradients.
fn draw_sv_triangle(
    painter: &egui::Painter,
    hue: f32,
    color_vtx: egui::Pos2,
    black_vtx: egui::Pos2,
    white_vtx: egui::Pos2,
) {
    let n: usize = 10; // subdivision level
    let mut mesh = egui::Mesh::default();

    // Generate vertices on a triangular grid using barycentric coordinates.
    // Index (i, j) where i + j <= n. k = n - i - j.
    // Barycentric weights: a = i/n (color_vtx), b = j/n (black_vtx), c = k/n (white_vtx)
    for i in 0..=n {
        for j in 0..=(n - i) {
            let k = n - i - j;
            let a = i as f32 / n as f32;
            let b = j as f32 / n as f32;
            let c = k as f32 / n as f32;

            let pos = egui::pos2(
                a * color_vtx.x + b * black_vtx.x + c * white_vtx.x,
                a * color_vtx.y + b * black_vtx.y + c * white_vtx.y,
            );

            // Convert barycentric to S,V: V = a + c, S = a / V
            let v = (a + c).max(0.001);
            let s = (a / v).clamp(0.0, 1.0);
            let [r, g, bl] = hsv_to_rgb(hue, s, v.clamp(0.0, 1.0));
            let color = egui::Color32::from_rgb(
                (r * 255.0) as u8,
                (g * 255.0) as u8,
                (bl * 255.0) as u8,
            );

            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: egui::epaint::WHITE_UV,
                color,
            });
        }
    }

    // Generate triangle indices.
    // Vertex at (i, j) has index: sum_{row=0}^{i-1} (n - row + 1) + j
    // = i*(n+1) - i*(i-1)/2 + j
    let vertex_index = |i: usize, j: usize| -> u32 {
        // Row i starts at sum_{row=0}^{i-1} (n - row + 1) = i*(n+1) - i*(i-1)/2
        let row_start = i * (n + 1) - (i * i.saturating_sub(1)) / 2;
        (row_start + j) as u32
    };

    for i in 0..n {
        for j in 0..(n - i) {
            // Upward triangle: (i,j), (i,j+1), (i+1,j)
            mesh.indices.push(vertex_index(i, j));
            mesh.indices.push(vertex_index(i, j + 1));
            mesh.indices.push(vertex_index(i + 1, j));

            // Downward triangle (only if valid): (i,j+1), (i+1,j+1), (i+1,j)
            if j + 1 <= n - (i + 1) {
                mesh.indices.push(vertex_index(i, j + 1));
                mesh.indices.push(vertex_index(i + 1, j + 1));
                mesh.indices.push(vertex_index(i + 1, j));
            }
        }
    }

    painter.add(egui::Shape::mesh(mesh));
}

/// Test if a point is inside a triangle using barycentric coordinates.
fn point_in_triangle(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2, c: egui::Pos2) -> bool {
    let v0x = c.x - a.x;
    let v0y = c.y - a.y;
    let v1x = b.x - a.x;
    let v1y = b.y - a.y;
    let v2x = p.x - a.x;
    let v2y = p.y - a.y;

    let dot00 = v0x * v0x + v0y * v0y;
    let dot01 = v0x * v1x + v0y * v1y;
    let dot02 = v0x * v2x + v0y * v2y;
    let dot11 = v1x * v1x + v1y * v1y;
    let dot12 = v1x * v2x + v1y * v2y;

    let inv_denom = 1.0 / (dot00 * dot11 - dot01 * dot01);
    let u = (dot11 * dot02 - dot01 * dot12) * inv_denom;
    let v = (dot00 * dot12 - dot01 * dot02) * inv_denom;

    u >= 0.0 && v >= 0.0 && u + v <= 1.0
}

/// Compute barycentric coordinates of point p with respect to triangle (a, b, c).
fn barycentric(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2, c: egui::Pos2) -> (f32, f32, f32) {
    let v0x = b.x - a.x;
    let v0y = b.y - a.y;
    let v1x = c.x - a.x;
    let v1y = c.y - a.y;
    let v2x = p.x - a.x;
    let v2y = p.y - a.y;

    let d00 = v0x * v0x + v0y * v0y;
    let d01 = v0x * v1x + v0y * v1y;
    let d11 = v1x * v1x + v1y * v1y;
    let d20 = v2x * v0x + v2y * v0y;
    let d21 = v2x * v1x + v2y * v1y;

    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-10 {
        return (1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0);
    }

    let bary_b = (d11 * d20 - d01 * d21) / denom;
    let bary_c = (d00 * d21 - d01 * d20) / denom;
    let bary_a = 1.0 - bary_b - bary_c;

    (bary_a, bary_b, bary_c)
}

/// Clamp barycentric coordinates so they all stay >= 0 (project onto nearest edge).
fn clamp_barycentric(a: f32, b: f32, c: f32) -> (f32, f32, f32) {
    if a >= 0.0 && b >= 0.0 && c >= 0.0 {
        return (a, b, c);
    }

    if a < 0.0 {
        // Outside edge BC (a=0), project onto BC
        let sum = b + c;
        if sum > 0.0 {
            return (0.0, (b / sum).clamp(0.0, 1.0), (c / sum).clamp(0.0, 1.0));
        }
        return (0.0, 0.5, 0.5);
    }
    if b < 0.0 {
        // Outside edge AC (b=0)
        let sum = a + c;
        if sum > 0.0 {
            return ((a / sum).clamp(0.0, 1.0), 0.0, (c / sum).clamp(0.0, 1.0));
        }
        return (0.5, 0.0, 0.5);
    }
    // c < 0.0: outside edge AB (c=0)
    let sum = a + b;
    if sum > 0.0 {
        return ((a / sum).clamp(0.0, 1.0), (b / sum).clamp(0.0, 1.0), 0.0);
    }
    (0.5, 0.5, 0.0)
}

/// Convert a screen position to (saturation, value) in the SV triangle.
/// Clamps to triangle bounds when the point is outside.
fn pos_to_sv(pos: egui::Pos2, color_vtx: egui::Pos2, black_vtx: egui::Pos2, white_vtx: egui::Pos2) -> (f32, f32) {
    let (a, b, c) = barycentric(pos, color_vtx, black_vtx, white_vtx);
    let (a, _b, c) = clamp_barycentric(a, b, c);
    // a = color_vtx weight (S=1,V=1), b = black_vtx weight (V=0), c = white_vtx weight (S=0,V=1)
    let v = (a + c).max(0.001);
    let s = (a / v).clamp(0.0, 1.0);
    (s, v.clamp(0.0, 1.0))
}

/// Convert (saturation, value) to a screen position in the SV triangle.
fn sv_to_pos(s: f32, v: f32, color_vtx: egui::Pos2, black_vtx: egui::Pos2, white_vtx: egui::Pos2) -> egui::Pos2 {
    let a = s * v;
    let b = 1.0 - v;
    let c = (1.0 - s) * v;
    egui::pos2(
        a * color_vtx.x + b * black_vtx.x + c * white_vtx.x,
        a * color_vtx.y + b * black_vtx.y + c * white_vtx.y,
    )
}

/// Parse a hex color string (#RGB, #RRGGBB, or #RRGGBBAA) into [r,g,b,a] (0..1).
pub fn hex_to_color(hex: &str) -> Option<[f32; 4]> {
    let hex = hex.trim_start_matches('#');
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some([
                (r * 17) as f32 / 255.0,
                (g * 17) as f32 / 255.0,
                (b * 17) as f32 / 255.0,
                1.0,
            ])
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                1.0,
            ])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some([
                r as f32 / 255.0,
                g as f32 / 255.0,
                b as f32 / 255.0,
                a as f32 / 255.0,
            ])
        }
        _ => None,
    }
}
