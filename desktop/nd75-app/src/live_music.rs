//! Music rhythm: audio analysis (Goertzel bank), the driver's rhythm modes as
//! pure frame generators, and capture of the default sink monitor through
//! `parec` or `pw-cat`.

use crate::light_preview::hsv;
use crate::live_fx::{brightness_factor, scale, Frame, LiveKey};
use std::f32::consts::TAU;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const SAMPLE_RATE: u32 = 44_100;
/// Samples per analysis window.
pub const WINDOW: usize = 1024;
/// Frequency bands, log spaced like the driver's 64 bars.
pub const BANDS: usize = 64;
/// Bands one key column listens to (the loudest of them counts).
const COLUMN_SPAN: usize = 4;
const F_LOW: f32 = 50.0;
const F_HIGH: f32 = 12_000.0;

/// Centre frequency of each band, log spaced.
pub fn band_freqs() -> [f32; BANDS] {
    std::array::from_fn(|i| F_LOW * (F_HIGH / F_LOW).powf(i as f32 / (BANDS - 1) as f32))
}

/// Magnitude of `freq` in `samples` (Hann window, Goertzel), as the
/// amplitude of a sine at that frequency (0..1 for full-scale input).
pub fn goertzel(samples: &[f32], freq: f32, rate: f32) -> f32 {
    let n = samples.len();
    if n < 2 {
        return 0.0;
    }
    let w = TAU * freq / rate;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for (i, &x) in samples.iter().enumerate() {
        let hann = 0.5 - 0.5 * (TAU * i as f32 / (n - 1) as f32).cos();
        let s = x * hann + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
    // Hann window halves the amplitude; a sine of amplitude A gives A*n/4.
    2.0 * power.max(0.0).sqrt() / (n as f32 * 0.5)
}

/// Level 0..1 from a linear amplitude: -60 dB maps to 0, 0 dB to 1.
pub fn level_from_amp(a: f32) -> f32 {
    if a <= 1e-6 {
        return 0.0;
    }
    ((20.0 * a.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// What the music sounds like right now, each value 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spectrum {
    pub amp: f32,
    pub bands: [f32; BANDS],
}

impl Default for Spectrum {
    fn default() -> Self {
        Self {
            amp: 0.0,
            bands: [0.0; BANDS],
        }
    }
}

/// RMS of one window.
fn rms_of(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Analyse one window of mono samples (-1..1), as recorded.
#[cfg(test)]
pub fn analyse(samples: &[f32]) -> Spectrum {
    analyse_with_gain(samples, 1.0)
}

/// Same, with the samples scaled by `gain` first.
pub fn analyse_with_gain(samples: &[f32], gain: f32) -> Spectrum {
    let rms = rms_of(samples);
    if rms < GATE {
        return Spectrum::default();
    }
    let f = band_freqs();
    Spectrum {
        amp: level_from_amp(rms * gain * 1.5),
        bands: std::array::from_fn(|i| {
            level_from_amp(goertzel(samples, f[i], SAMPLE_RATE as f32) * gain)
        }),
    }
}

/// Automatic gain, so the bars react the same at any system volume: the loud
/// passes of the last few seconds always reach the top, and a quiet system
/// volume only means a larger gain. Silence stays silent (the floor keeps the
/// gain from growing without limit).
pub struct Agc {
    peak: f32,
}

/// Windows quieter than this (about -60 dB) count as silence.
const GATE: f32 = 0.001;
/// Loudest recent level (RMS) the gain is based on never goes below this
/// (about -50 dB), so room noise is not blown up.
const AGC_FLOOR: f32 = 0.003;
/// Recent peak falls to half in about 4 s at one step per window.
const AGC_DECAY: f32 = 0.996;
/// The recent peak is scaled to this amplitude.
const AGC_TARGET: f32 = 0.35;

impl Agc {
    pub fn new() -> Self {
        Self { peak: AGC_FLOOR }
    }

    /// Gain for this window (and remember its loudness).
    pub fn gain(&mut self, samples: &[f32]) -> f32 {
        self.peak = (self.peak * AGC_DECAY).max(rms_of(samples)).max(AGC_FLOOR);
        AGC_TARGET / self.peak
    }
}

impl Default for Agc {
    fn default() -> Self {
        Self::new()
    }
}

/// Fast rise, slow fall, so bars do not flicker.
pub fn smooth(prev: &Spectrum, new: &Spectrum, fall: f32) -> Spectrum {
    let f = |p: f32, n: f32| if n > p { n } else { (p - fall).max(n) };
    Spectrum {
        amp: f(prev.amp, new.amp),
        bands: std::array::from_fn(|i| f(prev.bands[i], new.bands[i])),
    }
}

/// How the lit keys are shaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RhythmMode {
    /// Every column rises with the overall volume.
    Amplitude,
    /// Each column rises with its own frequency band.
    Spectrum,
}

impl RhythmMode {
    pub const ALL: [RhythmMode; 2] = [RhythmMode::Amplitude, RhythmMode::Spectrum];
    pub fn name(self) -> &'static str {
        match self {
            RhythmMode::Amplitude => "Amplitude",
            RhythmMode::Spectrum => "Spectrum",
        }
    }
}

/// How a layer (foreground or background) is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourMode {
    /// Green at the bottom, yellow, red at the top.
    GreenYellowRed,
    Rainbow,
    ReverseRainbow,
    /// From the layer colour to the other layer colour, bottom to top.
    Gradient,
    /// One hue that cycles over time.
    SpectrumCycle,
    Solid,
    /// The driver's fixed colour presets.
    White,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
}

impl ColourMode {
    /// The fixed presets, as in the driver's list.
    pub const FIXED: [ColourMode; 8] = [
        ColourMode::White,
        ColourMode::Red,
        ColourMode::Orange,
        ColourMode::Yellow,
        ColourMode::Green,
        ColourMode::Cyan,
        ColourMode::Blue,
        ColourMode::Purple,
    ];

    /// The colour of a fixed preset.
    pub fn fixed(self) -> Option<[u8; 3]> {
        Some(match self {
            ColourMode::White => [255, 255, 255],
            ColourMode::Red => [255, 0, 0],
            ColourMode::Orange => [255, 64, 0],
            ColourMode::Yellow => [255, 255, 0],
            ColourMode::Green => [0, 255, 0],
            ColourMode::Cyan => [0, 255, 255],
            ColourMode::Blue => [0, 0, 255],
            ColourMode::Purple => [64, 0, 255],
            _ => return None,
        })
    }

    pub const ALL: [ColourMode; 6] = [
        ColourMode::GreenYellowRed,
        ColourMode::Rainbow,
        ColourMode::ReverseRainbow,
        ColourMode::Gradient,
        ColourMode::SpectrumCycle,
        ColourMode::Solid,
    ];
    pub fn name(self) -> &'static str {
        match self {
            ColourMode::GreenYellowRed => "Green Yellow Red",
            ColourMode::Rainbow => "Rainbow",
            ColourMode::ReverseRainbow => "Reverse Rainbow",
            ColourMode::Gradient => "Gradient",
            ColourMode::SpectrumCycle => "Spectrum Cycle",
            ColourMode::Solid => "Solid",
            ColourMode::White => "White",
            ColourMode::Red => "Red",
            ColourMode::Orange => "Orange",
            ColourMode::Yellow => "Yellow",
            ColourMode::Green => "Green",
            ColourMode::Cyan => "Cyan",
            ColourMode::Blue => "Blue",
            ColourMode::Purple => "Purple",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RhythmParams {
    pub mode: RhythmMode,
    pub fg: ColourMode,
    pub fg_colour: [u8; 3],
    /// `None` leaves unlit keys dark.
    pub bg: Option<ColourMode>,
    pub bg_colour: [u8; 3],
    pub brightness: u8,
    /// Background brightness 1..5, separate from the bars.
    pub bg_brightness: u8,
}

impl Default for RhythmParams {
    fn default() -> Self {
        Self {
            mode: RhythmMode::Spectrum,
            fg: ColourMode::GreenYellowRed,
            fg_colour: [0, 200, 180],
            bg: None,
            bg_colour: [20, 40, 120],
            brightness: 5,
            bg_brightness: 2,
        }
    }
}

fn lerp(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// Colour of a layer at height `h` (0 bottom .. 1 top) over column `x`.
fn layer_colour(m: ColourMode, own: [u8; 3], other: [u8; 3], h: f32, x: f32, t: f32) -> [u8; 3] {
    match m {
        ColourMode::GreenYellowRed => {
            if h < 0.5 {
                lerp([0, 255, 0], [255, 255, 0], h * 2.0)
            } else {
                lerp([255, 255, 0], [255, 0, 0], (h - 0.5) * 2.0)
            }
        }
        ColourMode::Rainbow => hsv(x * 0.85),
        ColourMode::ReverseRainbow => hsv(0.85 - x * 0.85),
        ColourMode::Gradient => lerp(own, other, h),
        ColourMode::SpectrumCycle => hsv(t * 0.1),
        ColourMode::Solid => own,
        fixed => fixed.fixed().unwrap_or(own),
    }
}

/// The frame for one spectrum snapshot. Key height is `1 - y`; a key is lit
/// when its height is within the column's level.
pub fn rhythm_frame(p: &RhythmParams, sp: &Spectrum, keys: &[LiveKey], t: f32) -> Frame {
    let b = brightness_factor(p.brightness);
    keys.iter()
        .map(|k| {
            let h = 1.0 - k.y;
            let level = match p.mode {
                RhythmMode::Amplitude => sp.amp,
                RhythmMode::Spectrum => {
                    let first =
                        (k.x.clamp(0.0, 1.0) * (BANDS - COLUMN_SPAN) as f32).round() as usize;
                    sp.bands[first..first + COLUMN_SPAN]
                        .iter()
                        .copied()
                        .fold(0.0, f32::max)
                }
            };
            // Squared: the bars climb less for the same sound, and only loud
            // passes reach the top rows.
            let level = level * level;
            // One row of height counts as lit at any level above zero.
            let lit = level > 0.02 && h <= level + 0.12;
            let c = if lit {
                layer_colour(p.fg, p.fg_colour, p.bg_colour, h, k.x, t)
            } else if let Some(bg) = p.bg {
                scale(
                    layer_colour(bg, p.bg_colour, p.fg_colour, h, k.x, t),
                    brightness_factor(p.bg_brightness),
                )
            } else {
                [0; 3]
            };
            (k.led, scale(c, b))
        })
        .collect()
}

/// Mono f32 samples from little-endian signed 16-bit bytes.
pub fn samples_from_s16le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect()
}

/// The newest analysis, shared with the engine.
pub type SharedSpectrum = Arc<Mutex<Spectrum>>;

/// The capture child process, with a reader thread keeping `out` current.
pub struct Capture {
    child: Child,
    /// The source it listens to (`None`: the default output).
    source: Option<String>,
    /// The tool stopped giving sound.
    ended: Arc<AtomicBool>,
}

/// What to say when [`Capture::ended`].
pub const ENDED: &str = "The audio capture stopped. Check the audio source and start again.";

impl Capture {
    /// Record the chosen source (see [`crate::audio_source`]), else the
    /// default sink's monitor. Tries `parec`, then `pw-cat`.
    pub fn start(out: SharedSpectrum) -> Result<Capture, String> {
        let source = crate::audio_source::chosen();
        let attempts = capture_commands(source.as_deref());
        let mut last = "Neither parec nor pw-cat was found".to_string();
        for (tool, args) in attempts {
            let out = out.clone();
            match Command::new(tool)
                .args(&args)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .stdin(Stdio::null())
                .spawn()
            {
                Ok(mut child) => {
                    // One that can't reach the sound server quits at once.
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        last = ENDED.into();
                        continue;
                    }
                    return Capture::read(child, source, out);
                }
                // Not installed: the other one, else the message above.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => last = format!("{tool}: {e}"),
            }
        }
        Err(last)
    }
}

impl Capture {
    fn read(
        mut child: Child,
        source: Option<String>,
        out: SharedSpectrum,
    ) -> Result<Capture, String> {
        let mut stdout = child.stdout.take().ok_or("No sound from the recorder")?;
        let ended = Arc::new(AtomicBool::new(false));
        let done = ended.clone();
        std::thread::Builder::new()
            .name("nd75-audio".into())
            .spawn(move || {
                let mut buf = vec![0u8; WINDOW * 2];
                let mut prev = Spectrum::default();
                let mut agc = Agc::new();
                while stdout.read_exact(&mut buf).is_ok() {
                    let samples = samples_from_s16le(&buf);
                    let gain = agc.gain(&samples);
                    let now = smooth(&prev, &analyse_with_gain(&samples, gain), 0.06);
                    prev = now;
                    if let Ok(mut g) = out.lock() {
                        *g = now;
                    }
                }
                done.store(true, Ordering::SeqCst);
            })
            .map_err(|e| e.to_string())?;
        Ok(Capture {
            child,
            source,
            ended,
        })
    }

    /// The tool has quit or closed its output.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    /// The source this capture was started for.
    pub fn source(&self) -> Option<&str> {
        self.source.as_deref()
    }
}

/// The two ways to record, for the chosen source or the default output.
fn capture_commands(source: Option<&str>) -> [(&'static str, Vec<String>); 2] {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let mut parec = s(&[
        "--format=s16le",
        "--rate=44100",
        "--channels=1",
        "--latency-msec=20",
    ]);
    parec.insert(
        0,
        format!("--device={}", source.unwrap_or("@DEFAULT_MONITOR@")),
    );
    let mut pw = s(&["--record"]);
    match source {
        // The monitor of an output is the output's own node, captured as a sink.
        Some(n) if n.ends_with(".monitor") => {
            pw.extend(s(&["-P", "stream.capture.sink=true", "--target"]));
            pw.push(n.trim_end_matches(".monitor").to_string());
        }
        Some(n) => {
            pw.push("--target".into());
            pw.push(n.to_string());
        }
        None => pw.extend(s(&["-P", "stream.capture.sink=true"])),
    }
    pw.extend(s(&[
        "--format",
        "s16",
        "--rate",
        "44100",
        "--channels",
        "1",
        "--raw",
        "-",
    ]));
    [("parec", parec), ("pw-cat", pw)]
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32) -> Vec<f32> {
        (0..WINDOW)
            .map(|i| amp * (TAU * freq * i as f32 / SAMPLE_RATE as f32).sin())
            .collect()
    }

    #[test]
    fn capture_commands_follow_the_chosen_source() {
        let [(t, a), (t2, b)] = capture_commands(None);
        assert_eq!((t, t2), ("parec", "pw-cat"));
        assert_eq!(a[0], "--device=@DEFAULT_MONITOR@");
        assert!(b.contains(&"stream.capture.sink=true".to_string()));
        let [(_, a), (_, b)] = capture_commands(Some("alsa_output.x.monitor"));
        assert_eq!(a[0], "--device=alsa_output.x.monitor");
        let i = b.iter().position(|x| x == "--target").unwrap();
        assert_eq!(b[i + 1], "alsa_output.x");
        let [(_, a), (_, b)] = capture_commands(Some("alsa_input.mic"));
        assert_eq!(a[0], "--device=alsa_input.mic");
        assert!(!b.contains(&"stream.capture.sink=true".to_string()));
        assert!(b.contains(&"alsa_input.mic".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn a_recorder_that_quits_is_noticed() {
        let child = Command::new("true").stdout(Stdio::piped()).spawn().unwrap();
        let c = Capture::read(child, None, SharedSpectrum::default()).unwrap();
        for _ in 0..200 {
            if c.ended() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("not noticed");
    }

    #[test]
    fn goertzel_measures_a_sine_amplitude() {
        let m = goertzel(&sine(1000.0, 0.5), 1000.0, SAMPLE_RATE as f32);
        assert!((m - 0.5).abs() < 0.05, "{m}");
        let off = goertzel(&sine(1000.0, 0.5), 4000.0, SAMPLE_RATE as f32);
        assert!(off < 0.01, "{off}");
    }

    #[test]
    fn analyse_puts_a_tone_in_the_nearest_band() {
        let sp = analyse(&sine(1000.0, 0.8));
        let f = band_freqs();
        let best = (0..BANDS)
            .max_by(|&a, &b| sp.bands[a].total_cmp(&sp.bands[b]))
            .unwrap();
        assert!(
            (f[best] / 1000.0).ln().abs() < 0.3,
            "band {best} {}",
            f[best]
        );
        assert!(sp.amp > 0.5);
        assert_eq!(analyse(&[0.0; WINDOW]), Spectrum::default());
    }

    #[test]
    fn the_same_music_reacts_the_same_at_any_volume() {
        let loud = sine(1000.0, 0.8);
        let quiet = sine(1000.0, 0.02);
        let mut a = Agc::new();
        let mut b = Agc::new();
        let (mut sl, mut sq) = (Spectrum::default(), Spectrum::default());
        for _ in 0..5 {
            let g = a.gain(&loud);
            sl = analyse_with_gain(&loud, g);
            let g = b.gain(&quiet);
            sq = analyse_with_gain(&quiet, g);
        }
        assert!((sl.amp - sq.amp).abs() < 0.05, "{} vs {}", sl.amp, sq.amp);
        for i in 0..BANDS {
            assert!((sl.bands[i] - sq.bands[i]).abs() < 0.05);
        }
        assert!(sq.amp > 0.5);
    }

    #[test]
    fn silence_stays_silent_with_auto_gain() {
        let mut a = Agc::new();
        let sp = analyse_with_gain(&[0.0; WINDOW], a.gain(&[0.0; WINDOW]));
        assert_eq!(sp, Spectrum::default());
        let hiss = vec![0.0005_f32; WINDOW];
        let sp = analyse_with_gain(&hiss, a.gain(&hiss));
        assert!(sp.amp < 0.3, "{}", sp.amp);
    }

    #[test]
    fn levels_map_decibels() {
        assert_eq!(level_from_amp(0.0), 0.0);
        assert!((level_from_amp(1.0) - 1.0).abs() < 1e-6);
        assert!((level_from_amp(0.001) - 0.0).abs() < 1e-3);
        assert!((level_from_amp(0.0316) - 0.5).abs() < 0.01);
    }

    #[test]
    fn smoothing_rises_at_once_and_falls_slowly() {
        let hi = Spectrum {
            amp: 1.0,
            ..Default::default()
        };
        let up = smooth(&Spectrum::default(), &hi, 0.1);
        assert_eq!(up.amp, 1.0);
        let down = smooth(&up, &Spectrum::default(), 0.1);
        assert!((down.amp - 0.9).abs() < 1e-6);
    }

    fn column() -> Vec<LiveKey> {
        (0..4)
            .map(|r| LiveKey {
                led: 1 + r,
                x: 0.0,
                y: r as f32 / 3.0,
            })
            .collect()
    }

    #[test]
    fn amplitude_fills_from_the_bottom_with_green_yellow_red() {
        let p = RhythmParams {
            mode: RhythmMode::Amplitude,
            ..Default::default()
        };
        let mut sp = Spectrum {
            amp: 0.5,
            ..Default::default()
        };
        let f = rhythm_frame(&p, &sp, &column(), 0.0);
        // Rows from top (y=0) to bottom (y=1): top two dark, lower two lit.
        assert_eq!(f[0].1, [0; 3]);
        assert_eq!(f[1].1, [0; 3]);
        assert_eq!(f[2], (3, [170, 255, 0]));
        assert_eq!(f[3], (4, [0, 255, 0]));
        sp.amp = 1.0;
        let f = rhythm_frame(&p, &sp, &column(), 0.0);
        assert_eq!(f[0].1, [255, 0, 0]);
    }

    #[test]
    fn fixed_presets_light_bars_and_background_brightness_is_separate() {
        let sp = Spectrum {
            amp: 0.5,
            ..Default::default()
        };
        let mk = |bg_brightness| RhythmParams {
            mode: RhythmMode::Amplitude,
            fg: ColourMode::Orange,
            bg: Some(ColourMode::Blue),
            brightness: 5,
            bg_brightness,
            ..Default::default()
        };
        let f = rhythm_frame(&mk(5), &sp, &column(), 0.0);
        assert_eq!(f[3].1, [255, 64, 0]);
        assert_eq!(f[0].1, [0, 0, 255]);
        let dim = rhythm_frame(&mk(1), &sp, &column(), 0.0);
        assert_eq!(dim[0].1, [0, 0, 51]);
        assert_eq!(dim[3].1, [255, 64, 0]);
    }

    #[test]
    fn spectrum_uses_the_column_band_and_background_fills_the_rest() {
        let p = RhythmParams {
            mode: RhythmMode::Spectrum,
            fg: ColourMode::Solid,
            fg_colour: [255, 0, 0],
            bg: Some(ColourMode::Solid),
            bg_colour: [0, 100, 0],
            ..Default::default()
        };
        let keys = [
            LiveKey {
                led: 1,
                x: 0.0,
                y: 0.0,
            },
            LiveKey {
                led: 2,
                x: 0.99,
                y: 0.0,
            },
        ];
        let mut sp = Spectrum::default();
        sp.bands[0] = 1.0;
        let f = rhythm_frame(&p, &sp, &keys, 0.0);
        assert_eq!(f[0].1, [255, 0, 0]);
        assert_eq!(f[1].1, [0, 40, 0]);
    }

    #[test]
    fn rainbow_modes_run_opposite_ways_and_brightness_scales() {
        let keys = [LiveKey {
            led: 1,
            x: 0.0,
            y: 1.0,
        }];
        let mut sp = Spectrum::default();
        sp.bands[0] = 1.0;
        let mk = |fg, br| RhythmParams {
            fg,
            brightness: br,
            ..Default::default()
        };
        let a = rhythm_frame(&mk(ColourMode::Rainbow, 5), &sp, &keys, 0.0)[0].1;
        let b = rhythm_frame(&mk(ColourMode::ReverseRainbow, 5), &sp, &keys, 0.0)[0].1;
        assert_eq!(a, [255, 0, 0]);
        assert_ne!(a, b);
        let dim = rhythm_frame(&mk(ColourMode::Rainbow, 1), &sp, &keys, 0.0)[0].1;
        assert_eq!(dim, [51, 0, 0]);
    }

    #[test]
    fn s16_bytes_become_samples() {
        let s = samples_from_s16le(&[0x00, 0x40, 0x00, 0xc0, 0x01]);
        assert_eq!(s, vec![0.5, -0.5]);
    }
}
