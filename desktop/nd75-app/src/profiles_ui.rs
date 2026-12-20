//! The Profiles section of the Settings tab.

use crate::macros::Macro;
use crate::profiles::{self, Profile};
use crate::theme::{self, MUTED};
use crate::worker::Cmd;
use crate::{autostart, autoswitch};
use eframe::egui::{self, RichText, Ui};
use nd75_protocol::macros::MacroStep;

pub struct ProfilesPanel {
    list: Vec<Profile>,
    name: String,
    /// The name a capture in flight will be saved under.
    saving: Option<String>,
    applying: bool,
    rename: Option<(String, String)>,
    status: Option<Result<String, String>>,
    auto: autoswitch::Config,
    class: String,
    rule_profile: usize,
    autostart: bool,
}

impl ProfilesPanel {
    pub fn new() -> Self {
        Self {
            list: profiles::list(),
            name: String::new(),
            saving: None,
            applying: false,
            rename: None,
            status: None,
            auto: autoswitch::load(),
            class: String::new(),
            rule_profile: 0,
            autostart: autostart::enabled(),
        }
    }

    /// The keyboard's setup, read for a new profile.
    pub fn on_captured(&mut self, r: Result<Box<Profile>, String>, local: &[Macro]) {
        let Some(name) = self.saving.take() else {
            return;
        };
        self.status = Some(match r {
            Err(e) => Err(format!("Couldn't read the keyboard: {e}")),
            Ok(mut p) => {
                p.name = name.clone();
                // The keyboard stores no macro names; keep ours when they fit.
                let steps: Vec<Vec<MacroStep>> = p.macros.iter().map(|m| m.steps.clone()).collect();
                p.macros = crate::macros::named_from_read(local, steps);
                match profiles::save(&p) {
                    Ok(()) => {
                        self.name.clear();
                        Ok(format!("Saved {name}."))
                    }
                    Err(e) => Err(format!("Couldn't save: {e}")),
                }
            }
        });
        self.list = profiles::list();
    }

    pub fn on_applied(&mut self, r: Result<String, String>) {
        self.applying = false;
        self.status = Some(r);
    }

    pub fn ui(&mut self, ui: &mut Ui, connected: bool, send: &dyn Fn(Cmd)) {
        ui.add_space(22.0);
        ui.label(RichText::new("Profiles").font(theme::semibold(18.0)));
        ui.add_space(8.0);
        theme::panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name)
                        .hint_text("Name")
                        .char_limit(40)
                        .desired_width(200.0),
                );
                let name = self.name.trim().to_owned();
                let free = connected && self.saving.is_none() && !self.applying;
                if theme::secondary(ui, "Save current", free && !name.is_empty()).clicked() {
                    self.saving = Some(name);
                    self.status = None;
                    send(Cmd::CaptureProfile);
                }
                if theme::link(ui, "Import").clicked() {
                    self.import();
                }
            });
            let mut apply = None;
            let mut delete = None;
            let mut export = None;
            let mut start_rename = None;
            let mut finish_rename = None;
            for p in &self.list {
                ui.horizontal(|ui| {
                    if let Some((old, new)) = self.rename.as_mut().filter(|(o, _)| *o == p.name) {
                        ui.add(
                            egui::TextEdit::singleline(new)
                                .char_limit(40)
                                .desired_width(200.0),
                        );
                        if theme::secondary(ui, "OK", !new.trim().is_empty()).clicked() {
                            finish_rename = Some((old.clone(), new.trim().to_owned()));
                        }
                        if theme::link(ui, "Cancel").clicked() {
                            start_rename = Some(None);
                        }
                        return;
                    }
                    ui.label(RichText::new(&p.name).color(theme::TEXT));
                    let free = connected && self.saving.is_none() && !self.applying;
                    if theme::secondary(ui, "Apply", free).clicked() {
                        apply = Some(p.clone());
                    }
                    if theme::link(ui, "Rename").clicked() {
                        start_rename = Some(Some((p.name.clone(), p.name.clone())));
                    }
                    if theme::link(ui, "Export").clicked() {
                        export = Some(p.clone());
                    }
                    if theme::link(ui, "Delete").clicked() {
                        delete = Some(p.name.clone());
                    }
                });
            }
            if let Some(r) = start_rename {
                self.rename = r;
            }
            if let Some((old, new)) = finish_rename {
                self.status = Some(
                    profiles::rename_in(&profiles::dir(), &old, &new)
                        .map(|_| format!("Renamed to {new}."))
                        .inspect(|_| {
                            self.rename = None;
                            for r in &mut self.auto.rules {
                                if r.1 == old {
                                    r.1 = new.clone();
                                }
                            }
                            self.save_auto();
                        }),
                );
                self.list = profiles::list();
            }
            if let Some(p) = apply {
                self.applying = true;
                self.status = None;
                send(Cmd::ApplyProfile(Box::new(p)));
            }
            if let Some(p) = export {
                self.status = self.export(&p);
            }
            if let Some(n) = delete {
                self.status = Some(
                    profiles::delete_in(&profiles::dir(), &n)
                        .map(|_| format!("Deleted {n}."))
                        .map_err(|e| e.to_string()),
                );
                self.auto.rules.retain(|r| r.1 != n);
                self.save_auto();
                self.list = profiles::list();
            }
            if self.applying || self.saving.is_some() {
                ui.label(RichText::new("Working…").color(MUTED));
            }
            match &self.status {
                Some(Ok(t)) => theme::note(ui, true, t),
                Some(Err(e)) => theme::note(ui, false, e),
                None => {}
            }
        });

        ui.add_space(22.0);
        ui.label(RichText::new("Per program").font(theme::semibold(18.0)));
        ui.add_space(8.0);
        theme::panel(ui, |ui| {
            let hypr = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();
            super::settings::row(
                ui,
                "Switch by program",
                if hypr {
                    "After a program has been in front for 2 s."
                } else {
                    "Needs Hyprland."
                },
                |ui| {
                    let before = self.auto.enabled;
                    theme::segmented(
                        ui,
                        "",
                        &mut self.auto.enabled,
                        &[(false, "Off"), (true, "On")],
                    );
                    if before != self.auto.enabled {
                        self.save_auto();
                    }
                },
            );
            if !self.auto.rules.is_empty() || !self.list.is_empty() {
                ui.add_space(10.0);
            }
            let mut remove = None;
            for (i, (c, p)) in self.auto.rules.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(c).monospace().size(13.0));
                    ui.label(RichText::new(p).color(theme::TEXT));
                    if theme::link(ui, "Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                self.auto.rules.remove(i);
                self.save_auto();
            }
            if !self.list.is_empty() {
                self.rule_profile = self.rule_profile.min(self.list.len() - 1);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.class)
                            .hint_text("Window class")
                            .desired_width(160.0),
                    );
                    egui::ComboBox::from_id_salt("rule-profile")
                        .selected_text(&self.list[self.rule_profile].name)
                        .show_ui(ui, |ui| {
                            for (i, p) in self.list.iter().enumerate() {
                                ui.selectable_value(&mut self.rule_profile, i, &p.name);
                            }
                        });
                    let class = self.class.trim().to_owned();
                    if theme::secondary(ui, "Add", !class.is_empty()).clicked() {
                        let name = self.list[self.rule_profile].name.clone();
                        self.auto
                            .rules
                            .retain(|r| !r.0.eq_ignore_ascii_case(&class));
                        self.auto.rules.push((class, name));
                        self.class.clear();
                        self.save_auto();
                    }
                });
            }
        });

        if autostart::supported() {
            ui.add_space(22.0);
            theme::panel(ui, |ui| {
                super::settings::row(ui, "Start at login", "Starts minimised.", |ui| {
                    let before = self.autostart;
                    theme::segmented(ui, "", &mut self.autostart, &[(false, "Off"), (true, "On")]);
                    if before != self.autostart {
                        if let Err(e) = autostart::set(self.autostart) {
                            self.autostart = before;
                            self.status = Some(Err(e));
                        }
                    }
                });
            });
        }
    }

    fn save_auto(&mut self) {
        if let Err(e) = autoswitch::save(&self.auto) {
            self.status = Some(Err(format!("Couldn't save: {e}")));
        }
    }

    fn import(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Profile", &["json"])
            .pick_file()
        else {
            return;
        };
        self.status =
            Some(profiles::import_in(&profiles::dir(), &path).map(|n| format!("Imported {n}.")));
        self.list = profiles::list();
    }

    fn export(&self, p: &Profile) -> Option<Result<String, String>> {
        let stem = crate::config_file::file_stem(&p.name).unwrap_or_else(|_| "profile".into());
        let path = rfd::FileDialog::new()
            .set_file_name(format!("{stem}.json"))
            .save_file()?;
        Some(
            profiles::export(p, &path)
                .map(|_| format!("Exported {}.", p.name))
                .map_err(|e| e.to_string()),
        )
    }
}
