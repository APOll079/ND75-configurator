//! A tiny software canvas: just what the widgets need (rects, anti-aliased
//! shapes, text from the embedded IBM Plex Mono). Mirrors the bits of the
//! browser's 2D canvas the web widgets use.
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use nd75_protocol::tft::{SCREEN_HEIGHT, SCREEN_WIDTH};
use std::sync::OnceLock;

pub type Rgb = [u8; 3];

pub const W: usize = SCREEN_WIDTH;
pub const H: usize = SCREEN_HEIGHT;

/// The bundled typefaces a screen can use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Mono,
    Sans,
    SansBold,
}

fn font_in(face: Face) -> &'static FontRef<'static> {
    static MONO: OnceLock<FontRef<'static>> = OnceLock::new();
    static SANS: OnceLock<FontRef<'static>> = OnceLock::new();
    static SANS_BOLD: OnceLock<FontRef<'static>> = OnceLock::new();
    let (cell, bytes): (_, &'static [u8]) = match face {
        Face::Mono => (
            &MONO,
            include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf"),
        ),
        Face::Sans => (
            &SANS,
            include_bytes!("../../assets/fonts/IBMPlexSans-Medium.ttf"),
        ),
        Face::SansBold => (
            &SANS_BOLD,
            include_bytes!("../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
        ),
    };
    cell.get_or_init(|| FontRef::try_from_slice(bytes).expect("embedded font is valid"))
}

fn scale_for(face: Face, size: f32) -> PxScale {
    // ab_glyph scales by ascent+descent; canvas font sizes are em sizes.
    let f = font_in(face);
    let k = f.height_unscaled() / f.units_per_em().unwrap_or(1000.0);
    PxScale::from(size * k)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VAlign {
    Top,
    Middle,
    Bottom,
}

/// Width of a line of text, in pixels.
pub fn text_width(s: &str, size: f32, bold: bool) -> f32 {
    text_width_in(Face::Mono, s, size, bold)
}

/// Width in a chosen typeface. Only the mono face is thickened by "bold".
pub fn text_width_in(face: Face, s: &str, size: f32, bold: bool) -> f32 {
    let sf = font_in(face).as_scaled(scale_for(face, size));
    let w: f32 = s.chars().map(|c| sf.h_advance(sf.glyph_id(c))).sum();
    w + if bold && face == Face::Mono {
        size / 28.0
    } else {
        0.0
    }
}

/// Greedy word wrap, like the web's `wrapText`.
pub fn wrap(s: &str, size: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let next = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if text_width(&next, size, false) > max_w && !line.is_empty() {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub enum Shape {
    Circle(f32, f32, f32),
    /// A line with flat ends: (x1, y1, x2, y2, width).
    Seg(f32, f32, f32, f32, f32),
    Poly(Vec<(f32, f32)>),
}

impl Shape {
    fn bbox(&self) -> (f32, f32, f32, f32) {
        match self {
            Shape::Circle(x, y, r) => (x - r, y - r, x + r, y + r),
            Shape::Seg(ax, ay, bx, by, w) => (
                ax.min(*bx) - w,
                ay.min(*by) - w,
                ax.max(*bx) + w,
                ay.max(*by) + w,
            ),
            Shape::Poly(p) => p
                .iter()
                .fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |b, q| {
                    (b.0.min(q.0), b.1.min(q.1), b.2.max(q.0), b.3.max(q.1))
                }),
        }
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        match self {
            Shape::Circle(cx, cy, r) => (x - cx).powi(2) + (y - cy).powi(2) <= r * r,
            Shape::Seg(ax, ay, bx, by, w) => {
                let (dx, dy) = (bx - ax, by - ay);
                let len2 = dx * dx + dy * dy;
                if len2 == 0.0 {
                    return false;
                }
                let t = ((x - ax) * dx + (y - ay) * dy) / len2;
                let perp = ((x - ax) * dy - (y - ay) * dx).abs() / len2.sqrt();
                (0.0..=1.0).contains(&t) && perp <= w / 2.0
            }
            Shape::Poly(p) => {
                let mut inside = false;
                let mut j = p.len() - 1;
                for i in 0..p.len() {
                    let (xi, yi) = p[i];
                    let (xj, yj) = p[j];
                    if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
        }
    }
}

/// An opaque RGBA frame.
#[derive(Clone)]
pub struct Canvas {
    pub rgba: Vec<u8>,
}

impl Canvas {
    pub fn new(bg: Rgb) -> Self {
        let mut rgba = vec![255u8; W * H * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px[..3].copy_from_slice(&bg);
        }
        Self { rgba }
    }

    #[cfg(test)]
    pub fn pixel(&self, x: usize, y: usize) -> Rgb {
        let i = (y * W + x) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }

    fn blend(&mut self, i: usize, c: Rgb, a: f32) {
        if a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        for (d, s) in self.rgba[i * 4..i * 4 + 3].iter_mut().zip(c) {
            *d = (*d as f32 + (s as f32 - *d as f32) * a).round() as u8;
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb, alpha: f32) {
        for yy in y.max(0)..(y + h).min(H as i32) {
            for xx in x.max(0)..(x + w).min(W as i32) {
                self.blend(yy as usize * W + xx as usize, c, alpha);
            }
        }
    }

    /// Fill the union of shapes with 4x4 supersampled edges.
    pub fn fill_shapes(&mut self, shapes: &[Shape], c: Rgb, alpha: f32) {
        let b = shapes
            .iter()
            .map(Shape::bbox)
            .fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |a, b| {
                (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
            });
        let (x0, y0) = (b.0.floor().max(0.0) as usize, b.1.floor().max(0.0) as usize);
        let (x1, y1) = (
            (b.2.ceil().max(0.0) as usize).min(W),
            (b.3.ceil().max(0.0) as usize).min(H),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let mut hit = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                        let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                        if shapes.iter().any(|s| s.contains(px, py)) {
                            hit += 1;
                        }
                    }
                }
                self.blend(y * W + x, c, alpha * hit as f32 / 16.0);
            }
        }
    }

    /// Draw one line of text. `x`/`y` follow the canvas `textAlign` and
    /// `textBaseline` (top or middle) conventions. "Bold" thickens the
    /// regular weight, since only Plex Mono Regular is embedded.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        h: HAlign,
        v: VAlign,
        c: Rgb,
        alpha: f32,
    ) {
        self.text_in(Face::Mono, s, x, y, size, bold, h, v, c, alpha);
    }

    /// Like [`Canvas::text`] in a chosen typeface.
    #[allow(clippy::too_many_arguments)]
    pub fn text_in(
        &mut self,
        face: Face,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        h: HAlign,
        v: VAlign,
        c: Rgb,
        alpha: f32,
    ) {
        let f = font_in(face);
        let sf = f.as_scaled(scale_for(face, size));
        let w = text_width_in(face, s, size, bold);
        let x0 = match h {
            HAlign::Left => x,
            HAlign::Center => x - w / 2.0,
            HAlign::Right => x - w,
        };
        let baseline = match v {
            VAlign::Top => y + sf.ascent(),
            VAlign::Middle => y + (sf.ascent() + sf.descent()) / 2.0,
            VAlign::Bottom => y + sf.descent(),
        };
        let mut mask = vec![0f32; W * H];
        let offsets: &[f32] = if bold && face == Face::Mono {
            &[0.0, size / 28.0]
        } else {
            &[0.0]
        };
        for off in offsets {
            let mut cx = x0 + off;
            for ch in s.chars() {
                let id = sf.glyph_id(ch);
                let glyph = id.with_scale_and_position(sf.scale(), point(cx, baseline));
                if let Some(og) = f.outline_glyph(glyph) {
                    let bounds = og.px_bounds();
                    og.draw(|gx, gy, cov| {
                        let px = bounds.min.x as i32 + gx as i32;
                        let py = bounds.min.y as i32 + gy as i32;
                        if (0..W as i32).contains(&px) && (0..H as i32).contains(&py) {
                            let m = &mut mask[py as usize * W + px as usize];
                            *m = m.max(cov);
                        }
                    });
                }
                cx += sf.h_advance(id);
            }
        }
        for (i, cov) in mask.iter().enumerate() {
            if *cov > 0.0 {
                self.blend(i, c, cov * alpha);
            }
        }
    }
}
