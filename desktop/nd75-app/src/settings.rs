//! Settings tab. Port of `SettingsView.tsx` (without screen language).

use crate::keyboard::CaseColor;
use crate::theme::{self, medium, MUTED};
use crate::worker::Cmd;
use chrono::{Datelike, Timelike};
use eframe::egui::{self, RichText, Ui};
use nd75_data::layout::Variant;
use nd75_data::legends::LegendSet;
use nd75_protocol::config::{time_sync_payload, ClockTime};
use nd75_protocol::settings_page::Flag;
use std::collections::HashMap;

/// Sleep presets 1..=3 as the firmware counts them: about 1, 5 and 30 minutes.
pub const SLEEP_OPTIONS: [(u8, &str); 4] = [(0, "Off"), (1, "1 min"), (2, "5 min"), (3, "30 min")];
/// Debounce presets 1..=5 are 2, 3, 7, 10 and 14 scan passes, roughly 2 ms each.
pub const DEBOUNCE_OPTIONS: [(u8, &str); 5] = [
    (1, "2-3 ms"),
    (2, "5-6 ms"),
    (3, "8-9 ms"),
    (4, "13-14 ms"),
    (5, "17-18 ms"),
];
pub const SLEEP_NOTE: &str = "About 1, 5 or 30 minutes. Wireless only.";
pub const DEBOUNCE_NOTE: &str = "Approximate. Lower is faster.";

/// What the window's close button does when a tray icon is available.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CloseAction {
    Tray,
    #[default]
    Exit,
}

impl CloseAction {
    pub fn key(self) -> &'static str {
        match self {
            Self::Tray => "tray",
            Self::Exit => "exit",
        }
    }

    pub fn from_key(k: &str) -> Self {
        if k == "tray" {
            Self::Tray
        } else {
            Self::Exit
        }
    }
}

pub struct SettingsTab {
    /// Sleep preset 0 (off) or 1..=3 as last read from the keyboard.
    sleep: u8,
    /// Settings-page flags as last read, in `Flag::ALL` order.
    flags: [bool; 4],
    /// Which flag row was changed last, so only it shows the result.
    last_flag: Option<usize>,
    /// Debounce preset 1..=5 as last read from the keyboard.
    debounce: u8,
    /// Result per action ("clock", ...).
    pub results: HashMap<&'static str, Result<(), String>>,
}

impl SettingsTab {
    pub fn new() -> Self {
        Self {
            sleep: 2,
            flags: [false; 4],
            last_flag: None,
            debounce: 2,
            results: HashMap::new(),
        }
    }

    /// The keyboard's debounce preset, after a read (on connect) or a write.
    pub fn on_debounce(&mut self, wrote: bool, r: Result<u8, String>) {
        match r {
            Ok(v) => {
                self.debounce = v;
                if wrote {
                    self.results.insert("debounce", Ok(()));
                }
            }
            Err(e) => {
                self.results.insert("debounce", Err(e));
            }
        }
    }

    /// The keyboard's sleep preset, after a read (on connect) or a write.
    pub fn on_sleep(&mut self, wrote: bool, r: Result<u8, String>) {
        match r {
            Ok(v) => {
                self.sleep = v;
                if wrote {
                    self.results.insert("sleep", Ok(()));
                }
            }
            // Reading all three on connect gives one identical "no saved copy"
            // note; the debounce row shows it.
            Err(e) if !wrote && nd75_protocol::wireless_note(&e).is_some() => {}
            Err(e) => {
                self.results.insert("sleep", Err(e));
            }
        }
    }

    /// The settings-page flags, after a read (on connect) or a write.
    pub fn on_flags(&mut self, wrote: bool, r: Result<[bool; 4], String>) {
        match r {
            Ok(v) => {
                self.flags = v;
                if wrote {
                    self.results.insert("flags", Ok(()));
                }
            }
            Err(e) if !wrote && nd75_protocol::wireless_note(&e).is_some() => {}
            Err(e) => {
                if let Some(i) = self.last_flag {
                    self.flags[i] = !self.flags[i];
                }
                self.results.insert("flags", Err(e));
            }
        }
    }

    fn result(&self, ui: &mut Ui, what: &str, ok_text: &str) {
        match self.results.get(what) {
            Some(Ok(())) => theme::note(ui, true, ok_text),
            Some(Err(e)) => theme::note(ui, false, e),
            None => {}
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        variant: &mut Variant,
        legends: &mut LegendSet,
        case: &mut CaseColor,
        close: Option<&mut CloseAction>,
        send: &dyn Fn(Cmd),
    ) {
        theme::page_header(ui, "Settings", "", |_| {});
        ui.add_space(10.0);

        self.device_panel(ui, send);
        ui.add_space(22.0);
        Self::appearance_panel(ui, variant, legends, case, close);
    }

    fn device_panel(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        let config = |what: &'static str, payload, results: &mut HashMap<_, _>| {
            results.remove(what);
            send(Cmd::Config { what, payload });
        };

        theme::panel(ui, |ui| {
            row(ui, "Sync clock", "", |ui| {
                if theme::primary(ui, "Sync", true).clicked() {
                    let n = chrono::Local::now();
                    let t = ClockTime {
                        year: n.year() as u16,
                        month: n.month() as u8,
                        day: n.day() as u8,
                        hour: n.hour() as u8,
                        minute: n.minute() as u8,
                        second: n.second() as u8,
                        weekday: n.weekday().num_days_from_sunday() as u8,
                    };
                    config("clock", time_sync_payload(&t), &mut self.results);
                }
                self.result(ui, "clock", "Synced.");
            });

            row(ui, "Sleep", SLEEP_NOTE, |ui| {
                theme::segmented(ui, "", &mut self.sleep, &SLEEP_OPTIONS);
                if theme::secondary(ui, "Apply", true).clicked() {
                    self.results.remove("sleep");
                    send(Cmd::SetSleep(self.sleep));
                }
                self.result(ui, "sleep", "Applied.");
            });

            for (i, flag) in Flag::ALL.into_iter().enumerate() {
                let (title, body) = match flag {
                    Flag::WinLock => (
                        "Windows key lock",
                        "Windows mode only. Lost at power-off; Fn+Win on the keyboard keeps it.",
                    ),
                    Flag::FnLatch => ("Fn key", ""),
                    Flag::BlockAltTab => ("Block Alt+Tab", "Resets when the keyboard loses power."),
                    Flag::BlockAltF4 => ("Block Alt+F4", "Resets when the keyboard loses power."),
                };
                row(ui, title, body, |ui| {
                    let mut on = self.flags[i];
                    let opts: &[(bool, &str)] = if flag == Flag::FnLatch {
                        &[(false, "Momentary"), (true, "Toggle")]
                    } else {
                        &[(false, "Off"), (true, "On")]
                    };
                    if theme::segmented(ui, "", &mut on, opts) {
                        self.results.remove("flags");
                        self.last_flag = Some(i);
                        send(Cmd::SetFlag(flag, on));
                    }
                    self.flags[i] = on;
                    if self.last_flag == Some(i) {
                        self.result(ui, "flags", "Applied.");
                    }
                });
            }

            row(ui, "Key debounce", DEBOUNCE_NOTE, |ui| {
                theme::segmented(ui, "", &mut self.debounce, &DEBOUNCE_OPTIONS);
                if theme::secondary(ui, "Apply", true).clicked() {
                    self.results.remove("debounce");
                    send(Cmd::SetDebounce(self.debounce));
                }
                self.result(ui, "debounce", "Applied.");
            });
        });
    }

    fn appearance_panel(
        ui: &mut Ui,
        variant: &mut Variant,
        legends: &mut LegendSet,
        case: &mut CaseColor,
        close: Option<&mut CloseAction>,
    ) {
        ui.label(RichText::new("Appearance").font(theme::semibold(18.0)));
        ui.add_space(8.0);
        theme::panel(ui, |ui| {
            row(ui, "Layout", "", |ui| {
                theme::segmented(
                    ui,
                    "",
                    variant,
                    &[(Variant::Iso, "ISO"), (Variant::Ansi, "ANSI")],
                );
            });
            row(ui, "Key labels", "", |ui| {
                let opts: Vec<_> = LegendSet::ALL.iter().map(|l| (*l, l.name())).collect();
                theme::segmented(ui, "", legends, &opts);
            });
            row(ui, "Case colour", "", |ui| {
                theme::segmented(ui, "", case, &CaseColor::ALL);
            });
            if let Some(close) = close {
                row(ui, "Close button", "", |ui| {
                    theme::segmented(
                        ui,
                        "",
                        close,
                        &[
                            (CloseAction::Tray, "Minimize to tray"),
                            (CloseAction::Exit, "Exit"),
                        ],
                    );
                });
            }
        });
    }
}

/// Title and explanation on the left, controls on the right.
pub(crate) fn row(ui: &mut Ui, title: &str, body: &str, controls: impl FnOnce(&mut Ui)) {
    // A line between rows; none above the first row of a panel.
    if ui.cursor().top() - ui.min_rect().top() > 1.0 {
        ui.add_space(14.0);
        theme::rule(ui);
        ui.add_space(14.0);
    }
    // Too narrow for side by side (the widest control row is about 550 px,
    // in the right half): controls go under the title.
    if ui.available_width() < 1100.0 {
        ui.label(RichText::new(title).font(medium(16.0)));
        if !body.is_empty() {
            ui.label(RichText::new(body).color(MUTED).size(14.0));
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), controls);
        return;
    }
    ui.columns(2, |c| {
        c[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.label(RichText::new(title).font(medium(16.0)));
            if !body.is_empty() {
                ui.label(RichText::new(body).color(MUTED).size(14.0));
            }
        });
        c[1].with_layout(egui::Layout::top_down(egui::Align::Min), controls);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_is_short_and_approximate() {
        assert_eq!(
            SLEEP_OPTIONS.map(|o| o.1),
            ["Off", "1 min", "5 min", "30 min"]
        );
        assert_eq!(DEBOUNCE_OPTIONS[0].1, "2-3 ms");
        assert_eq!(DEBOUNCE_OPTIONS[4].1, "17-18 ms");
        assert!(SLEEP_NOTE.contains("Wireless only"));
        assert!(DEBOUNCE_NOTE.contains("Approximate"));
    }

    #[test]
    fn no_saved_copy_is_noted_once_not_three_times() {
        let mut t = SettingsTab::new();
        let e =
            "The keyboard sent something unexpected: no saved copy of the settings: connect once";
        t.on_debounce(false, Err(e.into()));
        t.on_sleep(false, Err(e.into()));
        t.on_flags(false, Err(e.into()));
        assert!(t.results.contains_key("debounce"));
        assert!(!t.results.contains_key("sleep") && !t.results.contains_key("flags"));
        // A real failure is still shown, and so is a failed write.
        t.on_sleep(false, Err("no ack".into()));
        t.on_flags(true, Err(e.into()));
        assert!(t.results.contains_key("sleep") && t.results.contains_key("flags"));
    }

    #[test]
    fn close_action_round_trip() {
        for a in [CloseAction::Tray, CloseAction::Exit] {
            assert_eq!(CloseAction::from_key(a.key()), a);
        }
        assert_eq!(CloseAction::from_key("junk"), CloseAction::Exit);
    }
}
