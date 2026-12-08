//! Low-level `tiny-skia` drawing helpers, embedded Archivo font rasterization,
//! and crisp Lucide-style 24-grid vector icons.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use golem_core::Rgba;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

const FONT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Archivo-Regular.ttf");
const FONT_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Archivo-Medium.ttf");
const FONT_SEMIBOLD: &[u8] =
    include_bytes!("../../../assets/fonts/ArchivoSemiExpanded-SemiBold.ttf");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
}

#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub const fn right(&self) -> f32 {
        self.x + self.w
    }

    pub const fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub const fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }
}

pub struct Fonts {
    regular: FontRef<'static>,
    medium: FontRef<'static>,
    semibold: FontRef<'static>,
}

impl Fonts {
    pub fn load() -> Self {
        Self {
            regular: FontRef::try_from_slice(FONT_REGULAR).expect("embedded Archivo-Regular.ttf"),
            medium: FontRef::try_from_slice(FONT_MEDIUM).expect("embedded Archivo-Medium.ttf"),
            semibold: FontRef::try_from_slice(FONT_SEMIBOLD)
                .expect("embedded ArchivoSemiExpanded-SemiBold.ttf"),
        }
    }

    fn font(&self, weight: Weight) -> &FontRef<'static> {
        match weight {
            Weight::Regular => &self.regular,
            Weight::Medium => &self.medium,
            Weight::SemiBold => &self.semibold,
        }
    }

    pub fn measure(&self, text: &str, size_px: f32, weight: Weight) -> f32 {
        let font = self.font(weight);
        let scaled = font.as_scaled(PxScale::from(size_px));
        let mut width = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                width += scaled.kern(p, gid);
            }
            width += scaled.h_advance(gid);
            prev = Some(gid);
        }
        width
    }
}

pub struct Canvas<'a> {
    pub pixmap: &'a mut Pixmap,
    pub fonts: &'a Fonts,
    pub scale: f32,
}

impl<'a> Canvas<'a> {
    pub fn new(pixmap: &'a mut Pixmap, fonts: &'a Fonts, scale: f32) -> Self {
        Self {
            pixmap,
            fonts,
            scale: scale.max(1.0),
        }
    }

    pub fn clear(&mut self, color: Rgba) {
        self.pixmap.fill(to_color(color));
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Rgba) {
        let Some(path) = rounded_rect_path(rect, 0.0, self.scale) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(to_color(color));
        paint.anti_alias = false;
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    pub fn fill_rounded_rect(&mut self, rect: Rect, radius: f32, color: Rgba) {
        let Some(path) = rounded_rect_path(rect, radius, self.scale) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(to_color(color));
        paint.anti_alias = true;
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    pub fn stroke_rounded_rect(&mut self, rect: Rect, radius: f32, stroke_w: f32, color: Rgba) {
        let inset = stroke_w * 0.5;
        let r = Rect::new(
            rect.x + inset,
            rect.y + inset,
            (rect.w - stroke_w).max(0.0),
            (rect.h - stroke_w).max(0.0),
        );
        let Some(path) = rounded_rect_path(r, (radius - inset).max(0.0), self.scale) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(to_color(color));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (stroke_w * self.scale).max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.pixmap
            .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// Subtle multi-pass soft drop shadow for floating overlays & modals.
    pub fn draw_soft_shadow(&mut self, rect: Rect, radius: f32, base: Rgba) {
        let passes = [
            (10.0f32, 10.0f32, 0.20f32),
            (5.0, 5.0, 0.30),
            (2.0, 2.0, 0.40),
        ];
        for (spread, dy, mul) in passes {
            let r = Rect::new(
                rect.x - spread * 0.5,
                rect.y + dy,
                rect.w + spread,
                rect.h + spread * 0.5,
            );
            let a = ((f32::from(base.a)) * mul).round().clamp(0.0, 255.0) as u8;
            self.fill_rounded_rect(r, radius + spread * 0.4, base.with_alpha(a));
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        let Some(path) =
            PathBuilder::from_circle(cx * self.scale, cy * self.scale, radius * self.scale)
        else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(to_color(color));
        paint.anti_alias = true;
        self.pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    pub fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(x1 * self.scale, y1 * self.scale);
        pb.line_to(x2 * self.scale, y2 * self.scale);
        let Some(path) = pb.finish() else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(to_color(color));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (width * self.scale).max(1.0),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.pixmap
            .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    /// Draws the crisp miniature K·A·R·E·L·I Golem split-`G` brand tile.
    pub fn draw_brand_mark(&mut self, x: f32, y: f32, size: f32, red: Rgba) {
        let tile = Rect::new(x, y, size, size);
        self.fill_rounded_rect(tile, size * 0.22, Rgba::rgb(0x22, 0x22, 0x22));
        let bezel = tile.inset(size * 0.13, size * 0.13);
        self.stroke_rounded_rect(
            bezel,
            size * 0.14,
            (size * 0.04).max(1.0),
            Rgba::rgb(0x4A, 0x4A, 0x4A),
        );

        // Split geometric white G arc approximated cleanly with 24 segments from -42° to 360°.
        let cx = x + size * 0.5;
        let cy = y + size * 0.5;
        let rad = size * 0.24;
        let mut pb = PathBuilder::new();
        let start_deg = -42.0f32;
        let end_deg = -360.0f32; // counter-clockwise around to 0° (right)
        let steps = 28;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let ang = (start_deg + (end_deg - start_deg) * t).to_radians();
            let px = (cx + rad * ang.cos()) * self.scale;
            let py = (cy + rad * ang.sin()) * self.scale;
            if i == 0 {
                pb.move_to(px, py);
            } else {
                pb.line_to(px, py);
            }
        }
        // Short inward crossbar leaving center pocket open for red play chevron.
        pb.line_to((cx + rad * 0.52) * self.scale, cy * self.scale);

        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(Color::WHITE);
            paint.anti_alias = true;
            let stroke = Stroke {
                width: (size * 0.082 * self.scale).max(1.5),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }

        // Signature `#E8262D` play triangle inside G pocket.
        let mut tri = PathBuilder::new();
        let tx = cx - size * 0.06;
        let th = size * 0.085;
        let tw = size * 0.115;
        tri.move_to(tx * self.scale, (cy - th) * self.scale);
        tri.line_to((tx + tw) * self.scale, cy * self.scale);
        tri.line_to(tx * self.scale, (cy + th) * self.scale);
        tri.close();
        if let Some(path) = tri.finish() {
            let mut paint = Paint::default();
            paint.set_color(to_color(red));
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn draw_play_icon(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(
            (cx - radius * 0.45) * self.scale,
            (cy - radius * 0.65) * self.scale,
        );
        pb.line_to((cx + radius * 0.72) * self.scale, cy * self.scale);
        pb.line_to(
            (cx - radius * 0.45) * self.scale,
            (cy + radius * 0.65) * self.scale,
        );
        pb.close();
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(to_color(color));
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    pub fn draw_stop_icon(&mut self, cx: f32, cy: f32, half: f32, color: Rgba) {
        self.fill_rounded_rect(
            Rect::new(cx - half, cy - half, half * 2.0, half * 2.0),
            2.2,
            color,
        );
    }

    pub fn draw_plus_icon(&mut self, cx: f32, cy: f32, half: f32, color: Rgba) {
        self.draw_line(cx - half, cy, cx + half, cy, 1.8, color);
        self.draw_line(cx, cy - half, cx, cy + half, 1.8, color);
    }

    /// Draws single-line left-aligned text vertically centered around `y_top + line_h / 2`
    /// or positioned by top-left `(x, y_top)`.
    pub fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y_top: f32,
        size_logical: f32,
        weight: Weight,
        color: Rgba,
    ) -> f32 {
        let px_size = size_logical * self.scale;
        let font = self.fonts.font(weight);
        let scaled = font.as_scaled(PxScale::from(px_size));
        let baseline = y_top * self.scale + scaled.ascent();

        let pw = self.pixmap.width() as i32;
        let ph = self.pixmap.height() as i32;
        let data = self.pixmap.data_mut();

        let mut cursor_x = x * self.scale;
        let mut prev = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                cursor_x += scaled.kern(p, gid);
            }
            let glyph =
                gid.with_scale_and_position(PxScale::from(px_size), point(cursor_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bb = outlined.px_bounds();
                let ox = bb.min.x.floor() as i32;
                let oy = bb.min.y.floor() as i32;
                outlined.draw(|gx, gy, cov| {
                    let px = ox + gx as i32;
                    let py = oy + gy as i32;
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        return;
                    }
                    let alpha = (cov * f32::from(color.a)).round().clamp(0.0, 255.0) as u32;
                    if alpha == 0 {
                        return;
                    }
                    let idx = ((py as usize) * (pw as usize) + (px as usize)) * 4;
                    blend_premul_pixel(&mut data[idx..idx + 4], color.r, color.g, color.b, alpha);
                });
            }
            cursor_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
        (cursor_x / self.scale) - x
    }

    /// Draws text centered horizontally and vertically inside `rect`.
    pub fn draw_text_centered(
        &mut self,
        text: &str,
        rect: Rect,
        size_logical: f32,
        weight: Weight,
        color: Rgba,
    ) {
        let w = self.fonts.measure(text, size_logical, weight);
        let x = rect.x + (rect.w - w) * 0.5;
        let y = rect.y + (rect.h - size_logical * 1.15) * 0.5;
        self.draw_text(text, x, y, size_logical, weight, color);
    }

    /// Draws text truncated with `…` if wider than `max_w`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_clipped(
        &mut self,
        text: &str,
        x: f32,
        y_top: f32,
        max_w: f32,
        size_logical: f32,
        weight: Weight,
        color: Rgba,
    ) {
        if self.fonts.measure(text, size_logical, weight) <= max_w {
            self.draw_text(text, x, y_top, size_logical, weight, color);
            return;
        }
        let mut clipped = String::new();
        for ch in text.chars() {
            let mut trial = clipped.clone();
            trial.push(ch);
            trial.push('…');
            if self.fonts.measure(&trial, size_logical, weight) > max_w {
                break;
            }
            clipped.push(ch);
        }
        clipped.push('…');
        self.draw_text(&clipped, x, y_top, size_logical, weight, color);
    }
}

#[inline]
fn blend_premul_pixel(dst: &mut [u8], sr: u8, sg: u8, sb: u8, sa: u32) {
    let inv = 255 - sa;
    let out_r = (u32::from(sr) * sa + u32::from(dst[0]) * inv + 127) / 255;
    let out_g = (u32::from(sg) * sa + u32::from(dst[1]) * inv + 127) / 255;
    let out_b = (u32::from(sb) * sa + u32::from(dst[2]) * inv + 127) / 255;
    let out_a = (sa * 255 + u32::from(dst[3]) * inv + 127) / 255;
    dst[0] = out_r.min(255) as u8;
    dst[1] = out_g.min(255) as u8;
    dst[2] = out_b.min(255) as u8;
    dst[3] = out_a.min(255) as u8;
}

fn to_color(c: Rgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn rounded_rect_path(rect: Rect, radius: f32, scale: f32) -> Option<Path> {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let x = rect.x * scale;
    let y = rect.y * scale;
    let w = rect.w * scale;
    let h = rect.h * scale;
    let r = (radius * scale).min(w * 0.5).min(h * 0.5).max(0.0);

    let mut pb = PathBuilder::new();
    if r <= 0.01 {
        pb.move_to(x, y);
        pb.line_to(x + w, y);
        pb.line_to(x + w, y + h);
        pb.line_to(x, y + h);
        pb.close();
        return pb.finish();
    }

    // Cubic Bezier circle-quarter constant
    let k = r * 0.552_284_8;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}
