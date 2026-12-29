//! Fluid desktop viewport canvas and drawing primitives (1:1 logical desktop pixels,
//! no 2576x1449 letterboxing).

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, TextureHandle,
    Vec2,
};

#[allow(dead_code)]
pub const DESIGN_W: f32 = 1280.0;
#[allow(dead_code)]
pub const DESIGN_H: f32 = 800.0;

#[derive(Debug, Clone, Copy)]
pub struct Canvas {
    pub origin: Pos2,
    pub scale: f32,
    pub bounds: Rect,
}

impl Canvas {
    /// Adapts fluidly to the entire available desktop window without letterboxing.
    pub fn fit(available: Rect) -> Self {
        let w = available.width().max(1.0);
        let h = available.height().max(1.0);
        let bounds = Rect::from_min_size(available.min, Vec2::new(w, h));
        Self {
            origin: available.min,
            scale: 1.0,
            bounds,
        }
    }

    pub fn width(&self) -> f32 {
        self.bounds.width()
    }

    pub fn height(&self) -> f32 {
        self.bounds.height()
    }

    /// Computes a responsive grid column count for `avail_w` given a minimum card width and gutter.
    pub fn responsive_cols(
        avail_w: f32,
        min_card_w: f32,
        gap: f32,
        min_cols: usize,
        max_cols: usize,
    ) -> usize {
        let raw = ((avail_w + gap) / (min_card_w + gap)).floor() as usize;
        raw.clamp(min_cols, max_cols)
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
        radius_px: f32,
        fill: Color32,
        stroke: Option<(f32, Color32)>,
    ) {
        let cr = self.radius(radius_px);
        if fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, cr, fill);
        }
        if let Some((width_px, color)) = stroke {
            if width_px > 0.0 && color != Color32::TRANSPARENT {
                painter.rect_stroke(
                    rect,
                    cr,
                    Stroke::new((width_px * self.scale).max(1.0), color),
                    StrokeKind::Inside,
                );
            }
        }
    }

    /// Draws single-line text clipped cleanly with an ellipsis if it exceeds `max_width_px`.
    /// Never slices UTF-8 strings by byte index.
    pub fn draw_text_ellipsis(
        &self,
        painter: &Painter,
        pos: Pos2,
        align: Align2,
        text: &str,
        font: FontId,
        color: Color32,
        max_width_px: f32,
    ) -> Rect {
        let max_w = (max_width_px * self.scale).max(12.0);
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
        radius_px: f32,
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

        let shape =
            egui::epaint::RectShape::filled(rect, self.radius(radius_px), fade_in_tint(painter, tex))
                .with_texture(tex.id(), uv);
        painter.add(egui::Shape::Rect(shape));
    }

    /// Draws a texture fitted inside `rect` preserving aspect ratio without cropping.
    pub fn draw_image_contain(
        &self,
        painter: &Painter,
        tex: &TextureHandle,
        rect: Rect,
        radius_px: f32,
    ) {
        let tex_size = tex.size_vec2();
        if tex_size.x <= 0.0 || tex_size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let scale = (rect.width() / tex_size.x).min(rect.height() / tex_size.y);
        let draw_size = tex_size * scale;
        let draw_rect = Rect::from_center_size(rect.center(), draw_size);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let shape =
            egui::epaint::RectShape::filled(draw_rect, self.radius(radius_px), fade_in_tint(painter, tex))
                .with_texture(tex.id(), uv);
        painter.add(egui::Shape::Rect(shape));
    }
}

/// Tint that fades a texture in over its first 220 ms on screen. Repaints are
/// requested only while the fade is running.
fn fade_in_tint(painter: &Painter, tex: &TextureHandle) -> Color32 {
    let ctx = painter.ctx();
    let now = ctx.input(|i| i.time);
    let id = egui::Id::new(("image_fade", tex.id()));
    let start = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    let t = ((now - start) / 0.22).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    let ease_out = 1.0 - (1.0 - t) * (1.0 - t);
    Color32::from_white_alpha((ease_out * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_standard_and_ultrawide_windows_fluidly() {
        let std_win = Canvas::fit(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0)));
        assert!((std_win.bounds.width() - 1280.0).abs() < 0.5);
        assert!((std_win.bounds.height() - 800.0).abs() < 0.5);
        assert_eq!(std_win.origin, Pos2::ZERO);

        let wide = Canvas::fit(Rect::from_min_size(Pos2::ZERO, Vec2::new(2560.0, 1080.0)));
        assert!((wide.bounds.width() - 2560.0).abs() < 0.5);
        assert!((wide.bounds.height() - 1080.0).abs() < 0.5);
        assert_eq!(wide.origin, Pos2::ZERO);

        assert_eq!(Canvas::responsive_cols(1232.0, 185.0, 16.0, 3, 6), 6);
        assert_eq!(Canvas::responsive_cols(1232.0, 270.0, 16.0, 2, 4), 4);
    }
}
