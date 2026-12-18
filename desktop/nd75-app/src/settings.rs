//! Settings tab. Port of `SettingsView.tsx` (without screen language).

use crate::keyboard::CaseColor;
use crate::theme::{self, medium, MUTED};
use crate::worker::Cmd;
use chrono::{Datelike, Timelike};
use eframe::egui::{self, RichText, Ui};
use nd75_data::layout::Variant;
use nd75_data::legends::LegendSet;
use nd75_protocol::config::{system_mode_payload, time_sync_payload, ClockTime, SystemMode};
use nd75_protocol::settings_page::Flag;
use std::collections::HashMap;

pub struct SettingsTab {
    os: SystemMode,
    /// Sleep preset 0 (off) or 1..=3 as last read from the keyboard.
    sleep: u8,
    /// Settings-page flags as last read, in `Flag::ALL` order.
    flags: [bool; 4],
    /// Which flag row was changed last, so only it shows the result.
    last_flag: Option<usize>,
    /// Debounce preset 1..=5 as last read from the keyboard.
    debounce: u8,
    /// Result per action ("clock", "os", ...).
    pub results: HashMap<&'static str, Result<(), String>>,
}

impl SettingsTab {
    pub fn new() -> Self {
        Self {
            os: SystemMode::Windows,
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
            Err(e) => {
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
        send: &dyn Fn(Cmd),
    ) {
        theme::page_header(ui, "Keyboard settings", "", |_| {});
        ui.add_space(10.0);

        let config = |what: &'static str, payload, results: &mut HashMap<_, _>| {
            results.remove(what);
            send(Cmd::Config { what, payload });
        };

        theme::panel(ui, |ui| {
            row(
                ui,
                "Clock",
                "Sets the keyboard's clock to your computer's time.",
                |ui| {
                    if theme::primary(ui, "Set the clock", true).clicked() {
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
                    self.result(ui, "clock", "Sent. Check the keyboard's screen.");
                },
            );

            row(
                ui,
                "Operating system",
                "Same as Fn+A (Windows) and Fn+S (Mac) on the keyboard.",
                |ui| {
                    let mut mac = self.os == SystemMode::Mac;
                    theme::segmented(ui, "", &mut mac, &[(false, "Windows"), (true, "Mac")]);
                    self.os = if mac {
                        SystemMode::Mac
                    } else {
                        SystemMode::Windows
                    };
                    if theme::secondary(ui, "Apply", true).clicked() {
                        config("os", system_mode_payload(self.os), &mut self.results);
                    }
                    self.result(ui, "os", "Applied.");
                },
            );

            row(
                ui,
                "Sleep",
                "Idle time before the keyboard sleeps. 1 is shortest, 2 the default.",
                |ui| {
                    theme::segmented(
                        ui,
                        "",
                        &mut self.sleep,
                        &[(0, "Off"), (1, "1"), (2, "2"), (3, "3")],
                    );
                    if theme::secondary(ui, "Apply", true).clicked() {
                        self.results.remove("sleep");
                        send(Cmd::SetSleep(self.sleep));
                    }
                    self.result(ui, "sleep", "Applied.");
                },
            );

            for (i, flag) in Flag::ALL.into_iter().enumerate() {
                let (title, body) = match flag {
                    Flag::WinLock => (
                        "Windows key lock",
                        "Turns off the Windows and Menu keys. Windows mode only.",
                    ),
                    Flag::FnLatch => ("Fn lock", "Pressing Fn switches it on and off."),
                    Flag::BlockAltTab => (
                        "Block Alt+Tab",
                        "Lasts until the keyboard loses power; apply again after replugging.",
                    ),
                    Flag::BlockAltF4 => (
                        "Block Alt+F4",
                        "Lasts until the keyboard loses power; apply again after replugging.",
                    ),
                };
                row(ui, title, body, |ui| {
                    let mut on = self.flags[i];
                    if theme::segmented(ui, "", &mut on, &[(false, "Off"), (true, "On")]) {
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

            row(
                ui,
                "Key debounce",
                "1 is fastest, 2 the default, 5 the slowest.",
                |ui| {
                    theme::segmented(
                        ui,
                        "",
                        &mut self.debounce,
                        &[(1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5")],
                    );
                    if theme::secondary(ui, "Apply", true).clicked() {
                        self.results.remove("debounce");
                        send(Cmd::SetDebounce(self.debounce));
                    }
                    self.result(ui, "debounce", "Applied.");
                },
            );
        });

        ui.add_space(22.0);
        ui.label(RichText::new("Appearance").font(theme::semibold(18.0)));
        ui.add_space(8.0);
        theme::panel(ui, |ui| {
            row(
                ui,
                "Layout",
                "Which board to draw. ISO has the tall Enter and the extra key left of Z.",
                |ui| {
                    theme::segmented(
                        ui,
                        "",
                        variant,
                        &[(Variant::Iso, "ISO"), (Variant::Ansi, "ANSI")],
                    );
                },
            );
            row(ui, "Key labels", "Which characters to print on the keys. Only changes the drawing; your computer's keyboard layout decides what is typed.", |ui| {
            let opts: Vec<_> = LegendSet::ALL.iter().map(|l| (*l, l.name())).collect();
            theme::segmented(ui, "", legends, &opts);
        });
            row(ui, "Case colour", "The ND75's four case colours, taken from Chilkey's product photos. Only changes the drawing.", |ui| {
                theme::segmented(ui, "", case, &CaseColor::ALL);
            });
        });
    }
}

/// Title and explanation on the left, controls on the right.
fn row(ui: &mut Ui, title: &str, body: &str, controls: impl FnOnce(&mut Ui)) {
    // A line between rows; none above the first row of a panel.
    if ui.cursor().top() - ui.min_rect().top() > 1.0 {
        ui.add_space(14.0);
        theme::rule(ui);
        ui.add_space(14.0);
    }
    ui.columns(2, |c| {
        c[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.label(RichText::new(title).font(medium(16.0)));
            ui.label(RichText::new(body).color(MUTED).size(14.0));
        });
        c[1].with_layout(egui::Layout::top_down(egui::Align::Min), controls);
    });
}
