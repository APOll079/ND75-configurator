//! Lighting tab. Port of `LightingView.tsx`.

use crate::keyboard::Keyboard;
use crate::theme::{self, MUTED};
use crate::worker::Cmd;
use eframe::egui::{self, Color32, RichText, Ui};
use nd75_data::layout::LayoutDef;
use nd75_data::legends::LegendSet;
use nd75_protocol::rgb::{
    mode_directions, mode_uses_color, Color, RgbState, DEFAULT_RGB_STATE, LIGHTING_MODE_NAMES,
};
use std::collections::HashMap;

pub struct LightingTab {
    state: RgbState,
    pub status: Option<Result<(), String>>,
    pub sending: bool,
}

impl LightingTab {
    pub fn new() -> Self {
        Self {
            state: DEFAULT_RGB_STATE,
            status: None,
            sending: false,
        }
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

        // Preview: the chosen colour on every key, or a rainbow across the
        // board. The real effect moves; this only shows which colours.
        let s = self.state;
        let off = LIGHTING_MODE_NAMES[s.mode as usize % 20].eq_ignore_ascii_case("off");
        let colors: Option<HashMap<usize, Color32>> = (!off).then(|| {
            let a = (60.0 + 195.0 * (s.brightness as f32 / 5.0)) as u8;
            let width = layout
                .keys
                .iter()
                .map(|k| (k.col + k.width) as f32)
                .fold(1.0_f32, f32::max);
            layout
                .keys
                .iter()
                .map(|k| {
                    let c = if s.rainbow || !mode_uses_color(s.mode) {
                        let hue = ((k.col as f32 + k.width as f32 / 2.0) / width) * 0.85;
                        let c: Color32 = egui::ecolor::Hsva::new(hue, 1.0, 1.0, 1.0).into();
                        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
                    } else {
                        Color32::from_rgba_unmultiplied(s.color.r, s.color.g, s.color.b, a)
                    };
                    (k.slot, c)
                })
                .collect()
        });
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
        }
        .show(ui);
        ui.label(
            RichText::new("The preview only shows the colour; effects play on the keyboard.")
                .color(MUTED)
                .size(13.5),
        );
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
                        }
                    }
                });
                ui.add_space(10.0);
                let mut rgb = [self.state.color.r, self.state.color.g, self.state.color.b];
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Custom").color(MUTED));
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        self.state.color = Color {
                            r: rgb[0],
                            g: rgb[1],
                            b: rgb[2],
                        };
                    }
                    ui.label(
                        RichText::new(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
                            .monospace()
                            .color(MUTED),
                    );
                });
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
    }
}

/// Levels 1 to 5 as joined boxes, like the keyboard's own five steps.
fn steps(ui: &mut Ui, id: &str, value: &mut u8) -> bool {
    let opts: Vec<(u8, String)> = (1..=5).map(|v| (v, v.to_string())).collect();
    let refs: Vec<(u8, &str)> = opts.iter().map(|(v, t)| (*v, t.as_str())).collect();
    ui.push_id(id, |ui| theme::segmented(ui, "", value, &refs))
        .inner
}
