//! The one thread that talks to the keyboard. The UI sends [`Cmd`]s and gets
//! [`Event`]s back, so the window never freezes on USB.
//!
//! Nothing here flashes firmware. Keymap writes only happen through
//! [`Cmd::Write`], which the UI sends after the user confirms the exact bytes.

use eframe::egui;
use nd75_protocol::keymap::{changed_slots, patch_slot, raw_layer_problems, Layer9};
use nd75_protocol::rgb::RgbState;
use nd75_protocol::{Layer, Nd75Device, Packet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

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
    Read(Result<(Box<Layer9>, Box<Layer9>), String>),
    Step(Source, &'static str),
    Wrote(Source, Result<Written, String>),
    /// Screen upload progress: chunks sent, total chunks.
    UploadProgress(usize, usize),
    Done {
        what: &'static str,
        result: Result<(), String>,
    },
}

pub struct Worker {
    tx: Sender<Cmd>,
    rx: Receiver<Event>,
}

impl Worker {
    pub fn spawn(ctx: egui::Context) -> Self {
        let (tx, cmd_rx) = channel::<Cmd>();
        let (ev_tx, rx) = channel::<Event>();
        thread::Builder::new()
            .name("nd75-usb".into())
            .spawn(move || run(cmd_rx, ev_tx, ctx))
            .expect("spawn USB thread");
        Self { tx, rx }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn poll(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }
}

fn run(rx: Receiver<Cmd>, tx: Sender<Event>, ctx: egui::Context) {
    let mut dev: Option<Nd75Device> = None;
    let emit = |e: Event| {
        let _ = tx.send(e);
        ctx.request_repaint();
    };

    for cmd in rx {
        match cmd {
            Cmd::Connect { fake } => {
                dev = None;
                match open(fake) {
                    Ok(mut d) => match d.firmware_version() {
                        Ok(info) => {
                            dev = Some(d);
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
            Cmd::Disconnect => {
                dev = None;
                emit(Event::Disconnected);
            }
            Cmd::ReadBoth => {
                let Some(d) = dev.as_mut() else {
                    emit(Event::Read(Err("Not connected".into())));
                    continue;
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
                    continue;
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
            Cmd::Config { what, payload } => {
                let result = match dev.as_mut() {
                    Some(d) => d.write_config(&payload).map_err(|e| e.to_string()),
                    None => Err("Not connected".into()),
                };
                emit(Event::Done { what, result });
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
}
