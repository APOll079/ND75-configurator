//! Settings tab. Port of `SettingsView.tsx` (without screen language).

use crate::keyboard::CaseColor;
use crate::theme;
use crate::worker::Cmd;
use chrono::{Datelike, Timelike};
use eframe::egui::{self, Ui};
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
pub const SLEEP_NOTE: &str = "Approximate. Wireless only.";
pub const DEBOUNCE_NOTE: &str = "Approximate.";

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

    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        variant: &mut Variant,
        legends: &mut LegendSet,
        case: &mut CaseColor,
        close: Option<&mut CloseAction>,
        send: &dyn Fn(Cmd),
        login: &mut dyn FnMut(&mut Ui),
    ) {
        let mut close = close;
        theme::columns(ui, &[560.0, 560.0], 40.0, |ui, i| match i {
            0 => self.device(ui, send),
            _ => {
                Self::appearance(ui, variant, legends, case, close.as_deref_mut());
                login(ui);
            }
        });
    }

    fn device(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        theme::heading(ui, "Keyboard");
        theme::row(ui, "Clock", |ui| {
            ui.horizontal(|ui| {
                if theme::secondary(ui, "Sync", true).clicked() {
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
                    self.results.remove("clock");
                    send(Cmd::Config {
                        what: "clock",
                        payload: time_sync_payload(&t),
                    });
                }
                self.result(ui, "clock", "Synced");
            });
        });
        theme::row(ui, "Sleep", |ui| {
            ui.horizontal(|ui| {
                theme::segmented(ui, &mut self.sleep, &SLEEP_OPTIONS);
                if theme::secondary(ui, "Apply", true).clicked() {
                    self.results.remove("sleep");
                    send(Cmd::SetSleep(self.sleep));
                }
                self.result(ui, "sleep", "Applied");
            });
            theme::hint(ui, SLEEP_NOTE);
        });
        theme::row(ui, "Debounce", |ui| {
            ui.horizontal(|ui| {
                theme::segmented(ui, &mut self.debounce, &DEBOUNCE_OPTIONS);
                if theme::secondary(ui, "Apply", true).clicked() {
                    self.results.remove("debounce");
                    send(Cmd::SetDebounce(self.debounce));
                }
            });
            self.result(ui, "debounce", "Applied");
            theme::hint(ui, DEBOUNCE_NOTE);
        });
        theme::row(ui, "Fn key", |ui| {
            ui.horizontal(|ui| self.flag(ui, Flag::FnLatch, send));
        });
        theme::row(ui, "Block", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for f in [Flag::WinLock, Flag::BlockAltTab, Flag::BlockAltF4] {
                ui.horizontal(|ui| self.flag(ui, f, send));
            }
            theme::small(
                ui,
                "Cleared at power-off, except a Windows key lock set with Fn+Win.",
            );
            theme::small(ui, "The Windows key lock works in Windows mode only.");
        });
    }

    /// One settings-page flag, written as soon as it is changed.
    fn flag(&mut self, ui: &mut Ui, flag: Flag, send: &dyn Fn(Cmd)) {
        let Some(i) = Flag::ALL.iter().position(|f| *f == flag) else {
            return;
        };
        let mut on = self.flags[i];
        let changed = match flag {
            Flag::FnLatch => {
                theme::segmented(ui, &mut on, &[(false, "Momentary"), (true, "Toggle")])
            }
            Flag::WinLock => theme::check(ui, &mut on, "Windows key").changed(),
            Flag::BlockAltTab => theme::check(ui, &mut on, "Alt+Tab").changed(),
            Flag::BlockAltF4 => theme::check(ui, &mut on, "Alt+F4").changed(),
        };
        if changed {
            self.results.remove("flags");
            self.last_flag = Some(i);
            send(Cmd::SetFlag(flag, on));
        }
        self.flags[i] = on;
        if self.last_flag == Some(i) {
            self.result(ui, "flags", "Applied");
        }
    }

    fn appearance(
        ui: &mut Ui,
        variant: &mut Variant,
        legends: &mut LegendSet,
        case: &mut CaseColor,
        close: Option<&mut CloseAction>,
    ) {
        theme::heading(ui, "App");
        theme::row(ui, "Layout", |ui| {
            theme::segmented(
                ui,
                variant,
                &[(Variant::Iso, "ISO"), (Variant::Ansi, "ANSI")],
            )
        });
        theme::row(ui, "Key labels", |ui| {
            egui::ComboBox::from_id_salt("key-labels")
                .selected_text(legends.name())
                .width(140.0)
                .height(260.0)
                .show_ui(ui, |ui| {
                    for l in LegendSet::ALL {
                        ui.selectable_value(legends, l, l.name());
                    }
                });
        });
        theme::row(ui, "Case colour", |ui| {
            theme::segmented(ui, case, &CaseColor::ALL)
        });
        if let Some(close) = close {
            theme::row(ui, "Close button", |ui| {
                theme::segmented(
                    ui,
                    close,
                    &[
                        (CloseAction::Tray, "Minimize to tray"),
                        (CloseAction::Exit, "Exit"),
                    ],
                )
            });
        }
    }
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
