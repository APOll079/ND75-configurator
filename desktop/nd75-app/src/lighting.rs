//! Lighting tab. Port of `LightingView.tsx`.

use crate::colour_picker::{self, colour_button, PickerState};
use crate::keyboard::{Keyboard, ShowOpts};
use crate::light_preview;
use crate::theme::{self, MUTED};
use crate::worker::Cmd;
use eframe::egui::{self, Color32, RichText, Ui};
use nd75_data::layout::LayoutDef;
use nd75_data::legends::LegendSet;
use nd75_protocol::keymap::Layer9;
use nd75_protocol::perkey::{decode_perkey, led_slot, LED_SLOTS};
use nd75_protocol::rgb::{
    mode_directions, mode_uses_color, Color, RgbState, DEFAULT_RGB_STATE, LIGHTING_MODE_NAMES,
    MODE_PER_KEY,
};
use std::collections::{BTreeMap, HashMap, HashSet};

pub const STORAGE_KEY: &str = "lighting";
/// Per-key colours, remembered between runs.
pub const PERKEY_KEY: &str = "perkey";

/// Colours by LED slot (the per-key page's slot numbers).
type PerKeyMap = BTreeMap<usize, [u8; 3]>;

fn mode_name(mode: u8) -> &'static str {
    if mode == MODE_PER_KEY {
        "Per key"
    } else {
        LIGHTING_MODE_NAMES[mode as usize % 20]
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Favourite {
    name: String,
    state: RgbState,
    /// The per-key colours, for a Per key favourite.
    perkey: Option<PerKeyMap>,
}

pub struct LightingTab {
    state: RgbState,
    pub status: Option<Result<(), String>>,
    pub sending: bool,
    favourites: Vec<Favourite>,
    fav_name: String,
    picking: bool,
    picker: PickerState,
    /// Per-key colours by LED slot.
    perkey: PerKeyMap,
    /// Selected keys (keymap slots).
    selection: HashSet<usize>,
    /// Read the keyboard's per-key page on the next frame.
    pub need_read: bool,
    /// Read the keyboard's lighting on the next frame.
    need_rgb: bool,
    /// The user changed a control since connecting; a late read won't overwrite it.
    touched: bool,
    /// Paint the selection with the current colour on the next frame.
    paint: bool,
}

impl LightingTab {
    pub fn new(stored: Option<String>, perkey: Option<String>) -> Self {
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
            perkey: perkey.as_deref().and_then(parse_perkey).unwrap_or_default(),
            selection: HashSet::new(),
            need_read: state.mode == MODE_PER_KEY,
            need_rgb: false,
            touched: false,
            paint: false,
        }
    }

    /// A keyboard connected: load its lighting when the tab is shown.
    pub fn on_connect(&mut self) {
        self.need_rgb = true;
        self.touched = false;
    }

    /// The keyboard's current lighting; ignored once the user has changed something.
    pub fn on_rgb(&mut self, r: Result<RgbState, String>) {
        let Ok(s) = r else { return }; // keep the remembered settings
        if self.touched {
            return;
        }
        if s.mode == MODE_PER_KEY {
            self.need_read = true;
        }
        self.picker = PickerState::new([s.color.r, s.color.g, s.color.b]);
        self.state = s;
    }

    /// The per-key colours as JSON for storage.
    pub fn perkey_json(&self) -> String {
        perkey_json(&self.perkey).to_string()
    }

    /// The keyboard's per-key page. An empty page keeps what the app remembers.
    pub fn on_perkey(&mut self, r: Result<Box<Layer9>, String>) {
        match r {
            Ok(page) => {
                let read: PerKeyMap = decode_perkey(&page)
                    .into_iter()
                    .enumerate()
                    .filter(|(s, _)| LED_SLOTS.contains(s))
                    .filter_map(|(s, c)| Some((s, c?)))
                    .filter(|(_, c)| *c != [0, 0, 0])
                    .collect();
                if !read.is_empty() {
                    self.perkey = read;
                }
            }
            Err(e) => self.status = Some(Err(format!("Couldn't read the key colours: {e}"))),
        }
    }

    /// Settings and favourites as JSON for storage.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "state": state_json(&self.state),
            "favourites": self.favourites.iter().map(|f| {
                let mut v = serde_json::json!({
                    "name": f.name,
                    "state": state_json(&f.state),
                });
                if let Some(p) = &f.perkey {
                    v["perkey"] = perkey_json(p);
                }
                v
            }).collect::<Vec<_>>(),
        })
        .to_string()
    }

    pub fn ui(&mut self, ui: &mut Ui, layout: &LayoutDef, legends: LegendSet, send: &dyn Fn(Cmd)) {
        if self.need_rgb {
            self.need_rgb = false;
            send(Cmd::ReadRgb);
        }
        let before = self.state;
        self.ui_inner(ui, layout, legends, send);
        if self.state != before {
            self.touched = true;
        }
    }

    fn ui_inner(
        &mut self,
        ui: &mut Ui,
        layout: &LayoutDef,
        legends: LegendSet,
        send: &dyn Fn(Cmd),
    ) {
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
        let per_key = self.state.mode == MODE_PER_KEY;
        if go {
            self.sending = true;
            self.status = None;
            if per_key {
                send(Cmd::WritePerKey {
                    changes: LED_SLOTS
                        .iter()
                        .map(|s| (*s, self.perkey.get(s).copied()))
                        .collect(),
                    state: self.state,
                });
            } else {
                send(Cmd::SetRgb(self.state));
            }
        }
        if per_key && self.need_read {
            self.need_read = false;
            send(Cmd::ReadPerKey);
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
        let off = mode_name(s.mode).eq_ignore_ascii_case("off");
        let t = ui.input(|i| i.time) as f32;
        let a = 60.0 + 195.0 * (s.brightness as f32 / 5.0);
        let colors: Option<HashMap<usize, Color32>> = if per_key {
            Some(
                layout
                    .keys
                    .iter()
                    .filter_map(|k| {
                        let [r, g, b] = *self.perkey.get(&led_slot(k.slot)?)?;
                        Some((k.slot, Color32::from_rgba_unmultiplied(r, g, b, a as u8)))
                    })
                    .collect(),
            )
        } else {
            (!off).then(|| {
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
            })
        };
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(if per_key {
                500
            } else {
                33
            }));
        let empty = HashMap::new();
        let clicked = Keyboard {
            layout,
            legends,
            selected: None,
            overrides: &empty,
            built_in: &empty,
            fn_layer: false,
            colors: colors.as_ref(),
            clickable: per_key,
            swappable: None,
        }
        .show_with(
            ui,
            ShowOpts {
                selection: per_key.then_some(&self.selection),
                click_lit: true,
                enabled: |slot| led_slot(slot).is_some(),
            },
        );
        if let Some(slot) = clicked {
            let m = ui.input(|i| i.modifiers);
            if m.shift || m.command || m.ctrl {
                if !self.selection.remove(&slot) {
                    self.selection.insert(slot);
                }
            } else {
                self.selection = HashSet::from([slot]);
            }
        }
        if per_key {
            self.selection_row(ui, layout);
        }
        ui.add_space(16.0);

        theme::panel(ui, |ui| {
            theme::heading(ui, "Effect");
            ui.add_space(8.0);
            let cols = 7usize;
            let gap = 8.0;
            let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            egui::Grid::new("effects")
                .spacing([gap, gap])
                .show(ui, |ui| {
                    let names = LIGHTING_MODE_NAMES.iter().chain(["Per key"].iter());
                    for (i, name) in names.enumerate() {
                        if theme::tile(ui, name, self.state.mode == i as u8, w).clicked() {
                            if i as u8 == MODE_PER_KEY && self.state.mode != MODE_PER_KEY {
                                self.need_read = true;
                            }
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
                ui.add_enabled_ui(uses_color && !per_key, |ui| {
                theme::segmented(
                    ui,
                    "",
                    &mut self.state.rainbow,
                    &[(false, "Single colour"), (true, "Rainbow")],
                );
                ui.add_space(10.0);
                });
                let rainbow = (self.state.rainbow && !per_key) || !uses_color;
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
                            self.paint = true;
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
                        self.paint = true;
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
                } else if per_key {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Applied to the selected keys.")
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
                    ui.add_enabled_ui(!per_key, |ui| {
                        if steps(ui, "speed", &mut sp) {
                            self.state.speed = sp;
                        }
                    });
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
        if std::mem::take(&mut self.paint) && per_key {
            let c = [self.state.color.r, self.state.color.g, self.state.color.b];
            for led in self.selection.iter().filter_map(|s| led_slot(*s)) {
                self.perkey.insert(led, c);
            }
        }
        ui.add_space(12.0);
        self.favourites_ui(ui);
    }

    /// Select all / none / clear under the board.
    fn selection_row(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if theme::secondary(ui, "Select all", true).clicked() {
                self.selection = layout
                    .keys
                    .iter()
                    .filter(|k| led_slot(k.slot).is_some())
                    .map(|k| k.slot)
                    .collect();
            }
            if theme::secondary(ui, "Select none", !self.selection.is_empty()).clicked() {
                self.selection.clear();
            }
            if theme::secondary(ui, "Clear colour", !self.selection.is_empty()).clicked() {
                for led in self.selection.iter().filter_map(|s| led_slot(*s)) {
                    self.perkey.remove(&led);
                }
            }
            let n = self.selection.len();
            let text = match n {
                0 => "Click a key. Shift or Ctrl-click adds more.".to_owned(),
                n => format!("{n} selected"),
            };
            ui.label(RichText::new(text).color(MUTED).size(13.5));
        });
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
                    let pk = (self.state.mode == MODE_PER_KEY).then(|| self.perkey.clone());
                    save_favourite(&mut self.favourites, &name, self.state, pk);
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
                    ui.label(RichText::new(mode_name(f.state.mode)).color(MUTED));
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
                if let Some(p) = &self.favourites[i].perkey {
                    self.perkey = p.clone();
                }
                let c = self.state.color;
                self.picker.set([c.r, c.g, c.b]);
            }
            if let Some(i) = delete {
                self.favourites.remove(i);
            }
        });
    }
}

fn save_favourite(
    list: &mut Vec<Favourite>,
    name: &str,
    state: RgbState,
    perkey: Option<PerKeyMap>,
) {
    match list.iter_mut().find(|f| f.name == name) {
        Some(f) => {
            f.state = state;
            f.perkey = perkey;
        }
        None => list.push(Favourite {
            name: name.to_owned(),
            state,
            perkey,
        }),
    }
}

fn perkey_json(m: &PerKeyMap) -> serde_json::Value {
    serde_json::Value::Array(
        m.iter()
            .map(|(s, c)| serde_json::json!([s, colour_picker::hex(*c)]))
            .collect(),
    )
}

fn perkey_from_json(v: &serde_json::Value) -> Option<PerKeyMap> {
    let mut out = PerKeyMap::new();
    for e in v.as_array()? {
        let slot = e.get(0)?.as_u64()? as usize;
        let c = colour_picker::parse_hex(e.get(1)?.as_str()?)?;
        if LED_SLOTS.contains(&slot) {
            out.insert(slot, c);
        }
    }
    Some(out)
}

fn parse_perkey(s: &str) -> Option<PerKeyMap> {
    perkey_from_json(&serde_json::from_str(s).ok()?)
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
    if mode > MODE_PER_KEY {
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
                        perkey: f.get("perkey").and_then(perkey_from_json),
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
        let mut t = LightingTab::new(None, None);
        t.state = RgbState {
            mode: 9,
            color: Color { r: 1, g: 2, b: 3 },
            rainbow: true,
            brightness: 2,
            speed: 4,
            direction: 2,
        };
        save_favourite(&mut t.favourites, "Night", t.state, None);
        let back = LightingTab::new(Some(t.to_json()), Some(t.perkey_json()));
        assert_eq!(back.state, t.state);
        assert_eq!(back.favourites, t.favourites);
    }

    #[test]
    fn saving_under_an_existing_name_replaces_it() {
        let mut l = Vec::new();
        save_favourite(&mut l, "A", DEFAULT_RGB_STATE, None);
        let other = RgbState {
            mode: 3,
            ..DEFAULT_RGB_STATE
        };
        save_favourite(&mut l, "A", other, None);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].state, other);
    }

    #[test]
    fn bad_storage_falls_back_to_defaults() {
        for bad in ["", "nope", "{}", r#"{"state":{"mode":99}}"#] {
            let t = LightingTab::new(Some(bad.into()), None);
            assert_eq!(t.state, DEFAULT_RGB_STATE);
            assert!(t.favourites.is_empty());
        }
    }

    #[test]
    fn stored_values_are_clamped() {
        let j = r##"{"state":{"mode":9,"color":"#ffffff","rainbow":false,"brightness":0,"speed":99,"direction":0}}"##;
        let t = LightingTab::new(Some(j.into()), None);
        assert_eq!(t.state.brightness, 1);
        assert_eq!(t.state.speed, 5);
        assert_eq!(t.state.direction, 2);
    }

    #[test]
    fn perkey_colours_and_favourites_round_trip() {
        let mut t = LightingTab::new(None, None);
        t.state.mode = MODE_PER_KEY;
        t.perkey.insert(1, [255, 0, 0]);
        t.perkey.insert(121, [1, 2, 3]);
        save_favourite(&mut t.favourites, "Mine", t.state, Some(t.perkey.clone()));
        let back = LightingTab::new(Some(t.to_json()), Some(t.perkey_json()));
        assert_eq!(back.perkey, t.perkey);
        assert_eq!(back.favourites, t.favourites);
        assert!(back.need_read);
    }

    #[test]
    fn stored_perkey_drops_slots_without_an_led() {
        let m = parse_perkey(r##"[[1,"#ff0000"],[0,"#00ff00"],[200,"#0000ff"],[107,"#ffffff"]]"##)
            .unwrap();
        assert_eq!(m.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert!(parse_perkey("nope").is_none());
    }

    #[test]
    fn a_read_page_replaces_the_map_unless_it_is_empty() {
        use nd75_protocol::perkey::{blank_perkey, patch_perkey};
        let mut t = LightingTab::new(None, None);
        t.perkey.insert(5, [9, 9, 9]);
        t.on_perkey(Ok(Box::new(blank_perkey())));
        assert_eq!(t.perkey.get(&5), Some(&[9, 9, 9]));
        let page = patch_perkey(
            &blank_perkey(),
            &[(2, Some([1, 2, 3])), (14, Some([4, 4, 4]))],
        );
        t.on_perkey(Ok(Box::new(page)));
        // Slot 14 has no LED, slot 5 is gone.
        assert_eq!(
            t.perkey.into_iter().collect::<Vec<_>>(),
            vec![(2, [1, 2, 3])]
        );
    }

    #[test]
    fn keyboard_state_loads_until_the_user_changes_something() {
        let mut t = LightingTab::new(None, None);
        t.on_connect();
        let read = RgbState {
            mode: 6,
            brightness: 2,
            ..DEFAULT_RGB_STATE
        };
        t.on_rgb(Ok(read));
        assert_eq!(t.state, read);
        t.touched = true;
        t.on_rgb(Ok(DEFAULT_RGB_STATE));
        assert_eq!(t.state, read);
        t.on_connect();
        assert!(!t.touched);
        t.on_rgb(Ok(RgbState {
            mode: MODE_PER_KEY,
            ..read
        }));
        assert!(t.need_read && t.state.mode == MODE_PER_KEY);
    }
}
