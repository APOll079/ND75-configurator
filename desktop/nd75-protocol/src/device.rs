//! Port of `device.ts`. Blocking; call from a worker thread.
use crate::commands::{op, read_keymap_op, write_keymap_op, KEYMAP_PACKET_COUNT};
use crate::keymap::Layer9;
use crate::packet::{
    apply_terminator, begin_tx_packet, begin_tx_rgb_packet, command_packet, command_packet_param,
    end_packet, end_packet_param, is_ack,
};
use crate::perkey::patch_perkey;
use crate::rgb::{decode_rgb_state, encode_rgb_state, RgbState};
use crate::settings_page::{
    debounce_preset, factory_settings_page, flags, sleep_preset, with_debounce, with_flag,
    with_sleep, Flag,
};
use crate::tft::{chunk_image, tft_begin_packet};
use crate::{Error, Layer, Packet, Result, Transport};
use std::thread::sleep;
use std::time::{Duration, Instant};

const STEP_MS: u64 = 5;
const LONG_MS: u64 = 20;
const KEYMAP_PACKET_MS: u64 = 50;
/// How often a write is tried before it is given up.
const TRIES: usize = 3;
/// How long a failed write is left alone: the keyboard drops it after ~2 s.
const WRITE_TIMEOUT: Duration = Duration::from_millis(4500);
/// The upload fails if the keyboard is silent this long between chunks.
const STALL: Duration = Duration::from_millis(5000);
/// How often a waiting upload checks whether to give up.
const SLICE: Duration = Duration::from_millis(200);

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

#[derive(Clone, Debug)]
pub struct FirmwareInfo {
    /// e.g. "V12"
    pub version: String,
    pub raw: Vec<u8>,
}

/// How one try of a write ended, short of success.
enum Failure {
    /// The write command was not sent: nothing was erased.
    Clean(Error),
    /// The keyboard said no: asking again won't help.
    Refused(Error),
    /// The keyboard may have erased the page and be taking data.
    Dirty(Error),
}

/// The packets of one write.
struct Upload<'a> {
    begin: Packet,
    command: Packet,
    data: &'a [Packet],
    /// Pause after each data packet, before END and after END.
    pace: (u64, u64, u64),
    end: Packet,
    what: &'static str,
}

/// The keyboard answers an accepted command with the command itself and `[3]=1`.
fn answers(reply: &Packet, command: &Packet) -> bool {
    is_ack(reply) && reply[..2] == command[..2]
}

/// The device is off the bus: nothing more can be tried through this handle.
fn gone(e: &Error) -> bool {
    matches!(e, Error::Io(m) if m.contains("No such device"))
}

fn unfinished(what: &str, e: Error) -> Error {
    Error::Unfinished(format!(
        "Couldn't confirm {what}: {e}. The keyboard may hold only part of it, so write it again"
    ))
}

pub struct Nd75Device {
    control: Box<dyn Transport>,
    screen: Option<Box<dyn Transport>>,
    /// A begin was sent and its END has not been acknowledged yet.
    open: bool,
    /// A write failed between its ACK and its END. The keyboard is still
    /// taking data packets and would store the next command as page data,
    /// so wait out its ~2 s timeout before the next begin. Holds when the
    /// last data was sent.
    quiet: Option<Instant>,
    /// Firmware V1.03 and later keep the ISO `<` and `#` keys in keymap
    /// slots 111 and 110 instead of 108 and 107. Layers are exchanged in the
    /// V1.01 numbering, so saved configs and the UI work on both.
    iso_keys_moved: bool,
    /// When the last live frame was sent (`live_frame`).
    last_live: Option<Instant>,
    live_on: bool,
    /// Frames sent since the stream started (for the error message).
    live_count: u32,
    /// The last live frame failed because the keyboard refused the begin.
    live_refused: bool,
    live_trace: Vec<String>,
    /// Linked through the 2.4G dongle instead of USB: writes go out as radio
    /// frames and reads come from the saved copy (the radio can't read).
    radio: Option<crate::dongle::Dongle>,
    shadow: crate::shadow::Shadow,
}

/// Nothing: the radio device has no USB control interface.
struct NoUsb;

impl Transport for NoUsb {
    fn send_feature(&mut self, _: &Packet) -> Result<()> {
        Err(no_usb())
    }
    fn receive_feature(&mut self) -> Result<Packet> {
        Err(no_usb())
    }
    fn send_output(&mut self, _: &[u8]) -> Result<()> {
        Err(no_usb())
    }
    fn read_input(&mut self, _: Duration) -> Result<Option<Vec<u8>>> {
        Err(no_usb())
    }
}

fn no_usb() -> Error {
    Error::Unexpected(MSG_NO_USB.into())
}

fn no_copy(what: &str) -> Error {
    Error::Unexpected(format!(
        "{NO_COPY} {what}: connect once with the cable so the app can read it"
    ))
}

const MSG_NO_USB: &str = "that needs the USB cable (not possible over 2.4G)";
const MSG_RADIO_LIVE: &str = "live lighting needs the cable; over 2.4G use the music bars";
const NO_COPY: &str = "no saved copy of";
/// Error texts for things the 2.4G radio can't do, shared with the UI so it
/// can show them as a plain note instead of an error.
pub const MSG_RADIO_IMAGE: &str = "screen images can't be sent over 2.4G yet; use the cable";
pub const MSG_RADIO_MACROS: &str = "the macros are too large for 2.4G; use the cable";

/// A short, calm sentence for an error that only means "not over 2.4G"
/// (no saved copy yet, macros too large, images, live lighting). `None` for
/// every other error text.
pub fn wireless_note(text: &str) -> Option<String> {
    if let Some(i) = text.find(NO_COPY) {
        let what = text[i + NO_COPY.len()..]
            .split(':')
            .next()
            .unwrap_or("")
            .trim();
        let what = if what.is_empty() {
            "the keyboard"
        } else {
            what
        };
        return Some(format!(
            "No saved copy of {what} yet. Connect once with the cable so the app can keep one."
        ));
    }
    if text.contains(MSG_RADIO_MACROS) {
        return Some(
            "These macros are too large to send over 2.4G. Remove some steps or use the cable."
                .into(),
        );
    }
    if text.contains(MSG_RADIO_IMAGE) {
        return Some("Pictures can't be sent over 2.4G. Connect with the cable.".into());
    }
    if text.contains(MSG_RADIO_LIVE) {
        return Some("Live lighting needs the cable. Over 2.4G use the music bars.".into());
    }
    if text.contains(MSG_NO_USB) {
        return Some("That needs the cable. It isn't possible over 2.4G.".into());
    }
    None
}

/// Battery percent to the keyboard's own 0..=5 buckets (`0x4a38`: above 95,
/// 75 and 50 percent are 5, 4 and 3; the lower steps are a guess).
fn bucket(percent: u8) -> u8 {
    match percent {
        96.. => 5,
        76.. => 4,
        51.. => 3,
        26.. => 2,
        11.. => 1,
        _ => 0,
    }
}

impl Nd75Device {
    pub fn new(control: Box<dyn Transport>, screen: Option<Box<dyn Transport>>) -> Self {
        Self {
            control,
            screen,
            open: false,
            quiet: None,
            iso_keys_moved: false,
            last_live: None,
            live_on: false,
            live_count: 0,
            live_refused: false,
            live_trace: Vec::new(),
            radio: None,
            shadow: crate::shadow::Shadow::default(),
        }
    }

    /// A device linked through the 2.4G dongle. `shadow` is the saved copy
    /// the USB sessions keep.
    pub fn new_radio(dongle: crate::dongle::Dongle, shadow: crate::shadow::Shadow) -> Self {
        let mut d = Self::new(Box::new(NoUsb), None);
        d.radio = Some(dongle);
        d.shadow = shadow;
        d
    }

    /// Keep a saved copy of the pages read and written, for 2.4G sessions.
    pub fn set_shadow(&mut self, shadow: crate::shadow::Shadow) {
        self.shadow = shadow;
    }

    pub fn is_radio(&self) -> bool {
        self.radio.is_some()
    }

    fn shadow_pages(&self, id: u8, n: usize, what: &str) -> Result<Vec<Packet>> {
        match self.shadow.get(id) {
            Some(p) if p.len() >= n => Ok(p[..n].to_vec()),
            _ => Err(no_copy(what)),
        }
    }

    fn radio(&mut self) -> Result<&mut crate::dongle::Dongle> {
        self.radio.as_mut().ok_or_else(no_usb)
    }

    /// Over 2.4G, before a write: make sure the keyboard answers (it may have
    /// gone to sleep). Nothing is written if it doesn't.
    fn radio_ready(&mut self) -> Result<()> {
        self.radio()?.ensure_awake()
    }
    /// After a write command: the keyboard may take page data. An END would
    /// be stored as data, so none is sent on failure.
    fn data_phase(&mut self) {
        self.open = false;
        self.quiet = Some(Instant::now());
    }
    /// One packet of the page being written.
    fn send_data(&mut self, p: &Packet) -> Result<()> {
        let sent = self.control.send_feature(p);
        self.quiet = Some(Instant::now());
        sent
    }
    fn settle(&mut self) {
        if let Some(t) = self.quiet.take() {
            sleep(WRITE_TIMEOUT.saturating_sub(t.elapsed()));
        }
    }
    /// A write failed halfway and the keyboard may still take whatever is
    /// sent as page data.
    pub fn recovering(&self) -> bool {
        self.quiet.is_some_and(|t| t.elapsed() < WRITE_TIMEOUT)
    }
    /// When the keyboard last got something of a transfer that didn't finish,
    /// if that is recent. Hand it to [`Self::set_unsettled`] of the device
    /// that takes over, so a quick replug doesn't write commands into a page.
    pub fn unsettled(&self) -> Option<Instant> {
        self.quiet.filter(|_| self.recovering())
    }
    pub fn set_unsettled(&mut self, since: Option<Instant>) {
        self.quiet = since;
    }
    /// Send END if a failed command left a transaction open. No-op otherwise.
    pub fn close_if_open(&mut self) {
        if self.open {
            let _ = self.end_transaction();
        }
    }
    /// DEVICE_INFO: version is `"V" + (r[9] * 10 + r[8])`.
    pub fn firmware_version(&mut self) -> Result<FirmwareInfo> {
        let payload = if self.radio.is_some() {
            let info = self.radio()?.info()?;
            // The reply is the keyboard's device-info page from byte 0 of the
            // frame data: bcdDevice sits at [8], [9] like on USB.
            let mut payload: Packet = [0; 64];
            payload[..28].copy_from_slice(&info);
            check_info(&payload)?;
            payload
        } else {
            // The first thing said to a keyboard. An unfinished write from
            // before (the app was closed, or the cable bumped) makes it store
            // this as page data: then leave it alone before asking again.
            self.again(Self::device_info)?
        };
        let version = format!("V{}", u32::from(payload[9]) * 10 + u32::from(payload[8]));
        // bcdDevice 0x0100 on V1.01, 0x0103 on V1.03 (static analysis; 0x0101
        // and 0x0102 were never seen and count as the old layout).
        self.iso_keys_moved = u16::from_le_bytes([payload[8], payload[9]]) >= 0x0103;
        Ok(FirmwareInfo {
            version,
            raw: payload.to_vec(),
        })
    }

    fn device_info(&mut self) -> Result<Packet> {
        self.settle();
        let command = command_packet_param(op::DEVICE_INFO, 0x02);
        self.control.send_feature(&command)?;
        ms(STEP_MS * 2);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("the device info read"));
        }
        ms(STEP_MS * 2);
        let payload = self.control.receive_feature()?;
        // The reply is two packets, the second one empty. Until it is read too
        // the keyboard refuses every other command, for 2 seconds.
        ms(STEP_MS * 2);
        let _ = self.control.receive_feature();
        ms(STEP_MS * 2);
        check_info(&payload)?;
        self.end_transaction()?;
        Ok(payload)
    }

    /// A read, done once more if it fails: after a refused command the
    /// keyboard loses the next reply until it has had a quiet moment.
    fn again<T>(&mut self, read: impl Fn(&mut Self) -> Result<T>) -> Result<T> {
        let mut result = read(self);
        for last in [false, true] {
            match &result {
                Ok(_) => break,
                Err(e) if self.live_guarded() || gone(e) => break,
                Err(_) => {
                    self.open = false;
                    self.quiet = Some(Instant::now());
                }
            }
            if !last {
                result = read(self);
            }
        }
        result
    }

    /// `04 18`, `04 <opcode>` `[8]=count`, ACK, `count` packets, `04 02`.
    fn read_packets(
        &mut self,
        opcode: u8,
        count: usize,
        what: &'static str,
    ) -> Result<Vec<Packet>> {
        self.again(|d| {
            d.begin_transaction()?;
            ms(STEP_MS);
            let command = command_packet_param(opcode, count as u8);
            d.control.send_feature(&command)?;
            ms(LONG_MS / 2);
            if !answers(&d.control.receive_feature()?, &command) {
                return Err(Error::NoAck(what));
            }
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                ms(KEYMAP_PACKET_MS);
                out.push(d.control.receive_feature()?);
            }
            // The data is here whether or not the END gets through.
            let _ = d.end_transaction();
            Ok(out)
        })
    }

    /// One try of a write. `Ok` says whether the keyboard acknowledged END.
    fn try_write(&mut self, u: &Upload) -> std::result::Result<bool, Failure> {
        if let Err(e) = self.begin_with(&u.begin) {
            self.open = false;
            self.quiet = Some(Instant::now());
            return Err(Failure::Clean(e));
        }
        ms(STEP_MS);
        self.data_phase();
        self.control
            .send_feature(&u.command)
            .map_err(Failure::Dirty)?;
        ms(STEP_MS);
        let reply = self.control.receive_feature().map_err(Failure::Dirty)?;
        if reply[3] == 0xff && reply[..2] == u.command[..2] {
            return Err(Failure::Refused(Error::NoAck(u.what)));
        }
        if !is_ack(&reply) {
            return Err(Failure::Dirty(Error::NoAck(u.what)));
        }
        ms(STEP_MS);
        for p in u.data {
            self.send_data(p).map_err(Failure::Dirty)?;
            ms(u.pace.0);
        }
        ms(u.pace.1);
        self.open = false;
        self.quiet = None;
        let acked = self.end_with(&u.end, u.pace.2).unwrap_or(false);
        Ok(acked)
    }

    /// Writes until it is certain to be on the keyboard: `check` reads it back
    /// (without one, the END must be acknowledged). Errors say when the
    /// keyboard may be left with part of it.
    fn write_checked(
        &mut self,
        what: &'static str,
        mut attempt: impl FnMut(&mut Self) -> std::result::Result<bool, Failure>,
        mut check: Option<&mut dyn FnMut(&mut Self) -> Result<bool>>,
    ) -> Result<()> {
        self.guard()?;
        let mut touched = false;
        let mut failed = 0;
        loop {
            let error = match attempt(self) {
                Ok(acked) => match check.as_mut() {
                    Some(check) => match check(self) {
                        Ok(true) => return Ok(()),
                        Ok(false) => Error::Unexpected("it reads back differently".into()),
                        Err(e) => e,
                    },
                    None if acked => return Ok(()),
                    None => Error::NoAck("the end of the write"),
                },
                Err(Failure::Clean(e)) => {
                    failed += 1;
                    if failed < TRIES && !gone(&e) {
                        continue;
                    }
                    return Err(if touched { unfinished(what, e) } else { e });
                }
                Err(Failure::Refused(e)) => {
                    // A refusal leaves the next read without its reply.
                    self.quiet = Some(Instant::now());
                    // After an earlier try got further, it is worth asking again.
                    if !touched {
                        return Err(e);
                    }
                    e
                }
                Err(Failure::Dirty(e)) => e,
            };
            touched = true;
            failed += 1;
            if failed >= TRIES || gone(&error) {
                return Err(unfinished(what, error));
            }
        }
    }

    /// Over 2.4G there is nothing to read back: the copy is updated when every
    /// frame was acknowledged, and marked as doubtful when one wasn't.
    fn radio_write(
        &mut self,
        id: u8,
        packets: &[Packet],
        send: impl FnOnce(&mut crate::dongle::Dongle) -> Result<()>,
        what: &'static str,
    ) -> Result<()> {
        self.radio_ready()?;
        match send(self.radio()?) {
            Ok(()) => {
                self.shadow.set(id, packets);
                Ok(())
            }
            Err(e) => {
                self.shadow.doubt(id);
                Err(unfinished(what, e))
            }
        }
    }

    /// A failed write may have left the keyboard's page different from the
    /// saved copy (keyed by the read opcode).
    pub fn doubtful(&self, id: u8) -> bool {
        self.shadow.doubtful(id)
    }

    /// The write and, on failure, the doubt about the saved copy.
    fn note_doubt(&mut self, id: u8, r: Result<()>) -> Result<()> {
        if matches!(r, Err(Error::Unfinished(_))) {
            self.shadow.doubt(id);
        }
        r
    }

    /// Battery bucket 0..=5 (`04 F6`, the ACK's `[4]`). `None` if the keyboard
    /// didn't ACK, or after a write that failed halfway (nothing is sent then).
    /// Sends nothing else: no begin, no END.
    pub fn battery_level(&mut self) -> Result<Option<u8>> {
        if self.radio.is_some() {
            return Ok(self.radio()?.battery_percent()?.map(bucket));
        }
        if self.recovering() {
            return Ok(None);
        }
        self.control
            .send_feature(&command_packet(op::READ_BATTERY))?;
        ms(STEP_MS);
        let r = self.control.receive_feature()?;
        Ok((is_ack(&r) && r[4] <= 5).then_some(r[4]))
    }

    /// Battery percent as the dongle reports it (2.4G only; `None` over USB
    /// or when the keyboard is asleep).
    pub fn radio_battery_percent(&mut self) -> Result<Option<u8>> {
        match self.radio.as_mut() {
            Some(g) => g.battery_percent(),
            None => Ok(None),
        }
    }

    /// The 64-byte settings page: `04 18`, `04 16` `[8]=1`, ACK, one packet, `04 02`.
    pub fn read_settings_page(&mut self) -> Result<Packet> {
        if self.radio.is_some() {
            return Ok(self.shadow_pages(op::READ_SETTINGS, 1, "the settings")?[0]);
        }
        let page = self.read_packets(op::READ_SETTINGS, 1, "the settings read")?[0];
        self.shadow.set(op::READ_SETTINGS, &[page]);
        Ok(page)
    }

    /// `04 18`, `04 17` `[8]=1`, ACK, the page, `04 02`, then read back. The
    /// keyboard erases the page when it ACKs, so only call this with a page
    /// from `with_debounce`.
    pub fn write_settings_page(&mut self, page: &Packet) -> Result<()> {
        if self.radio.is_some() {
            return self.radio_write(
                op::READ_SETTINGS,
                &[*page],
                |g| g.write_single(crate::dongle::CMD_SETTINGS, page),
                "the settings write",
            );
        }
        let u = Upload {
            begin: begin_tx_packet(),
            command: command_packet_param(op::WRITE_SETTINGS, 1),
            data: std::slice::from_ref(page),
            pace: (LONG_MS, 0, STEP_MS),
            end: end_packet(),
            what: "the settings write",
        };
        let r = self.write_checked(
            u.what,
            |d| d.try_write(&u),
            Some(&mut |d| Ok(d.read_settings_page()? == *page)),
        );
        self.note_doubt(op::READ_SETTINGS, r)
    }

    /// Read the key debounce preset (1..=5).
    /// A read to edit from. An all-zero page is re-read a few times first: a
    /// real page ends in AA 55, and an empty read would reset it to factory.
    /// A damaged page (power lost while it was written) starts over too.
    fn read_settings_for_edit(&mut self) -> Result<Packet> {
        let mut page = self.read_settings_page()?;
        for _ in 0..3 {
            if !page.iter().all(|&b| b == 0) && !settings_damaged(&page) {
                break;
            }
            ms(300);
            page = self.read_settings_page()?;
        }
        Ok(if settings_damaged(&page) {
            factory_settings_page()
        } else {
            page
        })
    }

    pub fn debounce(&mut self) -> Result<u8> {
        Ok(debounce_preset(&self.read_settings_page()?))
    }

    /// Read, change only the debounce byte, write, read again and compare.
    /// Returns the preset read back.
    pub fn set_debounce(&mut self, preset: u8) -> Result<u8> {
        let current = self.read_settings_for_edit()?;
        let target = with_debounce(&current, preset)?;
        self.write_settings_page(&target)?;
        Ok(debounce_preset(&target))
    }

    /// Read the idle/sleep preset (0 = off, 1..=3).
    pub fn sleep(&mut self) -> Result<u8> {
        Ok(sleep_preset(&self.read_settings_page()?))
    }

    /// Read, change only the sleep byte, write, read again and compare.
    /// Returns the preset read back.
    pub fn set_sleep(&mut self, preset: u8) -> Result<u8> {
        let current = self.read_settings_for_edit()?;
        let target = with_sleep(&current, preset)?;
        self.write_settings_page(&target)?;
        Ok(sleep_preset(&target))
    }

    /// Read, change only one flag's byte, write, read again and compare.
    /// Returns the flags read back.
    pub fn set_flag(&mut self, flag: Flag, on: bool) -> Result<[bool; 4]> {
        let current = self.read_settings_for_edit()?;
        let target = with_flag(&current, flag, on)?;
        self.write_settings_page(&target)?;
        Ok(flags(&target))
    }

    /// The per-key colour page (`04 18`, `04 22` `[8]=9`, ACK, 9 packets, `04 02`).
    pub fn read_perkey(&mut self) -> Result<Layer9> {
        self.read_pages(op::READ_PERKEY, "the per-key read")
    }

    /// Write the 9-packet per-key page (same steps as a keymap write), read
    /// back and compared. Only call this with a page from `patch_perkey`.
    pub fn write_perkey(&mut self, packets: &Layer9) -> Result<()> {
        self.write_pages(op::WRITE_PERKEY, packets, "the per-key write")
    }

    /// Read the page, change only the listed slots, write and verify. Returns
    /// the page now on the keyboard.
    pub fn set_perkey(&mut self, changes: &[(usize, Option<[u8; 3]>)]) -> Result<Layer9> {
        // Over 2.4G with no saved copy the whole page is built from the
        // colours given (every slot is written anyway).
        let base = if self.is_radio() && self.shadow.get(op::READ_PERKEY).is_none() {
            crate::perkey::blank_perkey()
        } else {
            let page = self.read_perkey()?;
            // A half-written page holds nothing worth keeping.
            let damaged = page.iter().flat_map(|p| p.chunks(4)).any(|e| e[0] == 0xff);
            if damaged {
                crate::perkey::blank_perkey()
            } else {
                page
            }
        };
        let target = patch_perkey(&base, changes);
        self.write_perkey(&target)?;
        Ok(target)
    }

    pub fn read_keymap_raw(&mut self, layer: Layer) -> Result<Layer9> {
        let mut l = self.read_pages(read_keymap_op(layer), "the keymap read")?;
        if self.iso_keys_moved {
            crate::keymap::swap_iso_keys(&mut l);
        }
        crate::keymap::complete_blank_layer(&mut l);
        Ok(l)
    }

    /// 9-packet read: `04 18`, `04 <op>` `[8]=9`, ACK, 9 packets, `04 02`.
    fn read_pages(&mut self, opcode: u8, what: &'static str) -> Result<Layer9> {
        let v = if self.radio.is_some() {
            self.shadow_pages(opcode, KEYMAP_PACKET_COUNT, what)?
        } else {
            self.read_packets(opcode, KEYMAP_PACKET_COUNT, what)?
        };
        let mut packets: Layer9 = [[0; 64]; 9];
        packets.copy_from_slice(&v);
        if self.radio.is_none() {
            self.shadow.set(opcode, &packets);
        }
        Ok(packets)
    }

    /// Read-only probe: `04 18`, then `04 <opcode>` with `[8] = packets`, then
    /// `packets` replies, then `04 02`. Only for read opcodes found in the
    /// firmware (0x05, 0x10, 0x12, 0x14, 0x16, 0x22, 0x26). Returns the
    /// acknowledgement followed by the packets.
    pub fn read_raw(&mut self, opcode: u8, packets: u8) -> Result<Vec<crate::Packet>> {
        if self.radio.is_some() {
            // Only the lighting read is served (from the saved copy).
            if opcode == op::READ_RGB_STATE && packets == 1 {
                let p = self.shadow_pages(op::READ_RGB_STATE, 1, "the lighting")?;
                return Ok(vec![crate::packet::ack_packet(), p[0]]);
            }
            return Err(no_usb());
        }
        let mut out = vec![crate::packet::ack_packet()];
        out.extend(self.read_packets(opcode, usize::from(packets), "the read")?);
        Ok(out)
    }

    /// Writes the 9 packets as given (END has `[8]=1`), reads them back and
    /// returns them.
    pub fn write_keymap_raw(&mut self, layer: Layer, packets: &Layer9) -> Result<Layer9> {
        let mut p = *packets;
        if self.iso_keys_moved {
            crate::keymap::swap_iso_keys(&mut p);
        }
        self.write_pages(write_keymap_op(layer), &p, "the keymap write")?;
        Ok(*packets)
    }

    fn write_pages(&mut self, opcode: u8, packets: &Layer9, what: &'static str) -> Result<()> {
        let id = opcode - 1;
        if self.radio.is_some() {
            use crate::dongle::{CMD_KEYMAP_BASE, CMD_KEYMAP_FN, CMD_PERKEY};
            let cmd = match opcode {
                op::WRITE_KEYMAP_L0 => CMD_KEYMAP_BASE,
                op::WRITE_KEYMAP_L1 => CMD_KEYMAP_FN,
                op::WRITE_PERKEY => CMD_PERKEY,
                _ => return Err(no_usb()),
            };
            return self.radio_write(id, packets, |g| g.write_layer9(cmd, packets), what);
        }
        let u = Upload {
            begin: begin_tx_packet(),
            command: command_packet_param(opcode, KEYMAP_PACKET_COUNT as u8),
            data: packets,
            pace: (KEYMAP_PACKET_MS, LONG_MS, 30),
            end: end_packet_param(1),
            what,
        };
        let r = self.write_checked(
            what,
            |d| d.try_write(&u),
            Some(&mut |d| Ok(d.read_pages(id, what)? == *packets)),
        );
        self.note_doubt(id, r)
    }

    /// The keyboard's current lighting (`04 18`, `04 12` `[8]=1`, ACK, 1 packet,
    /// `04 02`). Read-only.
    pub fn read_rgb_state(&mut self) -> Result<RgbState> {
        let packets = self.read_raw(op::READ_RGB_STATE, 1)?;
        match packets.as_slice() {
            [ack, p] if is_ack(ack) => decode_rgb_state(p)
                .ok_or_else(|| Error::Unexpected("unknown lighting mode on the keyboard".into())),
            _ => Err(Error::NoAck("the lighting read")),
        }
    }

    pub fn set_rgb_state(&mut self, state: &RgbState) -> Result<()> {
        let page = encode_rgb_state(state);
        let what = "the lighting write";
        if self.radio.is_some() {
            return self.radio_write(
                op::READ_RGB_STATE,
                &[page],
                |g| g.write_single(crate::dongle::CMD_RGB, &page),
                what,
            );
        }
        let u = Upload {
            begin: begin_tx_packet(),
            command: command_packet_param(op::WRITE_RGB_STATE, 1),
            data: std::slice::from_ref(&page),
            pace: (STEP_MS, 0, STEP_MS),
            end: end_packet(),
            what,
        };
        let r = self.write_checked(
            what,
            |d| d.try_write(&u),
            Some(&mut |d| Ok(d.read_packets(op::READ_RGB_STATE, 1, what)?[0] == page)),
        );
        if r.is_ok() {
            self.shadow.set(op::READ_RGB_STATE, &[page]);
        }
        self.note_doubt(op::READ_RGB_STATE, r)
    }

    /// Replace every macro on the keyboard with `packets` from
    /// [`crate::macros::encode_macros`]. Same steps as the official
    /// configurator: 04 19, 04 15 with the packet count, the packets, 04 02.
    /// The packets written are read back and compared.
    pub fn write_macros(&mut self, packets: &[crate::Packet]) -> Result<()> {
        if packets.len() > crate::macros::MAX_PACKETS {
            return Err(Error::Unexpected(format!(
                "{} macro packets is more than the keyboard holds",
                packets.len()
            )));
        }
        let mut all = packets.to_vec();
        all.resize(crate::macros::MAX_PACKETS, [0; 64]);
        let what = "the macro write";
        if self.radio.is_some() {
            if !crate::dongle::macros_fit(packets) {
                return Err(Error::Unexpected(MSG_RADIO_MACROS.into()));
            }
            return self.radio_write(op::READ_MACROS, &all, |g| g.write_macros(packets), what);
        }
        let u = Upload {
            begin: begin_tx_rgb_packet(),
            command: command_packet_param(op::WRITE_MACROS, packets.len() as u8),
            data: packets,
            pace: (LONG_MS, 0, STEP_MS),
            end: end_packet(),
            what,
        };
        let r = self.write_checked(
            what,
            |d| d.try_write(&u),
            Some(&mut |d| {
                if packets.is_empty() {
                    return Ok(true);
                }
                Ok(d.read_packets(op::READ_MACROS, packets.len(), what)? == packets)
            }),
        );
        if r.is_ok() {
            self.shadow.set(op::READ_MACROS, &all);
        }
        self.note_doubt(op::READ_MACROS, r)
    }

    /// The raw macro memory: `04 18`, `04 14` `[8]=48`, ACK, 48 packets, `04 02`.
    /// Read-only. Feed the result to [`crate::macros::decode_macros`].
    pub fn read_macros(&mut self) -> Result<Vec<crate::Packet>> {
        if self.radio.is_some() {
            return self.shadow_pages(op::READ_MACROS, crate::macros::MAX_PACKETS, "the macros");
        }
        let out = self.read_packets(
            op::READ_MACROS,
            crate::macros::MAX_PACKETS,
            "the macro read",
        )?;
        self.shadow.set(op::READ_MACROS, &out);
        Ok(out)
    }

    /// One WRITE_CONFIG payload from `config::*_payload`. The AA 55 terminator is
    /// applied to a copy before sending. Nothing can be read back, so only an
    /// acknowledged END counts.
    pub fn write_config(&mut self, payload: &crate::Packet) -> Result<()> {
        let mut payload = *payload;
        apply_terminator(&mut payload);
        let what = "the config write";
        if self.radio.is_some() {
            // The radio's config command (0x0C) only takes the clock.
            if payload[2] != 0x5a {
                return Err(no_usb());
            }
            self.radio_ready()?;
            return self
                .radio()?
                .write_single(crate::dongle::CMD_CLOCK, &payload);
        }
        let began = Instant::now();
        self.write_checked(
            what,
            |d| {
                let now = later(&payload, began.elapsed().as_secs());
                d.try_write(&Upload {
                    begin: begin_tx_packet(),
                    command: command_packet_param(op::WRITE_CONFIG, 1),
                    data: std::slice::from_ref(&now),
                    pace: (LONG_MS, 0, STEP_MS),
                    end: end_packet(),
                    what,
                })
            },
            None,
        )
    }

    /// RGB565 frames (see tft.rs). `progress(sent, total)` after each chunk.
    ///
    /// Sends the first chunk, then waits (up to 5 s) for an input report on the
    /// screen interface before each following chunk and after the last. A stall
    /// is reported as `Error::Unexpected("TFT upload stalled at chunk i/n ...")`
    /// because `Error::Timeout` only carries a static string.
    pub fn upload_image(
        &mut self,
        rgb565: &[u8],
        frame_delays: &[u8],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<()> {
        self.upload_image_cancel(rgb565, frame_delays, progress, &|| false)
    }

    /// Like [`Self::upload_image`], but gives up (with an error) as soon as
    /// `cancel` returns true, checked every 200 ms while waiting.
    pub fn upload_image_cancel(
        &mut self,
        rgb565: &[u8],
        frame_delays: &[u8],
        progress: &mut dyn FnMut(usize, usize),
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        if self.radio.is_some() {
            return Err(Error::Unexpected(MSG_RADIO_IMAGE.into()));
        }
        if self.screen.is_none() {
            return Err(Error::NoScreen);
        }
        let chunks = chunk_image(rgb565, frame_delays);
        let r = self.send_image(&chunks, progress, cancel);
        if r.is_err() {
            // Whatever got through, the keyboard may still be waiting for
            // the rest: leave it alone before the next command.
            self.open = false;
            self.quiet = Some(Instant::now());
        }
        r
    }

    fn send_image(
        &mut self,
        chunks: &[Vec<u8>],
        progress: &mut dyn FnMut(usize, usize),
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        let total = chunks.len();
        self.begin_transaction()?;
        ms(STEP_MS);
        self.control.send_feature(&tft_begin_packet(total))?;
        ms(STEP_MS);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("TFT_BEGIN"));
        }

        let screen = self.screen.as_mut().ok_or(Error::NoScreen)?;
        // A reply left over from an earlier upload would count for this one.
        for _ in 0..64 {
            if screen.read_input(Duration::ZERO)?.is_none() {
                break;
            }
        }
        screen.send_output(&chunks[0])?;
        for i in 0..total {
            let mut got = false;
            let mut waited = Duration::ZERO;
            while waited < STALL {
                if screen.read_input(SLICE)?.is_some() {
                    got = true;
                    break;
                }
                waited += SLICE;
                if cancel() {
                    return Err(Error::Unexpected("upload cancelled".into()));
                }
            }
            if !got {
                return Err(Error::Unexpected(format!(
                    "TFT upload stalled at chunk {i}/{total} (no ack for {}ms)",
                    STALL.as_millis()
                )));
            }
            progress(i + 1, total);
            if i + 1 < total {
                screen.send_output(&chunks[i + 1])?;
            }
        }
        if !self.end_transaction()? {
            return Err(Error::NoAck("the end of the picture"));
        }
        Ok(())
    }

    /// True while a live stream is on (between the first frame and `live_stop`
    /// or the stale guard).
    pub fn live_active(&self) -> bool {
        self.live_on
    }

    /// Send one live frame (opcode 0x20, RAM only): `04 20` with the packet
    /// count, read the ACK, the packets, `04 02`, read. `leds` are `(LED slot,
    /// RGB)` pairs. Returns `Ok(false)` without sending when the last frame was
    /// under 30 ms ago. Only call this on the owner's explicit say-so; tests use
    /// the fake keyboard.
    pub fn live_frame(&mut self, leds: &[(usize, [u8; 3])]) -> Result<bool> {
        use crate::live::{encode_frame, MIN_GAP, OP_LIVE};
        if self.radio.is_some() {
            return Err(Error::Unexpected(MSG_RADIO_LIVE.into()));
        }
        if self.open || self.recovering() {
            return Err(Error::Unexpected("the keyboard is busy".into()));
        }
        let packets = encode_frame(leds)?;
        if self.last_live.is_some_and(|t| t.elapsed() < MIN_GAP) {
            return Ok(false);
        }
        self.last_live = Some(Instant::now());
        if !self.live_on {
            self.live_count = 0;
        }
        self.live_count += 1;
        self.live_on = true;
        let began = Instant::now();
        self.live_trace.clear();
        self.live_refused = false;
        let sent = (|| {
            self.control
                .send_feature(&command_packet_param(OP_LIVE, packets.len() as u8))?;
            ms(5);
            let reply = self.control.receive_feature()?;
            self.live_trace.push(format!(
                "begin reply {}",
                crate::packet::to_hex(&reply[..reply.len().min(8)])
            ));
            // The driver sends the begin once more at once when the status
            // byte is 0xFF (busy), and drops the frame if that fails too.
            let reply = if reply.get(3) == Some(&0xff) {
                self.control
                    .send_feature(&command_packet_param(OP_LIVE, packets.len() as u8))?;
                ms(5);
                let again = self.control.receive_feature()?;
                self.live_trace.push(format!(
                    "begin retry reply {}",
                    crate::packet::to_hex(&again[..again.len().min(8)])
                ));
                again
            } else {
                reply
            };
            if !is_ack(&reply) {
                let n = reply.len().min(8);
                self.live_refused = true;
                return Err(Error::Unexpected(format!(
                    "no acknowledge for the live frame {} (reply {})",
                    self.live_count,
                    crate::packet::to_hex(&reply[..n])
                )));
            }
            for p in &packets {
                if began.elapsed() > crate::live::FRAME_BUDGET {
                    return Err(Error::Unexpected("the live frame took over 100 ms".into()));
                }
                self.control.send_feature(p)?;
                ms(2);
            }
            self.control.send_feature(&end_packet())?;
            // The driver waits 5 ms between the set and the get of every
            // single command, this one included.
            ms(5);
            let end = self.control.receive_feature()?;
            self.live_trace.push(format!(
                "end reply {} after {} ms",
                crate::packet::to_hex(&end[..end.len().min(8)]),
                began.elapsed().as_millis()
            ));
            Ok(())
        })();
        // A refused begin started nothing, so the stream stays on; the caller
        // decides when to give up.
        if sent.is_err() && !self.live_refused {
            self.live_on = false;
            // It may be waiting for the rest of the frame.
            self.quiet = Some(Instant::now());
        }
        sent.map(|_| true)
    }

    /// True when the last live frame failed only because the keyboard refused
    /// the begin: nothing was started, so the next frame may simply try again.
    pub fn live_refused(&self) -> bool {
        self.live_refused
    }

    /// What the keyboard answered during the last live frame (for diagnosis).
    pub fn live_trace(&self) -> &[String] {
        &self.live_trace
    }

    /// Stop streaming. Nothing more is sent: the keyboard returns to its
    /// stored lighting about 5 s after the last frame, and config writes stay
    /// refused for 6 s.
    pub fn live_stop(&mut self) {
        self.live_on = false;
    }

    /// Stale guard: if frames stopped for a second, stop the stream. True when
    /// it stopped just now.
    pub fn live_tick(&mut self) -> bool {
        let stale = self
            .last_live
            .is_some_and(|t| t.elapsed() > crate::live::STALE);
        if self.live_on && stale {
            self.live_on = false;
            return true;
        }
        false
    }

    /// True while config writes are refused (a live frame was sent under 6 s ago).
    pub fn live_guarded(&self) -> bool {
        self.last_live
            .is_some_and(|t| t.elapsed() < crate::live::CONFIG_GUARD)
    }

    /// Test hook: pretend the last frame was `by` ago.
    #[doc(hidden)]
    pub fn live_backdate(&mut self, by: Duration) {
        self.last_live = self.last_live.map(|t| t - by);
    }

    fn begin_transaction(&mut self) -> Result<()> {
        self.begin_with(&begin_tx_packet())
    }

    /// Nothing is sent to flash while the keyboard may still be streaming.
    fn guard(&self) -> Result<()> {
        if let Some(t) = self.last_live {
            if t.elapsed() < crate::live::CONFIG_GUARD {
                return Err(Error::Unexpected(
                    "live lighting just ran; wait 6 seconds".into(),
                ));
            }
        }
        Ok(())
    }

    /// Every read and write starts here, so all of them wait out live
    /// lighting and a write that failed halfway.
    fn begin_with(&mut self, begin: &Packet) -> Result<()> {
        self.guard()?;
        self.settle();
        self.open = true;
        self.control.send_feature(begin)?;
        ms(STEP_MS);
        // Not acknowledged: it was taken as page data.
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("the start of a transfer"));
        }
        Ok(())
    }

    fn end_transaction(&mut self) -> Result<bool> {
        self.end_with(&end_packet(), STEP_MS)
    }

    /// Sends END. Unless it is acknowledged the keyboard is left alone for a
    /// while: it may be waiting for more.
    fn end_with(&mut self, end: &Packet, wait: u64) -> Result<bool> {
        self.open = false;
        let reply = (|| {
            self.control.send_feature(end)?;
            ms(wait);
            self.control.receive_feature()
        })();
        self.quiet = match &reply {
            Ok(r) if is_ack(r) => None,
            _ => Some(Instant::now()),
        };
        reply.map(|r| is_ack(&r))
    }
}

/// The device info page starts with the same bytes on every ND75: the USB
/// vendor and product at `[4]`. Anything else is not that page, and the
/// version in it decides where the ISO keys are.
fn check_info(page: &Packet) -> Result<()> {
    if page[4..8] == [0xb5, 0x36, 0xa7, 0x2b] {
        Ok(())
    } else {
        Err(Error::Unexpected(
            "the keyboard's device info looks wrong".into(),
        ))
    }
}

/// Power lost while the settings page was written leaves 0xFF in it, or no
/// end marker.
fn settings_damaged(page: &Packet) -> bool {
    !page.iter().all(|&b| b == 0) && (page[62..] == [0xff, 0xff] || page[..9].contains(&0xff))
}

/// A clock payload `secs` later, for a second try. Left alone across midnight
/// (the date fields are not worked out again) and for other payloads.
fn later(payload: &Packet, secs: u64) -> Packet {
    let mut p = *payload;
    if p[2] == 0x5a {
        let t = u64::from(p[6]) * 3600 + u64::from(p[7]) * 60 + u64::from(p[8]) + secs;
        if t < 86_400 {
            p[6] = (t / 3600) as u8;
            p[7] = (t / 60 % 60) as u8;
            p[8] = (t % 60) as u8;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_copy_gives_a_calm_note() {
        let d = Nd75Device::new(Box::new(NoUsb), None);
        let e = d
            .shadow_pages(op::READ_MACROS, 48, "the macros")
            .unwrap_err();
        let n = wireless_note(&e.to_string()).unwrap();
        assert!(n.starts_with("No saved copy of the macros yet."));
        // A prefix added by the UI doesn't hide it.
        let n = wireless_note("Couldn't read the keymap: no saved copy of the base keymap: x");
        assert!(n.unwrap().contains("the base keymap"));
    }

    #[test]
    fn the_other_radio_limits_have_notes() {
        for m in [
            MSG_RADIO_IMAGE,
            MSG_RADIO_MACROS,
            MSG_RADIO_LIVE,
            MSG_NO_USB,
        ] {
            assert!(wireless_note(m).is_some(), "{m}");
        }
        assert!(wireless_note("The keyboard didn't acknowledge the write").is_none());
    }
}
