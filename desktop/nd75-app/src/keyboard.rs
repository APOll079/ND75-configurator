//! The ND75 drawn with egui's painter: dark case, two-tone sculpted caps,
//! the ISO Enter, the slot-less key left of Z (dashed) and the little LCD.
//! Port of `KeyboardLayout.tsx`.

use crate::theme::semibold;
use eframe::egui::{
    self, pos2, vec2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    Ui,
};
use nd75_data::layout::{LayoutDef, PhysicalKey, ISO_ENTER_BOTTOM};
use nd75_data::legends::{printed_fixed_legend, printed_legend, Legend, LegendSet};
use nd75_protocol::KeyPage;
use std::collections::HashMap;

/// Points per 0.25u at scale 1 (1u = 56).
const SCALE: f32 = 14.0;
const GAP: f32 = 4.0;
const CASE_PAD: f32 = 16.0;
const MARGIN: f32 = 6.0;
/// Memory key: where the current tab's content starts (set by the page).
pub const PAGE_TOP: &str = "nd75-page-top";
/// Left and right x of the whole page area, outside the centred column.
pub const PAGE_OUTER: &str = "nd75-page-outer";
/// Distance from the start of the tab's content to the top of the board.
const BOARD_TOP: f32 = 40.0;
const INSET_X: f32 = 4.0;
const INSET_TOP: f32 = 3.0;
const INSET_BOTTOM: f32 = 7.0;
const R_SKIRT: f32 = 6.0;
const R_TOP: f32 = 5.0;

const REMAPPED: Color32 = Color32::from_rgb(0xb4, 0x41, 0x0f);
const BUILT_IN: Color32 = Color32::from_rgb(0xc4, 0x1a, 0x1a);
const SELECTED: Color32 = Color32::from_rgb(0xea, 0x58, 0x0c);

/// The ND75's case colours (the standard model, not the LP), sampled from
/// Chilkey's product renders.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CaseColor {
    PureWhite,
    #[default]
    JetBlack,
    MountainBlue,
    ElegantPurple,
}

impl CaseColor {
    pub const ALL: [(CaseColor, &'static str); 4] = [
        (CaseColor::PureWhite, "Pure White"),
        (CaseColor::JetBlack, "Jet Black"),
        (CaseColor::MountainBlue, "Mountain Blue"),
        (CaseColor::ElegantPurple, "Elegant Purple"),
    ];

    pub fn key(self) -> &'static str {
        match self {
            CaseColor::PureWhite => "white",
            CaseColor::JetBlack => "black",
            CaseColor::MountainBlue => "blue",
            CaseColor::ElegantPurple => "purple",
        }
    }

    pub fn from_key(k: &str) -> Self {
        Self::ALL
            .iter()
            .map(|(c, _)| *c)
            .find(|c| c.key() == k)
            .unwrap_or_default()
    }

    fn fill(self) -> Color32 {
        match self {
            CaseColor::PureWhite => Color32::from_rgb(0xec, 0xec, 0xea),
            CaseColor::JetBlack => Color32::from_rgb(0x1b, 0x1b, 0x1b),
            CaseColor::MountainBlue => Color32::from_rgb(0x09, 0x80, 0x9d),
            CaseColor::ElegantPurple => Color32::from_rgb(0xb7, 0x8a, 0xba),
        }
    }

    fn edge(self) -> Stroke {
        match self {
            CaseColor::JetBlack | CaseColor::MountainBlue => {
                Stroke::new(1.0_f32, Color32::from_white_alpha(18))
            }
            _ => Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
        }
    }

    /// Outline for the key left of Z, which has no slot: dark on the light
    /// cases, light on the dark ones, so it reads on all four.
    fn dash(self) -> Color32 {
        match self {
            CaseColor::JetBlack | CaseColor::MountainBlue => Color32::from_rgb(0xc4, 0xc9, 0xd0),
            _ => Color32::from_rgb(0x4a, 0x4f, 0x57),
        }
    }

    /// Remember the choice for every board drawn in this window.
    pub fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("nd75-case"), self));
    }

    fn current(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("nd75-case")))
            .unwrap_or_default()
    }
}

/// Brushed-metal texture (white, 0.80..1.0), made once per window.
fn aluminium(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("nd75-aluminium");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let (w, h) = (512usize, 160usize);
    // Fine horizontal streaks: a cheap per-row hash, smoothed a little.
    let hash = |n: u32| {
        let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
        x ^= x >> 15;
        x = x.wrapping_mul(0x2c1b_3c6d);
        x ^= x >> 12;
        (x & 0xffff) as f32 / 65535.0
    };
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        // Light from above: brighter at the top, darker towards the front.
        let t = y as f32 / (h - 1) as f32;
        let light = 1.0 - 0.12 * t;
        for x in 0..w {
            let streak =
                0.5 * hash((y * 7919 + x / 48) as u32) + 0.5 * hash((y * 104_729 + x / 9) as u32);
            let v = (light - 0.06 * streak).clamp(0.0, 1.0);
            let c = (v * 255.0) as u8;
            pixels.push(Color32::from_rgb(c, c, c));
        }
    }
    let img = egui::ColorImage {
        size: [w, h],
        source_size: vec2(w as f32, h as f32),
        pixels,
    };
    let t = ctx.load_texture("aluminium", img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

struct Palette {
    top: Color32,
    skirt: Color32,
    text: Color32,
    sub: Color32,
}

fn palette() -> Palette {
    let c = Color32::from_rgb;
    Palette {
        top: c(0xf7, 0xf5, 0xf0),
        skirt: c(0xd6, 0xd1, 0xc6),
        text: c(0x1c, 0x1b, 0x19),
        sub: c(0x7a, 0x75, 0x6b),
    }
}

pub struct Keyboard<'a> {
    pub layout: &'a LayoutDef,
    pub legends: LegendSet,
    pub selected: Option<usize>,
    /// Labels read from the keyboard (drawn in the "changed" colour).
    pub overrides: &'a HashMap<usize, String>,
    /// Built-in Fn functions (drawn in red).
    pub built_in: &'a HashMap<usize, String>,
    /// Per-key colours (lighting preview). Keys become non-clickable.
    pub colors: Option<&'a HashMap<usize, Color32>>,
    pub clickable: bool,
    /// Keys that can be dragged onto each other to swap them.
    pub swappable: Option<&'a dyn Fn(usize) -> bool>,
}

/// Extras for boards that pick several keys (the Lighting tab).
pub struct ShowOpts<'a> {
    /// Keys drawn as selected (in addition to `selected`).
    pub selection: Option<&'a std::collections::HashSet<usize>>,
    /// Keys with a colour can be clicked too.
    pub click_lit: bool,
    /// Keys for which this is false can't be clicked.
    pub enabled: fn(usize) -> bool,
    /// Press and drag across keys; the keys passed over are reported through
    /// [`take_brush`].
    pub brush: bool,
    /// Lighting board: the selection ring is neutral and
    /// keys without a keymap slot but with an LED can be coloured.
    pub lighting: bool,
    /// A picture for the little screen, in place of the clock.
    pub screen: Option<egui::TextureId>,
}

/// The key right-clicked since the last call.
pub fn take_secondary(ctx: &egui::Context) -> Option<usize> {
    ctx.data_mut(|d| d.remove_temp(egui::Id::new("nd75-key-secondary")))
}

/// The keys a brush stroke passed over since the last call, and whether a
/// new stroke began.
pub fn take_brush(ctx: &egui::Context) -> (Vec<usize>, bool) {
    ctx.data_mut(|d| d.remove_temp(egui::Id::new("nd75-brush-hits")))
        .unwrap_or_default()
}

impl Default for ShowOpts<'_> {
    fn default() -> Self {
        Self {
            selection: None,
            click_lit: false,
            enabled: |_| true,
            brush: false,
            lighting: false,
            screen: None,
        }
    }
}

impl Keyboard<'_> {
    /// Draws the board at the available width. Returns the clicked slot,
    /// plus (dragged, dropped on) when a key was dragged onto another
    /// another swappable key.
    pub fn show_drag(self, ui: &mut Ui) -> (Option<usize>, Option<(usize, usize)>) {
        self.show_with_drag(ui, ShowOpts::default())
    }

    /// Like `show_with`, but also returns a swap drag/drop, same as `show_drag`.
    pub fn show_with(self, ui: &mut Ui, opts: ShowOpts) -> Option<usize> {
        self.show_with_drag(ui, opts).0
    }

    fn show_with_drag(
        self,
        ui: &mut Ui,
        opts: ShowOpts,
    ) -> (Option<usize>, Option<(usize, usize)>) {
        let l = self.layout;
        let case_w = l.width as f32 * SCALE + CASE_PAD * 2.0;
        let case_h = l.height as f32 * SCALE + CASE_PAD * 2.0;
        let full = vec2(case_w + MARGIN * 2.0, case_h + MARGIN * 2.0 + 4.0);
        let s = (ui.available_width() / full.x).clamp(0.4, 1.35);
        // The board sits the same distance below the top of the page on
        // every tab, so switching tabs doesn't move it.
        if let Some(top) = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(egui::Id::new(PAGE_TOP)))
        {
            let gap = top + BOARD_TOP - ui.cursor().top();
            if gap > 0.0 {
                ui.add_space(gap);
            }
        }
        // Centred in the page column.
        let (row, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), full.y * s), Sense::hover());
        let rect = Rect::from_center_size(row.center(), full * s);
        let p = ui.painter_at(rect.expand(8.0));
        let o = rect.min;
        let at = |x: f32, y: f32| pos2(o.x + x * s, o.y + y * s);

        // Case.
        let case = Rect::from_min_size(at(MARGIN, MARGIN), vec2(case_w, case_h) * s);
        let cr = CornerRadius::same((16.0 * s) as u8);
        p.add(
            egui::Shadow {
                offset: [0, (4.0 * s) as i8],
                blur: (10.0 * s) as u8,
                spread: 0,
                color: Color32::from_black_alpha(46),
            }
            .as_shape(case, cr),
        );
        let case_color = CaseColor::current(ui.ctx());
        // Anodised aluminium: the case colour times a brushed, softly lit
        // texture, a light top edge and a slightly darker bottom edge.
        p.add(
            egui::epaint::RectShape::filled(case, cr, case_color.fill()).with_texture(
                aluminium(ui.ctx()).id(),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            ),
        );
        p.rect_stroke(case.shrink(1.0), cr, case_color.edge(), StrokeKind::Inside);
        p.hline(
            case.x_range().shrink(16.0 * s),
            case.top() + 1.5,
            Stroke::new(1.0_f32, Color32::from_white_alpha(46)),
        );

        let ox = MARGIN + CASE_PAD;
        let oy = MARGIN + CASE_PAD;
        let row_y = |row: u8| {
            row as f32 * 4.0 * SCALE
                + if row > 0 {
                    l.f_row_gap as f32 * SCALE
                } else {
                    0.0
                }
        };

        let mut clicked = None;
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        let mut drag_stopped = false;
        let mut brush_hits: Vec<usize> = Vec::new();
        let mut brush_began = false;
        let mut brush_rects: Vec<(usize, Rect)> = Vec::new();
        let brush_id = egui::Id::new("nd75-brush-active");
        let (ptr_down, ptr_pressed, ptr_pos) = ui.input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.primary_pressed(),
                i.pointer.interact_pos(),
            )
        });
        let mut brush_active: bool = ui.ctx().data(|d| d.get_temp(brush_id)).unwrap_or(false);
        if !ptr_down {
            brush_active = false;
        }
        let drag_id = egui::Id::new("nd75-key-drag");
        let swappable = |slot: usize| self.swappable.is_some_and(|f| f(slot));
        for k in &l.keys {
            let legend = printed_legend(k, self.legends);
            let over = self.overrides.get(&k.slot);
            let built = if over.is_none() {
                self.built_in.get(&k.slot)
            } else {
                None
            };
            let color = self.colors.and_then(|c| c.get(&k.slot)).copied();
            let origin = at(ox + k.col as f32 * SCALE, oy + row_y(k.row));
            let geo = Geo::new(origin, k.width as f32, k.iso_enter, s);

            let id = ui.id().with(("key", k.slot));
            let resp = if self.clickable
                && (color.is_none() || opts.click_lit)
                && (opts.enabled)(k.slot)
            {
                let sense = if swappable(k.slot) {
                    Sense::click_and_drag()
                } else {
                    Sense::click()
                };
                Some(
                    ui.interact(geo.skirt_bounds(), id, sense)
                        .on_hover_cursor(egui::CursorIcon::PointingHand),
                )
            } else {
                None
            };
            let resp = match resp {
                Some(r) if k.slot == nd75_data::layout::ISO_LESS_SLOT => Some(r.on_hover_text(
                    "This key couldn't be changed, because Chilkey sold an ISO keyboard and \
                     built software with no entry for its ISO key. Total garbage, Chilkey. \
                     It's fixed now.",
                )),
                r => r,
            };
            let hovered = resp.as_ref().is_some_and(|r| r.hovered());
            rects.push((k.slot, geo.skirt_bounds()));
            if opts.brush && (opts.enabled)(k.slot) {
                brush_rects.push((k.slot, geo.skirt_bounds()));
            }
            if let Some(r) = &resp {
                if r.secondary_clicked() {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new("nd75-key-secondary"), k.slot));
                }
                if r.drag_started() {
                    ui.ctx().data_mut(|d| d.insert_temp(drag_id, k.slot));
                }
                if r.drag_stopped() {
                    drag_stopped = true;
                }
            }

            let shown = match (over, built) {
                (Some(o), _) => Legend {
                    label: o.clone(),
                    sublabel: None,
                    altgr: None,
                },
                (None, Some(b)) => Legend {
                    label: b.clone(),
                    sublabel: None,
                    altgr: None,
                },
                _ => legend.clone(),
            };
            let text = if over.is_some() {
                REMAPPED
            } else if built.is_some() {
                BUILT_IN
            } else {
                palette().text
            };
            draw_cap(
                &p,
                &geo,
                CapStyle {
                    icon: icon_of(k),
                    color,
                    hovered,
                    selected: self.selected == Some(k.slot)
                        || opts.selection.is_some_and(|s| s.contains(&k.slot)),
                    dashed: None,
                    text,
                    neutral_ring: opts.lighting,
                    dim: opts.lighting && color.is_none(),
                },
                &shown,
            );

            if let Some(r) = resp {
                if r.clicked() {
                    clicked = Some(k.slot);
                }
            }
        }

        let mut swap = None;
        let dragged: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id));
        if let Some(from) = dragged {
            let pos = ui.input(|i| i.pointer.latest_pos());
            let over = pos.and_then(|p| {
                rects
                    .iter()
                    .find(|(slot, r)| *slot != from && r.contains(p))
                    .map(|(slot, _)| *slot)
                    .filter(|slot| swappable(*slot))
            });
            if drag_stopped {
                ui.ctx().data_mut(|d| d.remove::<usize>(drag_id));
                swap = over.map(|to| (from, to));
            } else if let Some(pos) = pos {
                let rect_of = |slot: usize| rects.iter().find(|(s, _)| *s == slot).map(|(_, r)| *r);
                if let Some(r) = rect_of(from) {
                    p.rect_stroke(
                        r,
                        CornerRadius::same(5),
                        Stroke::new(1.5_f32, SELECTED),
                        StrokeKind::Inside,
                    );
                }
                if let Some(r) = over.and_then(rect_of) {
                    p.rect_stroke(
                        r,
                        CornerRadius::same(5),
                        Stroke::new(2.5_f32, SELECTED),
                        StrokeKind::Inside,
                    );
                }
                if let Some(k) = l.keys.iter().find(|k| k.slot == from) {
                    let name = printed_legend(k, self.legends).label;
                    let top = ui
                        .ctx()
                        .layer_painter(egui::LayerId::new(egui::Order::Tooltip, drag_id));
                    let galley = top.layout_no_wrap(name, semibold(14.0), Color32::WHITE);
                    let r =
                        Rect::from_min_size(pos + vec2(12.0, 8.0), galley.size() + vec2(14.0, 8.0));
                    top.rect_filled(r, CornerRadius::same(4), SELECTED);
                    top.galley(r.min + vec2(7.0, 4.0), galley, Color32::WHITE);
                }
                ui.ctx().request_repaint();
            }
            if drag_stopped {
                ui.ctx().data_mut(|d| d.remove::<usize>(drag_id));
            }
        }

        for f in &l.fixed_keys {
            let legend = printed_fixed_legend(f, self.legends);
            let origin = at(ox + f.col as f32 * SCALE, oy + row_y(f.row));
            let geo = Geo::new(origin, f.width as f32, false, s);
            // On the Lighting board a key with an LED is a key like the rest.
            let led = f
                .led
                .filter(|_| opts.lighting && (opts.enabled)(f.led.unwrap_or(0)));
            let color = led.and_then(|n| self.colors.and_then(|c| c.get(&n)).copied());
            draw_cap(
                &p,
                &geo,
                CapStyle {
                    icon: Icon::None,
                    color,
                    hovered: false,
                    selected: led.is_some_and(|n| opts.selection.is_some_and(|s| s.contains(&n))),
                    dashed: led.is_none().then(|| case_color.dash()),
                    text: palette().text,
                    neutral_ring: opts.lighting,
                    dim: led.is_some() && color.is_none(),
                },
                &legend,
            );
            match led {
                Some(n) => {
                    brush_rects.push((n, geo.skirt_bounds()));
                    let r = ui.interact(
                        geo.skirt_bounds(),
                        ui.id().with(("fixed", f.row, f.col)),
                        Sense::click(),
                    );
                    if r.secondary_clicked() {
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(egui::Id::new("nd75-key-secondary"), n));
                    }
                    if r.clicked() {
                        clicked = Some(n);
                    }
                }
                None => {
                    ui.interact(
                        geo.skirt_bounds(),
                        ui.id().with(("fixed", f.row, f.col)),
                        Sense::hover(),
                    )
                    .on_hover_text(f.note);
                }
            }
        }

        // Brush: a stroke may start anywhere on the board, and the keys
        // between two frames' pointer positions count too.
        if opts.brush {
            let last_id = egui::Id::new("nd75-brush-last");
            if ptr_pressed && ptr_pos.is_some_and(|q| rect.contains(q)) {
                brush_active = true;
                brush_began = true;
            }
            if brush_active {
                let last: Option<Pos2> = if brush_began {
                    None
                } else {
                    ui.ctx().data(|d| d.get_temp(last_id))
                };
                if let Some(cur) = ptr_pos {
                    let from = last.unwrap_or(cur);
                    let n = ((cur - from).length() / 6.0).ceil().max(1.0) as usize;
                    for i in 1..=n {
                        let q = from + (cur - from) * (i as f32 / n as f32);
                        if let Some((slot, _)) = brush_rects.iter().find(|(_, r)| r.contains(q)) {
                            if !brush_hits.contains(slot) {
                                brush_hits.push(*slot);
                            }
                        }
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(last_id, cur));
                }
            } else {
                ui.ctx().data_mut(|d| d.remove::<Pos2>(last_id));
            }
        }

        ui.ctx().data_mut(|d| {
            d.insert_temp(brush_id, brush_active);
            if opts.brush {
                d.insert_temp(egui::Id::new("nd75-brush-hits"), (brush_hits, brush_began));
            }
        });

        // LCD with the computer's clock.
        let sc = l.screen;
        let lcd = Rect::from_min_size(
            at(ox + sc.col * SCALE, oy + sc.y * SCALE),
            vec2(sc.width, sc.height) * SCALE * s,
        );
        p.rect_filled(
            lcd.expand(2.0 * s),
            CornerRadius::same((4.0 * s) as u8),
            Color32::from_rgb(0x0b, 0x0c, 0x0e),
        );
        p.rect(
            lcd,
            CornerRadius::same((2.5 * s) as u8),
            Color32::from_rgb(0x11, 0x15, 0x1c),
            Stroke::new(0.8_f32, Color32::from_rgb(0x2c, 0x32, 0x3b)),
            StrokeKind::Inside,
        );
        if let Some(t) = opts.screen {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t, lcd.shrink(s), uv, Color32::WHITE);
            return (clicked, swap);
        }
        let now = chrono::Local::now();
        let digits = Color32::from_rgb(0xe7, 0xe5, 0xdf);
        let f = semibold(11.0 * s);
        p.text(
            lcd.center() - vec2(0.0, 6.0 * s),
            egui::Align2::CENTER_CENTER,
            now.format("%H").to_string(),
            f.clone(),
            digits,
        );
        p.text(
            lcd.center() + vec2(0.0, 7.0 * s),
            egui::Align2::CENTER_CENTER,
            now.format("%M").to_string(),
            f,
            digits,
        );
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(20));

        (clicked, swap)
    }
}

/// Cap geometry in screen points.
struct Geo {
    s: f32,
    /// Outer skirt: the top part and (ISO Enter) the lower part.
    skirt_top: Rect,
    skirt_low: Option<Rect>,
    face_top: Rect,
    face_low: Option<Rect>,
}

impl Geo {
    fn new(origin: Pos2, width_q: f32, iso_enter: bool, s: f32) -> Self {
        let g = GAP / 2.0;
        let unit = 4.0 * SCALE;
        let w = width_q * SCALE;
        let h = if iso_enter { 2.0 * unit } else { unit };
        let r = |l: f32, t: f32, rr: f32, b: f32| {
            Rect::from_min_max(origin + vec2(l, t) * s, origin + vec2(rr, b) * s)
        };
        let (l, t, rr, b) = (g, g, w - g, h - g);
        if !iso_enter {
            return Self {
                s,
                skirt_top: r(l, t, rr, b),
                skirt_low: None,
                face_top: r(l + INSET_X, t + INSET_TOP, rr - INSET_X, b - INSET_BOTTOM),
                face_low: None,
            };
        }
        let step_x = (width_q - ISO_ENTER_BOTTOM as f32) * SCALE + g;
        let step_y = unit - g;
        Self {
            s,
            skirt_top: r(l, t, rr, step_y),
            skirt_low: Some(r(step_x, t, rr, b)),
            face_top: r(
                l + INSET_X,
                t + INSET_TOP,
                rr - INSET_X,
                step_y - INSET_BOTTOM,
            ),
            face_low: Some(r(
                step_x + INSET_X,
                t + INSET_TOP,
                rr - INSET_X,
                b - INSET_BOTTOM,
            )),
        }
    }

    fn skirt_bounds(&self) -> Rect {
        self.skirt_low
            .map_or(self.skirt_top, |low| self.skirt_top.union(low))
    }

    fn parts(&self, skirt: bool) -> impl Iterator<Item = Rect> {
        let (a, b) = if skirt {
            (self.skirt_top, self.skirt_low)
        } else {
            (self.face_top, self.face_low)
        };
        std::iter::once(a).chain(b)
    }
}

/// The little arrow symbols the driver's picture has on a few keys.
#[derive(Clone, Copy, PartialEq)]
enum Icon {
    None,
    Tab,
    Shift,
    Backspace,
    Enter,
}

fn icon_of(k: &PhysicalKey) -> Icon {
    let b = &k.default_base;
    if b.page != KeyPage::Keyboard {
        return Icon::None;
    }
    let usage = if b.usage_low == 0 && b.modifiers.count_ones() == 1 {
        0xe0 + b.modifiers.trailing_zeros() as u8
    } else {
        b.usage_low
    };
    match usage {
        0x2b => Icon::Tab,
        0xe1 | 0xe5 => Icon::Shift,
        0x2a => Icon::Backspace,
        0x28 => Icon::Enter,
        _ => Icon::None,
    }
}

fn draw_icon(p: &egui::Painter, face: Rect, icon: Icon, color: Color32, s: f32) {
    let st = Stroke::new(1.3 * s, color);
    // A line from a to b with an arrow head at b.
    let arrow = |a: Pos2, b: Pos2| {
        let d = (b - a).normalized();
        let n = vec2(-d.y, d.x);
        p.line_segment([a, b], st);
        p.line_segment([b, b - d * 3.5 * s + n * 2.8 * s], st);
        p.line_segment([b, b - d * 3.5 * s - n * 2.8 * s], st);
    };
    let y = face.bottom() - 9.0 * s;
    match icon {
        Icon::None => {}
        Icon::Tab => {
            let x = face.left() + 8.0 * s;
            arrow(pos2(x, y), pos2(x + 11.0 * s, y));
            p.line_segment(
                [
                    pos2(x + 13.0 * s, y - 3.5 * s),
                    pos2(x + 13.0 * s, y + 3.5 * s),
                ],
                st,
            );
        }
        Icon::Shift => {
            let x = face.left() + 12.0 * s;
            arrow(pos2(x, y + 5.0 * s), pos2(x, y - 5.0 * s));
        }
        Icon::Backspace => {
            let x = face.right() - 10.0 * s;
            arrow(pos2(x, y), pos2(x - 14.0 * s, y));
        }
        Icon::Enter => {
            let x = face.right() - 11.0 * s;
            let top = face.top() + 18.0 * s;
            p.line_segment([pos2(x, top), pos2(x, top + 7.0 * s)], st);
            arrow(pos2(x, top + 7.0 * s), pos2(x - 11.0 * s, top + 7.0 * s));
        }
    }
}

struct CapStyle {
    icon: Icon,
    color: Option<Color32>,
    hovered: bool,
    selected: bool,
    /// Outline colour for a key without a slot.
    dashed: Option<Color32>,
    text: Color32,
    neutral_ring: bool,
    /// Lighting board, no colour: a little dimmer than a lit key.
    dim: bool,
}

fn draw_cap(p: &egui::Painter, geo: &Geo, st: CapStyle, legend: &Legend) {
    let s = geo.s;
    let pal = palette();
    let fade = |c: Color32| {
        if st.dashed.is_some() {
            c.gamma_multiply(0.6)
        } else {
            c
        }
    };
    // A per-key colour is the backlight: it glows around the cap and tints
    // the translucent skirt; the alpha is the brightness.
    let light = st
        .color
        .map(|c| (Color32::from_rgb(c.r(), c.g(), c.b()), c.a() as f32 / 255.0));
    let mut top = pal.top;
    let mut skirt = pal.skirt;
    if let Some((c, k)) = light {
        top = lerp(top, c, 0.10 * k);
        skirt = lerp(skirt, c, 0.65 * k);
        for r in geo.parts(true) {
            let glow = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (150.0 * k) as u8);
            p.rect_filled(
                r.expand(2.5 * s),
                CornerRadius::same(((R_SKIRT + 2.0) * s) as u8),
                glow,
            );
        }
    }
    if st.dim {
        top = darken(top, 0.9);
        skirt = darken(skirt, 0.9);
    }
    if st.hovered {
        top = darken(top, 0.95);
    }
    let r_skirt = CornerRadius::same((R_SKIRT * s) as u8);
    let r_top = CornerRadius::same((R_TOP * s) as u8);

    if light.is_none() {
        for r in geo.parts(true) {
            p.rect_filled(
                r.translate(vec2(0.0, 1.5 * s)),
                r_skirt,
                Color32::from_black_alpha(if st.dashed.is_some() { 40 } else { 110 }),
            );
        }
    }
    for r in geo.parts(true) {
        p.rect_filled(r, r_skirt, fade(skirt));
    }
    for r in geo.parts(false) {
        p.rect_filled(r, r_top, fade(top));
    }
    // A soft sheen on the upper half of the face (not on the L-shaped Enter).
    for r in geo.parts(false).take(usize::from(geo.face_low.is_none())) {
        let sheen = Rect::from_min_max(r.min, pos2(r.max.x, r.min.y + r.height() * 0.45));
        p.rect_filled(
            sheen,
            CornerRadius {
                nw: r_top.nw,
                ne: r_top.ne,
                sw: 0,
                se: 0,
            },
            Color32::from_white_alpha(40),
        );
    }
    if let Some(c) = st.dashed {
        let b = geo.skirt_bounds();
        let pts = [
            b.left_top(),
            b.right_top(),
            b.right_bottom(),
            b.left_bottom(),
            b.left_top(),
        ];
        p.extend(Shape::dashed_line(
            &pts,
            Stroke::new(1.6 * s, c),
            4.0 * s,
            3.0 * s,
        ));
    }
    if st.selected {
        let e = 1.5 * s;
        let (ring_w, ring_c, outer) = if st.neutral_ring {
            (2.5 * s, Color32::WHITE, true)
        } else {
            (2.5 * s, SELECTED, false)
        };
        // One outline for the whole key, so the two halves of the ISO Enter
        // don't show a seam.
        let outline = |grow: f32| -> Vec<Pos2> {
            let t = geo.skirt_top;
            match geo.skirt_low {
                None => vec![
                    pos2(t.left() - grow, t.top() - grow),
                    pos2(t.right() + grow, t.top() - grow),
                    pos2(t.right() + grow, t.bottom() + grow),
                    pos2(t.left() - grow, t.bottom() + grow),
                ],
                Some(l) => vec![
                    pos2(t.left() - grow, t.top() - grow),
                    pos2(t.right() + grow, t.top() - grow),
                    pos2(t.right() + grow, l.bottom() + grow),
                    pos2(l.left() - grow, l.bottom() + grow),
                    pos2(l.left() - grow, t.bottom() + grow),
                    pos2(t.left() - grow, t.bottom() + grow),
                ],
            }
        };
        if outer {
            p.add(Shape::closed_line(
                outline(e + 1.0 * s),
                Stroke::new(ring_w, ring_c),
            ));
            p.add(Shape::closed_line(
                outline(e - 0.75 * s),
                Stroke::new(1.5 * s, Color32::from_black_alpha(210)),
            ));
        } else {
            p.add(Shape::closed_line(outline(e), Stroke::new(ring_w, ring_c)));
        }
    }

    // Legends sit on the face; a two-line legend aligns to the top part.
    let face = geo.face_top;
    draw_icon(p, face, st.icon, fade(st.text), s);
    let lx = face.left() + 6.0 * s;
    let max_w = face.width() - 10.0 * s;
    let text = fade(st.text);
    let sub = fade(pal.sub);
    match &legend.sublabel {
        Some(sl) => {
            p.text(
                pos2(lx, face.top() + 4.0 * s),
                egui::Align2::LEFT_TOP,
                sl,
                FontId::proportional(11.0 * s),
                sub,
            );
            fitted(
                p,
                pos2(lx, face.bottom() - 4.0 * s),
                egui::Align2::LEFT_BOTTOM,
                &legend.label,
                12.5 * s,
                max_w,
                text,
            );
        }
        None => {
            let n = legend.label.chars().count();
            let size = if n == 1 {
                14.0
            } else if n <= 3 {
                11.0
            } else {
                9.0
            };
            fitted(
                p,
                pos2(lx, face.top() + 4.0 * s),
                egui::Align2::LEFT_TOP,
                &legend.label,
                size * s,
                max_w,
                text,
            );
        }
    }
    if let Some(a) = &legend.altgr {
        p.text(
            pos2(face.right() - 6.0 * s, face.bottom() - 4.0 * s),
            egui::Align2::RIGHT_BOTTOM,
            a,
            FontId::proportional(10.0 * s),
            sub,
        );
    }
}

/// Text that shrinks until it fits `max_w` (long names like "Volume up").
fn fitted(
    p: &egui::Painter,
    pos: Pos2,
    align: egui::Align2,
    text: &str,
    size: f32,
    max_w: f32,
    color: Color32,
) {
    let mut size = size;
    loop {
        let g = p.layout_no_wrap(text.to_owned(), semibold(size), color);
        if g.size().x <= max_w || size <= 6.5 {
            let rect = align.anchor_size(pos, g.size());
            p.galley(rect.min, g, color);
            return;
        }
        size -= 0.5;
    }
}

fn darken(c: Color32, f: f32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 * f) as u8,
        (c.g() as f32 * f) as u8,
        (c.b() as f32 * f) as u8,
    )
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
