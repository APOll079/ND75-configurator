//! The live engine: a thread that computes frames from the chosen source and
//! hands them to the worker. Frames are produced here, not in the UI, so the
//! stream keeps going when the window is hidden.

use crate::live_fx::{effect_frame, Frame, Fx, LiveKey};
use crate::live_music::{rhythm_frame, Capture, RhythmParams, SharedSpectrum, Spectrum};
use crate::live_screen::{ambilight_frame, spawn_sampler, Grid, SharedGrid};
use crate::worker::LiveSink;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Time between frames. The keyboard drops back to its own effect when the
/// last frame began more than about 100 ms ago (50 ticks of 2 ms, at 48 MHz),
/// and the Windows driver ticks every 30 ms; 80 ms left only 20 ms of slack.
/// (Not measured on hardware; see docs/FIRMWARE_NOTES.md, Round 10c.)
pub const FRAME_EVERY: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Effect,
    Music,
    Screen,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveSettings {
    pub source: Source,
    pub fx: Fx,
    pub colour: [u8; 3],
    /// 1..5
    pub speed: u8,
    /// 1..5
    pub brightness: u8,
    pub rhythm: RhythmParams,
    pub saturation: f32,
}

impl Default for LiveSettings {
    fn default() -> Self {
        Self {
            source: Source::Effect,
            fx: Fx::RainbowWave,
            colour: [0, 180, 255],
            speed: 3,
            brightness: 3,
            rhythm: RhythmParams::default(),
            saturation: 0.5,
        }
    }
}

/// The frame for these settings at time `t`; `sp` and `grid` are the latest
/// music and screen snapshots.
pub fn compute(s: &LiveSettings, keys: &[LiveKey], t: f32, sp: &Spectrum, grid: &Grid) -> Frame {
    match s.source {
        Source::Effect => effect_frame(s.fx, s.colour, s.speed, s.brightness, keys, t),
        Source::Music => {
            let p = RhythmParams {
                brightness: s.brightness,
                ..s.rhythm
            };
            rhythm_frame(&p, sp, keys, t)
        }
        Source::Screen => ambilight_frame(grid, keys, s.brightness, s.saturation),
    }
}

pub struct Engine {
    stop: Arc<AtomicBool>,
    settings: Arc<Mutex<LiveSettings>>,
    error: Arc<Mutex<Option<String>>>,
    handle: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(sink: LiveSink, keys: Vec<LiveKey>, settings: LiveSettings) -> Engine {
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(settings));
        let error = Arc::new(Mutex::new(None));
        let (st, se, er) = (stop.clone(), shared.clone(), error.clone());
        let handle = std::thread::Builder::new()
            .name("nd75-live".into())
            .spawn(move || run(sink, keys, st, se, er))
            .ok();
        Engine {
            stop,
            settings: shared,
            error,
            handle,
        }
    }

    pub fn update(&self, s: LiveSettings) {
        if let Ok(mut g) = self.settings.lock() {
            *g = s;
        }
    }

    /// A source problem (no audio tool, no grim), once.
    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok()?.take()
    }

    pub fn running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }

    /// Stop and wait for the thread; it sends the stop to the worker.
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn run(
    sink: LiveSink,
    keys: Vec<LiveKey>,
    stop: Arc<AtomicBool>,
    settings: Arc<Mutex<LiveSettings>>,
    error: Arc<Mutex<Option<String>>>,
) {
    let spectrum: SharedSpectrum = Arc::new(Mutex::new(Spectrum::default()));
    let grid: SharedGrid = Arc::new(Mutex::new(Grid::blank()));
    let mut capture: Option<Capture> = None;
    let sampler_stop = Arc::new(AtomicBool::new(false));
    let mut sampling = false;
    let start = Instant::now();
    let mut next = start;
    while !stop.load(Ordering::SeqCst) {
        let s = settings.lock().map(|g| *g).unwrap_or_default();
        if capture
            .as_ref()
            .is_some_and(|c| c.source() != crate::audio_source::chosen().as_deref())
        {
            // The audio source was changed in the UI.
            capture = None;
        }
        if s.source == Source::Music && capture.is_none() {
            match Capture::start(spectrum.clone()) {
                Ok(c) => capture = Some(c),
                Err(e) => {
                    if let Ok(mut g) = error.lock() {
                        *g = Some(e);
                    }
                    break;
                }
            }
        } else if s.source != Source::Music {
            capture = None;
        }
        if capture.as_ref().is_some_and(|c| c.ended()) {
            if let Ok(mut g) = error.lock() {
                *g = Some(crate::live_music::ENDED.into());
            }
        }
        if s.source == Source::Screen && !sampling {
            sampler_stop.store(false, Ordering::SeqCst);
            spawn_sampler(grid.clone(), error.clone(), sampler_stop.clone(), None);
            sampling = true;
        } else if s.source != Source::Screen && sampling {
            sampler_stop.store(true, Ordering::SeqCst);
            sampling = false;
        }
        if error.lock().map(|e| e.is_some()).unwrap_or(false) {
            break;
        }
        let sp = *spectrum.lock().unwrap();
        let g = grid.lock().unwrap().clone();
        let t = start.elapsed().as_secs_f32();
        sink.frame(compute(&s, &keys, t, &sp, &g));
        next += FRAME_EVERY;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now;
        }
    }
    sampler_stop.store(true, Ordering::SeqCst);
    drop(capture);
    sink.stop();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> Vec<LiveKey> {
        vec![
            LiveKey {
                led: 1,
                x: 0.0,
                y: 1.0,
            },
            LiveKey {
                led: 2,
                x: 1.0,
                y: 0.0,
            },
        ]
    }

    #[test]
    fn compute_picks_the_source() {
        let sp = Spectrum::default();
        let mut g = Grid::blank();
        g.cells[0] = [255, 0, 0];
        let mut s = LiveSettings {
            source: Source::Effect,
            fx: Fx::StaticOn,
            colour: [10, 20, 30],
            brightness: 5,
            ..Default::default()
        };
        assert_eq!(
            compute(&s, &keys(), 0.0, &sp, &g),
            vec![(1, [10, 20, 30]), (2, [10, 20, 30])]
        );
        s.source = Source::Music;
        assert!(compute(&s, &keys(), 0.0, &sp, &g)
            .iter()
            .all(|(_, c)| *c == [0; 3]));
        s.source = Source::Screen;
        s.saturation = 0.0;
        let f = compute(&s, &keys(), 0.0, &sp, &g);
        assert_eq!(f[1].1, [0; 3]);
    }
}
