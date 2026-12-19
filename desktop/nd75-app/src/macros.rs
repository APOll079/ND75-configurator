//! Macros tab: record key presses, edit them, write them to the keyboard.
//! Works like the official configurator's Macro tab. The list is kept here
//! (saved with the app's settings); names aren't stored on the keyboard.
use crate::theme::{self, medium, semibold, MUTED, TEXT_2};
use crate::worker::Cmd;
use eframe::egui::{self, Key, Modifiers, RichText, Ui};
use nd75_data::labels::binding_label;
use nd75_data::legends::LegendSet;
use nd75_data::typing::text_to_steps;
use nd75_protocol::macros::{
    encode_macros, encoded_len, MacroStep, RunMode, StepKind, MAX_MACROS, MAX_STEPS, MOUSE_BUTTONS,
};
use nd75_protocol::KeyBinding;
use std::time::Instant;

pub const STORAGE_KEY: &str = "macros";

/// Longest wait the editor takes for one step, in ms.
const MAX_DELAY_MS: u32 = 300_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub mode: RunMode,
    /// For RunMode::PlayTimes, 1..=255.
    pub count: u8,
}

struct Recording {
    last: Instant,
    mods: Modifiers,
}

pub struct MacrosTab {
    pub list: Vec<Macro>,
    selected: usize,
    recording: Option<Recording>,
    confirm: bool,
    text: String,
    text_note: Option<(bool, String)>,
    pub sending: bool,
    pub status: Option<Result<(), String>>,
    /// The list as last written, to tell whether the keyboard is behind.
    written: Option<Vec<Vec<MacroStep>>>,
    /// What the write in flight sent.
    sent: Option<Vec<Vec<MacroStep>>>,
    pub reading: bool,
    read_note: Option<Result<(), String>>,
    /// Read from the keyboard, waiting for the OK to replace the list.
    pending: Option<Vec<Vec<MacroStep>>>,
}

impl MacrosTab {
    pub fn new(saved: Option<String>) -> Self {
        let list = saved.as_deref().map(from_json).unwrap_or_default();
        Self {
            list,
            selected: 0,
            recording: None,
            confirm: false,
            text: String::new(),
            text_note: None,
            sending: false,
            status: None,
            written: None,
            sent: None,
            reading: false,
            read_note: None,
            pending: None,
        }
    }

    pub fn to_json(&self) -> String {
        list_to_json(&self.list).to_string()
    }

    /// A profile was applied: the keyboard now holds these macros.
    pub fn on_profile(&mut self, list: Vec<Macro>) {
        self.written = Some(list.iter().map(|m| m.steps.clone()).collect());
        self.list = list;
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
        self.pending = None;
        self.status = None;
    }

    /// (name, mode, count) for the Keymap picker.
    pub fn summary(&self) -> Vec<(String, RunMode, u8)> {
        self.list
            .iter()
            .map(|m| (m.name.clone(), m.mode, m.count))
            .collect()
    }

    pub fn on_done(&mut self, result: Result<(), String>) {
        self.sending = false;
        if result.is_ok() {
            if let Some(sent) = self.sent.take() {
                self.written = Some(sent);
            }
        }
        self.status = Some(result);
    }

    pub fn on_read(&mut self, result: Result<Vec<Vec<MacroStep>>, String>) {
        self.reading = false;
        match result {
            Err(e) => self.read_note = Some(Err(e)),
            Ok(steps) => {
                let same = steps.len() == self.list.len()
                    && steps.iter().zip(&self.list).all(|(s, m)| *s == m.steps);
                if self.list.is_empty() || same {
                    self.load(steps);
                } else {
                    self.pending = Some(steps);
                }
            }
        }
    }

    /// Replace the list. Names, run modes and counts stay when the number of
    /// macros is the same (the keyboard stores none of them).
    fn load(&mut self, steps: Vec<Vec<MacroStep>>) {
        let list = merge_read(&self.list, steps);
        self.written = Some(list.iter().map(|m| m.steps.clone()).collect());
        self.read_note = Some(Ok(()));
        self.list = list;
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
        self.status = None;
        self.pending = None;
    }

    pub fn ui(&mut self, ui: &mut Ui, legends: LegendSet, send: &dyn Fn(Cmd)) {
        self.record_input(ui.ctx());
        if self.recording.is_some() {
            ui.ctx().request_repaint();
        }

        let mut open_confirm = false;
        theme::page_header(ui, "Macros", "", |ui| {
            let can = !self.sending && self.recording.is_none();
            if theme::primary(ui, "Write to keyboard", can).clicked() {
                open_confirm = true;
            }
            if theme::secondary(ui, "Read from keyboard", can && !self.reading).clicked() {
                self.reading = true;
                self.read_note = None;
                send(Cmd::ReadMacros);
            }
        });
        if open_confirm {
            self.status = None;
            self.confirm = true;
        }
        let behind = self.written.as_ref().is_some_and(|w| {
            *w != self
                .list
                .iter()
                .map(|m| m.steps.clone())
                .collect::<Vec<_>>()
        });
        match &self.status {
            Some(Ok(())) if !behind => theme::note(ui, true, "Saved to the keyboard."),
            Some(Ok(())) => theme::note(ui, true, "Not written yet."),
            Some(Err(e)) => theme::note(ui, false, &format!("Couldn't write: {e}")),
            None => {}
        }
        match &self.read_note {
            Some(Ok(())) => theme::note(
                ui,
                true,
                &match self.list.len() {
                    0 => "No macros on the keyboard.".to_string(),
                    1 => "Read 1 macro from the keyboard.".to_string(),
                    n => format!("Read {n} macros from the keyboard."),
                },
            ),
            Some(Err(e)) => theme::note(ui, false, &format!("Couldn't read: {e}")),
            None => {}
        }
        if self.reading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Reading macros…").color(MUTED));
            });
        }
        if self.sending {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Writing macros…").color(MUTED));
            });
        }
        ui.add_space(14.0);

        ui.horizontal_top(|ui| {
            let left = 260.0;
            ui.allocate_ui_with_layout(
                egui::vec2(left, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left);
                    theme::panel(ui, |ui| self.list_ui(ui));
                },
            );
            ui.add_space(12.0);
            ui.vertical(|ui| {
                theme::panel(ui, |ui| self.text_ui(ui, legends));
                ui.add_space(12.0);
                theme::panel(ui, |ui| self.data_ui(ui, legends));
                ui.add_space(12.0);
                theme::panel(ui, |ui| self.mode_ui(ui));
            });
        });

        self.confirm_ui(ui.ctx(), send);
        self.replace_ui(ui.ctx());
    }

    fn replace_ui(&mut self, ctx: &egui::Context) {
        let Some(read) = &self.pending else {
            return;
        };
        let (n_read, n_here) = (read.len(), self.list.len());
        let mut yes = false;
        let mut no = false;
        egui::Modal::new(egui::Id::new("replace-macros"))
            .frame(theme::card_frame().inner_margin(egui::Margin::same(26)))
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new("Replace the list?").font(semibold(20.0)));
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "The keyboard has {n_read}, the list here has {n_here}. The ones here that aren't on the keyboard will be lost."
                    ))
                    .color(TEXT_2),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if theme::primary(ui, "Replace", true).clicked() {
                        yes = true;
                    }
                    if theme::link(ui, "Cancel").clicked() {
                        no = true;
                    }
                });
            });
        if yes {
            if let Some(r) = self.pending.take() {
                self.load(r);
            }
        } else if no {
            self.pending = None;
        }
    }

    fn list_ui(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Macro list");
        ui.add_space(8.0);
        if self.list.is_empty() {
            ui.label(RichText::new("No macros yet.").color(MUTED));
        }
        let w = ui.available_width();
        let mut pick = None;
        for (i, m) in self.list.iter().enumerate() {
            if theme::tile(ui, &format!("{}. {}", i + 1, m.name), i == self.selected, w).clicked() {
                pick = Some(i);
            }
        }
        if let Some(i) = pick {
            if self.recording.is_none() {
                self.selected = i;
            }
        }
        ui.add_space(10.0);
        let idle = self.recording.is_none();
        ui.horizontal(|ui| {
            if theme::secondary(ui, "Add", idle && self.list.len() < MAX_MACROS).clicked() {
                let n = self.list.len() + 1;
                self.list.push(Macro {
                    name: format!("Macro {n}"),
                    steps: Vec::new(),
                    mode: RunMode::PlayOnce,
                    count: 1,
                });
                self.selected = self.list.len() - 1;
            }
            if !self.list.is_empty() && theme::link(ui, "Delete").clicked() && idle {
                self.list.remove(self.selected);
                self.selected = self.selected.min(self.list.len().saturating_sub(1));
            }
        });
        if let Some(m) = self.list.get_mut(self.selected) {
            ui.add_space(10.0);
            ui.label(RichText::new("Name").color(MUTED));
            ui.add(
                egui::TextEdit::singleline(&mut m.name)
                    .char_limit(24)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Keys use macro numbers, so deleting one shifts the rest.")
                    .color(MUTED)
                    .size(13.0),
            );
        }
    }

    /// Type text, add it as key steps for the chosen label set.
    fn text_ui(&mut self, ui: &mut Ui, legends: LegendSet) {
        theme::heading(ui, "Type text");
        ui.add_space(6.0);
        let idle = self.recording.is_none() && self.list.get(self.selected).is_some();
        ui.horizontal(|ui| {
            ui.add_enabled(
                idle,
                egui::TextEdit::singleline(&mut self.text)
                    .desired_width(ui.available_width() - 90.0),
            );
            if theme::secondary(ui, "Add", idle && !self.text.is_empty()).clicked() {
                let typed = text_to_steps(&self.text, legends);
                let m = &mut self.list[self.selected];
                let free = MAX_STEPS.saturating_sub(encoded_len(&m.steps));
                let mut msg = Vec::new();
                if typed.steps.len() > free {
                    self.text_note = Some((
                        false,
                        format!(
                            "Too long: needs {} steps, {free} of {MAX_STEPS} free.",
                            typed.steps.len()
                        ),
                    ));
                    return;
                }
                if !typed.skipped.is_empty() {
                    let list: String = typed.skipped.iter().collect();
                    msg.push(format!(
                        "Not on the {} layout, left out: {list}",
                        legends.name()
                    ));
                }
                m.steps.extend(typed.steps);
                self.text.clear();
                self.text_note = Some((msg.is_empty(), msg.join(" ")));
            }
        });
        if let Some((ok, t)) = &self.text_note {
            if !t.is_empty() {
                ui.add_space(4.0);
                theme::note(ui, *ok, t);
            }
        }
    }

    fn data_ui(&mut self, ui: &mut Ui, legends: LegendSet) {
        let recording = self.recording.is_some();
        ui.horizontal(|ui| {
            theme::heading(ui, "Macro data");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has = self.list.get(self.selected).is_some();
                if recording {
                    if theme::primary(ui, "Stop", true).clicked() {
                        self.recording = None;
                    }
                } else if theme::primary(ui, "Record", has).clicked() {
                    if let Some(m) = self.list.get_mut(self.selected) {
                        m.steps.clear();
                    }
                    ui.ctx().memory_mut(|mem| {
                        if let Some(id) = mem.focused() {
                            mem.surrender_focus(id);
                        }
                    });
                    self.recording = Some(Recording {
                        last: Instant::now(),
                        mods: ui.ctx().input(|i| i.modifiers),
                    });
                }
                if !recording
                    && self
                        .list
                        .get(self.selected)
                        .is_some_and(|m| !m.steps.is_empty())
                    && theme::link(ui, "Clear").clicked()
                {
                    self.list[self.selected].steps.clear();
                }
            });
        });
        let Some(m) = self.list.get_mut(self.selected) else {
            ui.label(RichText::new("Add a macro to start.").color(MUTED));
            return;
        };
        if !recording {
            ui.menu_button("Add mouse", |ui| {
                let room = MAX_STEPS.saturating_sub(encoded_len(&m.steps));
                for (mask, name) in MOUSE_BUTTONS {
                    if ui
                        .add_enabled(room >= 2, egui::Button::new(format!("{name} click")))
                        .clicked()
                    {
                        for (down, delay) in [(true, 5), (false, 10)] {
                            m.steps.push(MacroStep {
                                usage: mask,
                                down,
                                delay,
                                kind: StepKind::Mouse,
                            });
                        }
                        ui.close();
                    }
                }
                for (usage, name) in [(0xffu8, "Scroll up"), (0x01, "Scroll down")] {
                    if ui.add_enabled(room >= 2, egui::Button::new(name)).clicked() {
                        m.steps.push(MacroStep {
                            usage,
                            down: true,
                            delay: 10,
                            kind: StepKind::Wheel,
                        });
                        ui.close();
                    }
                }
            });
        }
        if recording {
            ui.label(
                RichText::new(format!(
                    "Recording: press keys now. {} of {MAX_STEPS} steps.",
                    m.steps.len()
                ))
                .color(theme::ACCENT),
            );
        } else if m.steps.is_empty() {
            ui.label(RichText::new("Click Record, then type, or add mouse steps.").color(MUTED));
            return;
        }
        ui.add_space(8.0);
        let mut action: Option<(usize, i8)> = None; // (row, -1 up / 1 down / 0 delete)
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("macro-steps")
                    .num_columns(5)
                    .spacing([22.0, 6.0])
                    .striped(false)
                    .show(ui, |ui| {
                        for t in ["#", "Key", "Action", "Then wait", ""] {
                            ui.label(RichText::new(t).color(MUTED));
                        }
                        ui.end_row();
                        let n = m.steps.len();
                        for (i, s) in m.steps.iter_mut().enumerate() {
                            ui.label(RichText::new(format!("{}", i + 1)).color(MUTED));
                            ui.label(RichText::new(step_label(s, legends)).font(medium(14.5)));
                            if s.kind == StepKind::Wheel {
                                ui.label(RichText::new("Scroll").color(MUTED));
                            } else {
                                ui.add_enabled_ui(!recording, |ui| {
                                    theme::segmented(
                                        ui,
                                        "",
                                        &mut s.down,
                                        &[(true, "Down"), (false, "Up")],
                                    );
                                });
                            }
                            let mut ms = s.delay as u32 * 10;
                            if ui
                                .add_enabled(
                                    !recording,
                                    egui::DragValue::new(&mut ms)
                                        .range(10..=MAX_DELAY_MS)
                                        .speed(10)
                                        .suffix(" ms"),
                                )
                                .changed()
                            {
                                s.delay = (ms / 10).clamp(1, MAX_DELAY_MS / 10) as u16;
                            }
                            ui.horizontal(|ui| {
                                ui.add_enabled_ui(!recording && i > 0, |ui| {
                                    if theme::link(ui, "Move up").clicked() {
                                        action = Some((i, -1));
                                    }
                                });
                                ui.add_enabled_ui(!recording && i + 1 < n, |ui| {
                                    if theme::link(ui, "Move down").clicked() {
                                        action = Some((i, 1));
                                    }
                                });
                                ui.add_enabled_ui(!recording, |ui| {
                                    if theme::link(ui, "Remove").clicked() {
                                        action = Some((i, 0));
                                    }
                                });
                            });
                            ui.end_row();
                        }
                    });
            });
        match action {
            Some((i, 0)) => {
                m.steps.remove(i);
            }
            Some((i, -1)) => m.steps.swap(i, i - 1),
            Some((i, _)) => m.steps.swap(i, i + 1),
            None => {}
        }
        let used = encoded_len(&m.steps);
        if used > m.steps.len() || used > MAX_STEPS {
            ui.add_space(6.0);
            theme::note(
                ui,
                used <= MAX_STEPS,
                &format!("{used} of {MAX_STEPS} events, a scroll takes two."),
            );
        }
        let held = |s: &&MacroStep| s.kind != StepKind::Wheel;
        let downs = m.steps.iter().filter(held).filter(|s| s.down).count();
        let ups = m.steps.iter().filter(held).count() - downs;
        if !recording && downs != ups {
            ui.add_space(6.0);
            theme::note(ui, false, "Some keys are pressed but never released.");
        }
    }

    fn mode_ui(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Run mode");
        let Some(m) = self.list.get_mut(self.selected) else {
            return;
        };
        ui.add_space(6.0);
        for mode in RunMode::ALL {
            ui.horizontal(|ui| {
                ui.radio_value(&mut m.mode, mode, mode.name());
                if mode == RunMode::PlayTimes && m.mode == RunMode::PlayTimes {
                    ui.add(
                        egui::DragValue::new(&mut m.count)
                            .range(1..=255)
                            .suffix(" times"),
                    );
                }
            });
        }
        if m.count == 0 {
            m.count = 1;
        }
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "After changing the run mode, pick the macro for the key again in Keymap.",
            )
            .color(MUTED)
            .size(13.0),
        );
    }

    fn confirm_ui(&mut self, ctx: &egui::Context, send: &dyn Fn(Cmd)) {
        if !self.confirm {
            return;
        }
        let steps: Vec<Vec<MacroStep>> = self.list.iter().map(|m| m.steps.clone()).collect();
        let packets = encode_macros(&steps);
        let mut write = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::new("confirm-macros"))
            .frame(theme::card_frame().inner_margin(egui::Margin::same(26)))
            .show(ctx, |ui| {
                ui.set_width(500.0);
                ui.label(RichText::new("Write the macros?").font(semibold(20.0)));
                ui.add_space(8.0);
                let n = self.list.len();
                ui.label(
                    RichText::new(format!(
                        "This replaces every macro on the keyboard with the {n} here."
                    ))
                    .color(TEXT_2),
                );
                ui.label(
                    RichText::new("Macros made elsewhere will be gone.")
                        .color(MUTED)
                        .size(13.5),
                );
                ui.add_space(8.0);
                match &packets {
                    Ok(p) => {
                        ui.label(
                            RichText::new(format!("{} packets of 64 bytes.", p.len()))
                                .color(MUTED)
                                .size(13.5),
                        );
                    }
                    Err(e) => theme::note(ui, false, &format!("Can't write: {e}.")),
                }
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if theme::primary(ui, "Write to keyboard", packets.is_ok()).clicked() {
                        write = true;
                    }
                    if theme::link(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.confirm = false;
        }
        if write {
            if let Ok(p) = packets {
                self.confirm = false;
                self.sending = true;
                self.sent = Some(self.list.iter().map(|m| m.steps.clone()).collect());
                self.status = None;
                send(Cmd::WriteMacros(p));
            }
        }
    }

    /// While recording, turn key presses (and modifier changes) into steps.
    fn record_input(&mut self, ctx: &egui::Context) {
        let Some(rec) = self.recording.as_mut() else {
            return;
        };
        let Some(m) = self.list.get_mut(self.selected) else {
            self.recording = None;
            return;
        };
        let (events, mods) = ctx.input(|i| (i.events.clone(), i.modifiers));
        let push = |m: &mut Macro, rec: &mut Recording, usage: u8, down: bool| {
            if m.steps.len() >= MAX_STEPS {
                return;
            }
            let now = Instant::now();
            let ticks = ((now - rec.last).as_millis() / 10).clamp(1, 255) as u16;
            if let Some(prev) = m.steps.last_mut() {
                prev.delay = ticks;
            }
            rec.last = now;
            m.steps.push(MacroStep {
                usage,
                down,
                delay: 1,
                kind: StepKind::Key,
            });
        };
        // Modifiers have no key events of their own.
        for (was, is, usage) in [
            (rec.mods.ctrl, mods.ctrl, 0xe0),
            (rec.mods.shift, mods.shift, 0xe1),
            (rec.mods.alt, mods.alt, 0xe2),
        ] {
            if was != is {
                push(m, rec, usage, is);
            }
        }
        rec.mods = mods;
        for e in events {
            // egui turns Ctrl+C/X/V presses into these instead of key events.
            let shortcut = match &e {
                egui::Event::Copy => Some(0x06),
                egui::Event::Cut => Some(0x1b),
                egui::Event::Paste(_) => Some(0x19),
                _ => None,
            };
            if let Some(u) = shortcut {
                push(m, rec, u, true);
                continue;
            }
            if let egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat: false,
                ..
            } = e
            {
                if let Some(u) = hid_usage(physical_key.unwrap_or(key)) {
                    push(m, rec, u, pressed);
                }
            }
        }
        if m.steps.len() >= MAX_STEPS {
            self.recording = None;
        }
    }
}

/// The macros read from the keyboard, with local names, run modes and counts
/// when there are as many as before, else "Macro N" and the defaults.
fn merge_read(local: &[Macro], read: Vec<Vec<MacroStep>>) -> Vec<Macro> {
    let keep = local.len() == read.len();
    read.into_iter()
        .enumerate()
        .map(|(i, steps)| match local.get(i).filter(|_| keep) {
            Some(l) => Macro { steps, ..l.clone() },
            None => Macro {
                name: format!("Macro {}", i + 1),
                steps,
                mode: RunMode::PlayOnce,
                count: 1,
            },
        })
        .collect()
}

pub(crate) fn list_to_json(list: &[Macro]) -> serde_json::Value {
    serde_json::Value::Array(
        list.iter()
            .map(|m| {
                serde_json::json!({
                    "name": m.name,
                    "mode": m.mode as u8,
                    "count": m.count,
                    "steps": m.steps.iter().map(|s| serde_json::json!([s.usage, s.down, s.delay, kind_code(s.kind)])).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// The macros read from the keyboard, named from `local` where possible.
pub(crate) fn named_from_read(local: &[Macro], read: Vec<Vec<MacroStep>>) -> Vec<Macro> {
    merge_read(local, read)
}

pub(crate) fn from_json(s: &str) -> Vec<Macro> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(s) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            let steps = v["steps"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    Some(MacroStep {
                        usage: s[0].as_u64()? as u8,
                        down: s[1].as_bool()?,
                        delay: s[2].as_u64()?.min(MAX_DELAY_MS as u64 / 10) as u16,
                        kind: match s[3].as_u64() {
                            Some(1) => StepKind::Mouse,
                            Some(2) => StepKind::Wheel,
                            _ => StepKind::Key,
                        },
                    })
                })
                .take(MAX_STEPS)
                .collect();
            Some(Macro {
                name: v["name"].as_str()?.to_owned(),
                steps,
                mode: RunMode::from_byte(v["mode"].as_u64()? as u8)?,
                count: (v["count"].as_u64().unwrap_or(1) as u8).max(1),
            })
        })
        .take(MAX_MACROS)
        .collect()
}

fn kind_code(k: StepKind) -> u8 {
    match k {
        StepKind::Key => 0,
        StepKind::Mouse => 1,
        StepKind::Wheel => 2,
    }
}

/// What a step presses, for the list.
fn step_label(s: &MacroStep, legends: LegendSet) -> String {
    match s.kind {
        StepKind::Key => binding_label(&KeyBinding::key(s.usage), legends),
        StepKind::Mouse => MOUSE_BUTTONS
            .iter()
            .find(|(m, _)| *m == s.usage)
            .map_or_else(
                || format!("Mouse {:#04x}", s.usage),
                |(_, n)| format!("{n} click"),
            ),
        StepKind::Wheel if s.usage == 0xff => "Scroll up".into(),
        StepKind::Wheel => "Scroll down".into(),
    }
}

/// HID usage for a key by its position on a US board (egui's physical key).
fn hid_usage(k: Key) -> Option<u8> {
    use Key::*;
    let letters = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    if let Some(i) = letters.iter().position(|l| *l == k) {
        return Some(0x04 + i as u8);
    }
    let digits = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0];
    if let Some(i) = digits.iter().position(|d| *d == k) {
        return Some(0x1e + i as u8);
    }
    let f = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    if let Some(i) = f.iter().position(|d| *d == k) {
        return Some(0x3a + i as u8);
    }
    let f13 = [F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24];
    if let Some(i) = f13.iter().position(|d| *d == k) {
        return Some(0x68 + i as u8);
    }
    Some(match k {
        Enter => 0x28,
        Escape => 0x29,
        Backspace => 0x2a,
        Tab => 0x2b,
        Space => 0x2c,
        Minus => 0x2d,
        Equals | Plus => 0x2e,
        OpenBracket => 0x2f,
        CloseBracket => 0x30,
        Backslash => 0x31,
        Semicolon => 0x33,
        Quote => 0x34,
        Backtick => 0x35,
        Comma => 0x36,
        Period => 0x37,
        Slash => 0x38,
        Insert => 0x49,
        Home => 0x4a,
        PageUp => 0x4b,
        Delete => 0x4c,
        End => 0x4d,
        PageDown => 0x4e,
        ArrowRight => 0x4f,
        ArrowLeft => 0x50,
        ArrowDown => 0x51,
        ArrowUp => 0x52,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip() {
        let mut t = MacrosTab::new(None);
        t.list.push(Macro {
            name: "Hi".into(),
            steps: vec![
                MacroStep {
                    usage: 0x0b,
                    down: true,
                    delay: 3,
                    kind: StepKind::Key,
                },
                MacroStep {
                    usage: 0x0b,
                    down: false,
                    delay: 1,
                    kind: StepKind::Key,
                },
            ],
            mode: RunMode::PlayTimes,
            count: 4,
        });
        let back = MacrosTab::new(Some(t.to_json()));
        assert_eq!(back.list, t.list);
    }

    fn step(usage: u8, down: bool) -> MacroStep {
        MacroStep {
            usage,
            down,
            delay: 5,
            kind: StepKind::Key,
        }
    }

    #[test]
    fn read_keeps_names_when_the_count_matches() {
        let mut t = MacrosTab::new(None);
        t.list.push(Macro {
            name: "Mine".into(),
            steps: vec![step(4, true)],
            mode: RunMode::PlayTimes,
            count: 3,
        });
        t.reading = true;
        t.on_read(Ok(vec![vec![step(5, true), step(5, false)]]));
        assert!(t.pending.is_some(), "differs, so ask first");
        assert_eq!(t.list[0].steps.len(), 1);
        t.load(t.pending.clone().unwrap());
        assert_eq!(t.list[0].name, "Mine");
        assert_eq!(t.list[0].mode, RunMode::PlayTimes);
        assert_eq!(t.list[0].steps.len(), 2);
    }

    #[test]
    fn read_renames_when_the_count_differs_and_skips_asking_when_empty() {
        let mut t = MacrosTab::new(None);
        t.on_read(Ok(vec![vec![step(4, true)], vec![step(5, true)]]));
        assert!(t.pending.is_none());
        let names: Vec<_> = t.list.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Macro 1", "Macro 2"]);
        // Same steps as here: no question.
        let same: Vec<_> = t.list.iter().map(|m| m.steps.clone()).collect();
        t.list[0].name = "A".into();
        t.on_read(Ok(same));
        assert!(t.pending.is_none());
        assert_eq!(t.list[0].name, "A");
        // A different count asks, then renames.
        t.on_read(Ok(vec![vec![step(9, true)]]));
        assert!(t.pending.is_some());
        t.load(t.pending.clone().unwrap());
        assert_eq!(t.list[0].name, "Macro 1");
        assert_eq!(t.list.len(), 1);
    }

    #[test]
    fn read_error_keeps_the_list() {
        let mut t = MacrosTab::new(None);
        t.on_read(Ok(vec![vec![step(4, true)]]));
        t.on_read(Err("x".into()));
        assert_eq!(t.list.len(), 1);
        assert!(t.read_note.as_ref().unwrap().is_err());
    }

    #[test]
    fn keys_map_to_hid_usages() {
        assert_eq!(hid_usage(Key::A), Some(0x04));
        assert_eq!(hid_usage(Key::Num0), Some(0x27));
        assert_eq!(hid_usage(Key::F12), Some(0x45));
        assert_eq!(hid_usage(Key::ArrowUp), Some(0x52));
    }
}
