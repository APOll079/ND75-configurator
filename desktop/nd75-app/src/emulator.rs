//! The emulated keyboard: picking the firmware file, the thread that runs it,
//! and its tab. Nothing here opens a real keyboard.

use crate::keyboard::{take_brush, take_secondary, Keyboard, ShowOpts};
use crate::theme;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Ui, Vec2};
use nd75_data::labels::binding_label;
use nd75_data::layout::LayoutDef;
use nd75_data::legends::{printed_legend, LegendSet};
use nd75_emu::{
    find_firmware, Conditions, Emu, Emulator, Memory, ResetReason, Status, Time, UsbFault, LCD_H,
    LCD_W,
};
use nd75_protocol::input::{parse_report, Held};
use nd75_protocol::keycodes::MOUSE_WHEEL;
use nd75_protocol::perkey::led_slot;
use nd75_protocol::{KeyBinding, KeyPage};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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
    /// Forgets what is held: its releases go another way, or nowhere.
    fn let_go(&mut self) {
        self.boot.clear();
        self.nkro.clear();
        self.buttons = 0;
    }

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

/// How the app can reach the emulated keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wire {
    Usb,
    Dongle,
}

impl Wire {
    fn code(wire: Option<Self>) -> u8 {
        match wire {
            None => 0,
            Some(Self::Usb) => 1,
            Some(Self::Dongle) => 2,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Usb),
            2 => Some(Self::Dongle),
            _ => None,
        }
    }
}

/// What decides it, read from the keyboard.
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    /// 0 USB, 1 Bluetooth, 2 the dongle.
    mode: u8,
    status: Status,
    off: bool,
    cable: bool,
    /// The computer set it up over the cable [`SETTLED`] ago or more.
    usb_ready: bool,
    /// Long enough on to have read its stored mode.
    booted: bool,
    /// Asleep it doesn't hear the dongle.
    asleep: bool,
}

impl Seen {
    fn of(e: &Emu, usb_ready: bool) -> Self {
        Self {
            mode: e.link_mode(),
            status: e.radio_status().1,
            off: e.powered_off(),
            cable: e.cable_plugged(),
            usb_ready,
            booted: e.millis() >= 1500,
            asleep: e.asleep(),
        }
    }
}

/// A connection that is up stays while the mode does, so that a bad radio
/// link gives errors, as with a real dongle.
fn reach(was: Option<Wire>, s: Seen) -> Option<Wire> {
    if s.off || (s.mode == 0 && !s.cable) {
        return None;
    }
    if !s.booted {
        return was;
    }
    match s.mode {
        0 if was == Some(Wire::Usb) || s.usb_ready => Some(Wire::Usb),
        2 if was == Some(Wire::Dongle) || (s.status == Status::Linked && !s.asleep) => {
            Some(Wire::Dongle)
        }
        _ => None,
    }
}

/// Things that go wrong, all off to begin with. They stay over Restart.
#[derive(Clone, Copy, PartialEq)]
struct Problems {
    drain: bool,
    /// Seconds of battery in one of the keyboard's.
    speed: u16,
    bounce_ms: u8,
    /// Key slots of the layout.
    stuck: Option<usize>,
    chatter: Option<usize>,
    out_of_range: bool,
    never_links: bool,
    loss: u8,
    reply_ms: u16,
}

impl Default for Problems {
    fn default() -> Self {
        Self {
            drain: false,
            speed: 1,
            bounce_ms: 0,
            stuck: None,
            chatter: None,
            out_of_range: false,
            never_links: false,
            loss: 0,
            reply_ms: 0,
        }
    }
}

impl Problems {
    /// Anything on. The drain speed alone does nothing.
    fn any(self) -> bool {
        let speed = self.speed;
        self != Self {
            speed,
            ..Self::default()
        }
    }

    /// Hands the keyboard what changed since `old`.
    fn apply(self, old: Self, e: &mut Emu) {
        e.set_battery_drain(self.drain);
        e.set_battery_speed(f64::from(self.speed));
        if self.bounce_ms != old.bounce_ms {
            e.set_bounce(f64::from(self.bounce_ms), 1);
        }
        for (now, was, chatter) in [
            (self.stuck, old.stuck, false),
            (self.chatter, old.chatter, true),
        ] {
            if now == was {
                continue;
            }
            for (key, on) in [(was, false), (now, true)] {
                if let Some(s) = key.and_then(led_slot) {
                    if chatter {
                        e.set_chatter(s, on);
                    } else {
                        e.set_stuck(s, on);
                    }
                }
            }
        }
        let radio = Conditions {
            out_of_range: self.out_of_range,
            never_links: self.never_links,
            loss_percent: self.loss,
            reply_delay_ms: self.reply_ms,
            ..Conditions::default()
        };
        if radio != e.radio_conditions() {
            e.set_radio_conditions(radio);
        }
    }
}

/// What happens to the next write over the cable, once.
#[derive(Clone, Copy, Default, PartialEq)]
enum NextWrite {
    #[default]
    Normal,
    LosesPacket,
    LosesAnswer,
    CableOut,
    PowerCut,
}

impl NextWrite {
    const ALL: [(Self, &str); 5] = [
        (Self::Normal, "Normal"),
        (Self::LosesPacket, "Loses a packet"),
        (Self::LosesAnswer, "Loses the answer"),
        (Self::CableOut, "Cable out halfway"),
        (Self::PowerCut, "Power cut halfway"),
    ];

    fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(n, _)| *n == self)
            .map_or("", |a| a.1)
    }

    fn arm(self, e: &mut Emu) {
        e.clear_usb_faults();
        e.disarm_power_cut();
        match self {
            // Past the erase, part of the way into programming the page.
            Self::PowerCut => e.arm_power_cut(Memory::Processor, 1024 + 300),
            _ => {
                if let Some(f) = self.fault() {
                    e.arm_usb_fault(f);
                }
            }
        }
    }

    fn fault(self) -> Option<UsbFault> {
        match self {
            Self::Normal | Self::PowerCut => None,
            Self::LosesPacket => Some(UsbFault::LoseData(0)),
            Self::LosesAnswer => Some(UsbFault::LoseWriteReply),
            // Halfway through the nine packets of a keymap page.
            Self::CableOut => Some(UsbFault::CableOut(4)),
        }
    }
}

/// Which problem the next key clicked gets.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Stuck,
    Chatter,
}

fn crash_text(f: &nd75_emu::cpu::Fault) -> String {
    format!("{} at 0x{:08X}", f.what, f.pc)
}

/// "2.4G, linked" and the like.
fn mode_text(e: &Emu) -> String {
    let (slot, status) = e.radio_status();
    let name = match (e.link_mode(), slot) {
        (0, _) if !e.cable_plugged() => return "USB, no cable".into(),
        (0, _) => return "USB".into(),
        (1, Some(n @ 1..=5)) => format!("Bluetooth {n}"),
        (1, _) => "Bluetooth".into(),
        (2, _) => "2.4G".into(),
        _ => return "Unknown".into(),
    };
    let status = match status {
        Status::Off => "off",
        Status::Connecting => "connecting",
        Status::Pairing => "pairing",
        Status::Linked => "linked",
        Status::Lost => "link lost",
    };
    format!("{name}, {status}")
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
    /// [`Wire::code`] as the run thread last saw it.
    wire: Arc<AtomicU8>,
    /// What the app last connected by; `None` to connect afresh.
    pub followed: Option<Option<Wire>>,
    /// To redraw when the link changes.
    ctx: egui::Context,
    thread: Option<JoinHandle<()>>,
    memory: PathBuf,
    erasing: bool,
    problems: Problems,
    next_write: NextWrite,
    /// The count when a power cut was armed.
    power_cuts: u64,
    picking: Option<Pick>,
    /// The click that picked a key is not a key press.
    swallow: bool,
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

/// How long after the computer has set the keyboard up the app connects. A
/// keyboard still waiting for the rest of a write gives up after two quiet
/// seconds; until then it stores whatever is sent as page data. Also, a
/// command right after a radio mode left the emulated firmware answering none
/// (seen; on a real keyboard unknown).
const SETTLED: u64 = 2500;

/// How long after the last write the memory is saved.
const SAVE_AFTER: Duration = Duration::from_secs(1);

/// Runs the keyboard until told to stop, and saves its memory.
fn run(
    emu: &Emulator,
    sent: &Mutex<Sent>,
    stop: &AtomicBool,
    wire: &AtomicU8,
    ctx: &egui::Context,
    memory: &Path,
) {
    let mut due = Instant::now();
    let mut lights_due = true;
    let mut uptime = 0;
    let mut seen = emu.lock().writes();
    let mut save_at = None;
    let mut last: Option<Seen> = None;
    // When the computer had set the keyboard up.
    let mut ready_since = None;
    // Link mode and cable.
    let mut last_link = (0, true);
    // The lock lights the radio side was last given.
    let mut radio_locks = None;
    // Power cuts and the chip's own restarts so far.
    let mut boots = (0, 0);
    loop {
        let stopping = stop.load(Ordering::Relaxed);
        let mut to_save = None;
        {
            let mut e = emu.lock();
            e.run_ms(SLICE.as_millis() as u64);
            if e.stopped().is_some() {
                // Not saved: with this memory it might only stop again.
                ctx.request_repaint();
                return;
            }
            let mut s = sent.lock().unwrap_or_else(|p| p.into_inner());
            for ep in [1, 2] {
                while let Some(r) = e.host.reports[ep].pop_front() {
                    lights_due |= s.report(&r);
                }
            }
            // Over 2.4G and Bluetooth.
            for interface in 0..3 {
                while let Some(r) = e.take_radio_report(interface) {
                    s.report(&r);
                }
            }
            if radio_locks != Some(s.locks) {
                radio_locks = Some(s.locks);
                e.set_radio_lights(s.locks);
            }
            // Switched off and on, or another way to the computer: it sets
            // the lights again.
            let link = (e.link_mode(), e.cable_plugged());
            if link != last_link {
                last_link = link;
                ready_since = None;
                s.let_go();
                lights_due = true;
            }
            lights_due |= e.millis() < uptime;
            uptime = e.millis();
            if lights_due && e.host.idle() {
                // The answer isn't needed.
                e.host.set_lights(s.locks);
                lights_due = false;
            }
            match e.usb_info() {
                Some(_) => {
                    ready_since.get_or_insert(uptime);
                }
                None => ready_since = None,
            }
            let usb_ready = ready_since.is_some_and(|t| uptime >= t + SETTLED);
            let seen_now = Seen::of(&e, usb_ready);
            let was = Wire::from_code(wire.load(Ordering::Relaxed));
            // A power cut or a reset drops it off the bus, however briefly.
            let n = (e.power_cuts(), e.restarts());
            let dropped = n.0 != boots.0 || n.1 > boots.1;
            boots = n;
            let now = if dropped { None } else { reach(was, seen_now) };
            wire.store(Wire::code(now), Ordering::Relaxed);
            if now != was || last != Some(seen_now) {
                ctx.request_repaint();
            }
            last = Some(seen_now);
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
    pub fn with_memory(image: Vec<u8>, ctx: egui::Context) -> Self {
        Self::start(image, crate::paths::data_dir().join(MEMORY), ctx)
    }

    fn start(image: Vec<u8>, memory: PathBuf, ctx: egui::Context) -> Self {
        let mut e = Emu::new(image);
        if let Ok(saved) = std::fs::read(&memory) {
            e.restore(&saved);
        }
        e.set_time(clock());
        e.set_battery(80, true);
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
            wire: Arc::new(AtomicU8::new(Wire::code(Some(Wire::Usb)))),
            followed: Some(Some(Wire::Usb)),
            ctx,
            thread: None,
            memory,
            erasing: false,
            problems: Problems::default(),
            next_write: NextWrite::Normal,
            power_cuts: 0,
            picking: None,
            swallow: false,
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
        let (wire, ctx) = (self.wire.clone(), self.ctx.clone());
        self.thread = Some(std::thread::spawn(move || {
            run(&emu, &sent, &stop, &wire, &ctx, &memory);
        }));
    }

    /// How the app can reach it now.
    pub fn wire(&self) -> Option<Wire> {
        Wire::from_code(self.wire.load(Ordering::Relaxed))
    }

    /// Why the other tabs can't work on it just now.
    pub fn why_away(&self) -> &'static str {
        let e = self.emu.lock();
        if e.stopped().is_some() {
            "The firmware stopped. See the Emulator tab."
        } else if e.powered_off() {
            "Its battery is empty. Plug in the USB cable on the Emulator tab."
        } else if e.restarts() > 0 {
            "The firmware restarted itself. See the Emulator tab."
        } else {
            match e.link_mode() {
                0 if !e.cable_plugged() => "Its USB cable is out.",
                1 => "It is in Bluetooth mode, which has no settings, like a real one. Press Fn+T or Fn+R on it.",
                2 if e.asleep() => "It is asleep. Press a key on it.",
                2 => "It is in 2.4G mode and not linked.",
                _ => "Not connected.",
            }
        }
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

    /// What its screen shows now.
    pub fn texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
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
                ask = self.panels(ui, legends, layout, firmware);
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

    fn panels(
        &mut self,
        ui: &mut Ui,
        legends: LegendSet,
        layout: &LayoutDef,
        firmware: &mut Firmware,
    ) -> Option<Ask> {
        let mut ask = None;
        // Three side by side, or the settings under each other.
        if ui.available_width() >= 872.0 {
            theme::columns(ui, &[200.0, 320.0, 320.0], theme::GAP, |ui, i| {
                theme::panel(ui, |ui| match i {
                    0 => self.output(ui, legends),
                    1 => ask = self.controls(ui, firmware),
                    _ => self.problems(ui, layout, legends),
                });
            });
        } else {
            theme::columns(ui, &[200.0, 340.0], theme::GAP, |ui, i| {
                if i == 0 {
                    theme::panel(ui, |ui| self.output(ui, legends));
                } else {
                    theme::panel(ui, |ui| ask = self.controls(ui, firmware));
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.problems(ui, layout, legends));
                }
            });
        }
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
        let mut shown = self.pressed.clone();
        shown.extend(self.problems.stuck);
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
                selection: Some(&shown),
                click_lit: true,
                brush: true,
                lighting: true,
                screen,
                ..ShowOpts::default()
            },
        );
        let secondary = take_secondary(ui.ctx());
        let (hits, _) = take_brush(ui.ctx());
        self.swallow &= ui.input(|i| i.pointer.primary_down());
        if let (Some(pick), Some(k)) = (self.picking, hits.last().copied().or(secondary)) {
            let old = self.problems;
            match pick {
                Pick::Stuck => self.problems.stuck = Some(k),
                Pick::Chatter => self.problems.chatter = Some(k),
            }
            self.problems.apply(old, &mut self.emu.lock());
            self.picking = None;
            self.swallow = true;
        } else if !self.swallow {
            if let Some(k) = secondary {
                if !self.held.remove(&k) {
                    self.held.insert(k);
                }
            }
            if let Some(k) = hits.last() {
                self.last = Some((*k, Instant::now()));
            }
        }
        let mut now = self.held.clone();
        // A quick click still counts: the firmware waits for a key to settle.
        now.extend(
            self.last
                .filter(|(_, t)| t.elapsed() < SHORTEST)
                .map(|(k, _)| k),
        );
        self.press(now);
        match self.picking {
            None => theme::small(ui, "Click a key to press it. Right-click to keep it down."),
            Some(Pick::Stuck) => theme::small(ui, "Click the key that sticks."),
            Some(Pick::Chatter) => theme::small(ui, "Click the key that chatters."),
        };
        if !self.held.is_empty() {
            let mut names: Vec<_> = layout
                .keys
                .iter()
                .filter(|k| self.held.contains(&k.slot))
                .map(|k| key_name(layout, legends, k.slot))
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
        theme::row(ui, "Power", |ui| {
            let (state, more) = match e.stopped() {
                Some(f) => (format!("Stopped: {}", crash_text(f)), ""),
                None if e.powered_off() => {
                    ("Off, battery empty".into(), "Charging brings it back.")
                }
                None if e.asleep() => ("Asleep".into(), ""),
                None => ("On".into(), ""),
            };
            line(ui, &state);
            if !more.is_empty() {
                theme::small(ui, more);
            }
        });
        if let Some(last) = e.last_restart() {
            let n = e.restarts();
            let times = if n == 1 { "time" } else { "times" };
            let why = match (&last.fault, last.reason) {
                (Some(f), _) => crash_text(f),
                (None, ResetReason::Watchdog) => "watchdog".into(),
                (None, ResetReason::SystemReset) => "the firmware asked for it".into(),
            };
            ui.label(format!("Restarted itself {n} {times}: {why}"));
        }
        let missing = e.unmodeled();
        if !missing.is_empty() {
            ui.horizontal_wrapped(|ui| {
                let n = missing.len();
                theme::small(ui, &format!("Registers used that aren't emulated: {n}"));
                if theme::quiet(ui, "Copy list", true).clicked() {
                    let list: Vec<_> = missing
                        .iter()
                        .map(|a| {
                            let what = if a.write { "write" } else { "read" };
                            format!(
                                "0x{:08X} {what} 0x{:08X} at 0x{:08X}, {} times",
                                a.address, a.value, a.pc, a.count
                            )
                        })
                        .collect();
                    ui.ctx().copy_text(list.join("\n"));
                }
            });
        }
        theme::row(ui, "Mode", |ui| line(ui, &mode_text(&e)));
        let battery = e.battery();
        let mut plugged = e.cable_plugged();
        let mut level = f32::from(battery.percent);
        if theme::slider(ui, "Battery", &mut level, 0.0..=100.0, &|v| {
            format!("{v:.0}%")
        }) {
            e.set_battery(level.round() as u8, true);
        }
        if !e.powered_off() {
            theme::row(ui, "", |ui| {
                let ma = battery.milliamps.round() + 0.0;
                theme::small(ui, &format!("{:.2} V, {ma:.0} mA", battery.volts));
            });
        }
        theme::row(ui, "", |ui| {
            // Out: no power and no computer over it.
            if theme::check(ui, &mut plugged, "USB cable").changed() {
                if plugged {
                    e.plug_cable();
                } else {
                    e.unplug_cable();
                }
            }
        });
        drop(e);
        if self.erasing {
            ui.label("Erase everything stored on it?");
        }
        ui.horizontal(|ui| {
            if self.erasing {
                let sure = theme::danger(ui, "Erase", true).clicked();
                if sure {
                    let _ = std::fs::remove_file(&self.memory);
                    let _ = std::fs::remove_file(crate::worker::emulator_shadow_path());
                    self.restart(true);
                    // The saved copy it had open is gone too.
                    self.followed = None;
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
        ask
    }

    fn problems(&mut self, ui: &mut Ui, layout: &LayoutDef, legends: LegendSet) {
        let old = self.problems;
        let mut p = old;
        let mut e = self.emu.lock();
        // Back to normal once it has happened.
        let happened = match self.next_write {
            NextWrite::PowerCut => e.power_cuts() > self.power_cuts,
            _ => e.usb_faults_pending() == 0,
        };
        if happened {
            self.next_write = NextWrite::Normal;
        }
        let any = old.any() || self.picking.is_some() || self.next_write != NextWrite::Normal;
        theme::heading(ui, "Problems");
        theme::check(ui, &mut p.drain, "Battery drains");
        if p.drain {
            theme::row(ui, "Speed", |ui| {
                theme::segmented(ui, &mut p.speed, &[(1, "1x"), (60, "60x"), (600, "600x")]);
            });
        }
        let mut bounce = f32::from(p.bounce_ms);
        theme::slider(ui, "Key bounce", &mut bounce, 0.0..=20.0, &|v| {
            format!("{v:.0} ms")
        });
        p.bounce_ms = bounce.round() as u8;
        for (label, pick, key) in [
            ("Stuck key", Pick::Stuck, &mut p.stuck),
            ("Chattering key", Pick::Chatter, &mut p.chatter),
        ] {
            theme::row(ui, label, |ui| {
                ui.horizontal(|ui| {
                    if self.picking == Some(pick) {
                        if theme::quiet(ui, "Cancel", true).clicked() {
                            self.picking = None;
                        }
                    } else if let Some(k) = *key {
                        ui.label(key_name(layout, legends, k));
                        if theme::quiet(ui, "Remove", true).clicked() {
                            *key = None;
                        }
                    } else if theme::secondary(ui, "Pick key", true).clicked() {
                        self.picking = Some(pick);
                    }
                });
            });
        }
        theme::check(ui, &mut p.out_of_range, "Radio out of range");
        theme::check(ui, &mut p.never_links, "Radio never links");
        let mut loss = f32::from(p.loss);
        theme::slider(ui, "Radio loss", &mut loss, 0.0..=100.0, &|v| {
            format!("{v:.0}%")
        });
        p.loss = loss.round() as u8;
        let mut delay = f32::from(p.reply_ms);
        theme::slider(ui, "Radio delay", &mut delay, 0.0..=1000.0, &|v| {
            format!("{v:.0} ms")
        });
        p.reply_ms = delay.round() as u16;
        let mut next = self.next_write;
        theme::row(ui, "Next write", |ui| {
            theme::menu(ui, self.next_write.name(), true, |ui| {
                for (n, name) in NextWrite::ALL {
                    ui.selectable_value(&mut next, n, name);
                }
            });
        });
        if next != self.next_write {
            self.next_write = next;
            self.power_cuts = e.power_cuts();
            next.arm(&mut e);
        }
        if any && theme::quiet(ui, "Clear all", true).clicked() {
            p = Problems::default();
            self.picking = None;
            self.next_write = NextWrite::Normal;
            self.next_write.arm(&mut e);
        }
        if p != old {
            self.problems = p;
            p.apply(old, &mut e);
        }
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
            e.release_all();
            e.set_time(clock());
            // A problem waiting for the next write stays chosen.
            self.next_write.arm(&mut e);
            self.power_cuts = e.power_cuts();
            was
        };
        *self.sent.lock().unwrap_or_else(|p| p.into_inner()) = Sent {
            locks: 1,
            ..Sent::default()
        };
        self.held.clear();
        self.pressed.clear();
        self.picking = None;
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

fn key_name(layout: &LayoutDef, legends: LegendSet, slot: usize) -> String {
    layout
        .keys
        .iter()
        .find(|k| k.slot == slot)
        .map_or_else(|| "Knob".into(), |k| printed_legend(k, legends).label)
}

/// A value in a form row, level with its label.
fn line(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| ui.label(text));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(mode: u8, status: Status) -> Seen {
        Seen {
            mode,
            status,
            off: false,
            cable: true,
            usb_ready: true,
            booted: true,
            asleep: false,
        }
    }

    #[test]
    fn the_app_follows_the_keyboard() {
        let usb = Some(Wire::Usb);
        let dongle = Some(Wire::Dongle);
        assert_eq!(reach(usb, seen(2, Status::Connecting)), None);
        assert_eq!(reach(None, seen(2, Status::Linked)), dongle);
        // A lost link keeps the connection, so writes fail as they would.
        assert_eq!(reach(dongle, seen(2, Status::Lost)), dongle);
        assert_eq!(reach(None, seen(2, Status::Lost)), None);
        // Asleep it wouldn't answer; the app connects once a key wakes it.
        let asleep = Seen {
            asleep: true,
            ..seen(2, Status::Linked)
        };
        assert_eq!(reach(None, asleep), None);
        assert_eq!(reach(dongle, asleep), dongle);
        assert_eq!(reach(dongle, seen(1, Status::Linked)), None);
        assert_eq!(reach(dongle, seen(0, Status::Off)), usb);
        let unplugged = Seen {
            cable: false,
            ..seen(0, Status::Off)
        };
        assert_eq!(reach(usb, unplugged), None);
        let not_ready = Seen {
            usb_ready: false,
            ..seen(0, Status::Off)
        };
        assert_eq!(reach(None, not_ready), None);
        assert_eq!(reach(usb, not_ready), usb);
        let starting = Seen {
            booted: false,
            ..seen(0, Status::Off)
        };
        assert_eq!(reach(dongle, starting), dongle);
        let off = Seen {
            off: true,
            ..seen(2, Status::Linked)
        };
        assert_eq!(reach(dongle, off), None);
    }

    #[test]
    fn problems_are_off_to_begin_with() {
        let p = Problems::default();
        assert!(!p.drain && !p.out_of_range && !p.never_links);
        assert!(p.stuck.is_none() && p.chatter.is_none());
        assert_eq!((p.bounce_ms, p.loss, p.reply_ms), (0, 0, 0));
        assert!(!p.any());
        assert!(!Problems { speed: 600, ..p }.any());
        assert!(Problems { loss: 1, ..p }.any());
        assert!(NextWrite::default().fault().is_none());
    }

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
