//! A pretend ND75 for tests and for running the app without a keyboard
//! (`ND75_FAKE=1`). It answers DEVICE_INFO, keymap reads/writes (keeping what
//! was written), RGB/config writes, and TFT uploads.
//!
//! It follows the firmware where that matters to the app: a write erases the
//! page (0xFF) and takes whatever comes next as its data until it gives up
//! after 2 s; END is only acknowledged when a transfer is waiting for it;
//! an unknown command is refused (0xFF) and the read after it loses its
//! acknowledgement until a quiet moment.
//!
//! Default layers: `nd75-layout-base.json` has labels per slot but its
//! `keycode` fields are not reliable HID usages (some are bitmasks, some are
//! blank or mixed hex/decimal), so the layers here are built from the *labels*
//! (slot = page * 16 + pageNumber) into the wire format the keyboard really
//! uses: keys as `[2, 0, usage, 0]`, modifiers as `[2, mask, 0, 0]`. The Fn
//! key itself is unbound and the Fn layer keeps the base bindings except the
//! 12 slots whose Fn function is a firmware default (stored as zeros, like the
//! real keyboard).
use crate::commands::{op, KEYMAP_PACKET_COUNT, MAX_KEY_SLOTS};
use crate::keymap::Layer9;
use crate::packet::{
    apply_terminator, begin_tx_packet, begin_tx_rgb_packet, command_packet, empty_packet,
};
use crate::settings_page::factory_settings_page;
use crate::{Error, Layer, Packet, Result, Transport};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Opcodes that must never reach a real keyboard: firmware update (0x38),
/// live per-LED write (0x20) and the serial/unknown 0xF0.
pub const FORBIDDEN_OPS: [u8; 3] = [0x38, 0x20, 0xF0];
/// The bootloader entry magic.
const BOOTLOADER_MAGIC: [u8; 8] = [0xAA, 0x42, 0x89, 0x5A, 0xFF, 0x71, 0x62, 0xCC];

/// How long the keyboard waits for the next data packet of a write.
const DATA_TIMEOUT: Duration = Duration::from_secs(2);

/// One USB failure. See [`FakeState::faults`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// This command never arrives; sending it gives an error.
    Command(u8),
    /// This command is answered without an ACK.
    Refuse(u8),
    /// Data packet `n` (from 0) of a write never arrives.
    Data(usize),
    /// Data packet `n` of a write is stored with its first byte changed.
    Garble(usize),
    /// This command arrives, but the reply to it is lost.
    Reply(u8),
    /// The keyboard gives up on the write before data packet `n` (the computer
    /// was silent for too long).
    Gap(usize),
    /// The cable comes out instead of data packet `n`; see [`FakeState::plug`].
    CableOut(usize),
    /// Power goes while data packet `n` is programmed: half of it lands.
    PowerCut(usize),
}

pub struct FakeState {
    pub base: Layer9,
    pub fn_layer: Layer9,
    /// Every opcode received, in order (byte `[1]` of each command packet;
    /// keymap/RGB/config payload packets are not commands and are not listed).
    pub ops: Vec<u8>,
    /// Count of keymap writes (both layers).
    pub writes: usize,
    pub writes_base: usize,
    pub writes_fn: usize,
    /// Last RGB state payload written (64 bytes), if any.
    pub last_rgb: Option<Packet>,
    /// Every WRITE_CONFIG payload written.
    pub configs: Vec<Packet>,
    /// Completed TFT_BEGIN uploads.
    pub uploads: usize,
    /// The last macro write's packets.
    pub macros: Vec<Packet>,
    /// Output chunks received on the screen interface.
    pub screen_chunks: Vec<Vec<u8>>,
    /// Firmware version bytes: `[8]` = minor, `[9]` = major (12 -> "V12").
    pub version: u8,
    /// Battery bucket answered to 0xF6.
    pub battery: u8,
    /// The 1-packet settings page (0x16/0x17).
    pub settings: Packet,
    pub settings_writes: usize,
    /// The per-key colour page (0x22/0x23) and how often it was written.
    pub perkey: Layer9,
    pub perkey_writes: usize,
    /// Anything the real keyboard must never be sent (see [`FORBIDDEN_OPS`]),
    /// a macro write over the packet cap, or a bootloader magic. Tests
    /// assert this stays empty.
    pub violations: Vec<String>,
    /// Accept the live opcode (0x20) instead of flagging it. Only the fake
    /// ever does; off by default.
    pub allow_live: bool,
    /// Every live frame received: entries `[slot, R, G, B]`, padding included.
    pub live_frames: Vec<Vec<(u8, [u8; 3])>>,
    /// USB failures to come, in this order. Each happens once.
    pub faults: VecDeque<Fault>,
    /// Off the bus: every call fails.
    pub unplugged: bool,
    last_live: Option<Instant>,
    responses: VecDeque<Packet>,
    /// The feature buffer: what a read without a pending reply returns.
    buffer: Packet,
    /// A reply that will not arrive.
    lose_reply: bool,
    /// A transfer is done and only END is accepted.
    ending: bool,
    /// Set by a refused command: the next read loses its acknowledgement.
    stale: bool,
    /// When the computer last did anything.
    seen: Instant,
    screen_inputs: VecDeque<Vec<u8>>,
    payload: Option<Payload>,
}

#[derive(Clone, Copy)]
enum PayloadKind {
    Keymap(Layer),
    Rgb,
    Config,
    Macros,
    Settings,
    Perkey,
    Live,
}

struct Payload {
    kind: PayloadKind,
    remaining: usize,
    packets: Vec<Packet>,
}

/// Slot -> wire bytes of the default base layer.
const DEFAULT_BASE: &[(usize, [u8; 4])] = &[
    (1, [0x02, 0x00, 0x29, 0x00]),
    (2, [0x02, 0x00, 0x3a, 0x00]),
    (3, [0x02, 0x00, 0x3b, 0x00]),
    (4, [0x02, 0x00, 0x3c, 0x00]),
    (5, [0x02, 0x00, 0x3d, 0x00]),
    (6, [0x02, 0x00, 0x3e, 0x00]),
    (7, [0x02, 0x00, 0x3f, 0x00]),
    (8, [0x02, 0x00, 0x40, 0x00]),
    (9, [0x02, 0x00, 0x41, 0x00]),
    (10, [0x02, 0x00, 0x42, 0x00]),
    (11, [0x02, 0x00, 0x43, 0x00]),
    (12, [0x02, 0x00, 0x44, 0x00]),
    (13, [0x02, 0x00, 0x45, 0x00]),
    (19, [0x02, 0x00, 0x35, 0x00]),
    (20, [0x02, 0x00, 0x1e, 0x00]),
    (21, [0x02, 0x00, 0x1f, 0x00]),
    (22, [0x02, 0x00, 0x20, 0x00]),
    (23, [0x02, 0x00, 0x21, 0x00]),
    (24, [0x02, 0x00, 0x22, 0x00]),
    (25, [0x02, 0x00, 0x23, 0x00]),
    (26, [0x02, 0x00, 0x24, 0x00]),
    (27, [0x02, 0x00, 0x25, 0x00]),
    (28, [0x02, 0x00, 0x26, 0x00]),
    (29, [0x02, 0x00, 0x27, 0x00]),
    (30, [0x02, 0x00, 0x2d, 0x00]),
    (31, [0x02, 0x00, 0x2e, 0x00]),
    (37, [0x02, 0x00, 0x2b, 0x00]),
    (38, [0x02, 0x00, 0x14, 0x00]),
    (39, [0x02, 0x00, 0x1a, 0x00]),
    (40, [0x02, 0x00, 0x08, 0x00]),
    (41, [0x02, 0x00, 0x15, 0x00]),
    (42, [0x02, 0x00, 0x17, 0x00]),
    (43, [0x02, 0x00, 0x1c, 0x00]),
    (44, [0x02, 0x00, 0x18, 0x00]),
    (45, [0x02, 0x00, 0x0c, 0x00]),
    (46, [0x02, 0x00, 0x12, 0x00]),
    (47, [0x02, 0x00, 0x13, 0x00]),
    (48, [0x02, 0x00, 0x2f, 0x00]),
    (49, [0x02, 0x00, 0x30, 0x00]),
    (55, [0x02, 0x00, 0x39, 0x00]),
    (56, [0x02, 0x00, 0x04, 0x00]),
    (57, [0x02, 0x00, 0x16, 0x00]),
    (58, [0x02, 0x00, 0x07, 0x00]),
    (59, [0x02, 0x00, 0x09, 0x00]),
    (60, [0x02, 0x00, 0x0a, 0x00]),
    (61, [0x02, 0x00, 0x0b, 0x00]),
    (62, [0x02, 0x00, 0x0d, 0x00]),
    (63, [0x02, 0x00, 0x0e, 0x00]),
    (64, [0x02, 0x00, 0x0f, 0x00]),
    (65, [0x02, 0x00, 0x33, 0x00]),
    (66, [0x02, 0x00, 0x34, 0x00]),
    (67, [0x02, 0x00, 0x31, 0x00]),
    (73, [0x02, 0x02, 0x00, 0x00]),
    (74, [0x02, 0x00, 0x1d, 0x00]),
    (75, [0x02, 0x00, 0x1b, 0x00]),
    (76, [0x02, 0x00, 0x06, 0x00]),
    (77, [0x02, 0x00, 0x19, 0x00]),
    (78, [0x02, 0x00, 0x05, 0x00]),
    (79, [0x02, 0x00, 0x11, 0x00]),
    (80, [0x02, 0x00, 0x10, 0x00]),
    (81, [0x02, 0x00, 0x36, 0x00]),
    (82, [0x02, 0x00, 0x37, 0x00]),
    (83, [0x02, 0x00, 0x38, 0x00]),
    (84, [0x02, 0x20, 0x00, 0x00]),
    (85, [0x02, 0x00, 0x28, 0x00]),
    (91, [0x02, 0x01, 0x00, 0x00]),
    (108, [0x02, 0x00, 0x64, 0x00]),
    (92, [0x02, 0x08, 0x00, 0x00]),
    (93, [0x02, 0x04, 0x00, 0x00]),
    (94, [0x02, 0x00, 0x2c, 0x00]),
    (98, [0x02, 0x10, 0x00, 0x00]),
    (99, [0x02, 0x00, 0x50, 0x00]),
    (100, [0x02, 0x00, 0x51, 0x00]),
    (101, [0x02, 0x00, 0x52, 0x00]),
    (102, [0x02, 0x00, 0x4f, 0x00]),
    (103, [0x02, 0x00, 0x2a, 0x00]),
    (107, [0x02, 0x00, 0x32, 0x00]),
    (116, [0x02, 0x00, 0x49, 0x00]),
    (118, [0x02, 0x00, 0x4b, 0x00]),
    (119, [0x02, 0x00, 0x4c, 0x00]),
    (121, [0x02, 0x00, 0x4e, 0x00]),
];

/// Slots whose Fn function is a firmware default (stored as zeros on the Fn layer).
const FN_FIRMWARE_DEFAULT_SLOTS: [usize; 12] = [1, 38, 39, 40, 41, 42, 99, 100, 101, 102, 118, 121];

fn layer_from(entries: impl Iterator<Item = (usize, [u8; 4])>) -> Layer9 {
    let mut l: Layer9 = std::array::from_fn(|_| empty_packet());
    for (slot, b) in entries {
        debug_assert!(slot < MAX_KEY_SLOTS - 1);
        let o = (slot % 16) * 4;
        l[slot / 16][o..o + 4].copy_from_slice(&b);
    }
    apply_terminator(&mut l[KEYMAP_PACKET_COUNT - 1]);
    l
}

/// The default base layer (also what `FakeNd75::new` starts with).
pub fn default_base_layer() -> Layer9 {
    layer_from(DEFAULT_BASE.iter().copied())
}

/// The default Fn layer.
pub fn default_fn_layer() -> Layer9 {
    layer_from(
        DEFAULT_BASE
            .iter()
            .copied()
            .filter(|(s, _)| !FN_FIRMWARE_DEFAULT_SLOTS.contains(s)),
    )
}

impl FakeState {
    /// `version` 13 and up behaves like firmware V1.03: the ISO `<` and `#`
    /// keys live in slots 111 and 110.
    fn with_version(version: u8) -> Self {
        let mut base = default_base_layer();
        let mut fn_layer = default_fn_layer();
        if version >= 13 {
            crate::keymap::swap_iso_keys(&mut base);
            crate::keymap::swap_iso_keys(&mut fn_layer);
        }
        Self {
            base,
            fn_layer,
            ops: Vec::new(),
            writes: 0,
            writes_base: 0,
            writes_fn: 0,
            last_rgb: None,
            configs: Vec::new(),
            uploads: 0,
            macros: Vec::new(),
            screen_chunks: Vec::new(),
            version,
            battery: 4,
            settings: factory_settings_page(),
            settings_writes: 0,
            perkey: std::array::from_fn(|_| empty_packet()),
            perkey_writes: 0,
            violations: Vec::new(),
            allow_live: false,
            live_frames: Vec::new(),
            faults: VecDeque::new(),
            unplugged: false,
            last_live: None,
            responses: VecDeque::new(),
            buffer: empty_packet(),
            lose_reply: false,
            ending: false,
            stale: false,
            seen: Instant::now(),
            screen_inputs: VecDeque::new(),
            payload: None,
        }
    }

    /// Takes the next fault if it is this one.
    fn fault(&mut self, f: Fault) -> bool {
        let hit = self.faults.front() == Some(&f);
        if hit {
            self.faults.pop_front();
        }
        hit
    }

    /// Pull the cable. The keyboard runs on, so a write it is waiting for
    /// stays waiting until it times out.
    pub fn unplug(&mut self) {
        self.unplugged = true;
        self.responses.clear();
    }

    pub fn plug(&mut self) {
        self.unplugged = false;
    }

    /// Switched off and on: what was in flash stays.
    pub fn power_cycle(&mut self) {
        self.abandon_write();
        self.responses.clear();
        self.buffer = empty_packet();
        self.last_live = None;
    }

    /// Two quiet seconds end whatever was going on.
    fn expire(&mut self) {
        if self.seen.elapsed() > DATA_TIMEOUT {
            self.abandon_write();
            self.responses.clear();
        }
        self.seen = Instant::now();
    }

    /// `Err` when the packet was lost on the way.
    fn handle_feature(&mut self, data: &Packet) -> Result<()> {
        if self.unplugged {
            return Err(gone());
        }
        self.expire();
        self.lose_reply = false;
        if let Some(n) = self.payload.as_ref().map(|p| p.packets.len()) {
            if self.fault(Fault::Gap(n)) {
                self.abandon_write();
            } else if self.fault(Fault::CableOut(n)) {
                self.unplug();
                return Err(gone());
            } else if self.fault(Fault::PowerCut(n)) {
                let mut half = [0xFF; 64];
                half[..32].copy_from_slice(&data[..32]);
                self.program(&half);
                self.power_cycle();
                self.unplug();
                return Err(gone());
            }
        }
        let lost = match &self.payload {
            Some(p) => Fault::Data(p.packets.len()),
            None => Fault::Command(data[1]),
        };
        if self.fault(lost) {
            return Err(Error::Io("ioctl (SFEATURE): Connection timed out".into()));
        }
        let command = self.payload.is_none();
        self.take_feature(data);
        if command && self.fault(Fault::Reply(data[1])) {
            self.lose_reply = true;
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Packet> {
        if self.unplugged {
            return Err(gone());
        }
        self.expire();
        let reply = self.responses.pop_front().unwrap_or(self.buffer);
        if std::mem::take(&mut self.lose_reply) {
            return Err(Error::Io("ioctl (GFEATURE): Connection timed out".into()));
        }
        Ok(reply)
    }

    /// The reply to a command: itself with `[3]` set.
    fn reply(&mut self, data: &Packet, status: u8) {
        let mut p = empty_packet();
        p[..2].copy_from_slice(&data[..2]);
        p[3] = status;
        self.responses.push_back(p);
    }

    fn refuse(&mut self, data: &Packet) {
        self.stale = true;
        self.reply(data, 0xff);
    }

    /// The reply to a read command, then its packets. After a refused command
    /// the first reply is gone.
    fn answer(&mut self, data: &Packet, packets: impl IntoIterator<Item = Packet>) {
        if !std::mem::take(&mut self.stale) {
            self.reply(data, 1);
        }
        self.responses.extend(packets);
        self.ending = true;
    }

    fn take_feature(&mut self, data: &Packet) {
        self.buffer = *data;
        let nth = self.payload.as_ref().map(|p| p.packets.len());
        let garble = nth.is_some_and(|n| self.fault(Fault::Garble(n)));
        if self.payload.is_some() {
            // A lone command in the middle of a write is stored as page data.
            if [
                command_packet(op::READ_BATTERY),
                begin_tx_packet(),
                begin_tx_rgb_packet(),
            ]
            .contains(data)
            {
                self.violations
                    .push(format!("command {:#04x} sent during a write", data[1]));
            }
            let mut stored = *data;
            if garble {
                stored[0] ^= 0xff;
            }
            self.program(&stored);
            return;
        }
        if data[..8] == BOOTLOADER_MAGIC {
            self.violations.push("bootloader magic".into());
            return;
        }
        if data[0] != 0x04 {
            return;
        }
        let opcode = data[1];
        self.ops.push(opcode);
        // Whatever was not fetched of the last reply is gone.
        self.responses.clear();
        if self.fault(Fault::Refuse(opcode)) {
            self.refuse(data);
            return;
        }
        if FORBIDDEN_OPS.contains(&opcode) && !(opcode == crate::live::OP_LIVE && self.allow_live) {
            self.violations.push(format!("opcode {opcode:#04x}"));
        }
        let config_write = [
            op::WRITE_KEYMAP_L0,
            op::WRITE_KEYMAP_L1,
            op::WRITE_RGB_STATE,
            op::WRITE_PERKEY,
            op::WRITE_MACROS,
            op::WRITE_SETTINGS,
            op::WRITE_CONFIG,
            op::TFT_BEGIN,
        ];
        if config_write.contains(&opcode)
            && self
                .last_live
                .is_some_and(|t| t.elapsed() < crate::live::CONFIG_GUARD)
        {
            self.violations
                .push(format!("opcode {opcode:#04x} within 6 s of a live frame"));
        }
        if opcode == op::END {
            if std::mem::take(&mut self.ending) {
                self.reply(data, 1);
            } else {
                self.refuse(data);
            }
            return;
        }
        // Waiting for END, nothing else is taken.
        if self.ending {
            self.refuse(data);
            return;
        }
        if opcode == crate::live::OP_LIVE && self.allow_live {
            let n = data[8] as usize;
            if n == 0 || n > crate::live::MAX_PACKETS {
                self.violations.push(format!("live frame of {n} packets"));
            }
            self.last_live = Some(Instant::now());
            self.reply(data, 1);
            self.expect(PayloadKind::Live, n);
            return;
        }
        const ERASED: Packet = [0xFF; 64];
        match opcode {
            op::DEVICE_INFO => {
                let mut info = empty_packet();
                info[4..8].copy_from_slice(&[0xb5, 0x36, 0xa7, 0x2b]);
                info[8] = self.version % 10;
                info[9] = self.version / 10;
                self.answer(data, [info, empty_packet()]);
            }
            op::READ_KEYMAP_L0 => self.answer(data, self.base),
            op::READ_KEYMAP_L1 => self.answer(data, self.fn_layer),
            op::READ_PERKEY => self.answer(data, self.perkey),
            op::READ_RGB_STATE => {
                let p = self.last_rgb.unwrap_or_else(|| {
                    crate::rgb::encode_rgb_state(&crate::rgb::DEFAULT_RGB_STATE)
                });
                self.answer(data, [p]);
            }
            op::READ_SETTINGS => self.answer(data, [self.settings]),
            op::READ_MACROS => {
                let n = (data[8] as usize).min(crate::macros::MAX_PACKETS);
                let packets: Vec<Packet> = (0..n)
                    .map(|i| self.macros.get(i).copied().unwrap_or_else(empty_packet))
                    .collect();
                self.answer(data, packets);
            }
            op::WRITE_KEYMAP_L0 | op::WRITE_KEYMAP_L1 => {
                let layer = if opcode == op::WRITE_KEYMAP_L0 {
                    Layer::Base
                } else {
                    Layer::Fn
                };
                // The page is erased when the write begins.
                match layer {
                    Layer::Base => self.base = [ERASED; KEYMAP_PACKET_COUNT],
                    Layer::Fn => self.fn_layer = [ERASED; KEYMAP_PACKET_COUNT],
                }
                self.accept(data, PayloadKind::Keymap(layer), KEYMAP_PACKET_COUNT);
            }
            op::WRITE_PERKEY => {
                self.perkey = [ERASED; KEYMAP_PACKET_COUNT];
                self.accept(data, PayloadKind::Perkey, KEYMAP_PACKET_COUNT);
            }
            op::WRITE_RGB_STATE => {
                self.last_rgb = Some(ERASED);
                self.accept(data, PayloadKind::Rgb, 1);
            }
            op::WRITE_SETTINGS => {
                self.settings = ERASED;
                self.accept(data, PayloadKind::Settings, 1);
            }
            op::WRITE_CONFIG => self.accept(data, PayloadKind::Config, 1),
            op::WRITE_MACROS => {
                if data[8] as usize > crate::macros::MAX_PACKETS {
                    self.violations
                        .push(format!("macro write of {} packets", data[8]));
                }
                self.accept(data, PayloadKind::Macros, data[8] as usize);
            }
            op::READ_BATTERY => {
                let mut p = command_packet(opcode);
                p[3] = 1;
                p[4] = self.battery;
                self.responses.push_back(p);
            }
            op::TFT_BEGIN => {
                self.reply(data, 1);
                self.uploads += 1;
                self.ending = true;
            }
            op::BEGIN_TX | op::BEGIN_TX_RGB => self.reply(data, 1),
            // Accepted by the real keyboard too, or one the app must not send
            // (noted above).
            0x20 | 0x38 | 0xAB | 0xE0 | 0xF0..=0xF3 => self.reply(data, 1),
            _ => self.refuse(data),
        }
    }

    fn accept(&mut self, data: &Packet, kind: PayloadKind, packets: usize) {
        // A write consumes the stale flag without harm.
        self.stale = false;
        self.reply(data, 1);
        self.expect(kind, packets);
    }

    /// The keyboard's data-phase timeout (about 2 s): the half-sent write is
    /// dropped and the next packet is a command again. What was not written
    /// stays erased.
    pub fn abandon_write(&mut self) {
        self.payload = None;
        self.ending = false;
        self.stale = false;
    }

    /// True while the keyboard is waiting for payload packets.
    pub fn in_data_phase(&self) -> bool {
        self.payload.is_some()
    }

    fn expect(&mut self, kind: PayloadKind, remaining: usize) {
        if remaining > 0 {
            self.payload = Some(Payload {
                kind,
                remaining,
                packets: Vec::new(),
            });
        }
    }

    /// One data packet of the running write lands in its page.
    fn program(&mut self, data: &Packet) {
        let Some(mut pl) = self.payload.take() else {
            return;
        };
        let n = pl.packets.len();
        pl.packets.push(*data);
        pl.remaining -= 1;
        let done = pl.remaining == 0;
        match pl.kind {
            PayloadKind::Keymap(layer) => {
                match layer {
                    Layer::Base => self.base[n] = *data,
                    Layer::Fn => self.fn_layer[n] = *data,
                }
                if done {
                    match layer {
                        Layer::Base => self.writes_base += 1,
                        Layer::Fn => self.writes_fn += 1,
                    }
                    self.writes += 1;
                }
            }
            PayloadKind::Perkey => {
                self.perkey[n] = *data;
                self.perkey_writes += usize::from(done);
            }
            PayloadKind::Rgb => self.last_rgb = Some(*data),
            PayloadKind::Settings => {
                self.settings = *data;
                self.settings_writes += 1;
            }
            PayloadKind::Config => self.configs.push(*data),
            // Flash is erased 1 KB (16 packets) at a time, as it is reached.
            PayloadKind::Macros => {
                let end = (n / 16 + 1) * 16;
                if self.macros.len() < end {
                    self.macros.resize(end, empty_packet());
                }
                if n % 16 == 0 {
                    self.macros[n..end].fill([0xFF; 64]);
                }
                self.macros[n] = *data;
            }
            PayloadKind::Live => {
                if done {
                    self.live_frames
                        .push(crate::live::decode_frame(&pl.packets));
                }
            }
        }
        if done {
            self.ending = true;
        } else {
            self.payload = Some(pl);
        }
    }
}

fn gone() -> Error {
    Error::Io("ioctl: No such device".into())
}

struct FakeControl(Arc<Mutex<FakeState>>);
struct FakeScreen(Arc<Mutex<FakeState>>);

impl Transport for FakeControl {
    fn send_feature(&mut self, data: &Packet) -> Result<()> {
        self.0.lock().unwrap().handle_feature(data)
    }
    fn receive_feature(&mut self) -> Result<Packet> {
        self.0.lock().unwrap().receive()
    }
    fn send_output(&mut self, _data: &[u8]) -> Result<()> {
        Ok(())
    }
    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        std::thread::sleep(timeout.min(Duration::from_millis(10)));
        Ok(None)
    }
}

impl Transport for FakeScreen {
    fn send_feature(&mut self, _data: &Packet) -> Result<()> {
        Ok(())
    }
    fn receive_feature(&mut self) -> Result<Packet> {
        Ok(crate::packet::ack_packet())
    }
    /// Stores the chunk and queues the input report that tells the host to send the next one.
    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        let mut s = self.0.lock().unwrap();
        if s.unplugged {
            return Err(gone());
        }
        s.screen_chunks.push(data.to_vec());
        s.screen_inputs.push_back(vec![0; 64]);
        Ok(())
    }
    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let next = self.0.lock().unwrap().screen_inputs.pop_front();
        if next.is_none() {
            std::thread::sleep(timeout.min(Duration::from_millis(10)));
        }
        Ok(next)
    }
}

pub struct FakeNd75;
impl FakeNd75 {
    /// (control, screen, shared state). Layers start from the official default layout.
    #[allow(clippy::new_ret_no_self, clippy::type_complexity)]
    pub fn new() -> (
        Box<dyn Transport>,
        Box<dyn Transport>,
        Arc<Mutex<FakeState>>,
    ) {
        Self::with_version(12)
    }

    /// Like [`Self::new`] but accepting live frames (opcode 0x20).
    #[allow(clippy::type_complexity)]
    pub fn with_live() -> (
        Box<dyn Transport>,
        Box<dyn Transport>,
        Arc<Mutex<FakeState>>,
    ) {
        let (c, s, st) = Self::new();
        st.lock().unwrap().allow_live = true;
        (c, s, st)
    }

    /// A pretend keyboard with this firmware version (12 = V1.02-like old slots,
    /// 13 = V1.03 slots).
    #[allow(clippy::type_complexity)]
    pub fn with_version(
        version: u8,
    ) -> (
        Box<dyn Transport>,
        Box<dyn Transport>,
        Arc<Mutex<FakeState>>,
    ) {
        let state = Arc::new(Mutex::new(FakeState::with_version(version)));
        (
            Box::new(FakeControl(state.clone())),
            Box::new(FakeScreen(state.clone())),
            state,
        )
    }
}
