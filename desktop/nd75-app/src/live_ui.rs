//! The Live section of the Lighting tab. Off until the switch is on; the
//! frames come from [`crate::live_run`].

use crate::lighting::{steps, swatch, PRESETS};
use crate::live_fx::{live_keys, Fx};
use crate::live_music::{ColourMode, RhythmMode};
use crate::live_run::{Engine, LiveSettings, Source};
use crate::theme::{self, MUTED};
use crate::worker;
use eframe::egui::{self, RichText, Ui};
use nd75_data::layout::LayoutDef;

#[derive(Default)]
pub struct LiveUi {
    /// Real-keyboard switch; never remembered between runs.
    allowed: bool,
    settings: LiveSettings,
    engine: Option<Engine>,
    error: Option<String>,
    source: crate::audio_source::Picker,
}

fn colour_row(ui: &mut Ui, c: &mut [u8; 3]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for p in PRESETS {
            if swatch(ui, p, 26.0, *c == p, None).clicked() {
                *c = p;
            }
        }
    });
}

impl LiveUi {
    /// Stop streaming (the keyboard returns to its own lighting in a few seconds).
    pub fn stop(&mut self) {
        if let Some(e) = self.engine.take() {
            e.stop();
        }
    }

    /// The keyboard went away or refused a frame.
    pub fn on_done(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.stop();
            self.error = Some(e);
        }
    }

    fn start(&mut self, layout: &LayoutDef) {
        self.error = None;
        let Some(sink) = worker::live_sink() else {
            self.error = Some("Not connected".into());
            return;
        };
        worker::set_live_armed(true);
        self.engine = Some(Engine::start(sink, live_keys(layout), self.settings));
    }

    pub fn ui(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        if let Some(e) = &self.engine {
            if let Some(err) = e.take_error() {
                self.stop();
                self.error = Some(err);
            } else if !e.running() {
                self.stop();
            }
        }
        theme::panel(ui, |ui| {
            theme::heading(ui, "Live");
            ui.add_space(6.0);
            let was = self.allowed;
            ui.checkbox(&mut self.allowed, "Allow live lighting");
            if was && !self.allowed {
                self.stop();
                worker::set_live_armed(false);
            }
            if !self.allowed {
                ui.label(RichText::new("Streams colours to the keyboard.").color(MUTED));
                return;
            }
            ui.add_space(8.0);
            let s = &mut self.settings;
            theme::segmented(
                ui,
                "",
                &mut s.source,
                &[
                    (Source::Effect, "Effects"),
                    (Source::Music, "Music"),
                    (Source::Screen, "Screen"),
                ],
            );
            ui.add_space(8.0);
            match s.source {
                Source::Effect => {
                    let w = 150.0;
                    egui::Grid::new("live_fx")
                        .spacing([8.0, 8.0])
                        .show(ui, |ui| {
                            for (i, fx) in Fx::ALL.iter().enumerate() {
                                if theme::tile(ui, fx.name(), s.fx == *fx, w).clicked() {
                                    s.fx = *fx;
                                }
                                if (i + 1) % 5 == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                    if s.fx.uses_colour() {
                        ui.add_space(8.0);
                        colour_row(ui, &mut s.colour);
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Speed").color(MUTED));
                    steps(ui, "live_speed", &mut s.speed);
                }
                Source::Music => {
                    self.source.ui(ui, "live_audio_source");
                    ui.add_space(8.0);
                    let r = &mut s.rhythm;
                    let modes: Vec<_> = RhythmMode::ALL.iter().map(|m| (*m, m.name())).collect();
                    theme::segmented(ui, "", &mut r.mode, &modes);
                    ui.add_space(8.0);
                    ui.label(RichText::new("Colour").color(MUTED));
                    colour_modes(ui, "live_fg", &mut r.fg);
                    fixed_colours(ui, "live_fg_fixed", &mut r.fg);
                    if matches!(r.fg, ColourMode::Solid | ColourMode::Gradient) {
                        colour_row(ui, &mut r.fg_colour);
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new("Background").color(MUTED));
                    let mut on = r.bg.is_some();
                    if ui.checkbox(&mut on, "On").changed() {
                        r.bg = on.then_some(ColourMode::Solid);
                    }
                    if let Some(bg) = r.bg.as_mut() {
                        colour_modes(ui, "live_bg", bg);
                        fixed_colours(ui, "live_bg_fixed", bg);
                        if matches!(bg, ColourMode::Solid | ColourMode::Gradient) {
                            colour_row(ui, &mut r.bg_colour);
                        }
                        ui.add_space(8.0);
                        ui.label(RichText::new("Background brightness").color(MUTED));
                        steps(ui, "live_bg_brightness", &mut r.bg_brightness);
                    }
                }
                Source::Screen => {
                    ui.label(RichText::new("Needs grim (Wayland).").color(MUTED));
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Brightness").color(MUTED));
            steps(ui, "live_brightness", &mut s.brightness);
            ui.add_space(10.0);
            let running = self.engine.is_some();
            ui.horizontal(|ui| {
                if running {
                    if theme::primary(ui, "Stop", true).clicked() {
                        self.stop();
                    }
                } else if theme::primary(ui, "Start", true).clicked() {
                    self.start(layout);
                }
            });
            if let Some(e) = &self.error {
                theme::note(ui, false, e);
            }
        });
        if let Some(e) = &self.engine {
            e.update(self.settings);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

fn fixed_colours(ui: &mut Ui, id: &str, m: &mut ColourMode) {
    let opts: Vec<_> = ColourMode::FIXED.iter().map(|c| (*c, c.name())).collect();
    ui.push_id(id, |ui| theme::segmented(ui, "", m, &opts));
}

fn colour_modes(ui: &mut Ui, id: &str, m: &mut ColourMode) {
    let opts: Vec<_> = ColourMode::ALL.iter().map(|c| (*c, c.name())).collect();
    ui.push_id(id, |ui| theme::segmented(ui, "", m, &opts));
}
