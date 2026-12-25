//! Music bars over the 2.4G dongle. The keyboard draws the bars itself (15
//! columns of up to 6 LEDs); this only sends a level per column and a colour
//! index for lit and unlit LEDs, about 15 times a second (the Windows driver
//! sends one every 30 ms). RAM only; the keyboard returns to its normal
//! lighting by itself a moment after the frames stop.
use crate::live_music::{Capture, SharedSpectrum, Spectrum, BANDS};
use nd75_protocol::dongle::{Dongle, MUSIC_COLUMNS, MUSIC_ROWS};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Bands each column listens to (the loudest one counts).
const SPAN: usize = 4;
const FRAME_GAP: Duration = Duration::from_millis(66);
/// Write failures in a row before it gives up.
const MAX_FAILS: u32 = 20;

/// The keyboard's colour indices, read from its firmware (`0x63C2`).
pub const COLOURS: [(u8, &str); 12] = [
    (1, "Green, yellow, red"),
    (2, "Rainbow"),
    (3, "Reverse rainbow"),
    (4, "Gradient"),
    (5, "Spectrum cycle"),
    (6, "White"),
    (7, "Red"),
    (8, "Orange"),
    (9, "Yellow"),
    (11, "Green"),
    (10, "Blue"),
    (0, "Off"),
];

/// 0..=6 LEDs lit per column. Squared, like the USB music mode, so quiet
/// passages don't light the top.
pub fn levels(sp: &Spectrum) -> [u8; MUSIC_COLUMNS] {
    std::array::from_fn(|c| {
        let first = (c * (BANDS - SPAN) + (MUSIC_COLUMNS - 1) / 2) / (MUSIC_COLUMNS - 1);
        let loud = sp.bands[first..first + SPAN]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max);
        ((loud * loud * f32::from(MUSIC_ROWS)).round() as u8).min(MUSIC_ROWS)
    })
}

pub struct WirelessMusic {
    stop: Arc<AtomicBool>,
    colours: Arc<Mutex<(u8, u8)>>,
    error: Arc<Mutex<Option<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl WirelessMusic {
    /// Through the emulated keyboard's dongle when `emulator` is given, else
    /// the real one.
    pub fn start(lit: u8, rest: u8, emulator: Option<nd75_emu::Emulator>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let colours = Arc::new(Mutex::new((lit, rest)));
        let error = Arc::new(Mutex::new(None));
        let (st, co, er) = (stop.clone(), colours.clone(), error.clone());
        let handle = std::thread::Builder::new()
            .name("nd75-wmusic".into())
            .spawn(move || {
                if let Err(e) = run(&st, &co, emulator) {
                    if let Ok(mut g) = er.lock() {
                        *g = Some(e);
                    }
                }
            })
            .ok();
        Self {
            stop,
            colours,
            error,
            handle,
        }
    }

    pub fn set_colours(&self, lit: u8, rest: u8) {
        if let Ok(mut g) = self.colours.lock() {
            *g = (lit, rest);
        }
    }

    /// Why it stopped, once.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok()?.take()
    }

    pub fn running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }
}

impl Drop for WirelessMusic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// How often the idle timer is reset while the bars run.
const KEEP_AWAKE_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

fn run(
    stop: &AtomicBool,
    colours: &Mutex<(u8, u8)>,
    emulator: Option<nd75_emu::Emulator>,
) -> Result<(), String> {
    let shared: SharedSpectrum = Arc::new(Mutex::new(Spectrum::default()));
    let mut capture = Capture::start(shared.clone())?;
    let mut dongle = match emulator {
        Some(e) => Dongle::over(e.open_dongle()),
        None => Dongle::open().map_err(|e| e.to_string())?,
    };
    let mut fails = 0u32;
    // Music frames don't reset the keyboard's idle timer, so ask it now and
    // then or it falls asleep after its sleep time (1 minute at the shortest).
    let mut alive = std::time::Instant::now();
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(FRAME_GAP);
        if alive.elapsed() >= KEEP_AWAKE_EVERY {
            dongle.keep_awake();
            alive = std::time::Instant::now();
        }
        if capture.source() != crate::audio_source::chosen().as_deref() {
            // The audio source was changed in the UI.
            drop(capture);
            capture = Capture::start(shared.clone())?;
        }
        if capture.ended() {
            return Err(crate::live_music::ENDED.into());
        }
        let sp = shared.lock().map(|g| *g).unwrap_or_default();
        let (lit, rest) = colours.lock().map(|g| *g).unwrap_or((1, 0));
        match dongle.write_music(lit, rest, &levels(&sp)) {
            Ok(()) => fails = 0,
            Err(e) => {
                fails += 1;
                if fails >= MAX_FAILS {
                    return Err(format!("The dongle stopped answering: {e}"));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_lights_nothing_and_full_scale_lights_every_row() {
        assert_eq!(levels(&Spectrum::default()), [0; MUSIC_COLUMNS]);
        let loud = Spectrum {
            amp: 1.0,
            bands: [1.0; BANDS],
        };
        assert_eq!(levels(&loud), [MUSIC_ROWS; MUSIC_COLUMNS]);
    }

    #[test]
    fn each_column_listens_to_its_own_bands() {
        let mut sp = Spectrum::default();
        // The last four bands only move the last column.
        for b in &mut sp.bands[BANDS - SPAN..] {
            *b = 1.0;
        }
        let l = levels(&sp);
        assert_eq!(l[MUSIC_COLUMNS - 1], MUSIC_ROWS);
        assert!(l[..MUSIC_COLUMNS - 1].iter().all(|&v| v == 0));
    }

    #[test]
    fn quiet_sound_stays_low() {
        let sp = Spectrum {
            amp: 0.3,
            bands: [0.3; BANDS],
        };
        // 0.3 squared is 0.09, about half a row: rounds to 1 at most.
        assert!(levels(&sp).iter().all(|&v| v <= 1));
    }
}
