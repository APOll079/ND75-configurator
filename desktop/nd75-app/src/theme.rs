//! Colours, fonts and small widgets shared by every view. Same palette and
//! type as the web app (warm paper background, IBM Plex, rust accent).

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Response, RichText,
    Sense, Stroke, TextStyle, Ui, Vec2,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0xee, 0xf3, 0xf1);
pub const SURFACE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
pub const LINE: Color32 = Color32::from_rgb(0xd5, 0xe0, 0xdc);
pub const LINE_STRONG: Color32 = Color32::from_rgb(0xb9, 0xcb, 0xc5);
pub const TEXT: Color32 = Color32::from_rgb(0x17, 0x33, 0x2d);
pub const TEXT_2: Color32 = Color32::from_rgb(0x34, 0x52, 0x4b);
pub const MUTED: Color32 = Color32::from_rgb(0x5f, 0x7b, 0x74);
pub const FAINT: Color32 = Color32::from_rgb(0x98, 0xae, 0xa8);
/// The header's teal, used for the main button and the chosen item.
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0x8b, 0x77);
/// Quiet fill for inactive tiles and the track behind a switch.
pub const TRACK: Color32 = Color32::from_rgb(0xdb, 0xe7, 0xe3);
pub const TILE: Color32 = Color32::from_rgb(0xf1, 0xf6, 0xf4);
pub const HOVER: Color32 = Color32::from_rgb(0xe3, 0xed, 0xea);
pub const DANGER: Color32 = Color32::from_rgb(0xb4, 0x23, 0x18);

pub const SEMIBOLD: &str = "semibold";
pub const MEDIUM: &str = "medium";

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let add = |fonts: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    };
    add(
        &mut fonts,
        "plex",
        include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    );
    add(
        &mut fonts,
        "plex-medium",
        include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
    );
    add(
        &mut fonts,
        "plex-semibold",
        include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    );
    add(
        &mut fonts,
        "plex-mono",
        include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    );

    // egui's own fonts stay as fallbacks for symbols Plex lacks.
    let fallbacks = fonts.families[&FontFamily::Proportional].clone();
    let family = |first: &str| {
        let mut v = vec![first.to_owned()];
        v.extend(fallbacks.iter().cloned());
        v
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family("plex"));
    fonts
        .families
        .insert(FontFamily::Name(MEDIUM.into()), family("plex-medium"));
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), family("plex-semibold"));
    let mono = fonts.families.entry(FontFamily::Monospace).or_default();
    mono.insert(0, "plex-mono".to_owned());
    ctx.set_fonts(fonts);

    ctx.style_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (
                TextStyle::Button,
                FontId::new(14.5, FontFamily::Name(MEDIUM.into())),
            ),
            (TextStyle::Heading, semibold(26.0)),
            (TextStyle::Monospace, FontId::monospace(13.5)),
        ]
        .into();
        s.spacing.scroll.floating = false;
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(14.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.slider_width = 220.0;
        s.interaction.selectable_labels = false;
        // Hover text comes up almost at once.
        s.interaction.tooltip_delay = 0.05;
        s.interaction.show_tooltips_only_when_still = false;

        let v = &mut s.visuals;
        *v = egui::Visuals::light();
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.extreme_bg_color = SURFACE;
        v.faint_bg_color = TILE;
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = Color32::from_rgb(0xbf, 0xe3, 0xdb);
        v.selection.stroke = Stroke::new(1.5_f32, ACCENT);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.window_stroke = Stroke::new(1.0_f32, LINE);
        v.window_corner_radius = CornerRadius::same(8);
        v.window_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(40),
        };
        v.popup_shadow = v.window_shadow;
        for (w, fill, stroke) in [
            (&mut v.widgets.noninteractive, BG, LINE),
            (&mut v.widgets.inactive, SURFACE, LINE_STRONG),
            (&mut v.widgets.hovered, HOVER, MUTED),
            (
                &mut v.widgets.active,
                Color32::from_rgb(0xd3, 0xe3, 0xde),
                TEXT,
            ),
            (&mut v.widgets.open, TRACK, MUTED),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0_f32, stroke);
            w.fg_stroke = Stroke::new(1.0_f32, TEXT);
            w.corner_radius = CornerRadius::same(6);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    });
}

/// Dark filled button: the one main action in a place.
pub fn primary(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let (fill, color) = if enabled {
        (ACCENT, Color32::WHITE)
    } else {
        (LINE, FAINT)
    };
    // The shadow goes under the button, so reserve its place first.
    let slot = ui.painter().add(egui::Shape::Noop);
    let r = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(color))
            .fill(fill)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 32.0)),
    );
    if enabled {
        let shadow = egui::Shadow {
            offset: [0, 3],
            blur: 8,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x00, 0x8b, 0x77, 60),
        };
        ui.painter()
            .set(slot, shadow.as_shape(r.rect, CornerRadius::same(6)));
    }
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Bordered button on a light fill.
pub fn secondary(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(if enabled { TEXT } else { FAINT }))
            .fill(SURFACE)
            .stroke(Stroke::new(1.0_f32, LINE_STRONG))
            .corner_radius(CornerRadius::same(6))
            .min_size(Vec2::new(0.0, 32.0)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A quiet button: no border until hovered.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::new(14.5, FontFamily::Name(MEDIUM.into())),
        TEXT_2,
    );
    let size = galley.size() + Vec2::new(20.0, 0.0);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(size.x, 32.0), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), HOVER);
    }
    let pos = rect.center() - galley.size() / 2.0;
    ui.painter().galley(pos, galley, TEXT_2);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of joined boxes, the chosen one filled ("Layer: [Base|Fn]").
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        if !label.is_empty() {
            ui.label(RichText::new(label).color(MUTED));
            ui.add_space(2.0);
        }
        let font = FontId::new(14.0, FontFamily::Name(MEDIUM.into()));
        let galleys: Vec<_> = options
            .iter()
            .map(|(_, t)| {
                ui.painter()
                    .layout_no_wrap((*t).to_owned(), font.clone(), Color32::PLACEHOLDER)
            })
            .collect();
        let h = 30.0;
        let pad = 4.0;
        let widths: Vec<f32> = galleys
            .iter()
            .map(|g| (g.size().x + 24.0).max(44.0))
            .collect();
        let total: f32 = widths.iter().sum();
        let base_id = ui.next_auto_id();
        let (outer, _) =
            ui.allocate_exact_size(Vec2::new(total + pad * 2.0, h + pad * 2.0), Sense::hover());
        ui.painter()
            .rect_filled(outer, CornerRadius::same(8), TRACK);
        let mut x = outer.left() + pad;
        for (i, ((v, _), g)) in options.iter().zip(galleys).enumerate() {
            let rect = egui::Rect::from_min_size(
                egui::pos2(x, outer.top() + pad),
                Vec2::new(widths[i], h),
            );
            x += widths[i];
            let r = ui
                .interact(rect, base_id.with(i), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = *value == *v;
            let p = ui.painter();
            let cr = CornerRadius::same(6);
            if on {
                p.rect(
                    rect,
                    cr,
                    SURFACE,
                    Stroke::new(1.0_f32, LINE),
                    egui::StrokeKind::Inside,
                );
            } else if r.hovered() {
                p.rect_filled(rect, cr, HOVER);
            }
            let color = if on { ACCENT } else { TEXT_2 };
            p.galley(rect.center() - g.size() / 2.0, g, color);
            if r.clicked() && !on {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// Page title with a one-line explanation, actions on the right.
pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str, actions: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title).font(semibold(24.0)));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).color(MUTED));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
    });
}

/// A thin rule across the available width.
pub fn rule(ui: &mut Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, LINE);
}

/// Text in red or normal, for the result of an action.
pub fn note(ui: &mut Ui, ok: bool, text: &str) {
    // "Not over 2.4G" is a limit, not a fault: say it quietly.
    if !ok {
        if let Some(calm) = nd75_protocol::wireless_note(text) {
            ui.label(RichText::new(calm).color(MUTED));
            return;
        }
    }
    ui.label(RichText::new(text).color(if ok { TEXT_2 } else { DANGER }));
}

fn soft_shadow() -> egui::Shadow {
    egui::Shadow {
        offset: [0, 3],
        blur: 12,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0x17, 0x33, 0x2d, 12),
    }
}

/// A full-width bordered panel holding a group of controls.
pub fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(CornerRadius::same(8))
        .shadow(soft_shadow())
        .inner_margin(egui::Margin::symmetric(22, 18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Small heading inside a panel.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(15.5)).color(TEXT));
}

/// Selectable tile (effects list and similar): bordered, filled when chosen.
pub fn tile(ui: &mut Ui, text: &str, selected: bool, width: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let p = ui.painter();
    let (fill, stroke, color) = if selected {
        (ACCENT, ACCENT, Color32::WHITE)
    } else if r.hovered() {
        (HOVER, HOVER, TEXT)
    } else {
        (TILE, TILE, TEXT_2)
    };
    p.rect(
        rect,
        CornerRadius::same(6),
        fill,
        Stroke::new(1.0_f32, stroke),
        egui::StrokeKind::Inside,
    );
    let g = p.layout_no_wrap(
        text.to_owned(),
        FontId::new(14.0, FontFamily::Name(MEDIUM.into())),
        color,
    );
    p.galley(
        egui::pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        color,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A bordered box (used for dialogs and the key details).
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(CornerRadius::same(8))
        .shadow(soft_shadow())
        .inner_margin(egui::Margin::same(18))
}

/// A labelled slider: thin track, round handle, the value written after it.
pub fn slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    text: &dyn Fn(f32) -> String,
) -> bool {
    let (lo, hi) = (*range.start(), *range.end());
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(92.0, 22.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(Vec2::new(92.0, 22.0));
                ui.label(RichText::new(label).color(MUTED))
            },
        );
        let (rect, r) = ui.allocate_exact_size(Vec2::new(220.0, 22.0), Sense::click_and_drag());
        if let Some(p) = r.interact_pointer_pos() {
            let t = ((p.x - rect.left() - 7.0) / (rect.width() - 14.0)).clamp(0.0, 1.0);
            let v = lo + t * (hi - lo);
            if v != *value {
                *value = v;
                changed = true;
            }
        }
        let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
        let x = rect.left() + 7.0 + t * (rect.width() - 14.0);
        let y = rect.center().y;
        let p = ui.painter();
        p.line_segment(
            [
                egui::pos2(rect.left() + 7.0, y),
                egui::pos2(rect.right() - 7.0, y),
            ],
            Stroke::new(3.0_f32, LINE_STRONG),
        );
        p.line_segment(
            [egui::pos2(rect.left() + 7.0, y), egui::pos2(x, y)],
            Stroke::new(3.0_f32, ACCENT),
        );
        p.circle(
            egui::pos2(x, y),
            7.0,
            if r.hovered() || r.dragged() {
                ACCENT
            } else {
                SURFACE
            },
            Stroke::new(2.0_f32, ACCENT),
        );
        ui.label(RichText::new(text(*value)).color(TEXT_2));
        r.on_hover_cursor(egui::CursorIcon::PointingHand);
    });
    changed
}
