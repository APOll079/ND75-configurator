//! The Profiles section of the Settings tab.

use crate::macros::Macro;
use crate::profiles::{self, Profile};
use crate::settings;
use crate::theme;
use crate::worker::Cmd;
use crate::{autostart, autoswitch};
use eframe::egui::{self, Ui};
use nd75_protocol::macros::MacroStep;

/// A profile that was deleted or replaced, to put back.
struct Gone {
    text: String,
    profile: Profile,
    /// The programs it went with, if it was deleted.
    rules: Vec<(String, String)>,
}

impl Gone {
    fn replaced(profile: Profile) -> Self {
        Self {
            text: format!("Replaced the old {}.", profile.name),
            profile,
            rules: Vec::new(),
        }
    }
}

pub struct ProfilesPanel {
    list: Vec<Profile>,
    name: String,
    /// The name a capture in flight will be saved under.
    saving: Option<String>,
    applying: bool,
    rename: Option<(String, String)>,
    status: Option<Result<String, String>>,
    undo: Option<Gone>,
    /// Waiting for the OK: the profile, and what it replaces in the app.
    ask: Option<(Profile, String)>,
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
            undo: None,
            ask: None,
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
                    Ok(old) => {
                        self.name.clear();
                        autoswitch::forget();
                        self.undo = old.map(Gone::replaced).or(self.undo.take());
                        Ok(format!("Saved {name}."))
                    }
                    Err(e) => Err(format!("Couldn't save: {e}")),
                }
            }
        });
        self.list = profiles::list();
    }

    /// What was said about the keyboard that was here before.
    pub fn new_keyboard(&mut self) {
        self.status = None;
        self.saving = None;
        self.applying = false;
        self.ask = None;
    }

    pub fn on_applied(&mut self, r: Result<String, String>) {
        self.applying = false;
        self.status = Some(r);
    }

    /// `replaces` names what is in the app, not on the keyboard, and would be
    /// replaced by a profile.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        connected: bool,
        replaces: &dyn Fn(&Profile) -> Option<String>,
        send: &dyn Fn(Cmd),
    ) {
        settings::section(ui, "Profiles", |ui| {
            self.list_ui(ui, connected, replaces, send)
        });
        self.ask_ui(ui.ctx(), connected, send);
        settings::section(ui, "Profile per program", |ui| self.programs_ui(ui));
    }

    fn apply(&mut self, p: Profile, send: &dyn Fn(Cmd)) {
        self.applying = true;
        self.status = None;
        send(Cmd::ApplyProfile {
            profile: Box::new(p),
            auto: false,
        });
    }

    fn ask_ui(&mut self, ctx: &egui::Context, connected: bool, send: &dyn Fn(Cmd)) {
        let Some((p, what)) = &self.ask else {
            return;
        };
        let (mut yes, mut no) = (false, !connected);
        let title = format!("Apply {}?", p.name);
        no |= crate::keymap::escaped(ctx);
        theme::dialog(ctx, "apply-profile", &title, 420.0, |ui| {
            ui.label(format!(
                "Replaces the {what} here, including what isn't written."
            ));
            theme::dialog_buttons(ui, |ui| {
                yes = theme::primary(ui, "Apply", true).clicked();
                no |= theme::secondary(ui, "Cancel", true).clicked();
            });
        });
        if yes || no {
            if let Some((p, _)) = self.ask.take().filter(|_| yes) {
                self.apply(p, send);
            }
        }
    }

    /// Puts the deleted or replaced profile back. One that has its name now is
    /// kept the same way.
    fn put_back(&mut self) {
        let Some(gone) = self.undo.take() else {
            return;
        };
        self.status = Some(match profiles::save(&gone.profile) {
            Err(e) => {
                let e = format!("Couldn't save: {e}");
                self.undo = Some(gone);
                Err(e)
            }
            Ok(old) => {
                self.undo = old.map(Gone::replaced);
                let known: Vec<_> = self.auto.rules.iter().map(|r| r.0.clone()).collect();
                let back = gone.rules.into_iter().filter(|r| !known.contains(&r.0));
                self.auto.rules.extend(back);
                self.save_auto();
                Ok(format!("{} is back.", gone.profile.name))
            }
        });
        self.list = profiles::list();
        autoswitch::forget();
    }

    fn list_ui(
        &mut self,
        ui: &mut Ui,
        connected: bool,
        replaces: &dyn Fn(&Profile) -> Option<String>,
        send: &dyn Fn(Cmd),
    ) {
        let free = connected && self.saving.is_none() && !self.applying;
        ui.horizontal(|ui| {
            ui.add(
                theme::field(&mut self.name)
                    .hint_text("Name")
                    .char_limit(40)
                    .desired_width(200.0),
            );
            let name = self.name.trim().to_owned();
            if theme::secondary(ui, "Save current", free && !name.is_empty()).clicked() {
                self.saving = Some(name);
                self.status = None;
                send(Cmd::CaptureProfile);
            }
            if theme::secondary(ui, "Import", true).clicked() {
                self.import();
            }
        });
        let mut apply = None;
        let mut delete = None;
        let mut export = None;
        let mut start_rename = None;
        let mut finish_rename = None;
        for p in &self.list {
            item_row(ui, |ui| {
                if let Some((old, new)) = self.rename.as_mut().filter(|(o, _)| *o == p.name) {
                    theme::at_right(ui, |ui| {
                        if theme::quiet(ui, "Cancel", true).clicked() {
                            start_rename = Some(None);
                        }
                        if theme::quiet(ui, "Rename", !new.trim().is_empty()).clicked() {
                            finish_rename = Some((old.clone(), new.trim().to_owned()));
                        }
                        ui.add(
                            theme::field(new)
                                .char_limit(40)
                                .desired_width(ui.available_width() - 16.0),
                        );
                    });
                    return;
                }
                theme::at_right(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if theme::quiet(ui, "Delete", true).clicked() {
                        delete = Some(p.clone());
                    }
                    if theme::quiet(ui, "Export", true).clicked() {
                        export = Some(p.clone());
                    }
                    if theme::quiet(ui, "Rename", true).clicked() {
                        start_rename = Some(Some((p.name.clone(), p.name.clone())));
                    }
                    if theme::quiet(ui, "Apply", free).clicked() {
                        apply = Some(p.clone());
                    }
                    rest_of_row(ui, &p.name);
                });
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
            match replaces(&p) {
                Some(what) => self.ask = Some((p, what)),
                None => self.apply(p, send),
            }
        }
        if let Some(p) = export {
            self.status = self.export(&p);
        }
        if let Some(p) = delete {
            self.status = match profiles::delete_in(&profiles::dir(), &p.name) {
                Err(e) => Some(Err(e.to_string())),
                Ok(()) => {
                    let (rules, rest) = std::mem::take(&mut self.auto.rules)
                        .into_iter()
                        .partition(|r| r.1 == p.name);
                    self.auto.rules = rest;
                    self.save_auto();
                    self.undo = Some(Gone {
                        text: format!("Deleted {}.", p.name),
                        profile: p,
                        rules,
                    });
                    None
                }
            };
            self.list = profiles::list();
        }
        if self.saving.is_some() {
            theme::note(ui, true, "Reading the keyboard");
        } else if self.applying {
            theme::note(ui, true, "Applying");
        }
        match &self.status {
            Some(Ok(t)) => theme::note(ui, true, t),
            Some(Err(e)) => theme::note(ui, false, e),
            None => {}
        }
        if let Some(gone) = &self.undo {
            let back = ui.horizontal(|ui| {
                theme::note(ui, true, &gone.text);
                theme::secondary(ui, "Undo", true).clicked()
            });
            if back.inner {
                self.put_back();
            }
        }
    }

    /// Which profile goes with which program.
    fn programs_ui(&mut self, ui: &mut Ui) {
        let before = self.auto.enabled;
        let body = if autoswitch::supported() {
            ""
        } else {
            "Doesn't work on this desktop."
        };
        settings::row(ui, "Switch automatically", body, |ui| {
            theme::segmented(ui, &mut self.auto.enabled, &[(false, "Off"), (true, "On")]);
        });
        if before != self.auto.enabled {
            self.save_auto();
        }
        if !self.list.is_empty() {
            self.rule_profile = self.rule_profile.min(self.list.len() - 1);
            ui.horizontal(|ui| {
                ui.add(
                    theme::field(&mut self.class)
                        .hint_text("Window class")
                        .desired_width(200.0),
                );
                egui::ComboBox::from_id_salt("rule-profile")
                    .selected_text(&self.list[self.rule_profile].name)
                    .width(140.0)
                    .truncate()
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
        let mut remove = None;
        for (i, (c, p)) in self.auto.rules.iter().enumerate() {
            item_row(ui, |ui| {
                theme::at_right(ui, |ui| {
                    if theme::quiet(ui, "Remove", true).clicked() {
                        remove = Some(i);
                    }
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), theme::ROW_H),
                        egui::Sense::hover(),
                    );
                    let (l, r) = rect.split_left_right_at_fraction(0.5);
                    let font = egui::FontId::proportional(14.0);
                    theme::text_in(ui.painter(), l.shrink(1.0), c, font.clone(), theme::TEXT);
                    theme::text_in(ui.painter(), r.shrink(1.0), p, font, theme::TEXT_2);
                });
            });
        }
        if let Some(i) = remove {
            self.auto.rules.remove(i);
            self.save_auto();
        }
    }

    /// The "Start at login" row of the App settings.
    pub fn login_row(&mut self, ui: &mut Ui) {
        if !autostart::supported() {
            return;
        }
        settings::row(ui, "Start at login", "Starts minimised.", |ui| {
            let before = self.autostart;
            theme::segmented(ui, &mut self.autostart, &[(false, "Off"), (true, "On")]);
            if before != self.autostart {
                if let Err(e) = autostart::set(self.autostart) {
                    self.autostart = before;
                    self.status = Some(Err(e));
                }
            }
        });
    }

    fn save_auto(&mut self) {
        autoswitch::forget();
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
        self.status = Some(
            profiles::import_in(&profiles::dir(), &path).map(|(name, old)| {
                self.undo = old.map(Gone::replaced).or(self.undo.take());
                format!("Imported {name}.")
            }),
        );
        self.list = profiles::list();
        autoswitch::forget();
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

/// A list row with a rule under it.
pub(crate) fn item_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let r = ui.horizontal(|ui| {
        ui.set_min_height(theme::CTL_H);
        add(ui);
    });
    let rect = r.response.rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() + 3.5,
        egui::Stroke::new(1.0_f32, theme::LINE),
    );
}

/// The row's name in the room its buttons leave.
pub(crate) fn rest_of_row(ui: &mut Ui, text: &str) {
    let size = egui::vec2(ui.available_width(), theme::ROW_H);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    theme::text_in(
        ui.painter(),
        rect,
        text,
        egui::FontId::proportional(14.0),
        theme::TEXT,
    );
}
