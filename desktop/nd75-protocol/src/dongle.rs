//! The 2.4G dongle's own protocol (see `docs/FIRMWARE_NOTES.md`, rounds 9 and
//! 9b). 32-byte frames: `[0]` command, `[1]` length, `[2]` chunk, `[3..30]`
//! data, `[31]` sum of bytes 0..30. Only the two read commands the Windows
//! driver uses are here: device info (0x02) and battery percent (0x20).
use crate::{Error, Result};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

/// (vendor, product) pairs seen: the driver's dongle and the Microdia one.
pub const DONGLE_IDS: [(u16, u16); 2] = [(0x05AC, 0x024F), (0x0C45, 0xFEFE)];
/// The vendor interface the driver talks to (`MI_03`).
const INTERFACE: i32 = 3;

pub const CMD_INFO: u8 = 0x02;
pub const CMD_BATTERY: u8 = 0x20;
/// Writes the lighting state (the radio twin of USB 0x13). One frame, data is
/// the first 28 bytes of the 64-byte state packet (its `AA 55` sits at 14, 15).
pub const CMD_RGB: u8 = 0x05;
/// Music bars: the keyboard draws 15 columns of up to 6 LEDs itself, from a
/// level per column and a colour index for lit and unlit LEDs (RAM only; it
/// returns to the normal lighting by itself when frames stop).
pub const CMD_MUSIC: u8 = 0x0b;
/// Per-key colours: the same 576-byte page the USB path writes to flash
/// `0x9C00`, in 21 frames of 28 bytes (the last one 16). The keyboard erases
/// the page when frame 0 lands, so all frames must follow.
pub const CMD_PERKEY: u8 = 0x14;
pub const PERKEY_FRAMES: usize = 21;
const PERKEY_BYTES: usize = 576;

/// The frames for a per-key page (report id included).
pub fn perkey_frames(page: &crate::keymap::Layer9) -> Vec<[u8; 33]> {
    let flat: Vec<u8> = page.iter().flatten().copied().collect();
    debug_assert_eq!(flat.len(), PERKEY_BYTES);
    (0..PERKEY_FRAMES)
        .map(|i| {
            let start = i * 28;
            let n = (PERKEY_BYTES - start).min(28);
            let mut f = [0u8; 33];
            f[1] = CMD_PERKEY;
            f[2] = if n == 28 { 0x1c } else { n as u8 };
            f[3] = i as u8;
            f[4..4 + n].copy_from_slice(&flat[start..start + n]);
            f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            f
        })
        .collect()
}
/// Columns the keyboard draws.
pub const MUSIC_COLUMNS: usize = 15;
/// Highest level per column.
pub const MUSIC_ROWS: u8 = 6;

/// The bars frame, report id included: `[3]` colour index of lit LEDs, `[4]`
/// of the rest, `[6..21]` the column levels (0..=6).
pub fn music_frame(lit: u8, rest: u8, levels: &[u8; MUSIC_COLUMNS]) -> [u8; 33] {
    let mut f = [0u8; 33];
    f[1] = CMD_MUSIC;
    f[2] = 0x1c;
    f[4] = lit;
    f[5] = rest;
    for (i, l) in levels.iter().enumerate() {
        f[7 + i] = (*l).min(MUSIC_ROWS);
    }
    f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f
}

/// A frame with report id 0 in front, ready for `HidDevice::write`.
pub fn frame(cmd: u8, len: u8) -> [u8; 33] {
    let mut f = [0u8; 33];
    f[1] = cmd;
    f[2] = len;
    f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f
}

/// Whether `reply` (32 bytes, no report id) is a valid answer to `cmd`/`len`.
pub fn reply_ok(reply: &[u8], cmd: u8, len: u8) -> bool {
    reply.len() >= 32
        && reply[0] == cmd
        && reply[1] == len
        && reply[2] == 0
        && reply[..31].iter().fold(0u8, |a, &b| a.wrapping_add(b)) == reply[31]
}

pub struct Dongle {
    dev: HidDevice,
}

/// Whether a dongle is on the bus.
pub fn is_present() -> bool {
    HidApi::new()
        .map(|api| {
            api.device_list()
                .any(|d| DONGLE_IDS.contains(&(d.vendor_id(), d.product_id())))
        })
        .unwrap_or(false)
}

impl Dongle {
    pub fn open() -> Result<Self> {
        let api = HidApi::new().map_err(|e| Error::Io(e.to_string()))?;
        let info = api
            .device_list()
            .find(|d| {
                DONGLE_IDS.contains(&(d.vendor_id(), d.product_id()))
                    && d.interface_number() == INTERFACE
            })
            .ok_or(Error::NotFound)?;
        let dev = info.open_device(&api).map_err(|e| {
            let m = e.to_string();
            if m.to_lowercase().contains("permission denied") {
                Error::Permission
            } else {
                Error::Io(m)
            }
        })?;
        Ok(Self { dev })
    }

    /// Writes one command and waits for its echo, as the driver does: up to
    /// 20 reads, 10 ms apart. Returns the 32-byte reply.
    fn ask(&mut self, cmd: u8, len: u8) -> Result<[u8; 32]> {
        self.dev
            .write(&frame(cmd, len))
            .map_err(|e| Error::Io(e.to_string()))?;
        for _ in 0..20 {
            let mut buf = [0u8; 64];
            match self.dev.read_timeout(&mut buf, 10) {
                Ok(n) if n >= 32 && reply_ok(&buf[..n], cmd, len) => {
                    let mut r = [0u8; 32];
                    r.copy_from_slice(&buf[..32]);
                    return Ok(r);
                }
                Ok(_) => {}
                Err(e) => return Err(Error::Io(e.to_string())),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(Error::Timeout("the dongle"))
    }

    /// Sends the lighting state and returns the raw 32-byte reply. Only for the
    /// hardware probe; the app does not call this yet.
    pub fn write_rgb(&mut self, state: &crate::rgb::RgbState) -> Result<[u8; 32]> {
        let page = crate::rgb::encode_rgb_state(state);
        let mut f = [0u8; 33];
        f[1] = CMD_RGB;
        f[2] = 1;
        f[4..32].copy_from_slice(&page[..28]);
        f[32] = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        self.dev.write(&f).map_err(|e| Error::Io(e.to_string()))?;
        for _ in 0..20 {
            let mut buf = [0u8; 64];
            match self.dev.read_timeout(&mut buf, 10) {
                Ok(n) if n >= 32 && buf[0] == CMD_RGB => {
                    let mut r = [0u8; 32];
                    r.copy_from_slice(&buf[..32]);
                    return Ok(r);
                }
                Ok(_) => {}
                Err(e) => return Err(Error::Io(e.to_string())),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(Error::Timeout("the dongle"))
    }

    /// Writes a whole per-key page. Every frame must be echoed back (the
    /// driver waits up to 20 reads for each); stops at the first that is not.
    pub fn write_perkey(&mut self, page: &crate::keymap::Layer9) -> Result<()> {
        for (i, f) in perkey_frames(page).iter().enumerate() {
            self.dev.write(f).map_err(|e| Error::Io(e.to_string()))?;
            // The keyboard erases the page while frame 0 is handled, so give
            // it much longer than the others.
            let tries = if i == 0 { 150 } else { 20 };
            let mut acked = false;
            let mut seen: Vec<String> = Vec::new();
            for _ in 0..tries {
                let mut buf = [0u8; 64];
                match self.dev.read_timeout(&mut buf, 10) {
                    Ok(n) if n >= 32 && buf[..3] == f[1..4] => {
                        acked = true;
                        break;
                    }
                    Ok(n) if n > 0 => {
                        let h: String = buf[..6.min(n)]
                            .iter()
                            .map(|b| format!("{b:02x} "))
                            .collect();
                        if seen.len() < 3 && !seen.contains(&h) {
                            seen.push(h);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => return Err(Error::Io(e.to_string())),
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if !acked {
                let got = if seen.is_empty() {
                    "no reply at all".to_string()
                } else {
                    format!("other replies: {}", seen.join("| ").trim_end())
                };
                return Err(Error::Unexpected(format!(
                    "the keyboard did not acknowledge per-key chunk {i} of {PERKEY_FRAMES} ({got})"
                )));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// One bars frame. The reply (an echo) is read if it is there but not
    /// waited for. Returns an error only when the write itself fails.
    pub fn write_music(&mut self, lit: u8, rest: u8, levels: &[u8; MUSIC_COLUMNS]) -> Result<()> {
        self.dev
            .write(&music_frame(lit, rest, levels))
            .map_err(|e| Error::Io(e.to_string()))?;
        let mut buf = [0u8; 64];
        let _ = self.dev.read_timeout(&mut buf, 5);
        Ok(())
    }

    /// The keyboard's own info page, forwarded: bytes 3..31 of the reply.
    pub fn info(&mut self) -> Result<[u8; 28]> {
        let r = self.ask(CMD_INFO, 0)?;
        let mut o = [0u8; 28];
        o.copy_from_slice(&r[3..31]);
        Ok(o)
    }

    /// Battery percent 0..=100. `None` when the dongle reports 0 (the driver
    /// ignores that too: the keyboard is asleep or not linked).
    pub fn battery_percent(&mut self) -> Result<Option<u8>> {
        let r = self.ask(CMD_BATTERY, 1)?;
        Ok((r[3] != 0).then_some(r[3].min(100)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_match_the_hardware_capture() {
        let f = frame(CMD_INFO, 0);
        assert_eq!((f[0], f[1], f[2], f[32]), (0, 2, 0, 2));
        let f = frame(CMD_BATTERY, 1);
        assert_eq!((f[1], f[2], f[3], f[32]), (0x20, 1, 0, 0x21));
    }

    #[test]
    fn perkey_frames_reassemble_the_page() {
        use crate::perkey::{blank_perkey, patch_perkey};
        let page = patch_perkey(
            &blank_perkey(),
            &[(3, Some([1, 2, 3])), (143, Some([9, 8, 7]))],
        );
        let frames = perkey_frames(&page);
        assert_eq!(frames.len(), PERKEY_FRAMES);
        let mut data = Vec::new();
        for (i, f) in frames.iter().enumerate() {
            assert_eq!((f[1], f[3] as usize), (CMD_PERKEY, i));
            let n = if i == PERKEY_FRAMES - 1 { 16 } else { 28 };
            assert_eq!(f[2] as usize, if n == 28 { 0x1c } else { n });
            data.extend_from_slice(&f[4..4 + n]);
            assert!(f[4 + n..32].iter().all(|&b| b == 0));
            assert_eq!(f[32], f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b)));
        }
        let flat: Vec<u8> = page.iter().flatten().copied().collect();
        assert_eq!(data, flat);
        // The page's AA 55 sits at offset 574, in the last frame.
        assert_eq!(&data[574..], &[0xaa, 0x55]);
    }

    #[test]
    fn music_frame_layout() {
        let mut lv = [0u8; MUSIC_COLUMNS];
        lv[0] = 6;
        lv[14] = 9;
        let f = music_frame(3, 1, &lv);
        // payload [0]=cmd [1]=len [2]=chunk [3]=lit [4]=rest [5]=0 [6..21]=levels
        assert_eq!(&f[1..5], &[0x0b, 0x1c, 0, 3]);
        assert_eq!((f[5], f[6]), (1, 0));
        assert_eq!((f[7], f[21]), (6, 6));
        let sum = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        assert_eq!(f[32], sum);
    }

    #[test]
    fn replies_from_the_capture_pass() {
        let mut r = [0u8; 32];
        r[..3].copy_from_slice(&[0x20, 1, 0]);
        r[3] = 0x64;
        r[31] = 0x85;
        assert!(reply_ok(&r, CMD_BATTERY, 1));
        r[31] = 0x84;
        assert!(!reply_ok(&r, CMD_BATTERY, 1));
        let mut i = [0u8; 32];
        i[..11].copy_from_slice(&[2, 0, 0, 0x40, 0x30, 0, 0, 0xb5, 0x36, 0xa7, 0x2b]);
        i[11] = 3;
        i[12] = 1;
        i[13] = 0xff;
        i[14] = 0xff;
        i[31] = 0x31;
        assert!(reply_ok(&i, CMD_INFO, 0));
    }
}
