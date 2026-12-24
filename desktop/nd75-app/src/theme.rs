//! Colours, fonts and the widgets shared by every view.
//!
//! Rules the views follow:
//! - Type: 14 body, 13.5 medium for controls, 14 semibold for section titles,
//!   12.5 for secondary text. Nothing larger except the dialog title (16).
//! - Every control is `CTL_H` high; rows are 8 apart.
//! - Each group of controls sits in a white `panel`; panels are `GAP` apart.
//! - Form labels sit in a `LABEL_W` column on the left.
//! - Teal fill on the primary button, the chosen tile, ticks and sliders. One
//!   primary button per view.

use eframe::egui::{
    self, pos2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2,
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
/// The header's teal, used for the main button.
pub const ACCENT: Color32 = Color32::from_rgb(0x00, 0x8b, 0x77);
/// The accent under the pointer, and pressed.
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x00, 0x76, 0x65);
const ACCENT_DOWN: Color32 = Color32::from_rgb(0x00, 0x62, 0x54);
/// Fill of the chosen item in a list, table or segmented control.
pub const SELECT: Color32 = Color32::from_rgb(0xc3, 0xe0, 0xd8);
/// A button held down.
pub const TRACK: Color32 = Color32::from_rgb(0xdb, 0xe7, 0xe3);
pub const HOVER: Color32 = Color32::from_rgb(0xe3, 0xed, 0xea);
pub const DANGER: Color32 = Color32::from_rgb(0xb4, 0x23, 0x18);

/// Height of every button, field and drop-down.
pub const CTL_H: f32 = 34.0;
/// Height of a list or table row.
pub const ROW_H: f32 = 26.0;
/// Width of the label column in a form.
pub const LABEL_W: f32 = 104.0;
pub const RADIUS: CornerRadius = CornerRadius::same(6);
const PANEL_RADIUS: CornerRadius = CornerRadius::same(8);
/// Quiet fill of a tile that is not chosen.
pub const TILE: Color32 = Color32::from_rgb(0xf1, 0xf6, 0xf4);
/// Something that waits for the user, as a dot beside its text.
pub const WAITING: Color32 = Color32::from_rgb(0xe0, 0x8a, 0x1e);
/// Between two panels.
pub const GAP: f32 = 16.0;

pub const SEMIBOLD: &str = "semibold";
pub const MEDIUM: &str = "medium";

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

/// The fonts for all text except numbers in a fixed width; `own` goes before Plex,
/// which still draws the characters it lacks.
pub fn set_font(ctx: &egui::Context, own: Option<Vec<u8>>) {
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
    let has_own = own.is_some();
    if let Some(bytes) = own {
        fonts
            .font_data
            .insert("own".to_owned(), Arc::new(FontData::from_owned(bytes)));
    }
    let family = |first: &str| {
        let mut v = Vec::new();
        if has_own {
            v.push("own".to_owned());
        }
        v.push(first.to_owned());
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
}

pub fn install(ctx: &egui::Context) {
    set_font(ctx, None);

    ctx.style_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Name(MEDIUM.into())),
            ),
            (TextStyle::Heading, semibold(16.0)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
        ]
        .into();
        s.spacing.scroll.floating = false;
        s.spacing.scroll.foreground_color = false;
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.interact_size.y = CTL_H;
        s.spacing.menu_margin = egui::Margin::same(4);
        s.spacing.combo_width = 80.0;
        s.spacing.slider_width = 220.0;
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.3;

        let v = &mut s.visuals;
        *v = egui::Visuals::light();
        v.panel_fill = BG;
        v.window_fill = SURFACE;
        v.extreme_bg_color = SURFACE;
        v.faint_bg_color = BG;
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = SELECT;
        v.selection.stroke = Stroke::new(1.5_f32, ACCENT);
        v.slider_trailing_fill = true;
        v.handle_shape = egui::style::HandleShape::Circle;
        v.window_stroke = Stroke::new(1.0_f32, LINE_STRONG);
        v.window_corner_radius = RADIUS;
        v.menu_corner_radius = RADIUS;
        v.window_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 20,
            spread: 0,
            color: Color32::from_black_alpha(36),
        };
        v.popup_shadow = v.window_shadow;
        for (w, fill, stroke) in [
            (&mut v.widgets.noninteractive, BG, LINE),
            (&mut v.widgets.inactive, SURFACE, LINE_STRONG),
            (&mut v.widgets.hovered, HOVER, MUTED),
            (&mut v.widgets.active, TRACK, MUTED),
            (&mut v.widgets.open, TRACK, MUTED),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0_f32, stroke);
            w.fg_stroke = Stroke::new(1.0_f32, TEXT);
            w.corner_radius = RADIUS;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Default,
    Primary,
    Quiet,
    Danger,
}

fn button(ui: &mut Ui, text: &str, enabled: bool, kind: Kind) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), medium(13.5), Color32::PLACEHOLDER);
    let pad = if kind == Kind::Quiet { 8.0 } else { 12.0 };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let size = Vec2::new((g.size().x + pad * 2.0).ceil(), CTL_H);
    let (rect, r) = ui.allocate_exact_size(size, sense);
    let live = enabled && ui.is_enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, live, text));
    let (hover, down) = (live && r.hovered(), live && r.is_pointer_button_down_on());
    // Inside a disabled group the painter fades everything already.
    let (fill, edge, color) = match (kind, enabled) {
        (Kind::Primary, true) => {
            let f = if down {
                ACCENT_DOWN
            } else if hover {
                ACCENT_HOVER
            } else {
                ACCENT
            };
            (f, f, Color32::WHITE)
        }
        (Kind::Quiet, false) => (Color32::TRANSPARENT, Color32::TRANSPARENT, FAINT),
        (_, false) => (BG, LINE, FAINT),
        (_, true) => {
            let rest = if kind == Kind::Quiet {
                Color32::TRANSPARENT
            } else {
                SURFACE
            };
            let f = if down {
                TRACK
            } else if hover {
                HOVER
            } else {
                rest
            };
            let edge = if kind == Kind::Quiet { f } else { LINE_STRONG };
            (f, edge, if kind == Kind::Danger { DANGER } else { TEXT })
        }
    };
    let p = ui.painter();
    if kind == Kind::Primary && live {
        let shadow = egui::Shadow {
            offset: [0, 3],
            blur: 8,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x00, 0x8b, 0x77, 60),
        };
        p.add(shadow.as_shape(rect, RADIUS));
    }
    p.rect(
        rect,
        RADIUS,
        fill,
        Stroke::new(1.0_f32, edge),
        StrokeKind::Inside,
    );
    if r.has_focus() {
        focus_ring(p, rect);
    }
    p.galley(rect.center() - g.size() / 2.0, g, color);
    r
}

fn focus_ring(p: &egui::Painter, rect: Rect) {
    p.rect_stroke(
        rect.expand(1.0),
        RADIUS,
        Stroke::new(1.0_f32, ACCENT_DOWN),
        StrokeKind::Outside,
    );
}

/// Teal button: the one main action of a view or dialog.
pub fn primary(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    button(ui, text, enabled, Kind::Primary)
}

/// The default button.
pub fn secondary(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    button(ui, text, enabled, Kind::Default)
}

/// Text only, for actions inside a row.
pub fn quiet(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    button(ui, text, enabled, Kind::Quiet)
}

/// Throws something away.
pub fn danger(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    button(ui, text, enabled, Kind::Danger)
}

/// A round tick with its label.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    const BOX: f32 = 16.0;
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(14.0), TEXT);
    let gap = if text.is_empty() { 0.0 } else { 7.0 };
    let size = Vec2::new(BOX + gap + g.size().x, CTL_H);
    let (rect, mut r) = ui.allocate_exact_size(size, Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, text)
    });
    let p = ui.painter();
    let b = Rect::from_center_size(
        pos2(rect.left() + BOX / 2.0, rect.center().y),
        Vec2::splat(BOX),
    );
    let (fill, edge) = match (*on, r.hovered()) {
        (true, false) => (ACCENT, ACCENT),
        (true, true) => (ACCENT_HOVER, ACCENT_HOVER),
        (false, false) => (SURFACE, MUTED),
        (false, true) => (HOVER, MUTED),
    };
    p.circle(
        b.center(),
        BOX / 2.0 - 0.5,
        fill,
        Stroke::new(1.0_f32, edge),
    );
    if *on {
        let c = b.center();
        p.add(egui::Shape::line(
            vec![
                c + Vec2::new(-3.6, 0.2),
                c + Vec2::new(-1.0, 2.9),
                c + Vec2::new(3.8, -2.9),
            ],
            Stroke::new(1.8_f32, Color32::WHITE),
        ));
    }
    if r.has_focus() {
        p.circle_stroke(
            b.center(),
            BOX / 2.0 + 1.5,
            Stroke::new(1.0_f32, ACCENT_DOWN),
        );
    }
    p.galley(
        pos2(b.right() + gap, rect.center().y - g.size().y / 2.0),
        g,
        TEXT,
    );
    r
}

/// A row of joined boxes on a grey track, the chosen one raised.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    const PAD: f32 = 3.0;
    let galleys: Vec<_> = options
        .iter()
        .map(|(_, t)| {
            ui.painter()
                .layout_no_wrap((*t).to_owned(), medium(13.5), Color32::PLACEHOLDER)
        })
        .collect();
    // Tighter cells where there is little room.
    let text: f32 = galleys.iter().map(|g| g.size().x.max(8.0)).sum();
    let room = ui.available_width() - 2.0 * PAD - text;
    let pad = (room / (2.0 * options.len() as f32)).clamp(5.0, 13.0);
    let widths: Vec<f32> = galleys
        .iter()
        .map(|g| (g.size().x.max(8.0) + pad * 2.0).floor())
        .collect();
    let base = ui.next_auto_id();
    let size = Vec2::new(widths.iter().sum::<f32>() + PAD * 2.0, CTL_H);
    let (outer, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(outer, PANEL_RADIUS, TRACK);
    let mut changed = false;
    let mut x = outer.left() + PAD;
    for (i, ((v, name), g)) in options.iter().zip(galleys).enumerate() {
        let rect = Rect::from_min_size(
            pos2(x, outer.top() + PAD),
            Vec2::new(widths[i], CTL_H - PAD * 2.0),
        );
        x += widths[i];
        let r = ui.interact(rect, base.with(i), Sense::click());
        let on = *value == *v;
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, ui.is_enabled(), on, *name)
        });
        if on {
            p.rect(
                rect,
                RADIUS,
                SURFACE,
                Stroke::new(1.0_f32, LINE),
                StrokeKind::Inside,
            );
        } else if r.hovered() {
            p.rect_filled(rect, RADIUS, HOVER);
        }
        p.galley(
            rect.center() - g.size() / 2.0,
            g,
            if on { ACCENT_HOVER } else { TEXT_2 },
        );
        if r.has_focus() {
            focus_ring(&p, rect.shrink(1.0));
        }
        if r.clicked() && !on {
            *value = *v;
            changed = true;
        }
    }
    changed
}

/// Paints a tile's box and returns the colour of its text.
fn tile_box(ui: &Ui, rect: Rect, r: &Response, on: bool) -> Color32 {
    let (fill, color) = match (on, r.hovered()) {
        (true, _) => (ACCENT, Color32::WHITE),
        (false, true) => (HOVER, TEXT),
        (false, false) => (TILE, TEXT_2),
    };
    ui.painter().rect_filled(rect, RADIUS, fill);
    if r.has_focus() {
        focus_ring(ui.painter(), rect);
    }
    color
}

/// Height of a tile.
pub const TILE_H: f32 = 36.0;

/// Tiles in `cols` columns filled left to right. `lead` is room at the left of
/// each tile that `draw` fills (tile number, that room, hovered). Returns the
/// clicked tile.
pub fn tiles(
    ui: &mut Ui,
    id: &str,
    items: &[&str],
    selected: Option<usize>,
    cols: usize,
    lead: f32,
    draw: impl FnMut(&mut Ui, usize, Rect, bool),
) -> Option<usize> {
    tiles_with_tails(ui, id, items, &[], selected, cols, lead, draw)
}

/// `tiles` with a short muted text at the right end of each tile ("" for none).
#[allow(clippy::too_many_arguments)]
fn tiles_with_tails(
    ui: &mut Ui,
    id: &str,
    items: &[&str],
    tails: &[String],
    selected: Option<usize>,
    cols: usize,
    lead: f32,
    mut draw: impl FnMut(&mut Ui, usize, Rect, bool),
) -> Option<usize> {
    const SPACE: f32 = 6.0;
    let rows = items.len().div_ceil(cols);
    let h = rows as f32 * (TILE_H + SPACE) - SPACE;
    let (outer, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), h.max(0.0)), Sense::hover());
    let w = (outer.width() - SPACE * (cols - 1) as f32) / cols as f32;
    let mut hit = None;
    for (i, name) in items.iter().enumerate() {
        let at = Vec2::new(
            (i % cols) as f32 * (w + SPACE),
            (i / cols) as f32 * (TILE_H + SPACE),
        );
        let rect = Rect::from_min_size(outer.min + at, Vec2::new(w, TILE_H));
        let r = ui.interact(rect, ui.id().with((id, i)), Sense::click());
        let on = selected == Some(i);
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, *name)
        });
        let color = tile_box(ui, rect, &r, on);
        let mut text = rect.shrink2(Vec2::new(10.0, 0.0));
        if lead > 0.0 {
            let room = Rect::from_min_size(rect.min, Vec2::new(lead, TILE_H));
            draw(ui, i, room, r.hovered());
            text.min.x = rect.left() + lead + 8.0;
        }
        if let Some(tail) = tails.get(i).filter(|t| !t.is_empty()) {
            let dim = if on { Color32::WHITE } else { MUTED };
            let g = ui
                .painter()
                .layout_no_wrap(tail.clone(), FontId::proportional(12.5), dim);
            let at = pos2(
                text.right() - g.size().x,
                rect.center().y - g.size().y / 2.0,
            );
            text.max.x = at.x - 8.0;
            ui.painter().galley(at, g, dim);
        }
        text_in(ui.painter(), text, name, medium(13.5), color);
        if r.clicked() {
            hit = Some(i);
        }
    }
    hit
}

/// Tiles with only a name.
pub fn list_box(
    ui: &mut Ui,
    id: &str,
    items: &[&str],
    selected: Option<usize>,
    cols: usize,
) -> Option<usize> {
    tiles(ui, id, items, selected, cols, 0.0, |_, _, _, _| {})
}

/// `list_box` with a short text at the right end of each tile.
pub fn list_box_tailed(
    ui: &mut Ui,
    id: &str,
    items: &[&str],
    tails: &[String],
    selected: Option<usize>,
    cols: usize,
) -> Option<usize> {
    let none = |_: &mut Ui, _: usize, _: Rect, _: bool| {};
    tiles_with_tails(ui, id, items, tails, selected, cols, 0.0, none)
}

/// A white box around a group of controls, as wide as the room there is.
pub fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(PANEL_RADIUS)
        .shadow(egui::Shadow {
            offset: [0, 3],
            blur: 12,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0x17, 0x33, 0x2d, 16),
        })
        .inner_margin(egui::Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Text with a coloured dot before it: the state of something.
pub fn state(ui: &mut Ui, dot: Color32, text: &str) {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(13.5), TEXT_2);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 15.0, CTL_H), Sense::hover());
    let p = ui.painter();
    p.circle_filled(pos2(rect.left() + 4.0, rect.center().y), 4.0, dot);
    p.galley(
        pos2(rect.left() + 15.0, rect.center().y - g.size().y / 2.0),
        g,
        TEXT_2,
    );
}

/// One line of text at the left of `rect`, cut short when it doesn't fit.
pub fn text_in(p: &egui::Painter, rect: Rect, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let g = p.layout_job(job);
    p.galley(
        pos2(rect.left(), rect.center().y - g.size().y / 2.0),
        g,
        color,
    );
}

/// A read-only table: header, then ruled rows. `cols` are (title, share of
/// the width, monospaced).
pub fn table(ui: &mut Ui, cols: &[(&str, f32, bool)], rows: &[Vec<String>]) {
    let total: f32 = cols.iter().map(|c| c.1).sum();
    let w = ui.available_width();
    let gap = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
    let line = |ui: &mut Ui, cells: &dyn Fn(usize) -> (String, FontId, Color32), edge: Color32| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
        let mut x = rect.left();
        for (i, c) in cols.iter().enumerate() {
            let cw = w * c.1 / total;
            let cell = Rect::from_min_size(pos2(x, rect.top()), Vec2::new(cw - 8.0, 24.0));
            let (t, f, col) = cells(i);
            text_in(ui.painter(), cell, &t, f, col);
            x += cw;
        }
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0_f32, edge));
    };
    line(
        ui,
        &|i| (cols[i].0.to_owned(), medium(12.5), MUTED),
        LINE_STRONG,
    );
    for r in rows {
        line(
            ui,
            &|i| {
                let f = if cols[i].2 {
                    FontId::monospace(12.5)
                } else {
                    FontId::proportional(13.5)
                };
                (r.get(i).cloned().unwrap_or_default(), f, TEXT)
            },
            LINE,
        );
    }
    ui.spacing_mut().item_spacing.y = gap;
}

/// A button that opens a menu; `add` holds the items.
pub fn menu(ui: &mut Ui, text: &str, enabled: bool, add: impl FnOnce(&mut Ui)) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.spacing_mut().button_padding.x = 12.0;
        // Room for the triangle after the text.
        let r = ui
            .menu_button(format!("{text}\u{a0}\u{a0}\u{a0}\u{a0}"), |ui| {
                ui.set_min_width(140.0);
                add(ui);
            })
            .response;
        let c = pos2(r.rect.right() - 14.0, r.rect.center().y);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                c + Vec2::new(-4.5, -2.5),
                c + Vec2::new(4.5, -2.5),
                c + Vec2::new(0.0, 3.0),
            ],
            if enabled { TEXT } else { FAINT },
            Stroke::NONE,
        ));
    });
}

/// A text field as high as the buttons.
pub fn field(text: &mut String) -> egui::TextEdit<'_> {
    egui::TextEdit::singleline(text)
        .margin(egui::Margin::symmetric(10, 6))
        .min_size(Vec2::new(0.0, CTL_H))
        .vertical_align(egui::Align::Center)
}

/// A thin rule across the available width.
pub fn rule(ui: &mut Ui) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, LINE);
}

/// The break between two sections: space, rule, space.
pub fn divider(ui: &mut Ui) {
    ui.add_space(10.0);
    rule(ui);
    ui.add_space(10.0);
}

/// Title of a section.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(15.5)).color(TEXT));
    ui.add_space(4.0);
}

/// Section title followed by a count or state in grey.
pub fn heading_with(ui: &mut Ui, text: &str, state: &str) {
    ui.scope(|ui| {
        // As high as a plain heading.
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(text).font(semibold(15.5)).color(TEXT));
            ui.label(RichText::new(state).color(MUTED));
        });
    });
    ui.add_space(2.0);
}

/// Secondary text.
pub fn small(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).color(MUTED).size(12.5))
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

/// A form label in its fixed column.
pub fn label_cell(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_W, CTL_H), Sense::hover());
    text_in(ui.painter(), rect, text, FontId::proportional(14.0), TEXT_2);
}

/// A form row: label on the left, controls after it. More than one line of
/// controls stacks under the first.
pub fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        label_cell(ui, label);
        ui.vertical(add).inner
    })
    .inner
}

/// Columns side by side, the last one taking what is left. Stacked when
/// they don't fit.
pub fn columns(ui: &mut Ui, widths: &[f32], gap: f32, mut add: impl FnMut(&mut Ui, usize)) {
    let need = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let room = ui.available_width();
    if room + 0.5 < need {
        for i in 0..widths.len() {
            if i > 0 {
                ui.add_space(gap.min(GAP));
            }
            ui.push_id(i, |ui| add(ui, i));
        }
        return;
    }
    let spacing = ui.spacing().item_spacing;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (i, w) in widths.iter().enumerate() {
            if i > 0 {
                ui.add_space(gap);
            }
            let last = i + 1 == widths.len();
            let w = if last { w + room - need } else { *w };
            ui.allocate_ui_with_layout(
                Vec2::new(w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing = spacing;
                    ui.push_id(i, |ui| add(ui, i));
                },
            );
        }
    });
}

/// A dialog in the middle of the window: title, contents.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = width.min(ctx.content_rect().width() - 80.0);
    egui::Modal::new(egui::Id::new(id))
        .backdrop_color(Color32::from_black_alpha(70))
        .frame(
            egui::Frame::new()
                .fill(SURFACE)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(PANEL_RADIUS)
                .inner_margin(egui::Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.label(RichText::new(title).font(semibold(16.0)));
            ui.add_space(4.0);
            add(ui)
        })
        .inner
}

/// The buttons at the bottom right of a dialog, main action first.
pub fn dialog_buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(12.0);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), CTL_H),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    );
}

/// Buttons at the right end of the current line, main action first.
pub fn at_right(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
}

/// A slider with its label in the form column and the value after it.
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
        label_cell(ui, label);
        // Shorter in a narrow panel, to leave room for the value.
        let w = (ui.available_width() - 64.0).clamp(80.0, 200.0);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(w, CTL_H), Sense::click_and_drag());
        let (x0, x1) = (rect.left() + 7.0, rect.right() - 7.0);
        if let Some(p) = r.interact_pointer_pos() {
            let v = lo + ((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * (hi - lo);
            if v != *value {
                *value = v;
                changed = true;
            }
        }
        let t = ((*value - lo) / (hi - lo)).clamp(0.0, 1.0);
        let x = x0 + t * (x1 - x0);
        let y = rect.center().y;
        let p = ui.painter();
        p.hline(x0..=x1, y, Stroke::new(3.0_f32, LINE_STRONG));
        p.hline(x0..=x, y, Stroke::new(3.0_f32, ACCENT));
        p.circle(
            pos2(x, y),
            7.0,
            if r.hovered() || r.dragged() {
                ACCENT
            } else {
                SURFACE
            },
            Stroke::new(2.0_f32, ACCENT),
        );
        ui.label(RichText::new(text(*value)).color(TEXT_2));
    });
    changed
}
