//! The "Run on this PC" editor inside the keymap tab's key details.

use crate::actions::{self, Action, Kind};
use crate::theme;
use eframe::egui::{self, Ui};
use nd75_protocol::Layer;

pub struct RunEdit {
    /// The layer it was opened on: that is the key it saves to.
    pub layer: Layer,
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
    pub fn new(layer: Layer, slot: usize, existing: Option<&Action>) -> Self {
        RunEdit {
            layer,
            slot,
            kind: existing.map_or(Kind::Program, |a| a.kind),
            text: existing.map(|a| a.text.clone()).unwrap_or_default(),
            note: None,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) -> Do {
        let mut act = Do::Nothing;
        theme::heading(ui, "Run on this PC");
        theme::row(ui, "Action", |ui| {
            egui::ComboBox::from_id_salt("run-kind")
                .selected_text(self.kind.name())
                .width(180.0)
                .height(360.0)
                .show_ui(ui, |ui| {
                    for k in Kind::ALL {
                        ui.selectable_value(&mut self.kind, k, k.name());
                    }
                });
        });
        if let Some(label) = self.kind.text_label() {
            theme::row(ui, label, |ui| {
                let w = ui.available_width().min(420.0);
                if self.kind == Kind::Text {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.text)
                            .margin(egui::Margin::symmetric(7, 5))
                            .desired_rows(3)
                            .desired_width(w),
                    );
                } else {
                    let hint = if self.kind == Kind::MultiKey {
                        "ctrl+shift+t"
                    } else {
                        ""
                    };
                    ui.add(
                        theme::field(&mut self.text)
                            .hint_text(hint)
                            .desired_width(w),
                    );
                }
            });
        }
        if self.kind == Kind::MultiKey && !self.text.trim().is_empty() {
            if let Err(e) = actions::parse_chord(&self.text) {
                theme::note(ui, false, &e);
            }
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let ok = self.kind.text_label().is_none()
                || (!self.text.trim().is_empty()
                    && (self.kind != Kind::MultiKey || actions::parse_chord(&self.text).is_ok()));
            if theme::primary(ui, "Save", ok).clicked() {
                act = Do::Save;
            }
            if theme::secondary(ui, "Close", true).clicked() {
                act = Do::Close;
            }
            let export = if actions::on_niri() {
                "Export niri binds"
            } else {
                "Export Hyprland binds"
            };
            if theme::secondary(ui, export, true).clicked() {
                act = Do::Export;
            }
        });
        if let Some((ok, t)) = &self.note {
            theme::note(ui, *ok, t);
        }
        act
    }
}
