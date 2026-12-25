//! The one thread that talks to the keyboard. The UI sends [`Cmd`]s and gets
//! [`Event`]s back, so the window never freezes on USB.
//!
//! Nothing here flashes firmware. Keymap writes only happen through
//! [`Cmd::Write`] and [`Cmd::ApplyProfile`].

use crate::config_file;
use crate::macros::rekey;
use crate::profiles::Profile;
use crate::screen::{self, Job};
use crate::{autoswitch, link};
use eframe::egui;
use nd75_protocol::commands::{op, read_keymap_op};
use nd75_protocol::keymap::{
    changed_slots, patch_slot, raw_layer_problems, read_slot_bytes, Layer9,
};
use nd75_protocol::macros::{decode_macros, encode_macros, MacroStep};
use nd75_protocol::perkey::{decode_perkey, LED_SLOTS};
use nd75_protocol::rgb::RgbState;
use nd75_protocol::settings_page::{damaged, debounce_preset, flags, sleep_preset, Flag};
use nd75_protocol::shadow::Shadow;
use nd75_protocol::tft::rgba_to_rgb565;
use nd75_protocol::{Layer, Nd75Device, Packet};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// A keyboard that has just started says 0 until it has measured, so the first
/// few of those are asked again before one is shown.
const EMPTY_TRIES: u8 = 4;
const DONGLE_EVERY: Duration = Duration::from_secs(15);
/// How often to check that the keyboard is still on the USB bus.
const WATCH_EVERY: Duration = Duration::from_secs(2);

pub enum Change {
    /// Set one slot to these 4 bytes, keeping every other byte.
    Slot { slot: usize, bytes: [u8; 4] },
    /// Set several slots, keeping every other byte.
    Slots(Vec<(usize, [u8; 4])>),
    /// Put a whole layer back (undo).
    Restore(Box<Layer9>),
}

/// Which tab asked for a keymap write, so the result goes back to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Keymap,
}

#[derive(Clone)]
pub enum Follow {
    Usb,
    Radio,
    /// The emulated keyboard again; `true` through its dongle.
    Emulator(nd75_emu::Emulator, bool),
}

pub enum Cmd {
    Connect {
        fake: bool,
    },
    /// Use an emulated keyboard over its cable.
    ConnectEmulator(nd75_emu::Emulator),
    /// Use an emulated keyboard through its emulated dongle.
    ConnectEmulatorRadio(nd75_emu::Emulator),
    /// The emulated keyboard can't be reached just now; it is still in use.
    EmulatorAway,
    /// Made by the worker itself: open the keyboard that has turned up, and
    /// say nothing if it doesn't answer.
    Follow(Follow),
    /// Link through the 2.4G dongle: writes go over the radio, reads come
    /// from the saved copy the USB sessions keep.
    ConnectRadio,
    Disconnect,
    ReadBoth,
    Write {
        source: Source,
        layer: Layer,
        /// The layer as the UI last read it; the write stops if the keyboard differs.
        expect: Box<Layer9>,
        change: Change,
    },
    SetRgb(RgbState),
    /// Read the keyboard's current lighting (read-only, 0x12).
    ReadRgb,
    /// Send RGB565 frames (tft.rs format) to the screen.
    Upload {
        rgb565: Vec<u8>,
        frame_delays: Vec<u8>,
    },
    Config {
        what: &'static str,
        payload: Packet,
    },
    /// Replace every macro on the keyboard and bring the keys that play them
    /// along.
    WriteMacros(Box<rekey::Job>),
    /// Read the macros back (read-only, 0x14).
    ReadMacros,
    /// The same, only to know what the keyboard holds.
    PeekMacros,
    /// Set the key debounce preset (1..=5): read, change that byte, write, read back.
    SetDebounce(u8),
    /// Set the sleep preset (0 = off, 1..=3): same steps, byte `[6]`.
    SetSleep(u8),
    /// Switch one settings-page flag (Windows lock, Fn latch, Alt+Tab/F4 block).
    SetFlag(Flag, bool),
    /// Read the per-key colour page.
    ReadPerKey,
    /// Change the listed per-key slots (read, patch, write, verify), then send
    /// the RGB state (per key, brightness).
    WritePerKey {
        changes: Vec<(usize, Option<[u8; 3]>)>,
        state: RgbState,
    },
    /// Keep the clock or weather on the screen up to date (None stops).
    Keep(Option<Job>),
    /// Read everything a profile holds (read-only).
    CaptureProfile,
    /// Put a profile on the keyboard, step by step; stops at the first error.
    ApplyProfile {
        profile: Box<Profile>,
        /// Sent by the automatic switching, not by the user.
        auto: bool,
    },
    /// One live frame (opcode 0x20): `(LED slot, RGB)`. Ignored unless live
    /// lighting was switched on in the UI ([`set_live_armed`]).
    LiveFrame(Vec<(usize, [u8; 3])>),
    /// Stop streaming (nothing more is sent; the keyboard reverts by itself).
    LiveStop,
    /// Let go of the keyboard and end the thread, after everything sent before.
    Quit,
}

impl Cmd {
    /// The user puts something on the keyboard.
    fn changes_the_keyboard(&self) -> bool {
        self.matters_at_quit() && !matches!(self, Self::Quit)
    }

    /// Whether it still has to happen when the app is quitting.
    fn matters_at_quit(&self) -> bool {
        matches!(
            self,
            Self::Write { .. }
                | Self::SetRgb(_)
                | Self::Config { .. }
                | Self::WriteMacros(_)
                | Self::SetDebounce(_)
                | Self::SetSleep(_)
                | Self::SetFlag(..)
                | Self::WritePerKey { .. }
                | Self::ApplyProfile { auto: false, .. }
                | Self::Quit
        )
    }
}

/// The app is quitting: writes are finished, everything else is dropped.
static QUITTING: AtomicBool = AtomicBool::new(false);

/// Drop what isn't a write (reads, pictures, live frames), so that a
/// [`Cmd::Quit`] is reached soon.
pub fn hurry() {
    set_live_armed(false);
    QUITTING.store(true, Ordering::SeqCst);
}

pub fn quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// Live lighting is off until the owner switches it on in the UI.
static LIVE_ARMED: AtomicBool = AtomicBool::new(false);
/// When a live frame was last accepted (or the stream started). Refused frames
/// are dropped, as the driver does, until nothing got through for this long.
static LIVE_PROGRESS: Mutex<Option<Instant>> = Mutex::new(None);
const LIVE_GIVE_UP: Duration = Duration::from_secs(3);

fn live_progress(now: Option<Instant>) {
    if let Ok(mut g) = LIVE_PROGRESS.lock() {
        *g = now;
    }
}

fn live_stalled() -> bool {
    LIVE_PROGRESS
        .lock()
        .ok()
        .and_then(|g| *g)
        .is_none_or(|t| t.elapsed() > LIVE_GIVE_UP)
}

pub fn set_live_armed(on: bool) {
    live_progress(on.then(Instant::now));
    LIVE_ARMED.store(on, Ordering::SeqCst);
}

/// Where the live engine thread sends frames, skipping a frame while the
/// worker still has a backlog.
#[derive(Clone)]
pub struct LiveSink {
    tx: Sender<Cmd>,
    pending: Arc<AtomicUsize>,
}

impl LiveSink {
    pub fn frame(&self, f: Vec<(usize, [u8; 3])>) {
        if self.pending.load(Ordering::SeqCst) < 3 {
            self.pending.fetch_add(1, Ordering::SeqCst);
            let _ = self.tx.send(Cmd::LiveFrame(f));
        }
    }
    pub fn stop(&self) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::LiveStop);
    }
}

static LIVE_SINK: Mutex<Option<LiveSink>> = Mutex::new(None);

/// The sink of the running worker.
pub fn live_sink() -> Option<LiveSink> {
    LIVE_SINK.lock().ok()?.clone()
}

pub struct Written {
    pub layer: Layer,
    pub before: Box<Layer9>,
    pub target: Box<Layer9>,
    pub after: Box<Layer9>,
}

/// A profile is on the keyboard.
#[derive(Debug)]
pub struct Applied {
    /// One line for the user.
    pub text: String,
    /// The macros the keyboard held before.
    pub macros_before: Vec<Vec<MacroStep>>,
}

pub enum Event {
    Connected {
        firmware: String,
        fake: bool,
        /// Linked through the 2.4G dongle.
        radio: bool,
    },
    ConnectFailed(String),
    Disconnected,
    /// Answer to `Cmd::EmulatorAway`.
    Away,
    /// The keyboard was unplugged; the worker reconnects by itself when it is back.
    Lost,
    Read(Result<(Box<Layer9>, Box<Layer9>), String>),
    Step(Source, &'static str),
    Wrote(Source, Result<Written, String>),
    /// A "Keep updated" upload gave way to a command.
    UploadStopped,
    /// Screen upload progress: chunks sent, total chunks.
    UploadProgress(usize, usize),
    /// Battery bucket 0..=5; None when the keyboard didn't answer.
    Battery(Option<u8>),
    /// Battery percent from the 2.4G dongle; None when there is no dongle or it didn't answer.
    Dongle(Option<u8>),
    /// Debounce preset read from the keyboard; `wrote` when it follows a write.
    Debounce {
        wrote: bool,
        result: Result<u8, String>,
    },
    /// Sleep preset read from the keyboard; `wrote` when it follows a write.
    Sleep {
        wrote: bool,
        result: Result<u8, String>,
    },
    /// Settings-page flags in `Flag::ALL` order; `wrote` when it follows a write.
    Flags {
        wrote: bool,
        result: Result<[bool; 4], String>,
    },
    /// The per-key colour page, as read.
    PerKey(Result<Box<Layer9>, String>),
    /// The keyboard's current lighting.
    Rgb(Result<RgbState, String>),
    Done {
        what: &'static str,
        result: Result<(), String>,
    },
    /// The macros as stored on the keyboard.
    MacrosRead(Result<Vec<Vec<MacroStep>>, String>),
    MacrosSeen(Vec<Vec<MacroStep>>),
    MacrosWritten(rekey::Outcome),
    /// The keyboard's setup, from `Cmd::CaptureProfile` (the name is empty).
    Captured(Result<Box<Profile>, String>),
    /// The result of `Cmd::ApplyProfile`, and the profile.
    Applied {
        result: Result<Applied, String>,
        profile: Box<Profile>,
        auto: bool,
    },
}

pub struct Worker {
    tx: Sender<Cmd>,
    /// Commands sent and not yet picked up; a background upload gives way to them.
    pending: Arc<AtomicUsize>,
    rx: Receiver<Event>,
    done: Arc<AtomicBool>,
}

#[derive(Clone)]
pub struct Handle {
    tx: Sender<Cmd>,
    pending: Arc<AtomicUsize>,
    done: Arc<AtomicBool>,
}

impl Handle {
    pub fn send(&self, cmd: Cmd) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(cmd);
    }

    /// The thread has ended; nothing is being written.
    pub fn done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }
}

/// Marks the thread as ended, also after a panic.
struct Ended(Arc<AtomicBool>);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (tx, cmd_rx) = channel::<Cmd>();
        let (ev_tx, rx) = channel::<Event>();
        let pending = Arc::new(AtomicUsize::new(0));
        let p = pending.clone();
        if let Ok(mut g) = LIVE_SINK.lock() {
            *g = Some(LiveSink {
                tx: tx.clone(),
                pending: pending.clone(),
            });
        }
        let done = Arc::new(AtomicBool::new(false));
        let ended = Ended(done.clone());
        thread::Builder::new()
            .name("nd75-usb".into())
            .spawn(move || {
                let _ended = ended;
                run(cmd_rx, ev_tx, ctx, p)
            })
            .expect("spawn USB thread");
        Self {
            tx,
            pending,
            rx,
            done,
        }
    }

    pub fn send(&self, cmd: Cmd) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(cmd);
    }

    /// A sender other threads can use (the window watcher).
    pub fn handle(&self) -> Handle {
        Handle {
            tx: self.tx.clone(),
            pending: self.pending.clone(),
            done: self.done.clone(),
        }
    }

    pub fn done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    pub fn poll(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }
}

fn run(rx: Receiver<Cmd>, tx: Sender<Event>, ctx: egui::Context, pending: Arc<AtomicUsize>) {
    let mut dev: Option<Nd75Device> = None;
    let emit = |e: Event| {
        let _ = tx.send(e);
        ctx.request_repaint();
    };

    let mut keep = Keeper::default();
    // When the battery is read next (only while connected).
    let mut battery_due: Option<Instant> = None;
    // Empty readings since connecting.
    let mut empty = 0;
    // The 2.4G dongle is read every DONGLE_EVERY, whether or not the keyboard is on USB.
    let mut dongle_due = Some(Instant::now());
    let mut dongle_seen = false;
    // An emulated keyboard is in use: no real dongle is opened then.
    let mut emulating = false;
    // When to look for the keyboard again.
    let mut watch_due: Option<Instant> = None;
    let mut watch = link::Watch::default();
    // The emulated keyboard that is to be connected, until it answers.
    let mut emu_wanted: Option<(nd75_emu::Emulator, bool)> = None;
    // Why the last try by itself failed, so it is said only once.
    let mut said = String::new();
    let mut slept = SleepWatch::new();
    // A write was cut off (cable pulled): the next device waits it out.
    let mut unsettled: Option<Instant> = None;
    loop {
        if slept.woke(Instant::now(), SystemTime::now()) {
            keep.woke();
        }
        let guarded_now = dev.as_ref().is_some_and(|d| d.live_guarded());
        // While live frames are going out, housekeeping that can block the
        // thread (dongle poll, USB scan, battery read) waits: a gap of more
        // than about 100 ms between frames lets the keyboard drop back to its
        // own effect, and the dongle poll alone can take 400 ms.
        let streaming = dev.as_ref().is_some_and(|d| d.live_active());
        let wait = [
            keep.wait().filter(|_| dev.is_some()).map(|d| {
                if guarded_now {
                    d.max(Duration::from_millis(250))
                } else {
                    d
                }
            }),
            battery_due
                .filter(|_| !streaming)
                .map(|t| t.saturating_duration_since(Instant::now())),
            dongle_due
                .filter(|_| !streaming)
                .map(|t| t.saturating_duration_since(Instant::now())),
            watch_due
                .filter(|_| !streaming)
                .map(|t| t.saturating_duration_since(Instant::now())),
            dev.as_ref()
                .is_some_and(|d| d.live_active())
                .then_some(Duration::from_millis(250)),
        ]
        .into_iter()
        .flatten()
        .min();
        let cmd = match wait {
            None => match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            },
            Some(d) => match rx.recv_timeout(d) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
        };
        if cmd.is_some() {
            pending.fetch_sub(1, Ordering::SeqCst);
        }
        if matches!(cmd, Some(Cmd::Quit)) {
            break;
        }
        let mut cmd = cmd.filter(|c| !quitting() || c.matters_at_quit());
        let streaming = dev.as_ref().is_some_and(|d| d.live_active());
        if !streaming && cmd.is_none() && watch_due.is_some_and(|t| Instant::now() >= t) {
            watch_due = Some(Instant::now() + WATCH_EVERY);
            let next = match &emu_wanted {
                Some((e, radio)) => dev.is_none().then(|| Follow::Emulator(e.clone(), *radio)),
                None => match watch.look(link::bus()) {
                    Some(link::Do::Lost) => {
                        unsettled = dev.as_ref().and_then(|d| d.unsettled()).or(unsettled);
                        dev = None;
                        battery_due = None;
                        said.clear();
                        emit(Event::Lost);
                        None
                    }
                    // A keyboard still waiting for the rest of a write must
                    // be left alone.
                    _ if dev.as_ref().is_some_and(|d| d.recovering()) => None,
                    Some(link::Do::Usb) => Some(Follow::Usb),
                    Some(link::Do::Radio) => Some(Follow::Radio),
                    None => None,
                },
            };
            cmd = next.map(Cmd::Follow);
        }
        if let Some(Cmd::ApplyProfile { auto: true, .. }) = &cmd {
            // Never to the emulated keyboard, and only to one that takes
            // writes now; the switching tries again.
            let ready = !emulating
                && dev
                    .as_ref()
                    .is_some_and(|d| !d.live_guarded() && !d.recovering());
            if !ready {
                autoswitch::feed(autoswitch::Feed::Later);
                cmd = None;
            }
        }
        if let Some(cmd) = cmd {
            let mut connecting = matches!(
                cmd,
                Cmd::Connect { .. }
                    | Cmd::ConnectRadio
                    | Cmd::ConnectEmulator(_)
                    | Cmd::ConnectEmulatorRadio(_)
            );
            let by_hand = cmd.changes_the_keyboard() && !emulating;
            let was_emulating = emulating;
            match &cmd {
                Cmd::ConnectEmulator(_) | Cmd::ConnectEmulatorRadio(_) | Cmd::EmulatorAway => {
                    emulating = true;
                }
                Cmd::Connect { .. } | Cmd::ConnectRadio | Cmd::Disconnect => emulating = false,
                _ => {}
            }
            // What one kind of keyboard is kept showing never goes to the other.
            if emulating != was_emulating {
                keep.set(None);
            }
            // What is on the bus before opening, so a replug meanwhile counts.
            let mut before = link::Bus::default();
            match &cmd {
                Cmd::Connect { fake: false } | Cmd::ConnectRadio => {
                    emu_wanted = None;
                    said.clear();
                    before = link::bus();
                }
                // The USB presence watch doesn't apply to these.
                Cmd::Connect { fake: true } | Cmd::EmulatorAway | Cmd::Disconnect => {
                    emu_wanted = None;
                    watch.stop();
                }
                Cmd::ConnectEmulator(e) => {
                    emu_wanted = Some((e.clone(), false));
                    watch.stop();
                }
                Cmd::ConnectEmulatorRadio(e) => {
                    emu_wanted = Some((e.clone(), true));
                    watch.stop();
                }
                _ => {}
            }
            let real = matches!(cmd, Cmd::Connect { fake: false } | Cmd::ConnectRadio);
            match cmd {
                Cmd::Follow(to) => {
                    let over = match to {
                        Follow::Usb => Some(link::On::Usb),
                        Follow::Radio => Some(link::On::Radio),
                        Follow::Emulator(..) => None,
                    };
                    before = link::bus();
                    connecting = follow(to, &mut dev, &mut keep, &mut unsettled, &emit, &mut said);
                    if let Some(on) = over.filter(|_| connecting) {
                        watch.now_on(on, before);
                    }
                }
                cmd => handle(cmd, &mut dev, &mut keep, &mut unsettled, &emit),
            }
            if real {
                let on = match &dev {
                    None => link::On::Nothing,
                    Some(d) if d.is_radio() => link::On::Radio,
                    Some(_) => link::On::Usb,
                };
                watch.now_on(on, before);
            }
            watch_due = (watch.active() || emu_wanted.is_some())
                .then(|| watch_due.unwrap_or_else(|| Instant::now() + WATCH_EVERY));
            if connecting && dev.is_some() {
                keep.forget_sent();
                if !emulating {
                    autoswitch::feed(autoswitch::Feed::Reconnected);
                }
            } else if by_hand {
                autoswitch::feed(autoswitch::Feed::ByHand);
            }
            if let Some(d) = dev.as_mut() {
                d.close_if_open();
            }
            match (&mut dev, connecting) {
                (None, _) => battery_due = None,
                (Some(d), true) => {
                    let page = read_settings_retry(d);
                    emit(Event::Debounce {
                        wrote: false,
                        result: page.clone().map(|p| debounce_preset(&p)),
                    });
                    emit(Event::Sleep {
                        wrote: false,
                        result: page.clone().map(|p| sleep_preset(&p)),
                    });
                    emit(Event::Flags {
                        wrote: false,
                        result: page.clone().map(|p| flags(&p)),
                    });
                    if page.is_ok_and(|p| damaged(&p)) {
                        emit(Event::Debounce {
                            wrote: false,
                            result: Err("The keyboard's settings are damaged: a write was cut off. Pick a debounce to write them again.".into()),
                        });
                    }
                    if d.is_radio() {
                        // The dongle poll below reports the percent instead.
                        battery_due = None;
                        dongle_due = Some(Instant::now());
                    } else {
                        battery_due = Some(Instant::now());
                        empty = 0;
                    }
                }
                _ => {}
            }
        }
        if let Some(d) = dev.as_mut() {
            if d.live_tick() {
                emit(Event::Done {
                    what: "live",
                    result: Err("Frames stopped".into()),
                });
            }
        }
        // Config writes (the screen clock) wait out the live guard.
        if !dev.as_ref().is_some_and(|d| d.live_guarded()) {
            keep.run(dev.as_mut(), &emit, &|| pending.load(Ordering::SeqCst) > 0);
        }
        if let Some(d) = dev.as_mut() {
            d.close_if_open();
        }
        let streaming = dev.as_ref().is_some_and(|d| d.live_active());
        if !streaming && dongle_due.is_some_and(|t| Instant::now() >= t) {
            dongle_due = Some(Instant::now() + DONGLE_EVERY);
            // Over 2.4G ask through the open link, so the poll never
            // interleaves with a page write from a second handle.
            let read = match dev.as_mut().filter(|d| d.is_radio()) {
                Some(d) => d.radio_battery_percent(),
                None if emulating => Err(nd75_protocol::Error::NotFound),
                None => nd75_protocol::dongle::Dongle::open().and_then(|mut g| g.battery_percent()),
            };
            match read {
                Ok(p) => {
                    dongle_seen = true;
                    emit(Event::Dongle(p));
                }
                Err(_) if dongle_seen => {
                    dongle_seen = false;
                    emit(Event::Dongle(None));
                }
                Err(_) => {}
            }
        }
        if let (Some(d), Some(t)) = (dev.as_mut(), battery_due) {
            if !streaming && Instant::now() >= t {
                battery_due = Some(if d.recovering() {
                    Instant::now() + Duration::from_secs(5)
                } else {
                    let level = d.battery_level().unwrap_or(None);
                    if level == Some(0) && empty < EMPTY_TRIES {
                        empty += 1;
                        Instant::now() + Duration::from_secs(5)
                    } else {
                        empty = EMPTY_TRIES;
                        emit(Event::Battery(level));
                        Instant::now() + BATTERY_EVERY
                    }
                });
            }
        }
    }
}

/// A wall clock that ran much further than the steady one: the PC slept.
struct SleepWatch(Instant, SystemTime);

impl SleepWatch {
    fn new() -> Self {
        Self(Instant::now(), SystemTime::now())
    }

    fn woke(&mut self, now: Instant, wall: SystemTime) -> bool {
        let steady = now.saturating_duration_since(self.0);
        let passed = wall.duration_since(self.1).unwrap_or_default();
        *self = Self(now, wall);
        passed > steady + Duration::from_secs(30)
    }
}

/// The first settings read after connecting (or after a replug) can go
/// unanswered while the keyboard is still starting up, so try a few times.
fn read_settings_retry(d: &mut Nd75Device) -> Result<nd75_protocol::Packet, String> {
    let mut last = String::new();
    // Over 2.4G this is the saved copy: no point asking again. A USB read
    // already tries twice, with a pause.
    let tries = if d.is_radio() { 1 } else { 2 };
    for attempt in 0..tries {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(600));
        }
        match d.read_settings_page() {
            Ok(p) => return Ok(p),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

fn handle(
    cmd: Cmd,
    dev: &mut Option<Nd75Device>,
    keep: &mut Keeper,
    unsettled: &mut Option<Instant>,
    emit: &dyn Fn(Event),
) {
    {
        if let Some(t) = dev.as_ref().and_then(|d| d.unsettled()) {
            *unsettled = Some(t);
        }
        match cmd {
            // Handled by `follow`.
            Cmd::Follow(_) => {}
            Cmd::Connect { fake } => {
                *dev = None;
                keep.forget_sent();
                match open(fake) {
                    Ok(mut d) => {
                        d.set_unsettled(unsettled.take());
                        connected(d, fake, dev, emit)
                    }
                    Err(e) => emit(Event::ConnectFailed(e)),
                }
            }
            // Its own saved copy for 2.4G, never the real keyboard's.
            Cmd::ConnectEmulator(e) => {
                *dev = None;
                keep.forget_sent();
                let (control, screen) = e.open();
                let mut d = Nd75Device::new(control, Some(screen));
                d.set_shadow(Shadow::load(emulator_shadow_path()));
                connected(d, false, dev, emit);
            }
            Cmd::ConnectEmulatorRadio(e) => {
                *dev = None;
                keep.forget_sent();
                let g = nd75_protocol::dongle::Dongle::over(e.open_dongle());
                let d = Nd75Device::new_radio(g, Shadow::load(emulator_shadow_path()));
                // Just after linking the first frame can go unanswered.
                connected_radio(d, 3, dev, emit);
            }
            Cmd::EmulatorAway => {
                *dev = None;
                keep.forget_sent();
                emit(Event::Away);
            }
            Cmd::ConnectRadio => {
                *dev = None;
                keep.forget_sent();
                match open_radio() {
                    Ok(d) => connected_radio(d, 1, dev, emit),
                    Err(e) => emit(Event::ConnectFailed(e)),
                }
            }
            Cmd::Keep(job) => keep.set(job),
            Cmd::LiveFrame(f) => {
                if !LIVE_ARMED.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(d) = dev.as_mut() {
                    match d.live_frame(&f) {
                        Ok(true) => live_progress(Some(Instant::now())),
                        Ok(false) => {}
                        // A refused begin started nothing: drop that frame and
                        // carry on, like the driver, unless nothing gets through.
                        Err(_) if d.live_refused() && !live_stalled() => {}
                        Err(e) => {
                            d.live_stop();
                            // Stop sending: the keyboard needs about 2 s of quiet
                            // after a failed frame, and nothing retries by itself.
                            set_live_armed(false);
                            emit(Event::Done {
                                what: "live",
                                result: Err(e.to_string()),
                            });
                        }
                    }
                }
            }
            Cmd::LiveStop => {
                if let Some(d) = dev.as_mut() {
                    d.live_stop();
                }
            }
            Cmd::Disconnect => {
                *dev = None;
                keep.set(None);
                emit(Event::Disconnected);
            }
            Cmd::ReadBoth => {
                let Some(d) = dev.as_mut() else {
                    emit(Event::Read(Err("Not connected".into())));
                    return;
                };
                let r = (|| {
                    let base = d.read_keymap_raw(Layer::Base)?;
                    let fn_layer = d.read_keymap_raw(Layer::Fn)?;
                    Ok::<_, nd75_protocol::Error>((Box::new(base), Box::new(fn_layer)))
                })();
                emit(Event::Read(r.map_err(|e| e.to_string())));
            }
            Cmd::Write {
                source,
                layer,
                expect,
                change,
            } => {
                let Some(d) = dev.as_mut() else {
                    emit(Event::Wrote(source, Err("Not connected".into())));
                    return;
                };
                let r = write(d, layer, &expect, change, &|step| {
                    emit(Event::Step(source, step))
                });
                emit(Event::Wrote(source, r));
            }
            Cmd::Upload {
                rgb565,
                frame_delays,
            } => {
                let result = match dev.as_mut() {
                    Some(d) => d
                        .upload_image_cancel(
                            &rgb565,
                            &frame_delays,
                            &mut |sent, total| emit(Event::UploadProgress(sent, total)),
                            &quitting,
                        )
                        .map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Done {
                    what: "screen",
                    result,
                });
            }
            Cmd::SetRgb(state) => {
                let result = match dev.as_mut() {
                    Some(d) => d.set_rgb_state(&state).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Done {
                    what: "lighting",
                    result,
                });
            }
            Cmd::ReadRgb => {
                let result = match dev.as_mut() {
                    Some(d) => d.read_rgb_state().map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Rgb(result));
            }
            Cmd::Config { what, payload } => {
                let result = match dev.as_mut() {
                    Some(d) => d.write_config(&payload).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Done { what, result });
            }
            Cmd::SetDebounce(preset) => {
                let result = match dev.as_mut() {
                    Some(d) => d.set_debounce(preset).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Debounce {
                    wrote: true,
                    result,
                });
            }
            Cmd::SetFlag(flag, on) => {
                let result = match dev.as_mut() {
                    Some(d) => d.set_flag(flag, on).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Flags {
                    wrote: true,
                    result,
                });
            }
            Cmd::SetSleep(preset) => {
                let result = match dev.as_mut() {
                    Some(d) => d.set_sleep(preset).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Sleep {
                    wrote: true,
                    result,
                });
            }
            Cmd::ReadPerKey => {
                let result = match dev.as_mut() {
                    Some(d) => d.read_perkey().map(Box::new).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::PerKey(result));
            }
            Cmd::WritePerKey { changes, state } => {
                let result = match dev.as_mut() {
                    Some(d) => d
                        .set_perkey(&changes)
                        .and_then(|_| d.set_rgb_state(&state))
                        .map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Done {
                    what: "lighting",
                    result,
                });
            }
            Cmd::ReadMacros => {
                let result = match dev.as_mut() {
                    Some(d) => d
                        .read_macros()
                        .map_err(|e| e.to_string())
                        .and_then(|p| decode_macros(&p).map_err(|e| e.to_string())),
                    None => Err("Not connected".into()),
                };
                emit(Event::MacrosRead(result));
            }
            Cmd::PeekMacros => {
                let held = dev
                    .as_mut()
                    .and_then(|d| d.read_macros().ok())
                    .and_then(|p| decode_macros(&p).ok());
                if let Some(steps) = held {
                    emit(Event::MacrosSeen(steps));
                }
            }
            Cmd::CaptureProfile => {
                let r = match dev.as_mut() {
                    Some(d) => capture_profile(d).map(Box::new),
                    None => Err("Not connected".into()),
                };
                emit(Event::Captured(r));
            }
            Cmd::ApplyProfile { profile, auto } => {
                let result = match dev.as_mut() {
                    Some(d) => apply_profile(d, &profile, &config_file::auto_backup),
                    None => Err("Not connected".into()),
                };
                if auto {
                    autoswitch::feed(match result {
                        Ok(_) => autoswitch::Feed::Applied,
                        Err(_) => autoswitch::Feed::Failed,
                    });
                }
                emit(Event::Applied {
                    result,
                    profile,
                    auto,
                });
            }
            // Ends the loop before it gets here.
            Cmd::Quit => {}
            Cmd::WriteMacros(job) => {
                let out = match dev.as_mut() {
                    Some(d) => rekey::write(d, &job, &config_file::auto_backup),
                    None => rekey::Outcome {
                        error: Some("Not connected".into()),
                        ..Default::default()
                    },
                };
                emit(Event::MacrosWritten(out));
            }
        }
    }
}

type Fetched = Result<screen::Remote, String>;

/// "Keep it up to date", run here rather than in the window so it keeps
/// going when the window isn't drawn (hidden on another workspace).
#[derive(Default)]
struct Keeper {
    job: Option<Job>,
    due: Option<Instant>,
    live: screen::Live,
    /// Fetched weather or price, and when.
    remote: Option<(screen::Remote, Instant)>,
    fetching: Option<Receiver<Fetched>>,
    /// The last picture the keyboard got, to skip sending the same again.
    last: Option<Vec<u8>>,
}

impl Keeper {
    fn set(&mut self, job: Option<Job>) {
        if job == self.job {
            return;
        }
        let same = matches!((&job, &self.job), (Some(a), Some(b)) if a.same_source(b));
        if !same {
            self.remote = None;
            self.fetching = None;
            self.live = screen::Live::new();
        }
        self.last = None;
        self.due = job.as_ref().map(|_| Instant::now());
        self.job = job;
    }

    /// The keyboard may have been replugged: send the next picture even if
    /// it equals the last, and at once.
    fn forget_sent(&mut self) {
        self.last = None;
        if self.job.is_some() {
            self.due = Some(Instant::now());
        }
    }

    /// The PC slept: what was fetched is old and the picture is behind.
    fn woke(&mut self) {
        self.remote = None;
        self.forget_sent();
    }

    /// How long to wait for a command before running again; None = no job.
    fn wait(&self) -> Option<Duration> {
        self.job.as_ref()?;
        if self.fetching.is_some() {
            return Some(Duration::from_millis(300));
        }
        Some(self.due?.saturating_duration_since(Instant::now()))
    }

    fn run(&mut self, dev: Option<&mut Nd75Device>, emit: &dyn Fn(Event), busy: &dyn Fn() -> bool) {
        let Some(job) = self.job.clone() else { return };
        // Without a keyboard the job waits for one.
        let Some(d) = dev else { return };
        if let Some(rx) = &self.fetching {
            match rx.try_recv() {
                Ok(Ok(r)) => {
                    self.fetching = None;
                    self.remote = Some((r, Instant::now()));
                }
                Ok(Err(e)) => {
                    self.fetching = None;
                    self.due = Some(Instant::now() + Duration::from_secs(60));
                    emit(Event::Done {
                        what: "screen",
                        result: Err(e),
                    });
                    return;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.fetching = None,
            }
        }
        if self.due.is_none_or(|d| Instant::now() < d) {
            return;
        }
        let frames = if screen::is_remote(&job) {
            let fresh = self
                .remote
                .as_ref()
                .filter(|(_, at)| at.elapsed() < job.ttl());
            match fresh {
                Some((r, _)) => screen::job_frames(&mut self.live, &job, Some(r)),
                None => {
                    let known = match &self.remote {
                        Some((screen::Remote::Weather(_, p), _)) => Some(p.clone()),
                        _ => None,
                    };
                    let (tx, rx) = channel();
                    let j = job.clone();
                    thread::spawn(move || {
                        let _ = tx.send(screen::fetch_remote(&j, known));
                    });
                    self.fetching = Some(rx);
                    return;
                }
            }
        } else {
            screen::job_frames(&mut self.live, &job, None)
        };
        let Some(frames) = frames else { return };
        if self.last.as_ref() == Some(&frames.rgba) {
            self.due = Some(Instant::now() + job.next_wait(true));
            return;
        }
        let result = d
            .upload_image_cancel(
                &rgba_to_rgb565(&frames.rgba),
                &frames.delays,
                &mut |sent, total| emit(Event::UploadProgress(sent, total)),
                busy,
            )
            .map_err(|e| e.to_string());
        if result.is_err() && busy() {
            // Gave way to a command; try again right after it.
            emit(Event::UploadStopped);
            self.due = Some(Instant::now() + Duration::from_secs(1));
            return;
        }
        let ok = result.is_ok();
        self.last = ok.then_some(frames.rgba);
        emit(Event::Done {
            what: "screen",
            result,
        });
        self.due = Some(Instant::now() + job.next_wait(ok));
    }
}

/// The keyboard turned up by itself: open it. What is connected stays unless
/// this one answers. True when it did.
fn follow(
    to: Follow,
    dev: &mut Option<Nd75Device>,
    keep: &mut Keeper,
    unsettled: &mut Option<Instant>,
    emit: &dyn Fn(Event),
    said: &mut String,
) -> bool {
    let mut found = None;
    let why = Mutex::new(None);
    let report = |e: Event| match e {
        Event::ConnectFailed(m) => *why.lock().unwrap_or_else(|p| p.into_inner()) = Some(m),
        e => emit(e),
    };
    let quiet = matches!(to, Follow::Radio);
    match to {
        Follow::Usb => match open(false) {
            Ok(mut d) => {
                d.set_unsettled(unsettled.take());
                connected(d, false, &mut found, &report)
            }
            Err(e) => report(Event::ConnectFailed(e)),
        },
        Follow::Radio => {
            if let Ok(d) = open_radio() {
                connected_radio(d, 1, &mut found, &report);
            }
        }
        Follow::Emulator(e, false) => handle(
            Cmd::ConnectEmulator(e),
            &mut found,
            keep,
            unsettled,
            &report,
        ),
        Follow::Emulator(e, true) => handle(
            Cmd::ConnectEmulatorRadio(e),
            &mut found,
            keep,
            unsettled,
            &report,
        ),
    }
    if found.is_some() {
        *dev = found;
        said.clear();
        return true;
    }
    // Something that is there but can't be opened is worth saying, once.
    let why = why.into_inner().unwrap_or_else(|p| p.into_inner());
    if let Some(why) = why.filter(|w| !quiet && dev.is_none() && w != said) {
        said.clone_from(&why);
        emit(Event::ConnectFailed(why));
    }
    false
}

/// Keeps a device that answers.
fn connected(mut d: Nd75Device, fake: bool, dev: &mut Option<Nd75Device>, emit: &dyn Fn(Event)) {
    match d.firmware_version() {
        Ok(info) => {
            *dev = Some(d);
            emit(Event::Connected {
                firmware: info.version,
                fake,
                radio: false,
            });
        }
        Err(e) => emit(Event::ConnectFailed(e.to_string())),
    }
}

/// Keeps a device behind a dongle that answers.
fn connected_radio(
    mut d: Nd75Device,
    tries: usize,
    dev: &mut Option<Nd75Device>,
    emit: &dyn Fn(Event),
) {
    let mut answer = d.firmware_version();
    for _ in 1..tries {
        if answer.is_ok() {
            break;
        }
        answer = d.firmware_version();
    }
    match answer {
        Ok(info) => {
            *dev = Some(d);
            emit(Event::Connected {
                firmware: info.version,
                fake: false,
                radio: true,
            });
        }
        Err(nd75_protocol::Error::Timeout(_)) => emit(Event::ConnectFailed(
            "The dongle didn't answer. Switch the keyboard to 2.4G with Fn+R and wake it with a key press.".into(),
        )),
        Err(e) => emit(Event::ConnectFailed(e.to_string())),
    }
}

fn open(fake: bool) -> Result<Nd75Device, String> {
    if fake {
        let (control, screen, _state) = nd75_protocol::fake::FakeNd75::with_live();
        return Ok(Nd75Device::new(control, Some(screen)));
    }
    let (control, screen) = nd75_protocol::hid::open_nd75().map_err(|e| e.to_string())?;
    let mut d = Nd75Device::new(control, screen);
    d.set_shadow(Shadow::load(shadow_path()));
    Ok(d)
}

/// The saved copy of the keyboard's pages, read over 2.4G.
pub fn shadow_path() -> std::path::PathBuf {
    crate::paths::data_dir().join("radio_shadow.bin")
}

/// The same for the emulated keyboard.
pub fn emulator_shadow_path() -> std::path::PathBuf {
    crate::paths::data_dir().join("emulator_shadow.bin")
}

fn open_radio() -> Result<Nd75Device, String> {
    use nd75_protocol::dongle::Dongle;
    let g = Dongle::open().map_err(|e| match e {
        nd75_protocol::Error::Permission => {
            "No permission to open the dongle. Install the udev rule below, then replug it."
                .to_string()
        }
        nd75_protocol::Error::NotFound => "2.4G dongle not found. Is it plugged in?".to_string(),
        e => e.to_string(),
    })?;
    Ok(Nd75Device::new_radio(g, Shadow::load(shadow_path())))
}

/// Re-read, check nothing moved since the UI's read, patch, write, read back.
pub(crate) fn write(
    d: &mut Nd75Device,
    layer: Layer,
    expect: &Layer9,
    change: Change,
    step: &dyn Fn(&'static str),
) -> Result<Written, String> {
    let e = |e: nd75_protocol::Error| e.to_string();
    step("Reading the layer again");
    let fresh = d.read_keymap_raw(layer).map_err(e)?;
    if !changed_slots(expect, &fresh).is_empty() {
        return Err(
            "The keyboard changed since your last read. Nothing was written, try again.".into(),
        );
    }
    // A whole good layer may replace a damaged one; nothing of it is kept.
    let problems = raw_layer_problems(&fresh);
    if !problems.is_empty() && !matches!(change, Change::Restore(_)) {
        return Err(format!(
            "Not writing: the layer read back looks wrong ({}).",
            problems.join("; ")
        ));
    }
    let slots: Vec<usize> = match &change {
        Change::Slot { slot, .. } => vec![*slot],
        Change::Slots(list) => list.iter().map(|(s, _)| *s).collect(),
        Change::Restore(_) => vec![],
    };
    if slots.iter().any(|s| *s >= 143) {
        return Err("Not writing: that key can't be changed.".into());
    }
    if let Change::Restore(t) = &change {
        let problems = raw_layer_problems(&t[..]);
        if !problems.is_empty() {
            return Err(format!(
                "Not writing: the saved layer looks wrong ({}).",
                problems.join("; ")
            ));
        }
    }
    let target = match change {
        Change::Slot { slot, bytes } => patch_slot(&fresh, slot, bytes),
        Change::Slots(list) => list
            .into_iter()
            .fold(fresh, |acc, (slot, bytes)| patch_slot(&acc, slot, bytes)),
        Change::Restore(before) => *before,
    };
    step("Writing");
    // It reads the layer back itself and writes again until it matches.
    let after = d.write_keymap_raw(layer, &target).map_err(e)?;
    Ok(Written {
        layer,
        before: Box::new(fresh),
        target: Box::new(target),
        after: Box::new(after),
    })
}

fn perkey_map(page: &Layer9) -> BTreeMap<usize, [u8; 3]> {
    decode_perkey(page)
        .into_iter()
        .enumerate()
        .filter(|(s, _)| LED_SLOTS.contains(s))
        .filter_map(|(s, c)| Some((s, c?)))
        .filter(|(_, c)| *c != [0, 0, 0])
        .collect()
}

/// Everything a profile holds, read from the keyboard.
pub(crate) fn capture_profile(d: &mut Nd75Device) -> Result<Profile, String> {
    let e = |e: nd75_protocol::Error| e.to_string();
    let base = d.read_keymap_raw(Layer::Base).map_err(e)?;
    let fn_layer = d.read_keymap_raw(Layer::Fn).map_err(e)?;
    let rgb = d.read_rgb_state().map_err(e)?;
    let perkey = perkey_map(&d.read_perkey().map_err(e)?);
    let packets = d.read_macros().map_err(e)?;
    let steps = decode_macros(&packets).map_err(|x| x.to_string())?;
    let page = d.read_settings_page().map_err(e)?;
    let macros = crate::macros::named_from_read(&[], steps);
    Ok(Profile {
        name: String::new(),
        base,
        fn_layer,
        rgb,
        perkey,
        macros,
        debounce: debounce_preset(&page),
        sleep: sleep_preset(&page),
        flags: flags(&page),
    })
}

/// Puts `p` on the keyboard: macros, keymap (backed up first), lighting, then
/// the settings. Only what differs is written, and the first error stops it.
pub(crate) fn apply_profile(
    d: &mut Nd75Device,
    p: &Profile,
    backup: &dyn Fn(&Layer9, &Layer9) -> std::io::Result<std::path::PathBuf>,
) -> Result<Applied, String> {
    let e = |e: nd75_protocol::Error| e.to_string();
    let fail = |what: &str, m: String| format!("{}: {what} failed. {m}", p.name);
    let mut changes = 0usize;

    let steps: Vec<Vec<MacroStep>> = p.macros.iter().map(|m| m.steps.clone()).collect();
    // A damaged macro area can't be decoded: write over it.
    let held = d.read_macros().map_err(e).map_err(|m| fail("macros", m))?;
    let held = decode_macros(&held);
    let damaged = held.is_err();
    let macros_before = held.unwrap_or_default();
    let mut cur_base = d
        .read_keymap_raw(Layer::Base)
        .map_err(e)
        .map_err(|m| fail("keymap", m))?;
    let mut cur_fn = d
        .read_keymap_raw(Layer::Fn)
        .map_err(e)
        .map_err(|m| fail("keymap", m))?;
    let doubt = |d: &Nd75Device| d.doubtful(op::READ_KEYMAP_L0) || d.doubtful(op::READ_KEYMAP_L1);
    // A damaged layer is not worth keeping, and would push out good copies.
    let whole = |l: &Layer9| raw_layer_problems(l).is_empty();
    if (cur_base != p.base || cur_fn != p.fn_layer || doubt(d))
        && whole(&cur_base)
        && whole(&cur_fn)
    {
        backup(&cur_base, &cur_fn).map_err(|x| fail("keymap backup", x.to_string()))?;
    }
    if damaged || macros_before != steps || d.doubtful(op::READ_MACROS) {
        let packets = encode_macros(&steps).map_err(|x| fail("macros", x.to_string()))?;
        // A key whose macro number is about to mean another macro is cleared
        // first, so that it never plays the wrong one if this stops halfway.
        for (layer, cur, target) in [
            (Layer::Base, &mut cur_base, &p.base),
            (Layer::Fn, &mut cur_fn, &p.fn_layer),
        ] {
            let stale: Vec<_> = (0..143)
                .filter(|s| {
                    let k = read_slot_bytes(cur, *s);
                    let n = usize::from(k[1]);
                    k[0] == 6
                        && k != read_slot_bytes(target, *s)
                        && macros_before.get(n) != steps.get(n)
                })
                .map(|s| (s, [0; 4]))
                .collect();
            // A damaged one is replaced whole below.
            if !stale.is_empty() && whole(cur) {
                let w = write(d, layer, cur, Change::Slots(stale), &|_| {})
                    .map_err(|m| fail("keymap", m))?;
                *cur = *w.after;
            }
        }
        d.write_macros(&packets)
            .map_err(e)
            .map_err(|m| fail("macros", m))?;
        changes += 1;
    }

    if cur_base != p.base || cur_fn != p.fn_layer || doubt(d) {
        for (layer, cur, target) in [
            (Layer::Base, &cur_base, &p.base),
            (Layer::Fn, &cur_fn, &p.fn_layer),
        ] {
            if cur != target || d.doubtful(read_keymap_op(layer)) {
                let w = write(d, layer, cur, Change::Restore(Box::new(*target)), &|_| {})
                    .map_err(|m| fail("keymap", m))?;
                let wrong = changed_slots(&w.target, &w.after).len();
                if wrong > 0 {
                    let keys = if wrong == 1 { "key" } else { "keys" };
                    return Err(fail("keymap", format!("{wrong} {keys} read back wrong.")));
                }
                changes += 1;
            }
        }
    }

    let page = d
        .read_perkey()
        .map_err(e)
        .map_err(|m| fail("lighting", m))?;
    if perkey_map(&page) != p.perkey || d.doubtful(op::READ_PERKEY) {
        let list: Vec<_> = LED_SLOTS
            .iter()
            .map(|s| (*s, p.perkey.get(s).copied()))
            .collect();
        d.set_perkey(&list)
            .map_err(e)
            .map_err(|m| fail("lighting", m))?;
        d.set_rgb_state(&p.rgb)
            .map_err(e)
            .map_err(|m| fail("lighting", m))?;
        changes += 1;
    } else if d.read_rgb_state().ok() != Some(p.rgb) || d.doubtful(op::READ_RGB_STATE) {
        d.set_rgb_state(&p.rgb)
            .map_err(e)
            .map_err(|m| fail("lighting", m))?;
        changes += 1;
    }

    let page = d
        .read_settings_page()
        .map_err(e)
        .map_err(|m| fail("settings", m))?;
    if debounce_preset(&page) != p.debounce {
        d.set_debounce(p.debounce)
            .map_err(e)
            .map_err(|m| fail("debounce", m))?;
        changes += 1;
    }
    if sleep_preset(&page) != p.sleep {
        d.set_sleep(p.sleep)
            .map_err(e)
            .map_err(|m| fail("sleep", m))?;
        changes += 1;
    }
    let now = flags(&page);
    for (i, flag) in Flag::ALL.into_iter().enumerate() {
        if now[i] != p.flags[i] {
            d.set_flag(flag, p.flags[i])
                .map_err(e)
                .map_err(|m| fail("settings", m))?;
            changes += 1;
        }
    }
    Ok(Applied {
        text: if changes == 0 {
            format!("{} is already on the keyboard.", p.name)
        } else {
            format!("Applied {}.", p.name)
        },
        macros_before,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::fake::FakeNd75;
    use nd75_protocol::keymap::{read_slot_bytes, stock_layer};

    fn device() -> (
        Nd75Device,
        std::sync::Arc<std::sync::Mutex<nd75_protocol::fake::FakeState>>,
    ) {
        let (c, s, state) = FakeNd75::new();
        (Nd75Device::new(c, Some(s)), state)
    }

    /// A screen that never asks for the next chunk.
    struct Silent;
    impl nd75_protocol::Transport for Silent {
        fn send_feature(&mut self, _: &Packet) -> nd75_protocol::Result<()> {
            Ok(())
        }
        fn receive_feature(&mut self) -> nd75_protocol::Result<Packet> {
            Err(nd75_protocol::Error::NotFound)
        }
        fn send_output(&mut self, _: &[u8]) -> nd75_protocol::Result<()> {
            Ok(())
        }
        fn read_input(&mut self, _: Duration) -> nd75_protocol::Result<Option<Vec<u8>>> {
            Ok(None)
        }
    }

    #[test]
    fn an_update_that_gives_way_says_so() {
        let (c, _, _) = FakeNd75::new();
        let mut d = Nd75Device::new(c, Some(Box::new(Silent)));
        let job = Job::from_json(&format!(
            r#"{{"mode":"mail","theme":"{}","mail":"/x"}}"#,
            screen::default_theme()
        ))
        .expect("a job");
        let mut keep = Keeper::default();
        keep.set(Some(job));
        let events = std::cell::RefCell::new(Vec::new());
        let emit = |e: Event| events.borrow_mut().push(e);
        keep.run(Some(&mut d), &emit, &|| true);
        let events = events.into_inner();
        assert!(matches!(events.last(), Some(Event::UploadStopped)));
    }

    #[test]
    #[ignore = "needs ND75_FIRMWARE"]
    fn a_keyboard_that_just_started_never_shows_an_empty_battery() {
        let k = crate::screen::emu_tests::Keyboard::just_started();
        let w = Worker::spawn(egui::Context::default());
        w.send(Cmd::ConnectEmulator(k.emu.clone()));
        let began = Instant::now();
        let until = Instant::now() + Duration::from_secs(40);
        let level = loop {
            let left = until.saturating_duration_since(Instant::now());
            match w.rx.recv_timeout(left).expect("a battery level") {
                Event::Battery(Some(b)) => break b,
                _ => {}
            }
        };
        assert_eq!(level, 4);
        assert!(
            began.elapsed() > Duration::from_secs(4),
            "it was never empty"
        );
    }

    #[test]
    fn writes_one_slot_and_undo_restores() {
        let (mut d, state) = device();
        let before = d.read_keymap_raw(Layer::Base).unwrap();
        let w = write(
            &mut d,
            Layer::Base,
            &before,
            Change::Slot {
                slot: 65,
                bytes: [2, 0, 0x68, 0],
            },
            &|_| {},
        )
        .unwrap();
        assert_eq!(changed_slots(&before, &w.after), vec![65]);
        assert_eq!(read_slot_bytes(&w.after, 65), [2, 0, 0x68, 0]);
        assert_eq!(state.lock().unwrap().base, *w.after);
        let w2 = write(
            &mut d,
            Layer::Base,
            &w.after,
            Change::Restore(w.before),
            &|_| {},
        )
        .unwrap();
        assert!(changed_slots(&before, &w2.after).is_empty());
        // The Fn layer was never touched.
        assert_eq!(state.lock().unwrap().writes_fn, 0);
    }

    #[test]
    fn refuses_when_keyboard_changed_since_read() {
        let (mut d, _state) = device();
        let mut stale = d.read_keymap_raw(Layer::Fn).unwrap();
        stale[0][5] ^= 0xff;
        let r = write(
            &mut d,
            Layer::Fn,
            &stale,
            Change::Slot {
                slot: 1,
                bytes: [2, 0, 4, 0],
            },
            &|_| {},
        );
        assert!(matches!(r, Err(e) if e.contains("changed since your last read")));
    }

    #[test]
    fn v103_iso_keys_write_and_undo_in_the_old_numbering() {
        let (c, sc, state) = FakeNd75::with_version(13);
        let mut d = Nd75Device::new(c, Some(sc));
        d.firmware_version().unwrap();
        let before = d.read_keymap_raw(Layer::Base).unwrap();
        let w = write(
            &mut d,
            Layer::Base,
            &before,
            Change::Slots(vec![(108, [2, 0, 0x1d, 0]), (107, [2, 0, 0x1b, 0])]),
            &|_| {},
        )
        .unwrap();
        assert_eq!(changed_slots(&before, &w.after), vec![107, 108]);
        assert_eq!(
            read_slot_bytes(&state.lock().unwrap().base, 111),
            [2, 0, 0x1d, 0]
        );
        assert_eq!(
            read_slot_bytes(&state.lock().unwrap().base, 110),
            [2, 0, 0x1b, 0]
        );
        let w2 = write(
            &mut d,
            Layer::Base,
            &w.after,
            Change::Restore(w.before),
            &|_| {},
        )
        .unwrap();
        assert!(changed_slots(&before, &w2.after).is_empty());
        assert_eq!(state.lock().unwrap().base[6], {
            let mut b = nd75_protocol::fake::default_base_layer();
            nd75_protocol::keymap::swap_iso_keys(&mut b);
            b[6]
        });
        assert!(state.lock().unwrap().violations.is_empty());
    }

    fn no_backup(
        calls: &std::cell::Cell<usize>,
    ) -> impl Fn(&Layer9, &Layer9) -> std::io::Result<std::path::PathBuf> + '_ {
        move |_, _| {
            calls.set(calls.get() + 1);
            Ok(std::path::PathBuf::new())
        }
    }

    #[test]
    fn profile_saves_applies_and_round_trips() {
        use nd75_protocol::macros::StepKind;
        let (mut d, state) = device();
        let calls = std::cell::Cell::new(0);
        let backup = no_backup(&calls);
        let mut a = capture_profile(&mut d).unwrap();
        a.name = "A".into();

        // Change everything the profile holds.
        let mut b = a.clone();
        b.name = "B".into();
        b.base = patch_slot(&a.base, 65, [2, 0, 0x68, 0]);
        b.fn_layer = patch_slot(&a.fn_layer, 3, [2, 0, 0x05, 0]);
        b.rgb.mode = nd75_protocol::rgb::MODE_PER_KEY;
        b.rgb.color = nd75_protocol::rgb::Color { r: 0, g: 0, b: 0 }; // per key stores no colour
        b.rgb.brightness = 3;
        b.perkey = BTreeMap::from([(LED_SLOTS[0], [10, 20, 30]), (LED_SLOTS[1], [1, 2, 3])]);
        b.macros = vec![crate::macros::Macro {
            name: "Macro 1".into(),
            steps: vec![
                MacroStep {
                    usage: 4,
                    down: true,
                    delay: 3,
                    kind: StepKind::Key,
                },
                MacroStep {
                    usage: 4,
                    down: false,
                    delay: 3,
                    kind: StepKind::Key,
                },
            ],
            mode: nd75_protocol::macros::RunMode::PlayOnce,
            count: 1,
            slot: None,
            waiting: Vec::new(),
        }];
        b.debounce = 4;
        b.sleep = 3;
        b.flags = [true, true, false, true];

        let msg = apply_profile(&mut d, &b, &backup).unwrap();
        assert_eq!(msg.text, "Applied B.");
        assert!(msg.macros_before.is_empty());
        assert_eq!(calls.get(), 1, "keymap backed up once");
        let mut got = capture_profile(&mut d).unwrap();
        got.name = "B".into();
        assert_eq!(got.base, b.base);
        assert_eq!(got.fn_layer, b.fn_layer);
        assert_eq!(got.rgb, b.rgb);
        assert_eq!(got.perkey, b.perkey);
        assert_eq!(got.macros[0].steps, b.macros[0].steps);
        assert_eq!(
            (got.debounce, got.sleep, got.flags),
            (b.debounce, b.sleep, b.flags)
        );

        // Applying the same profile again writes nothing.
        let writes = state.lock().unwrap().writes_fn;
        assert!(apply_profile(&mut d, &b, &backup)
            .unwrap()
            .text
            .contains("already"));
        assert_eq!(calls.get(), 1);
        assert_eq!(state.lock().unwrap().writes_fn, writes);

        // And back to A.
        assert_eq!(
            apply_profile(&mut d, &a, &backup).unwrap().text,
            "Applied A."
        );
        let mut back = capture_profile(&mut d).unwrap();
        back.name = "A".into();
        assert_eq!(back, a);
        assert!(state.lock().unwrap().violations.is_empty());
    }

    #[test]
    fn profile_apply_checks_the_keymap_it_wrote() {
        use nd75_protocol::fake::Fault;
        let (mut d, state) = device();
        let mut p = capture_profile(&mut d).unwrap();
        p.name = "Web".into();
        p.base = patch_slot(&p.base, 65, [2, 0, 0x68, 0]);
        // Every try goes wrong.
        state.lock().unwrap().faults.extend([Fault::Garble(2); 3]);
        let r = apply_profile(&mut d, &p, &|_, _| Ok(std::path::PathBuf::new()));
        let e = r.unwrap_err();
        assert!(
            e.starts_with("Web: keymap failed.") && e.contains("reads back differently"),
            "{e}"
        );
    }

    #[test]
    fn a_damaged_layer_can_only_be_replaced_whole() {
        let (mut d, state) = device();
        // Power went after three of the nine packets.
        state.lock().unwrap().base[3..].fill([0xff; 64]);
        let read = d.read_keymap_raw(Layer::Base).unwrap();
        let change = Change::Slot {
            slot: 1,
            bytes: [2, 0, 4, 0],
        };
        let r = write(&mut d, Layer::Base, &read, change, &|_| {});
        assert!(matches!(r, Err(e) if e.contains("looks wrong")));
        assert_eq!(state.lock().unwrap().writes_base, 0);
        let stock = Box::new(stock_layer());
        let w = write(&mut d, Layer::Base, &read, Change::Restore(stock), &|_| {}).unwrap();
        assert_eq!(*w.after, stock_layer());
        assert_eq!(state.lock().unwrap().base, stock_layer());
    }

    #[test]
    fn quitting_finishes_the_writes_sent_before() {
        let w = Worker::spawn(egui::Context::default());
        w.send(Cmd::Connect { fake: true });
        w.send(Cmd::ReadBoth);
        let read = loop {
            let r = w.rx.recv().unwrap();
            if let Event::Read(r) = r {
                break r.unwrap().0;
            }
        };
        w.send(Cmd::Write {
            source: Source::Keymap,
            layer: Layer::Base,
            expect: read,
            change: Change::Slot {
                slot: 65,
                bytes: [2, 0, 0x68, 0],
            },
        });
        w.send(Cmd::Quit);
        assert!(!w.done());
        let mut wrote = false;
        // Ends when the thread is gone.
        while let Ok(e) = w.rx.recv() {
            if let Event::Wrote(_, r) = e {
                wrote = read_slot_bytes(&r.unwrap().after, 65) == [2, 0, 0x68, 0];
            }
        }
        assert!(wrote);
        while !w.done() {
            thread::yield_now();
        }
    }

    #[test]
    fn profile_apply_stops_at_the_first_error() {
        let (mut d, state) = device();
        let mut p = capture_profile(&mut d).unwrap();
        p.name = "Bad".into();
        p.base = patch_slot(&p.base, 65, [2, 0, 0x68, 0]);
        p.base[8][62] = 0; // no terminator: the layer check refuses it
        p.debounce = 5;
        let fails = |_: &Layer9, _: &Layer9| Ok(std::path::PathBuf::new());
        let r = apply_profile(&mut d, &p, &fails);
        assert!(
            matches!(&r, Err(e) if e.starts_with("Bad: keymap failed")),
            "{r:?}"
        );
        // Settings after the keymap were not touched.
        assert_ne!(debounce_preset(&d.read_settings_page().unwrap()), 5);
        assert!(state.lock().unwrap().violations.is_empty());
    }

    #[test]
    fn a_profile_that_stops_halfway_leaves_no_key_on_the_wrong_macro() {
        use nd75_protocol::macros::{RunMode, StepKind};
        let typing = |usage| crate::macros::Macro {
            name: String::new(),
            steps: [true, false]
                .map(|down| MacroStep {
                    usage,
                    down,
                    delay: 2,
                    kind: StepKind::Key,
                })
                .to_vec(),
            mode: RunMode::PlayOnce,
            count: 1,
            slot: None,
            waiting: Vec::new(),
        };
        let (mut d, state) = device();
        let mut p = capture_profile(&mut d).unwrap();
        d.write_macros(&encode_macros(&[typing(4).steps, typing(5).steps]).unwrap())
            .unwrap();
        for (slot, n) in [(65, 0), (66, 1)] {
            let mut s = state.lock().unwrap();
            s.base = patch_slot(&s.base, slot, [6, n, 0, 0]);
        }
        // Macro 0 stays, macro 1 becomes another one.
        p.macros = vec![typing(4), typing(6)];
        let faults = vec![nd75_protocol::fake::Fault::Refuse(0x15); 40];
        state.lock().unwrap().faults.extend(faults);
        let backup = |_: &Layer9, _: &Layer9| Ok(std::path::PathBuf::new());
        assert!(apply_profile(&mut d, &p, &backup).is_err());
        state.lock().unwrap().faults.clear();
        let base = state.lock().unwrap().base;
        assert_eq!(read_slot_bytes(&base, 65), [6, 0, 0, 0]);
        assert_eq!(read_slot_bytes(&base, 66), [0; 4]);
        apply_profile(&mut d, &p, &backup).unwrap();
        assert_eq!(d.read_keymap_raw(Layer::Base).unwrap(), p.base);
    }

    fn calendar_job() -> Job {
        let ics = std::env::temp_dir().join(format!("nd75-keep-{}.ics", std::process::id()));
        std::fs::write(&ics, "BEGIN:VCALENDAR\nEND:VCALENDAR\n").unwrap();
        let v = serde_json::json!({"mode": "calendar", "theme": "phosphor", "calendar": ics});
        Job::from_json(&v.to_string()).unwrap()
    }

    /// The first screen result within `secs`.
    fn screen_result(w: &Worker, secs: u64) -> Option<Result<(), String>> {
        let until = Instant::now() + Duration::from_secs(secs);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match w.rx.recv_timeout(left) {
                Ok(Event::Done {
                    what: "screen",
                    result,
                }) => return Some(result),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        None
    }

    #[test]
    fn keep_updated_waits_for_the_keyboard_and_never_follows_to_another_kind() {
        let w = Worker::spawn(egui::Context::default());
        // Handed over before there is a keyboard, as when started hidden.
        w.send(Cmd::Keep(Some(calendar_job())));
        assert_eq!(screen_result(&w, 1), None);
        w.send(Cmd::Connect { fake: true });
        assert_eq!(screen_result(&w, 10), Some(Ok(())));
        // The emulated keyboard takes over; going back starts without a job
        // until the window hands one over.
        w.send(Cmd::EmulatorAway);
        w.send(Cmd::Connect { fake: true });
        assert_eq!(screen_result(&w, 2), None);
    }

    #[test]
    fn a_sleeping_pc_is_told_from_a_slow_loop() {
        let mut s = SleepWatch::new();
        let (t, wall) = (s.0, s.1);
        let at = |secs| Duration::from_secs(secs);
        assert!(!s.woke(t + at(60), wall + at(60)));
        assert!(!s.woke(t + at(70), wall + at(75)));
        assert!(s.woke(t + at(71), wall + at(4000)));
        // The clock set back is no sleep.
        assert!(!s.woke(t + at(72), wall));
    }

    #[test]
    fn switching_by_itself_leaves_the_emulated_keyboard_alone() {
        let w = Worker::spawn(egui::Context::default());
        w.send(Cmd::Connect { fake: true });
        w.send(Cmd::CaptureProfile);
        let mut p = loop {
            if let Event::Captured(r) = w.rx.recv().unwrap() {
                break r.unwrap();
            }
        };
        p.name = "Web".into();
        w.send(Cmd::EmulatorAway);
        w.send(Cmd::ApplyProfile {
            profile: p,
            auto: true,
        });
        w.send(Cmd::Quit);
        while let Ok(e) = w.rx.recv() {
            assert!(!matches!(e, Event::Applied { .. }), "it was sent");
        }
    }
}
