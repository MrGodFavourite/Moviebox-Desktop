//! Lightweight vector icons drawn directly via egui::Painter so Linux and Windows
//! render identically without relying on system emoji/symbol fonts.

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

/// Right-pointing filled play triangle centered at `center`.
pub fn draw_play(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let half_h = size * 0.36;
    let left_x = center.x - size * 0.24;
    let right_x = center.x + size * 0.34;
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(left_x, center.y - half_h),
            Pos2::new(right_x, center.y),
            Pos2::new(left_x, center.y + half_h),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Magnifying-glass search icon centered at `center`.
pub fn draw_search(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let r = size * 0.30;
    let ring_center = Pos2::new(center.x - size * 0.08, center.y - size * 0.08);
    let stroke = Stroke::new((size * 0.11).max(1.4), color);
    painter.circle_stroke(ring_center, r, stroke);

    let dir = Vec2::new(0.707, 0.707);
    let start = ring_center + dir * r;
    let end = ring_center + dir * (r + size * 0.28);
    painter.line_segment([start, end], stroke);
}

/// 5-point star centered at `center`.
pub fn draw_star(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    let inner = radius * 0.42;
    let mut pts = [Pos2::ZERO; 10];
    for (i, pt) in pts.iter_mut().enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { radius } else { inner };
        *pt = Pos2::new(center.x + r * angle.cos(), center.y + r * angle.sin());
    }
    for i in 0..10 {
        let next = (i + 1) % 10;
        painter.add(Shape::convex_polygon(
            vec![center, pts[i], pts[next]],
            color,
            Stroke::NONE,
        ));
    }
}

/// Left-pointing back arrow centered at `center`.
pub fn draw_back_arrow(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.11).max(1.5), color);
    let half = size * 0.34;
    let left = Pos2::new(center.x - half, center.y);
    let right = Pos2::new(center.x + half, center.y);
    let top = Pos2::new(center.x - half * 0.15, center.y - half * 0.8);
    let bottom = Pos2::new(center.x - half * 0.15, center.y + half * 0.8);
    painter.line_segment([left, right], stroke);
    painter.line_segment([left, top], stroke);
    painter.line_segment([left, bottom], stroke);
}

/// Compass / Browse circle icon.
pub fn draw_browse(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.09).max(1.4), color);
    let r = size * 0.36;
    painter.circle_stroke(center, r, stroke);
    let d = r * 0.45;
    painter.line_segment(
        [
            Pos2::new(center.x - d, center.y + d),
            Pos2::new(center.x + d, center.y - d),
        ],
        stroke,
    );
}

/// Heart outline or filled icon.
pub fn draw_heart(painter: &Painter, center: Pos2, size: f32, color: Color32, filled: bool) {
    let r = size * 0.18;
    let left_c = Pos2::new(center.x - r * 0.9, center.y - r * 0.55);
    let right_c = Pos2::new(center.x + r * 0.9, center.y - r * 0.55);
    let bottom = Pos2::new(center.x, center.y + size * 0.34);
    if filled {
        painter.circle_filled(left_c, r, color);
        painter.circle_filled(right_c, r, color);
        painter.add(Shape::convex_polygon(
            vec![
                Pos2::new(center.x - r * 1.75, center.y - r * 0.15),
                Pos2::new(center.x + r * 1.75, center.y - r * 0.15),
                bottom,
            ],
            color,
            Stroke::NONE,
        ));
    } else {
        let stroke = Stroke::new((size * 0.09).max(1.4), color);
        painter.line_segment(
            [Pos2::new(center.x - r * 1.5, center.y - r * 0.2), bottom],
            stroke,
        );
        painter.line_segment(
            [Pos2::new(center.x + r * 1.5, center.y - r * 0.2), bottom],
            stroke,
        );
        painter.circle_stroke(left_c, r * 0.75, stroke);
        painter.circle_stroke(right_c, r * 0.75, stroke);
    }
}

/// Download arrow + tray icon.
pub fn draw_download(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.10).max(1.4), color);
    let h = size * 0.32;
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - h),
            Pos2::new(center.x, center.y + h * 0.55),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - h * 0.6, center.y),
            Pos2::new(center.x, center.y + h * 0.6),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + h * 0.6, center.y),
            Pos2::new(center.x, center.y + h * 0.6),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - h, center.y + h),
            Pos2::new(center.x + h, center.y + h),
        ],
        stroke,
    );
}

/// Clock / Watch History icon.
pub fn draw_clock(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.09).max(1.4), color);
    let r = size * 0.36;
    painter.circle_stroke(center, r, stroke);
    painter.line_segment([center, Pos2::new(center.x, center.y - r * 0.55)], stroke);
    painter.line_segment(
        [center, Pos2::new(center.x + r * 0.45, center.y + r * 0.15)],
        stroke,
    );
}

/// Live TV monitor icon.
pub fn draw_tv(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.09).max(1.4), color);
    let w = size * 0.76;
    let h = size * 0.52;
    let rect = Rect::from_center_size(Pos2::new(center.x, center.y - size * 0.05), Vec2::new(w, h));
    painter.rect_stroke(rect, CornerRadius::same(3), stroke, StrokeKind::Inside);
    painter.line_segment(
        [
            Pos2::new(center.x - w * 0.25, rect.max.y + size * 0.12),
            Pos2::new(center.x + w * 0.25, rect.max.y + size * 0.12),
        ],
        stroke,
    );
}

/// Addons / Sources stacked blocks icon.
pub fn draw_addons(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.09).max(1.4), color);
    let s = size * 0.28;
    let r1 = Rect::from_center_size(
        Pos2::new(center.x - s * 0.6, center.y - s * 0.6),
        Vec2::splat(s),
    );
    let r2 = Rect::from_center_size(
        Pos2::new(center.x + s * 0.6, center.y - s * 0.6),
        Vec2::splat(s),
    );
    let r3 = Rect::from_center_size(
        Pos2::new(center.x - s * 0.6, center.y + s * 0.6),
        Vec2::splat(s),
    );
    let r4 = Rect::from_center_size(
        Pos2::new(center.x + s * 0.6, center.y + s * 0.6),
        Vec2::splat(s),
    );
    for r in [r1, r2, r3, r4] {
        painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
    }
}

/// Gear / Settings icon.
pub fn draw_settings(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.09).max(1.3), color);
    let outer = size * 0.34;
    let inner = size * 0.14;
    painter.circle_stroke(center, inner, stroke);
    painter.circle_stroke(center, outer * 0.78, stroke);
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
        let p0 = Pos2::new(
            center.x + outer * 0.78 * a.cos(),
            center.y + outer * 0.78 * a.sin(),
        );
        let p1 = Pos2::new(
            center.x + outer * 1.05 * a.cos(),
            center.y + outer * 1.05 * a.sin(),
        );
        painter.line_segment([p0, p1], stroke);
    }
}

/// Circular reload / refresh icon centered at `center`.
pub fn draw_reload(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let stroke = Stroke::new((size * 0.10).max(1.4), color);
    let r = size * 0.32;
    let steps = 14;
    let start_angle = -std::f32::consts::FRAC_PI_4;
    let sweep = std::f32::consts::TAU * 0.78;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = start_angle + sweep * (i as f32 / steps as f32);
        pts.push(Pos2::new(center.x + r * a.cos(), center.y + r * a.sin()));
    }
    for pair in pts.windows(2) {
        painter.line_segment([pair[0], pair[1]], stroke);
    }
    // Arrowhead at the start_angle tip
    let tip = pts[0];
    let head = size * 0.18;
    painter.line_segment(
        [tip, Pos2::new(tip.x - head, tip.y - head * 0.15)],
        stroke,
    );
    painter.line_segment(
        [tip, Pos2::new(tip.x + head * 0.15, tip.y - head)],
        stroke,
    );
}
