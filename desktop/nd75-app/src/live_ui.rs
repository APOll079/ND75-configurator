//! The Live section of the Lighting tab. Off until the switch is on; the
//! frames come from [`crate::live_run`].

use crate::lighting::{steps, swatches, PRESETS};
use crate::live_fx::{live_keys, Fx};
use crate::live_music::{ColourMode, RhythmMode};
use crate::live_run::{Engine, LiveSettings, Source};
use crate::theme;
use crate::worker;
use eframe::egui::{self, Ui};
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
    if let Some(p) = swatches(ui, &PRESETS, Some(*c)) {
        *c = p;
    }
}

impl LiveUi {
    /// Stop streaming (the keyboard returns to its own lighting in a few seconds).
    pub fn stop(&mut self) {
        if let Some(e) = self.engine.take() {
            e.stop();
        }
    }

    /// Frames are going out, so the keyboard takes no other writes.
    pub fn running(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.running())
    }

    /// Stops it and forgets what went wrong on the keyboard before.
    pub fn new_keyboard(&mut self) {
        self.stop();
        self.error = None;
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
        self.controls(ui, layout);
        if let Some(e) = &self.engine {
            e.update(self.settings);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
    fn controls(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        theme::heading(ui, "Live");
        let was = self.allowed;
        theme::check(ui, &mut self.allowed, "Allow live lighting");
        if was && !self.allowed {
            self.stop();
            worker::set_live_armed(false);
        }
        if !self.allowed {
            return;
        }
        let s = &mut self.settings;
        theme::row(ui, "Source", |ui| {
            theme::segmented(
                ui,
                &mut s.source,
                &[
                    (Source::Effect, "Effects"),
                    (Source::Music, "Music"),
                    (Source::Screen, "Screen"),
                ],
            )
        });
        match s.source {
            Source::Effect => {
                let names: Vec<&str> = Fx::ALL.iter().map(|f| f.name()).collect();
                let at = Fx::ALL.iter().position(|f| *f == s.fx);
                let cols = if ui.available_width() > 480.0 { 4 } else { 3 };
                if let Some(i) = theme::list_box(ui, "live_fx", &names, at, cols) {
                    s.fx = Fx::ALL[i];
                }
                if s.fx.uses_colour() {
                    theme::row(ui, "Colour", |ui| colour_row(ui, &mut s.colour));
                }
                theme::row(ui, "Speed", |ui| steps(ui, "live_speed", &mut s.speed));
            }
            Source::Music => {
                self.source.ui(ui, "live_audio_source");
                let r = &mut s.rhythm;
                let modes: Vec<_> = RhythmMode::ALL.iter().map(|m| (*m, m.name())).collect();
                theme::row(ui, "Bars", |ui| {
                    theme::segmented(ui, &mut r.mode, &modes);
                });
                theme::row(ui, "Colour", |ui| {
                    colour_mode(ui, "live_fg", &mut r.fg);
                    if matches!(r.fg, ColourMode::Solid | ColourMode::Gradient) {
                        colour_row(ui, &mut r.fg_colour);
                    }
                });
                theme::row(ui, "Background", |ui| {
                    let mut on = r.bg.is_some();
                    ui.horizontal(|ui| {
                        if theme::check(ui, &mut on, "On").changed() {
                            r.bg = on.then_some(ColourMode::Solid);
                        }
                        if let Some(bg) = r.bg.as_mut() {
                            colour_mode(ui, "live_bg", bg);
                        }
                    });
                    if let Some(bg) = r.bg {
                        if matches!(bg, ColourMode::Solid | ColourMode::Gradient) {
                            colour_row(ui, &mut r.bg_colour);
                        }
                        steps(ui, "live_bg_brightness", &mut r.bg_brightness);
                    }
                });
            }
            Source::Screen => {
                theme::small(ui, "Needs grim (Wayland).");
            }
        }
        theme::row(ui, "Brightness", |ui| {
            steps(ui, "live_brightness", &mut s.brightness)
        });
        if self.engine.is_some() {
            if theme::secondary(ui, "Stop", true).clicked() {
                self.stop();
            }
        } else if theme::secondary(ui, "Start", true).clicked() {
            self.start(layout);
        }
        if let Some(e) = &self.error {
            theme::note(ui, false, e);
        }
    }
}

/// The colouring of a music layer.
fn colour_mode(ui: &mut Ui, id: &str, m: &mut ColourMode) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(m.name())
        .width(180.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            for c in ColourMode::ALL.into_iter().chain(ColourMode::FIXED) {
                ui.selectable_value(m, c, c.name());
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_connection_drops_the_old_error() {
        let mut ui = LiveUi::default();
        ui.on_done(Err("the live frame took over 100 ms".into()));
        assert!(ui.error.is_some());
        ui.new_keyboard();
        assert_eq!(ui.error, None);
    }
}
