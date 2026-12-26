//! 2576x1449 letterboxed design canvas transform and drawing primitives.

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, TextureHandle,
    Vec2,
};

pub const DESIGN_W: f32 = 2576.0;
pub const DESIGN_H: f32 = 1449.0;

#[derive(Debug, Clone, Copy)]
pub struct Canvas {
    pub origin: Pos2,
    pub scale: f32,
    pub bounds: Rect,
}

impl Canvas {
    pub fn fit(available: Rect) -> Self {
        let aw = available.width().max(1.0);
        let ah = available.height().max(1.0);
        let scale = (aw / DESIGN_W).min(ah / DESIGN_H);
        let scaled_w = DESIGN_W * scale;
        let scaled_h = DESIGN_H * scale;
        let origin = Pos2::new(
            available.min.x + (aw - scaled_w) * 0.5,
            available.min.y + (ah - scaled_h) * 0.5,
        );
        let bounds = Rect::from_min_size(origin, Vec2::new(scaled_w, scaled_h));
        Self {
            origin,
            scale,
            bounds,
        }
    }

    pub fn s(&self, v: f32) -> f32 {
        v * self.scale
    }

    pub fn pos(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(
            self.origin.x + x * self.scale,
            self.origin.y + y * self.scale,
        )
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.pos(x, y), Vec2::new(w * self.scale, h * self.scale))
    }

    pub fn radius(&self, r: f32) -> CornerRadius {
        let px = (r * self.scale).round().clamp(0.0, 255.0) as u8;
        CornerRadius::same(px)
    }

    pub fn draw_panel(
        &self,
        painter: &Painter,
        rect: Rect,
        radius_design: f32,
        fill: Color32,
        stroke: Option<(f32, Color32)>,
    ) {
        let cr = self.radius(radius_design);
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, cr, fill);
        }
        if let Some((width_design, color)) = stroke {
            if width_design > 0.0 && color != Color32::TRANSPARENT {
                painter.rect_stroke(
                    rect,
                    cr,
                    Stroke::new((width_design * self.scale).max(1.0), color),
                    StrokeKind::Inside,
                );
            }
        }
    }

    /// Draws single-line text clipped cleanly with an ellipsis if it exceeds `max_width_design`.
    /// Never slices UTF-8 strings by byte index.
    pub fn draw_text_ellipsis(
        &self,
        painter: &Painter,
        pos: Pos2,
        align: Align2,
        text: &str,
        font: FontId,
        color: Color32,
        max_width_design: f32,
    ) -> Rect {
        let max_w = (max_width_design * self.scale).max(12.0);
        let mut job = LayoutJob::single_section(
            text.to_owned(),
            TextFormat {
                font_id: font,
                color,
                ..Default::default()
            },
        );
        job.wrap.max_width = max_w;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.overflow_character = Some('…');

        let galley = painter.layout_job(job);
        let galley_size = galley.size();
        let draw_pos = align.anchor_size(pos, galley_size).min;
        painter.galley(draw_pos, galley, color);
        Rect::from_min_size(draw_pos, galley_size)
    }

    /// Draws a texture filling `rect` with aspect-preserving center crop (ContentScale.Crop).
    pub fn draw_image_cover(
        &self,
        painter: &Painter,
        tex: &TextureHandle,
        rect: Rect,
        radius_design: f32,
    ) {
        let tex_size = tex.size_vec2();
        if tex_size.x <= 0.0 || tex_size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let tex_aspect = tex_size.x / tex_size.y;
        let rect_aspect = rect.width() / rect.height();

        let uv = if tex_aspect > rect_aspect {
            let keep = rect_aspect / tex_aspect;
            let pad = (1.0 - keep) * 0.5;
            Rect::from_min_max(Pos2::new(pad, 0.0), Pos2::new(1.0 - pad, 1.0))
        } else {
            let keep = tex_aspect / rect_aspect;
            let pad = (1.0 - keep) * 0.5;
            Rect::from_min_max(Pos2::new(0.0, pad), Pos2::new(1.0, 1.0 - pad))
        };

        let shape = egui::epaint::RectShape::filled(
            rect,
            self.radius(radius_design),
            Color32::WHITE,
        )
        .with_texture(tex.id(), uv);
        painter.add(egui::Shape::Rect(shape));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterboxes_16_9_and_ultrawide_correctly() {
        let exact = Canvas::fit(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)));
        assert!((exact.bounds.width() - 1280.0).abs() < 1.0);
        assert!((exact.bounds.height() - 720.0).abs() < 1.0);

        let wide = Canvas::fit(Rect::from_min_size(Pos2::ZERO, Vec2::new(2560.0, 720.0)));
        assert!((wide.bounds.height() - 720.0).abs() < 1.0);
        assert!(wide.origin.x > 600.0);
    }
}
