//! The "Run on this PC" editor inside the keymap tab's key details.

use crate::actions::{self, Action, Kind};
use crate::theme::{self, MUTED};
use eframe::egui::{self, RichText, Ui};

pub struct RunEdit {
    pub slot: usize,
    pub kind: Kind,
    pub text: String,
    pub note: Option<(bool, String)>,
}

#[derive(PartialEq, Eq)]
pub enum Do {
    Nothing,
    Save,
    Export,
    Close,
}

impl RunEdit {
    pub fn new(slot: usize, existing: Option<&Action>) -> Self {
        RunEdit {
            slot,
            kind: existing.map_or(Kind::Program, |a| a.kind),
            text: existing.map(|a| a.text.clone()).unwrap_or_default(),
            note: None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) -> Do {
        let mut act = Do::Nothing;
        ui.add_space(10.0);
        theme::rule(ui);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Kind").color(MUTED));
            egui::ComboBox::from_id_salt("run-kind")
                .selected_text(self.kind.name())
                .show_ui(ui, |ui| {
                    for k in Kind::ALL {
                        ui.selectable_value(&mut self.kind, k, k.name());
                    }
                });
        });
        if let Some(label) = self.kind.text_label() {
            ui.add_space(4.0);
            ui.label(RichText::new(label).color(MUTED));
            ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .desired_rows(if self.kind == Kind::Text { 3 } else { 1 })
                    .desired_width(f32::INFINITY),
            );
        }
        if self.kind == Kind::MultiKey && !self.text.trim().is_empty() {
            if let Err(e) = actions::parse_chord(&self.text) {
                ui.add_space(4.0);
                theme::note(ui, false, &e);
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ok = self.kind.text_label().is_none()
                || (!self.text.trim().is_empty()
                    && (self.kind != Kind::MultiKey || actions::parse_chord(&self.text).is_ok()));
            if theme::primary(ui, "Save", ok).clicked() {
                act = Do::Save;
            }
            if theme::secondary(ui, "Export Hyprland binds", true).clicked() {
                act = Do::Export;
            }
            if theme::link(ui, "Close").clicked() {
                act = Do::Close;
            }
        });
        if let Some((ok, t)) = &self.note {
            ui.add_space(4.0);
            theme::note(ui, *ok, t);
        }
        act
    }
}
