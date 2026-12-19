//! The one thread that talks to the keyboard. The UI sends [`Cmd`]s and gets
//! [`Event`]s back, so the window never freezes on USB.
//!
//! Nothing here flashes firmware. Keymap writes only happen through
//! [`Cmd::Write`], which the UI sends after the user confirms the exact bytes.

use crate::screen::{self, Job};
use eframe::egui;
use nd75_protocol::keymap::{changed_slots, patch_slot, raw_layer_problems, Layer9};
use nd75_protocol::macros::{decode_macros, MacroStep};
use nd75_protocol::rgb::RgbState;
use nd75_protocol::settings_page::{debounce_preset, flags, sleep_preset, Flag};
use nd75_protocol::tft::rgba_to_rgb565;
use nd75_protocol::{Layer, Nd75Device, Packet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const BATTERY_EVERY: Duration = Duration::from_secs(60);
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

pub enum Cmd {
    Connect {
        fake: bool,
    },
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
    /// Replace every macro on the keyboard (macros::encode_macros output).
    WriteMacros(Vec<Packet>),
    /// Read the macros back (read-only, 0x14).
    ReadMacros,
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
}

pub struct Written {
    pub layer: Layer,
    pub before: Box<Layer9>,
    pub target: Box<Layer9>,
    pub after: Box<Layer9>,
}

pub enum Event {
    Connected {
        firmware: String,
        fake: bool,
    },
    ConnectFailed(String),
    Disconnected,
    /// The keyboard was unplugged; the worker reconnects by itself when it is back.
    Lost,
    Read(Result<(Box<Layer9>, Box<Layer9>), String>),
    Step(Source, &'static str),
    Wrote(Source, Result<Written, String>),
    /// Screen upload progress: chunks sent, total chunks.
    UploadProgress(usize, usize),
    /// Battery bucket 0..=5; None when the keyboard didn't answer.
    Battery(Option<u8>),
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
}

pub struct Worker {
    tx: Sender<Cmd>,
    /// Commands sent and not yet picked up; a background upload gives way to them.
    pending: Arc<AtomicUsize>,
    rx: Receiver<Event>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (tx, cmd_rx) = channel::<Cmd>();
        let (ev_tx, rx) = channel::<Event>();
        let pending = Arc::new(AtomicUsize::new(0));
        let p = pending.clone();
        thread::Builder::new()
            .name("nd75-usb".into())
            .spawn(move || run(cmd_rx, ev_tx, ctx, p))
            .expect("spawn USB thread");
        Self { tx, pending, rx }
    }

    pub fn send(&self, cmd: Cmd) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        let _ = self.tx.send(cmd);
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
    // Watching a real keyboard: when to look again, and whether it went away.
    let mut watch_due: Option<Instant> = None;
    let mut lost = false;
    let mut misses = 0u8;
    let mut reconnecting = false;
    loop {
        let wait = [
            keep.wait(),
            battery_due.map(|t| t.saturating_duration_since(Instant::now())),
            watch_due.map(|t| t.saturating_duration_since(Instant::now())),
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
        let mut cmd = cmd;
        if cmd.is_none() && watch_due.is_some_and(|t| Instant::now() >= t) {
            watch_due = Some(Instant::now() + WATCH_EVERY);
            let present = nd75_protocol::hid::is_present();
            if present {
                misses = 0;
            }
            if lost && present {
                cmd = Some(Cmd::Connect { fake: false });
                reconnecting = true;
            } else if !lost && dev.is_none() {
                watch_due = None;
            } else if !lost && !present && {
                misses += 1;
                misses >= 2
            } {
                dev = None;
                keep.set(None);
                battery_due = None;
                lost = true;
                emit(Event::Lost);
            }
        }
        if let Some(cmd) = cmd {
            let connecting = matches!(cmd, Cmd::Connect { .. });
            match &cmd {
                Cmd::Connect { fake } => {
                    lost = false;
                    watch_due = (!fake).then(|| Instant::now() + WATCH_EVERY);
                }
                Cmd::Disconnect => {
                    lost = false;
                    watch_due = None;
                }
                _ => {}
            }
            handle(cmd, &mut dev, &mut keep, &emit);
            if let Some(d) = dev.as_mut() {
                d.close_if_open();
            }
            if std::mem::take(&mut reconnecting) && dev.is_none() {
                // Still can't open it: keep trying.
                lost = true;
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
                        result: page.map(|p| flags(&p)),
                    });
                    battery_due = Some(Instant::now());
                }
                _ => {}
            }
        }
        keep.run(dev.as_mut(), &emit, &|| pending.load(Ordering::SeqCst) > 0);
        if let Some(d) = dev.as_mut() {
            d.close_if_open();
        }
        if let (Some(d), Some(t)) = (dev.as_mut(), battery_due) {
            if Instant::now() >= t {
                emit(Event::Battery(d.battery_level().unwrap_or(None)));
                battery_due = Some(Instant::now() + BATTERY_EVERY);
            }
        }
    }
}

/// The first settings read after connecting (or after a replug) can go
/// unanswered while the keyboard is still starting up, so try a few times.
fn read_settings_retry(d: &mut Nd75Device) -> Result<nd75_protocol::Packet, String> {
    let mut last = String::new();
    for attempt in 0..4 {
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

fn handle(cmd: Cmd, dev: &mut Option<Nd75Device>, keep: &mut Keeper, emit: &dyn Fn(Event)) {
    {
        match cmd {
            Cmd::Connect { fake } => {
                *dev = None;
                keep.forget_sent();
                match open(fake) {
                    Ok(mut d) => match d.firmware_version() {
                        Ok(info) => {
                            *dev = Some(d);
                            emit(Event::Connected {
                                firmware: info.version,
                                fake,
                            });
                        }
                        Err(e) => emit(Event::ConnectFailed(e.to_string())),
                    },
                    Err(e) => emit(Event::ConnectFailed(e)),
                }
            }
            Cmd::Keep(job) => keep.set(job),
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
                        .upload_image(&rgb565, &frame_delays, &mut |sent, total| {
                            emit(Event::UploadProgress(sent, total))
                        })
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
            Cmd::WriteMacros(packets) => {
                let result = match dev.as_mut() {
                    Some(d) => d.write_macros(&packets).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Done {
                    what: "macros",
                    result,
                });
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
    /// it equals the last.
    fn forget_sent(&mut self) {
        self.last = None;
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
        if dev.is_some() && self.last.as_ref() == Some(&frames.rgba) {
            self.due = Some(Instant::now() + job.next_wait(true));
            return;
        }
        let result = match dev {
            Some(d) => d
                .upload_image_cancel(
                    &rgba_to_rgb565(&frames.rgba),
                    &frames.delays,
                    &mut |sent, total| emit(Event::UploadProgress(sent, total)),
                    busy,
                )
                .map_err(|e| e.to_string()),
            None => Err("Not connected".into()),
        };
        if result.is_err() && busy() {
            // Gave way to a command; try again right after it.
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

fn open(fake: bool) -> Result<Nd75Device, String> {
    if fake {
        let (control, screen, _state) = nd75_protocol::fake::FakeNd75::new();
        return Ok(Nd75Device::new(control, Some(screen)));
    }
    let (control, screen) = nd75_protocol::hid::open_nd75().map_err(|e| e.to_string())?;
    Ok(Nd75Device::new(control, screen))
}

/// Re-read, check nothing moved since the UI's read, patch, write, read back.
fn write(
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
            "The keyboard changed since your last read. Click Read again, then try again.".into(),
        );
    }
    let problems = raw_layer_problems(&fresh);
    if !problems.is_empty() {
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
    d.write_keymap_raw(layer, &target).map_err(e)?;
    step("Reading back to check");
    let after = d.read_keymap_raw(layer).map_err(e)?;
    Ok(Written {
        layer,
        before: Box::new(fresh),
        target: Box::new(target),
        after: Box::new(after),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::fake::FakeNd75;
    use nd75_protocol::keymap::read_slot_bytes;

    fn device() -> (
        Nd75Device,
        std::sync::Arc<std::sync::Mutex<nd75_protocol::fake::FakeState>>,
    ) {
        let (c, s, state) = FakeNd75::new();
        (Nd75Device::new(c, Some(s)), state)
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
}
