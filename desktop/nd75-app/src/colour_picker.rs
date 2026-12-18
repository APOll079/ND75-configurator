//! Colour picker shared by the Screen and Lighting tabs: saturation/value
//! square, hue bar, hex field and Done.

use crate::theme::{self, LINE_STRONG, MUTED, TEXT, TEXT_2};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui,
};

/// The open colour while editing: hex text and hue/saturation/value (so the
/// hue survives black).
#[derive(Clone, Debug)]
pub struct PickerState {
    pub hex: String,
    pub hsv: egui::ecolor::Hsva,
}

impl PickerState {
    pub fn new(c: [u8; 3]) -> Self {
        Self {
            hex: hex(c),
            hsv: egui::ecolor::Hsva::from_srgb(c),
        }
    }

    pub fn set(&mut self, c: [u8; 3]) {
        *self = Self::new(c);
    }
}

/// Parses `#rrggbb` or `rrggbb`.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 || !t.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(t, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Picker on the left, hex and Done on the right. Returns (changed, done).
pub fn picker(ui: &mut Ui, st: &mut PickerState, colour: &mut [u8; 3]) -> (bool, bool) {
    let mut changed = false;
    let mut done = false;
    ui.horizontal_top(|ui| {
        let moved = ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                let a = sv_square(ui, &mut st.hsv);
                let b = hue_bar(ui, &mut st.hsv);
                a || b
            })
            .inner;
        if moved {
            *colour = st.hsv.to_srgb();
            st.hex = hex(*colour);
            changed = true;
        }
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(RichText::new("Hex").color(MUTED));
            let r = ui.add(
                egui::TextEdit::singleline(&mut st.hex)
                    .font(egui::TextStyle::Monospace)
                    .char_limit(7)
                    .desired_width(90.0),
            );
            if r.changed() {
                if let Some(c) = parse_hex(&st.hex) {
                    *colour = c;
                    st.hsv = egui::ecolor::Hsva::from_srgb(c);
                    changed = true;
                }
            }
            ui.add_space(10.0);
            if theme::secondary(ui, "Done", true).clicked() {
                done = true;
            }
        });
    });
    (changed, done)
}

const PICK_W: f32 = 240.0;

/// Saturation left to right, brightness top to bottom.
pub fn sv_square(ui: &mut Ui, hsv: &mut egui::ecolor::Hsva) -> bool {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};
    let (rect, r) = ui.allocate_exact_size(vec2(PICK_W, 150.0), Sense::click_and_drag());
    let mut changed = false;
    if let Some(p) = r.interact_pointer_pos() {
        hsv.s = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv.v = 1.0 - ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        hsv.a = 1.0;
        changed = true;
    }
    const N: u32 = 24;
    let mut mesh = Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let (fx, fy) = (x as f32 / N as f32, y as f32 / N as f32);
            let c: Color32 = egui::ecolor::Hsva::new(hsv.h, fx, 1.0 - fy, 1.0).into();
            mesh.vertices.push(Vertex {
                pos: pos2(
                    rect.left() + fx * rect.width(),
                    rect.top() + fy * rect.height(),
                ),
                uv: WHITE_UV,
                color: c,
            });
            if x < N && y < N {
                let i = y * (N + 1) + x;
                mesh.add_triangle(i, i + 1, i + N + 1);
                mesh.add_triangle(i + 1, i + N + 2, i + N + 1);
            }
        }
    }
    let p = ui.painter();
    p.add(mesh);
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, LINE_STRONG),
        StrokeKind::Outside,
    );
    let at = pos2(
        rect.left() + hsv.s * rect.width(),
        rect.top() + (1.0 - hsv.v) * rect.height(),
    );
    p.circle_stroke(at, 6.0, Stroke::new(2.0_f32, Color32::WHITE));
    p.circle_stroke(
        at,
        7.5,
        Stroke::new(1.0_f32, Color32::from_black_alpha(120)),
    );
    changed
}

/// The hue, left to right.
pub fn hue_bar(ui: &mut Ui, hsv: &mut egui::ecolor::Hsva) -> bool {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};
    let (rect, r) = ui.allocate_exact_size(vec2(PICK_W, 14.0), Sense::click_and_drag());
    let mut changed = false;
    if let Some(p) = r.interact_pointer_pos() {
        hsv.h = ((p.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
        changed = true;
    }
    const N: u32 = 36;
    let mut mesh = Mesh::default();
    for x in 0..=N {
        let f = x as f32 / N as f32;
        let c: Color32 = egui::ecolor::Hsva::new(f, 1.0, 1.0, 1.0).into();
        let px = rect.left() + f * rect.width();
        for y in [rect.top(), rect.bottom()] {
            mesh.vertices.push(Vertex {
                pos: pos2(px, y),
                uv: WHITE_UV,
                color: c,
            });
        }
        if x < N {
            let i = x * 2;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
    }
    let p = ui.painter();
    p.add(mesh);
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, LINE_STRONG),
        StrokeKind::Outside,
    );
    let x = rect.left() + hsv.h * rect.width();
    let mark = Rect::from_center_size(pos2(x, rect.center().y), vec2(5.0, rect.height() + 6.0));
    p.rect_filled(mark, CornerRadius::same(2), Color32::WHITE);
    p.rect_stroke(
        mark,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, TEXT),
        StrokeKind::Outside,
    );
    changed
}

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// A bordered button: colour chip, name, hex code.
pub fn colour_button(ui: &mut Ui, label: &str, c: [u8; 3], open: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(220.0, 34.0), Sense::click());
    let p = ui.painter();
    let stroke = if open {
        Stroke::new(1.5_f32, TEXT)
    } else if r.hovered() {
        Stroke::new(1.0_f32, MUTED)
    } else {
        Stroke::new(1.0_f32, LINE_STRONG)
    };
    p.rect_filled(rect, CornerRadius::same(4), theme::SURFACE);
    p.rect_stroke(rect, CornerRadius::same(4), stroke, StrokeKind::Inside);
    let chip = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(18.0, 18.0));
    p.rect_filled(
        chip,
        CornerRadius::same(3),
        Color32::from_rgb(c[0], c[1], c[2]),
    );
    p.rect_stroke(
        chip,
        CornerRadius::same(3),
        Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
        StrokeKind::Inside,
    );
    p.text(
        pos2(chip.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        TEXT,
    );
    p.text(
        pos2(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        hex(c),
        FontId::monospace(13.0),
        TEXT_2,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}
