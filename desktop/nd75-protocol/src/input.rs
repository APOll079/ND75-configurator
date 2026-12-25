//! Read-only view of the keyboard's own USB input reports, so the key tester
//! can see keys the OS hides from the app (Caps Lock, Win, left/right mods).
//!
//! Layout is from static analysis of the descriptors, not yet confirmed on
//! hardware: interface 0 is a boot keyboard (8 bytes, `[mods, 0, k1..k6]`),
//! interface 1 has report ids, id 1 being NKRO (`01` + 15-byte bitmap).
//! Only keyboard-class interfaces (usage page 0x01) are opened, and only
//! `read_timeout` is ever called.
use std::collections::BTreeSet;

/// Usages currently held (0x04..=0x77 keys, 0xE0..=0xE7 modifiers).
pub type Held = BTreeSet<u8>;

/// Parse one input report into the usages it holds. `None` for reports that
/// aren't keyboard reports (other ids, odd lengths).
pub fn parse_report(b: &[u8]) -> Option<Held> {
    match b.len() {
        // Boot report, or the same with a leading report id 0.
        9 if b[0] == 0 => parse_boot(&b[1..]),
        8 => parse_boot(b),
        16 if b[0] == 1 => Some(parse_bitmap(&b[1..])),
        _ => None,
    }
}

fn parse_boot(b: &[u8]) -> Option<Held> {
    if b.len() != 8 || b[1] != 0 {
        return None;
    }
    let mut held = Held::new();
    for bit in 0..8 {
        if b[0] & (1 << bit) != 0 {
            held.insert(0xe0 + bit);
        }
    }
    // A key bound to a code above 0x77 fills a slot too; the other keys and the
    // modifiers held with it still count.
    held.extend(b[2..].iter().copied().filter(|k| (4..=0x77).contains(k)));
    Some(held)
}

fn parse_bitmap(map: &[u8]) -> Held {
    let mut held = Held::new();
    for u in 4u8..=0x77 {
        let (byte, bit) = (u as usize / 8, u % 8);
        if map.get(byte).is_some_and(|v| v & (1 << bit) != 0) {
            held.insert(u);
        }
    }
    held
}

#[cfg(feature = "hid")]
pub use watcher::Watcher;

#[cfg(feature = "hid")]
mod watcher {
    use super::{parse_report, Held};
    use crate::commands::{PRODUCT_ID, VENDOR_ID};
    use crate::dongle::DONGLE_IDS;
    use hidapi::HidApi;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The thread ends on its own if nobody asks for the keys for this long.
    const IDLE: Duration = Duration::from_secs(3);

    #[derive(Default)]
    struct Shared {
        /// Latest state per open interface.
        held: Mutex<Vec<Held>>,
        stop: AtomicBool,
        /// The thread has ended because opening or reading failed.
        failed: AtomicBool,
        /// The thread has ended (for any reason).
        done: AtomicBool,
        /// At least one keyboard report has been understood.
        reporting: AtomicBool,
        polled: Mutex<Option<Instant>>,
    }

    /// Background reader of the keyboard's input reports.
    pub struct Watcher {
        shared: Arc<Shared>,
    }

    impl Watcher {
        pub fn start() -> Self {
            let shared = Arc::new(Shared::default());
            *shared.polled.lock().unwrap() = Some(Instant::now());
            let s = shared.clone();
            std::thread::spawn(move || {
                if run(&s).is_none() {
                    s.failed.store(true, Ordering::Relaxed);
                }
                s.done.store(true, Ordering::Relaxed);
            });
            Self { shared }
        }

        /// Usages held now. Also tells the thread it is still wanted.
        pub fn held(&self) -> Held {
            *self.shared.polled.lock().unwrap() = Some(Instant::now());
            self.shared
                .held
                .lock()
                .unwrap()
                .iter()
                .flatten()
                .copied()
                .collect()
        }

        /// A keyboard report has arrived, so `held` can be trusted.
        pub fn reporting(&self) -> bool {
            self.shared.reporting.load(Ordering::Relaxed)
        }

        /// Opening or reading failed; the caller should use another source.
        pub fn failed(&self) -> bool {
            self.shared.failed.load(Ordering::Relaxed)
        }

        /// The thread has ended, failed or not.
        pub fn done(&self) -> bool {
            self.shared.done.load(Ordering::Relaxed)
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            self.shared.stop.store(true, Ordering::Relaxed);
        }
    }

    fn run(s: &Shared) -> Option<()> {
        let api = HidApi::new().ok()?;
        // The cable, or the 2.4G dongle. A dongle goes by other makers' ids,
        // so it has to have the dongle's vendor interface too.
        let dongle = |id: (u16, u16)| {
            DONGLE_IDS.contains(&id)
                && api
                    .device_list()
                    .any(|d| (d.vendor_id(), d.product_id()) == id && d.usage_page() >= 0xff00)
        };
        let devs: Vec<_> = api
            .device_list()
            .filter(|d| {
                let id = (d.vendor_id(), d.product_id());
                (id == (VENDOR_ID, PRODUCT_ID) || dongle(id))
                    // Keyboard class only; never the vendor interfaces.
                    && d.usage_page() == 0x01
                    && d.usage() != 0x02
            })
            .filter_map(|d| d.open_device(&api).ok())
            .collect();
        if devs.is_empty() {
            return None;
        }
        *s.held.lock().unwrap() = vec![Held::new(); devs.len()];
        let mut buf = [0u8; 64];
        while !s.stop.load(Ordering::Relaxed) {
            let wanted = s.polled.lock().unwrap().is_some_and(|t| t.elapsed() < IDLE);
            if !wanted {
                return Some(());
            }
            for (i, dev) in devs.iter().enumerate() {
                match dev.read_timeout(&mut buf, 10) {
                    Ok(0) => {}
                    Ok(n) => {
                        if let Some(h) = parse_report(&buf[..n]) {
                            s.held.lock().unwrap()[i] = h;
                            s.reporting.store(true, Ordering::Relaxed);
                        }
                    }
                    Err(_) => return None,
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[u8]) -> Held {
        v.iter().copied().collect()
    }

    #[test]
    fn boot_report_gives_modifiers_and_keys() {
        let r = [0b0000_1010, 0, 0x04, 0x39, 0, 0, 0, 0];
        assert_eq!(parse_report(&r), Some(set(&[0xe1, 0xe3, 0x04, 0x39])));
        let r = [0b1001_0000, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_report(&r), Some(set(&[0xe4, 0xe7])));
    }

    #[test]
    fn boot_report_with_report_id_zero() {
        let r = [0, 0x01, 0, 0x2a, 0, 0, 0, 0, 0];
        assert_eq!(parse_report(&r), Some(set(&[0xe0, 0x2a])));
    }

    #[test]
    fn empty_and_rollover_reports() {
        assert_eq!(parse_report(&[0; 8]), Some(Held::new()));
        let r = [0, 0, 1, 1, 1, 1, 1, 1];
        assert_eq!(parse_report(&r), Some(Held::new()));
    }

    #[test]
    fn nkro_bitmap() {
        let mut r = [0u8; 16];
        r[0] = 1;
        for u in [0x04usize, 0x39, 0x77] {
            r[1 + u / 8] |= 1 << (u % 8);
        }
        assert_eq!(parse_report(&r), Some(set(&[0x04, 0x39, 0x77])));
    }

    #[test]
    fn unknown_reports_are_ignored() {
        assert_eq!(parse_report(&[]), None);
        assert_eq!(parse_report(&[2, 1, 0, 0]), None);
        let mut r = [0u8; 16];
        r[0] = 3;
        assert_eq!(parse_report(&r), None);
        assert_eq!(parse_report(&[0; 5]), None);
    }

    #[test]
    fn a_code_the_tester_does_not_know_hides_no_other_key() {
        let r = [0x02, 0, 0x04, 0x87, 0x05, 0, 0, 0];
        assert_eq!(parse_report(&r), Some(set(&[0xe1, 0x04, 0x05])));
        let r = [0, 0, 0xff, 0, 0, 0, 0, 0];
        assert_eq!(parse_report(&r), Some(Held::new()));
    }
}
