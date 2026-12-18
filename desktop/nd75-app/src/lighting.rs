//! Lighting tab. Port of `LightingView.tsx`.

use crate::colour_picker::{self, colour_button, PickerState};
use crate::keyboard::Keyboard;
use crate::light_preview;
use crate::theme::{self, MUTED};
use crate::worker::Cmd;
use eframe::egui::{self, Color32, RichText, Ui};
use nd75_data::layout::LayoutDef;
use nd75_data::legends::LegendSet;
use nd75_protocol::rgb::{
    mode_directions, mode_uses_color, Color, RgbState, DEFAULT_RGB_STATE, LIGHTING_MODE_NAMES,
};
use std::collections::HashMap;

pub const STORAGE_KEY: &str = "lighting";

#[derive(Clone, Debug, PartialEq)]
struct Favourite {
    name: String,
    state: RgbState,
}

pub struct LightingTab {
    state: RgbState,
    pub status: Option<Result<(), String>>,
    pub sending: bool,
    favourites: Vec<Favourite>,
    fav_name: String,
    picking: bool,
    picker: PickerState,
}

impl LightingTab {
    pub fn new(stored: Option<String>) -> Self {
        let (state, favourites) = stored
            .as_deref()
            .and_then(parse_stored)
            .unwrap_or((DEFAULT_RGB_STATE, Vec::new()));
        Self {
            picker: PickerState::new([state.color.r, state.color.g, state.color.b]),
            state,
            status: None,
            sending: false,
            favourites,
            fav_name: String::new(),
            picking: false,
        }
    }

    /// Settings and favourites as JSON for storage.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "state": state_json(&self.state),
            "favourites": self.favourites.iter().map(|f| serde_json::json!({
                "name": f.name,
                "state": state_json(&f.state),
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }

    pub fn ui(&mut self, ui: &mut Ui, layout: &LayoutDef, legends: LegendSet, send: &dyn Fn(Cmd)) {
        let mut go = false;
        theme::page_header(
            ui,
            "Lighting",
            "Choose an effect and colour, then send it. The keyboard keeps it after a restart.",
            |ui| {
                if theme::primary(ui, "Write to keyboard", !self.sending).clicked() {
                    go = true;
                }
            },
        );
        if go {
            self.sending = true;
            self.status = None;
            send(Cmd::SetRgb(self.state));
        }
        match &self.status {
            Some(Ok(())) => theme::note(
                ui,
                true,
                "Written. The keyboard shows it now and keeps it after a restart.",
            ),
            Some(Err(e)) => theme::note(ui, false, &format!("Couldn't send: {e}")),
            None => {}
        }
        ui.add_space(12.0);

        let s = self.state;
        let off = LIGHTING_MODE_NAMES[s.mode as usize % 20].eq_ignore_ascii_case("off");
        let t = ui.input(|i| i.time) as f32;
        let colors: Option<HashMap<usize, Color32>> = (!off).then(|| {
            let a = 60.0 + 195.0 * (s.brightness as f32 / 5.0);
            light_preview::positions(layout)
                .iter()
                .map(|k| {
                    let g = light_preview::glow(&s, k, t);
                    let [r, gr, b] = g.rgb;
                    (
                        k.slot,
                        Color32::from_rgba_unmultiplied(r, gr, b, (a * g.level) as u8),
                    )
                })
                .collect()
        });
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
        let empty = HashMap::new();
        Keyboard {
            layout,
            legends,
            selected: None,
            overrides: &empty,
            built_in: &empty,
            fn_layer: false,
            colors: colors.as_ref(),
            clickable: false,
            swappable: None,
        }
        .show(ui);
        ui.add_space(16.0);

        theme::panel(ui, |ui| {
            theme::heading(ui, "Effect");
            ui.add_space(8.0);
            let cols = 5usize;
            let gap = 8.0;
            let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            egui::Grid::new("effects")
                .spacing([gap, gap])
                .show(ui, |ui| {
                    for (i, name) in LIGHTING_MODE_NAMES.iter().enumerate() {
                        if theme::tile(ui, name, self.state.mode == i as u8, w).clicked() {
                            self.state.mode = i as u8;
                            let dirs = mode_directions(i as u8);
                            if !dirs.is_empty()
                                && !dirs.iter().any(|(d, _)| *d == self.state.direction)
                            {
                                // The official tool's defaults: Down for
                                // Scrolling, Left for the others.
                                self.state.direction = if i == 9 { 3 } else { 0 };
                            }
                        }
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        });
        ui.add_space(12.0);

        ui.columns(2, |cols| {
            let [c0, c1] = cols else { return };
            theme::panel(c0, |ui| {
                theme::heading(ui, "Colour");
                ui.add_space(4.0);
                let uses_color = mode_uses_color(self.state.mode);
                ui.add_enabled_ui(uses_color, |ui| {
                theme::segmented(
                    ui,
                    "",
                    &mut self.state.rainbow,
                    &[(false, "Single colour"), (true, "Rainbow")],
                );
                ui.add_space(10.0);
                });
                let rainbow = self.state.rainbow || !uses_color;
                ui.add_enabled_ui(!rainbow, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                    for (r, g, b) in [
                        (255, 255, 255),
                        (255, 0, 0),
                        (255, 96, 0),
                        (255, 200, 0),
                        (0, 200, 60),
                        (0, 180, 255),
                        (40, 60, 255),
                        (170, 0, 255),
                        (255, 0, 140),
                    ] {
                        let (rect, resp) =
                            ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::click());
                        let chosen = self.state.color == Color { r, g, b };
                        let p = ui.painter();
                        if chosen {
                            p.rect_stroke(
                                rect.expand(1.0),
                                5.0,
                                egui::Stroke::new(2.0_f32, theme::TEXT),
                                egui::StrokeKind::Outside,
                            );
                        }
                        p.rect(
                            rect,
                            4.0,
                            Color32::from_rgb(r, g, b),
                            egui::Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
                            egui::StrokeKind::Inside,
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.state.color = Color { r, g, b };
                            self.picker.set([r, g, b]);
                        }
                    }
                });
                ui.add_space(10.0);
                let mut rgb = [self.state.color.r, self.state.color.g, self.state.color.b];
                if colour_button(ui, "Custom", rgb, self.picking).clicked() {
                    self.picking = !self.picking;
                    self.picker.set(rgb);
                }
                if self.picking {
                    ui.add_space(8.0);
                    let (changed, done) = colour_picker::picker(ui, &mut self.picker, &mut rgb);
                    if changed {
                        self.state.color = Color {
                            r: rgb[0],
                            g: rgb[1],
                            b: rgb[2],
                        };
                    }
                    if done {
                        self.picking = false;
                    }
                }
                });
                if !uses_color {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("This effect has its own colours.")
                            .color(MUTED)
                            .size(13.5),
                    );
                } else if rainbow {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Rainbow uses the effect's own colours, so the colour above isn't used.")
                            .color(MUTED)
                            .size(13.5),
                    );
                }
            });

            theme::panel(c1, |ui| {
                let left = egui::Layout::top_down(egui::Align::Min);
                ui.with_layout(left, |ui| {
                    theme::heading(ui, "Brightness");
                    let mut b = self.state.brightness;
                    if steps(ui, "brightness", &mut b) {
                        self.state.brightness = b;
                    }
                    ui.add_space(10.0);
                    theme::heading(ui, "Speed");
                    let mut sp = self.state.speed;
                    if steps(ui, "speed", &mut sp) {
                        self.state.speed = sp;
                    }
                    ui.add_space(10.0);
                    theme::heading(ui, "Direction");
                    let dirs = mode_directions(self.state.mode);
                    if dirs.is_empty() {
                        ui.label(
                            RichText::new("This effect has no direction.")
                                .color(MUTED)
                                .size(13.5),
                        );
                    } else {
                        theme::segmented(ui, "", &mut self.state.direction, dirs);
                    }
                });
            });
        });
        ui.add_space(12.0);
        self.favourites_ui(ui);
    }

    fn favourites_ui(&mut self, ui: &mut Ui) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Favourites");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.fav_name)
                        .hint_text("Name")
                        .char_limit(40)
                        .desired_width(200.0),
                );
                let name = self.fav_name.trim().to_owned();
                if theme::secondary(ui, "Save", !name.is_empty()).clicked() {
                    save_favourite(&mut self.favourites, &name, self.state);
                    self.fav_name.clear();
                }
            });
            let mut apply = None;
            let mut delete = None;
            for (i, f) in self.favourites.iter().enumerate() {
                ui.horizontal(|ui| {
                    let c = f.state.color;
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    ui.painter().rect(
                        rect,
                        3.0,
                        Color32::from_rgb(c.r, c.g, c.b),
                        egui::Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
                        egui::StrokeKind::Inside,
                    );
                    ui.label(RichText::new(&f.name).color(theme::TEXT));
                    ui.label(
                        RichText::new(LIGHTING_MODE_NAMES[f.state.mode as usize % 20]).color(MUTED),
                    );
                    if theme::link(ui, "Use").clicked() {
                        apply = Some(i);
                    }
                    if theme::link(ui, "Delete").clicked() {
                        delete = Some(i);
                    }
                });
            }
            if let Some(i) = apply {
                self.state = self.favourites[i].state;
                let c = self.state.color;
                self.picker.set([c.r, c.g, c.b]);
            }
            if let Some(i) = delete {
                self.favourites.remove(i);
            }
        });
    }
}

fn save_favourite(list: &mut Vec<Favourite>, name: &str, state: RgbState) {
    match list.iter_mut().find(|f| f.name == name) {
        Some(f) => f.state = state,
        None => list.push(Favourite {
            name: name.to_owned(),
            state,
        }),
    }
}

fn state_json(s: &RgbState) -> serde_json::Value {
    serde_json::json!({
        "mode": s.mode,
        "color": format!("#{:02x}{:02x}{:02x}", s.color.r, s.color.g, s.color.b),
        "rainbow": s.rainbow,
        "brightness": s.brightness,
        "speed": s.speed,
        "direction": s.direction,
    })
}

fn state_from_json(v: &serde_json::Value) -> Option<RgbState> {
    let n = |k: &str| v.get(k).and_then(|x| x.as_u64());
    let [r, g, b] = colour_picker::parse_hex(v.get("color")?.as_str()?)?;
    let mode = n("mode")? as u8;
    if mode >= 20 {
        return None;
    }
    let direction = n("direction")? as u8;
    // Keep only directions the effect offers.
    let dirs = mode_directions(mode);
    let direction = if dirs.is_empty() || dirs.iter().any(|(d, _)| *d == direction) {
        direction
    } else {
        dirs[0].0
    };
    Some(RgbState {
        mode,
        color: Color { r, g, b },
        rainbow: v.get("rainbow")?.as_bool()?,
        brightness: (n("brightness")? as u8).clamp(1, 5),
        speed: (n("speed")? as u8).clamp(1, 5),
        direction,
    })
}

fn parse_stored(s: &str) -> Option<(RgbState, Vec<Favourite>)> {
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let state = state_from_json(v.get("state")?)?;
    let favs = v
        .get("favourites")
        .and_then(|f| f.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|f| {
                    Some(Favourite {
                        name: f.get("name")?.as_str()?.to_owned(),
                        state: state_from_json(f.get("state")?)?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some((state, favs))
}

/// Levels 1 to 5 as joined boxes, like the keyboard's own five steps.
fn steps(ui: &mut Ui, id: &str, value: &mut u8) -> bool {
    let opts: Vec<(u8, String)> = (1..=5).map(|v| (v, v.to_string())).collect();
    let refs: Vec<(u8, &str)> = opts.iter().map(|(v, t)| (*v, t.as_str())).collect();
    ui.push_id(id, |ui| theme::segmented(ui, "", value, &refs))
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_favourites_round_trip() {
        let mut t = LightingTab::new(None);
        t.state = RgbState {
            mode: 9,
            color: Color { r: 1, g: 2, b: 3 },
            rainbow: true,
            brightness: 2,
            speed: 4,
            direction: 2,
        };
        save_favourite(&mut t.favourites, "Night", t.state);
        let back = LightingTab::new(Some(t.to_json()));
        assert_eq!(back.state, t.state);
        assert_eq!(back.favourites, t.favourites);
    }

    #[test]
    fn saving_under_an_existing_name_replaces_it() {
        let mut l = Vec::new();
        save_favourite(&mut l, "A", DEFAULT_RGB_STATE);
        let other = RgbState {
            mode: 3,
            ..DEFAULT_RGB_STATE
        };
        save_favourite(&mut l, "A", other);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].state, other);
    }

    #[test]
    fn bad_storage_falls_back_to_defaults() {
        for bad in ["", "nope", "{}", r#"{"state":{"mode":99}}"#] {
            let t = LightingTab::new(Some(bad.into()));
            assert_eq!(t.state, DEFAULT_RGB_STATE);
            assert!(t.favourites.is_empty());
        }
    }

    #[test]
    fn stored_values_are_clamped() {
        let j = r##"{"state":{"mode":9,"color":"#ffffff","rainbow":false,"brightness":0,"speed":99,"direction":0}}"##;
        let t = LightingTab::new(Some(j.into()));
        assert_eq!(t.state.brightness, 1);
        assert_eq!(t.state.speed, 5);
        assert_eq!(t.state.direction, 2);
    }
}
