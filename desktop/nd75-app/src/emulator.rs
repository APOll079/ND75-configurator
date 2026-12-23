//! The emulated keyboard: picking the firmware file, the thread that runs it,
//! and its tab. Nothing here opens a real keyboard.

use crate::keyboard::{take_brush, take_secondary, Keyboard, ShowOpts};
use crate::theme;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Ui, Vec2};
use nd75_data::labels::binding_label;
use nd75_data::layout::LayoutDef;
use nd75_data::legends::{printed_legend, LegendSet};
use nd75_emu::{find_firmware, Emu, Emulator, Time, LCD_H, LCD_W};
use nd75_protocol::input::{parse_report, Held};
use nd75_protocol::keycodes::MOUSE_WHEEL;
use nd75_protocol::perkey::led_slot;
use nd75_protocol::{KeyBinding, KeyPage};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const STORAGE_KEY: &str = "firmware";

/// What the emulated keyboard has stored, in the app's data folder.
const MEMORY: &str = "emulator.bin";

fn save(path: &Path, memory: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Never leaves half a file behind.
    let new = path.with_extension("new");
    std::fs::write(&new, memory)?;
    std::fs::rename(new, path)
}

/// The firmware file the user picked. Only the path is kept.
#[derive(Default)]
pub struct Firmware {
    path: Option<PathBuf>,
    picking: Option<Receiver<Option<PathBuf>>>,
}

impl Firmware {
    pub fn new(saved: Option<String>) -> Self {
        Self {
            path: saved.filter(|p| !p.is_empty()).map(Into::into),
            picking: None,
        }
    }

    pub fn saved(&self) -> String {
        self.path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn chosen(&self) -> bool {
        self.path.is_some()
    }

    /// True when a file has just been chosen.
    pub fn row(&mut self, ui: &mut Ui) -> bool {
        let mut chosen = false;
        match self.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(p)) => {
                self.picking = None;
                chosen = p.is_some();
                self.path = p.or(self.path.take());
            }
            Some(Err(TryRecvError::Disconnected)) => self.picking = None,
            _ => {}
        }
        theme::row(ui, "Firmware", |ui| {
            if theme::secondary(ui, "Choose file", self.picking.is_none()).clicked() {
                let (tx, rx) = channel();
                self.picking = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(rfd::FileDialog::new().pick_file());
                    ctx.request_repaint();
                });
            }
            if let Some(n) = self.path.as_ref().and_then(|p| p.file_name()) {
                ui.add(egui::Label::new(n.to_string_lossy()).truncate());
            }
        });
        chosen
    }

    /// The firmware in the chosen file.
    pub fn image(&self) -> Result<Vec<u8>, String> {
        let path = self.path.as_ref().ok_or("Choose a firmware file.")?;
        let file = std::fs::read(path).map_err(|e| format!("Can't open the file: {e}"))?;
        find_firmware(&file).ok_or_else(|| "No ND75 firmware V1.03 in this file.".into())
    }
}

/// What the keyboard has sent over USB, read the way a computer does.
#[derive(Default)]
struct Sent {
    boot: Held,
    nkro: Held,
    buttons: u8,
    /// Newest last.
    log: VecDeque<KeyBinding>,
    /// Num, Caps and Scroll Lock, as bits.
    locks: u8,
}

const LOG: usize = 8;

impl Sent {
    fn add(&mut self, b: KeyBinding) {
        self.log.push_back(b);
        if self.log.len() > LOG {
            self.log.pop_front();
        }
    }

    /// Takes one report. True when the lock lights change.
    fn report(&mut self, r: &[u8]) -> bool {
        let binding = |page, usage_low, usage_high| KeyBinding {
            page,
            usage_low,
            usage_high,
            modifiers: 0,
        };
        match *r {
            [2, bits] if bits != 0 => self.add(binding(KeyPage::System, bits, 0)),
            [3, lo, hi] if lo != 0 || hi != 0 => self.add(binding(KeyPage::Consumer, lo, hi)),
            [6, buttons, _, _, wheel] => {
                if buttons & !self.buttons != 0 {
                    self.add(binding(KeyPage::Mouse, buttons & !self.buttons, 0));
                }
                self.buttons = buttons;
                if wheel != 0 {
                    self.add(binding(KeyPage::Mouse, wheel, MOUSE_WHEEL));
                }
            }
            _ => {
                let Some(now) = parse_report(r) else {
                    return false;
                };
                let before: Held = self.boot.union(&self.nkro).copied().collect();
                if r.len() == 16 {
                    self.nkro = now;
                } else {
                    self.boot = now;
                }
                let held: Held = self.boot.union(&self.nkro).copied().collect();
                let modifiers = held
                    .range(0xE0..)
                    .fold(0, |m, u| m | 1u8.wrapping_shl(u32::from(u - 0xE0)));
                let old = self.locks;
                for usage in held.difference(&before) {
                    if *usage >= 0xE0 {
                        self.add(KeyBinding {
                            modifiers: 1 << (usage - 0xE0),
                            ..KeyBinding::default()
                        });
                        continue;
                    }
                    self.add(KeyBinding {
                        modifiers,
                        ..KeyBinding::key(*usage)
                    });
                    self.locks ^= match usage {
                        0x53 => 1,
                        0x39 => 2,
                        0x47 => 4,
                        _ => 0,
                    };
                }
                return self.locks != old;
            }
        }
        false
    }
}

/// What the user asked for on the tab, for the app to do.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    /// Run the chosen firmware file.
    Load,
    Restarted,
    Stop,
}

/// An emulated keyboard that is switched on. Stops when dropped.
pub struct Machine {
    pub emu: Emulator,
    sent: Arc<Mutex<Sent>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    memory: PathBuf,
    erasing: bool,
    battery: u8,
    charging: bool,
    /// Keys held with the right button.
    held: HashSet<usize>,
    /// The key last under the pressed pointer, and when.
    last: Option<(usize, Instant)>,
    pressed: HashSet<usize>,
    screen: Option<(TextureHandle, u64)>,
}

/// The least time a clicked key stays down.
const SHORTEST: Duration = Duration::from_millis(60);
/// How much is run at a time.
const SLICE: Duration = Duration::from_millis(2);

/// How long after the last write the memory is saved.
const SAVE_AFTER: Duration = Duration::from_secs(1);

/// Runs the keyboard until told to stop, and saves its memory.
fn run(emu: &Emulator, sent: &Mutex<Sent>, stop: &AtomicBool, memory: &Path) {
    let mut due = Instant::now();
    let mut lights_due = true;
    let mut uptime = 0;
    let mut seen = emu.lock().writes();
    let mut save_at = None;
    loop {
        let stopping = stop.load(Ordering::Relaxed);
        let mut to_save = None;
        {
            let mut e = emu.lock();
            e.run_ms(SLICE.as_millis() as u64);
            if e.stopped().is_some() {
                // Not saved: with this memory it might only stop again.
                return;
            }
            let mut s = sent.lock().unwrap_or_else(|p| p.into_inner());
            for ep in [1, 2] {
                while let Some(r) = e.host.reports[ep].pop_front() {
                    lights_due |= s.report(&r);
                }
            }
            // Switched off and on: the computer sets the lights again.
            lights_due |= e.millis() < uptime;
            uptime = e.millis();
            if lights_due && e.host.idle() {
                // The answer isn't needed.
                e.host.set_lights(s.locks);
                lights_due = false;
            }
            if e.writes() != seen {
                seen = e.writes();
                save_at = Some(Instant::now() + SAVE_AFTER);
            }
            if save_at.is_some_and(|t| stopping || Instant::now() >= t) {
                save_at = None;
                to_save = Some(e.memory());
            }
        }
        if let Some(m) = to_save {
            let _ = save(memory, &m);
        }
        if stopping {
            return;
        }
        due += SLICE;
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        } else if now - due > Duration::from_millis(100) {
            // Too slow, or the PC slept: don't race to catch up.
            due = now;
        }
    }
}

fn clock() -> Time {
    use chrono::{Datelike, Timelike};
    let n = chrono::Local::now();
    Time {
        year: n.year().rem_euclid(100) as u8,
        month: n.month() as u8,
        day: n.day() as u8,
        weekday: n.weekday().num_days_from_sunday() as u8,
        hour: n.hour() as u8,
        minute: n.minute() as u8,
        second: n.second().min(59) as u8,
    }
}

impl Machine {
    /// Switched on with what it had stored last time.
    pub fn with_memory(image: Vec<u8>) -> Self {
        Self::start(image, crate::paths::data_dir().join(MEMORY))
    }

    fn start(image: Vec<u8>, memory: PathBuf) -> Self {
        let mut e = Emu::new(image);
        if let Ok(saved) = std::fs::read(&memory) {
            e.restore(&saved);
        }
        e.set_time(clock());
        let (battery, charging) = (80, true);
        e.set_battery(battery, charging);
        let emu = Emulator::new(e);
        let sent = Arc::new(Mutex::new(Sent {
            locks: 1,
            ..Sent::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let mut machine = Self {
            emu,
            sent,
            stop,
            thread: None,
            memory,
            erasing: false,
            battery,
            charging,
            held: HashSet::new(),
            last: None,
            pressed: HashSet::new(),
            screen: None,
        };
        machine.spawn();
        machine
    }

    fn spawn(&mut self) {
        let (emu, sent, stop) = (self.emu.clone(), self.sent.clone(), self.stop.clone());
        let memory = self.memory.clone();
        self.thread = Some(std::thread::spawn(move || {
            run(&emu, &sent, &stop, &memory);
        }));
    }

    /// Hands the emulator the keys that are down now.
    fn press(&mut self, now: HashSet<usize>) {
        if now == self.pressed {
            return;
        }
        let mut e = self.emu.lock();
        for (keys, down) in [
            (self.pressed.difference(&now), false),
            (now.difference(&self.pressed), true),
        ] {
            for k in keys {
                if let Some(s) = led_slot(*k) {
                    e.key(s, down);
                }
            }
        }
        drop(e);
        self.pressed = now;
    }

    /// Lets go of everything, for when the tab isn't shown.
    pub fn release(&mut self) {
        self.held.clear();
        self.press(HashSet::new());
    }

    fn texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let e = self.emu.lock();
        let generation = e.screen_generation();
        if let Some((t, g)) = &self.screen {
            if *g == generation {
                return t.id();
            }
        }
        let pixels = e
            .screen()
            .iter()
            .map(|p| {
                let (r, g, b) = (p >> 11, p >> 5 & 63, p & 31);
                Color32::from_rgb(
                    (r << 3 | r >> 2) as u8,
                    (g << 2 | g >> 4) as u8,
                    (b << 3 | b >> 2) as u8,
                )
            })
            .collect();
        drop(e);
        let img = ColorImage {
            size: [LCD_W, LCD_H],
            source_size: Vec2::new(LCD_W as f32, LCD_H as f32),
            pixels,
        };
        match &mut self.screen {
            Some((t, g)) => {
                t.set(img, TextureOptions::NEAREST);
                *g = generation;
                t.id()
            }
            None => {
                let t = ctx.load_texture("emulated-screen", img, TextureOptions::NEAREST);
                let id = t.id();
                self.screen = Some((t, generation));
                id
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        layout: &LayoutDef,
        legends: LegendSet,
        firmware: &mut Firmware,
    ) -> Option<Ask> {
        let mut ask = None;
        ui.ctx().request_repaint_after(Duration::from_millis(16));
        let side = 2.0 * LCD_W as f32 + 32.0;
        let room = ui.available_width() - side - theme::GAP;
        let left = if room > 560.0 { room } else { 560.0 };
        theme::columns(ui, &[left, side], theme::GAP, |ui, i| {
            if i == 0 {
                self.board(ui, layout, legends);
                ui.add_space(theme::GAP);
                theme::columns(ui, &[270.0, 270.0], theme::GAP, |ui, i| {
                    theme::panel(ui, |ui| match i {
                        0 => self.output(ui, legends),
                        _ => ask = self.controls(ui, firmware),
                    });
                });
            } else {
                theme::panel(ui, |ui| {
                    theme::heading(ui, "Screen");
                    let t = self.texture(ui.ctx());
                    ui.image((t, 2.0 * Vec2::new(LCD_W as f32, LCD_H as f32)));
                });
            }
        });
        ask
    }

    fn board(&mut self, ui: &mut Ui, layout: &LayoutDef, legends: LegendSet) {
        let mut colors = HashMap::new();
        {
            let e = self.emu.lock();
            let slots = layout.keys.iter().map(|k| k.slot);
            for slot in slots.chain(layout.fixed_keys.iter().filter_map(|k| k.led)) {
                let [r, g, b] = led_slot(slot).map_or([0; 3], |s| e.light(s));
                if [r, g, b] != [0; 3] {
                    colors.insert(slot, Color32::from_rgb(r, g, b));
                }
            }
        }
        let screen = Some(self.texture(ui.ctx()));
        let none = HashMap::new();
        Keyboard {
            layout,
            legends,
            selected: None,
            overrides: &none,
            built_in: &none,
            colors: Some(&colors),
            clickable: true,
            swappable: None,
        }
        .show_with(
            ui,
            ShowOpts {
                selection: Some(&self.pressed),
                click_lit: true,
                brush: true,
                lighting: true,
                screen,
                ..ShowOpts::default()
            },
        );
        if let Some(k) = take_secondary(ui.ctx()) {
            if !self.held.remove(&k) {
                self.held.insert(k);
            }
        }
        let (hits, _) = take_brush(ui.ctx());
        if let Some(k) = hits.last() {
            self.last = Some((*k, Instant::now()));
        }
        let mut now = self.held.clone();
        // A quick click still counts: the firmware waits for a key to settle.
        now.extend(
            self.last
                .filter(|(_, t)| t.elapsed() < SHORTEST)
                .map(|(k, _)| k),
        );
        self.press(now);
        theme::small(ui, "Click a key to press it. Right-click to keep it down.");
        if !self.held.is_empty() {
            let mut names: Vec<_> = layout
                .keys
                .iter()
                .filter(|k| self.held.contains(&k.slot))
                .map(|k| printed_legend(k, legends).label)
                .collect();
            names.sort();
            ui.horizontal(|ui| {
                ui.label(format!("Down: {}", names.join(", ")));
                if theme::quiet(ui, "Release", true).clicked() {
                    self.held.clear();
                }
            });
        }
    }

    fn output(&self, ui: &mut Ui, legends: LegendSet) {
        theme::heading(ui, "Sent to the PC");
        let s = self.sent.lock().unwrap_or_else(|p| p.into_inner());
        if s.log.is_empty() {
            theme::small(ui, "Nothing yet.");
        }
        for b in s.log.iter().rev() {
            ui.label(binding_label(b, legends));
        }
    }

    fn controls(&mut self, ui: &mut Ui, firmware: &mut Firmware) -> Option<Ask> {
        theme::heading(ui, "Keyboard");
        let mut ask = firmware.row(ui).then_some(Ask::Load);
        let mut e = self.emu.lock();
        let state = match e.stopped() {
            Some(f) => format!("Stopped: {f:?}"),
            None if e.asleep() => "Asleep".into(),
            None => "On".into(),
        };
        theme::row(ui, "Power", |ui| {
            ui.horizontal(|ui| ui.label(state));
        });
        theme::row(ui, "Mode", |ui| {
            let mode = match e.link_mode() {
                0 => "USB",
                1 => "Bluetooth",
                2 => "2.4G",
                _ => "Unknown",
            };
            ui.horizontal(|ui| ui.label(mode));
        });
        let mut changed = false;
        theme::row(ui, "Battery", |ui| {
            changed |= ui
                .add(egui::Slider::new(&mut self.battery, 0..=100).suffix("%"))
                .changed();
        });
        theme::row(ui, "", |ui| {
            changed |= theme::check(ui, &mut self.charging, "Charging").changed();
        });
        if changed {
            e.set_battery(self.battery, self.charging);
        }
        drop(e);
        theme::row(ui, "", |ui| {
            if self.erasing {
                ui.label("Erase everything stored on it?");
            }
            ui.horizontal(|ui| {
                if self.erasing {
                    let sure = theme::danger(ui, "Erase", true).clicked();
                    if sure {
                        let _ = std::fs::remove_file(&self.memory);
                        self.restart(true);
                        ask = Some(Ask::Restarted);
                    }
                    if theme::quiet(ui, "Cancel", true).clicked() || sure {
                        self.erasing = false;
                    }
                    return;
                }
                if theme::secondary(ui, "Restart", true).clicked() {
                    self.restart(false);
                    ask = Some(Ask::Restarted);
                }
                if theme::danger(ui, "Erase", true).clicked() {
                    self.erasing = true;
                }
                if theme::quiet(ui, "Stop", true).clicked() {
                    ask = Some(Ask::Stop);
                }
            });
        });
        ask
    }

    /// Power off and on. What is stored stays, unless it is to be erased.
    fn restart(&mut self, erase: bool) {
        let was_stopped = {
            let mut e = self.emu.lock();
            let was = e.stopped().is_some();
            if erase {
                e.erase();
            } else {
                e.power_cycle();
            }
            e.set_time(clock());
            was
        };
        *self.sent.lock().unwrap_or_else(|p| p.into_inner()) = Sent {
            locks: 1,
            ..Sent::default()
        };
        self.held.clear();
        self.pressed.clear();
        if was_stopped {
            self.spawn();
        }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // It may still have something to save.
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_become_a_list_and_caps_lock_toggles() {
        let mut s = Sent::default();
        // Shift, then Shift+A, then Caps Lock down and up.
        assert!(!s.report(&[2, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!s.report(&[2, 0, 4, 0, 0, 0, 0, 0]));
        assert!(s.report(&[0, 0, 0x39, 0, 0, 0, 0, 0]));
        assert!(!s.report(&[0; 8]));
        assert_eq!(s.locks, 2);
        s.report(&[3, 0xE9, 0]);
        s.report(&[3, 0, 0]);
        s.report(&[6, 0, 0, 0, 0xFF]);
        let names: Vec<_> = s
            .log
            .iter()
            .map(|b| binding_label(b, LegendSet::Us))
            .collect();
        assert_eq!(names, ["SHIFT", "SHIFT+A", "CAPS", "VOL+", "Scroll up"]);
    }

    #[test]
    fn a_file_without_the_firmware_is_refused() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let f = Firmware::new(Some(p.into()));
        assert!(f.image().is_err_and(|e| e.contains("V1.03")));
        assert!(Firmware::new(Some(String::new())).image().is_err());
    }
}
