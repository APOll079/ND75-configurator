//! The Lighting tab's preview of the keyboard's built-in effects.
//!
//! It runs the firmware's own lighting engine (`nd75_protocol::fwlight`, checked
//! tick for tick against the firmware) in real time and reads each key's
//! colour off it. What differs from the keyboard: the "random" colours come
//! from a free generator, and the indicator LEDs aren't shown.

use nd75_protocol::fwlight::{Engine, Params, Random, LED_LIST, SLOT_TO_LED};
use nd75_protocol::rgb::RgbState;

/// The firmware steps its effects every 0.5 ms.
const TICKS_PER_SECOND: f64 = 2000.0;
/// After a longer pause (hidden window, other tab) it carries on from where it
/// was instead of racing to catch up.
const MAX_CATCH_UP: f64 = 0.25;
/// How long a click on the board counts as a key press.
const PRESS: f64 = 0.4;
/// Highest compare value the firmware ever outputs.
const FULL: f32 = 253.0;

/// Modes that react to key presses.
pub fn reacts_to_keys(mode: u8) -> bool {
    matches!(mode, 1 | 2 | 12 | 13 | 14)
}

/// Effect modes the engine shows (0..=18; Off and Per key are handled apart).
pub fn is_effect(mode: u8) -> bool {
    mode <= 18
}

pub struct FwPreview {
    engine: Engine,
    applied: Option<RgbState>,
    last: Option<f64>,
    /// Ticks owed from the time between frames.
    owed: f64,
    /// A click being held: the key's matrix index and when to let go.
    held: Option<(usize, f64)>,
    /// Keys held on the real keyboard: matrix indexes.
    down: Vec<usize>,
    /// LED number to its place in `LED_LIST`.
    place: [Option<usize>; 128],
}

impl Default for FwPreview {
    fn default() -> Self {
        Self::new()
    }
}

impl FwPreview {
    pub fn new() -> Self {
        let mut place = [None; 128];
        for (i, &led) in LED_LIST.iter().enumerate() {
            place[led as usize] = Some(i);
        }
        Self {
            engine: Engine::new(Random::Free(0x5eed_1234_abcd)),
            applied: None,
            last: None,
            owed: 0.0,
            held: None,
            down: Vec::new(),
            place,
        }
    }

    /// Advance to time `now` (seconds) with the settings `s`.
    pub fn step(&mut self, s: &RgbState, now: f64) {
        if self.applied != Some(*s) {
            self.engine.apply(&Params {
                mode: s.mode,
                rgb: [s.color.r, s.color.g, s.color.b],
                rainbow: s.rainbow,
                brightness: s.brightness,
                speed: s.speed,
                direction: s.direction,
                colour_index: None,
            });
            self.applied = Some(*s);
        }
        let dt = self
            .last
            .map_or(0.0, |l| (now - l).clamp(0.0, MAX_CATCH_UP));
        self.last = Some(now);
        self.owed += dt * TICKS_PER_SECOND;
        let n = self.owed as u32;
        self.owed -= f64::from(n);
        for _ in 0..n {
            self.engine.tick();
        }
        if let Some((kidx, until)) = self.held {
            if now >= until {
                self.engine.key(kidx, false);
                self.held = None;
            }
        }
    }

    /// A click on the key whose per-key page slot is `page_slot`.
    pub fn press(&mut self, page_slot: usize, now: f64) {
        let Some(led) = self.led_of(page_slot) else {
            return;
        };
        let Some(kidx) = Engine::led_to_kidx(led) else {
            return;
        };
        if let Some((old, _)) = self.held.take() {
            self.engine.key(old, false);
        }
        self.engine.key(kidx, true);
        self.held = Some((kidx, now + PRESS));
    }

    /// A real key going down or up, at per-key page slot `page_slot`.
    pub fn key(&mut self, page_slot: usize, down: bool) {
        let Some(kidx) = self.led_of(page_slot).and_then(Engine::led_to_kidx) else {
            return;
        };
        if down == self.down.contains(&kidx) {
            return;
        }
        if down {
            self.down.push(kidx);
        } else {
            self.down.retain(|k| *k != kidx);
        }
        self.engine.key(kidx, down);
    }

    /// Let go of every real key (focus lost).
    pub fn release_all(&mut self) {
        for kidx in std::mem::take(&mut self.down) {
            self.engine.key(kidx, false);
        }
    }

    fn led_of(&self, page_slot: usize) -> Option<usize> {
        let led = usize::from(*SLOT_TO_LED.get(page_slot)?);
        self.place.get(led)?.map(|_| led)
    }

    /// The colour of the key at per-key page slot `page_slot`, as
    /// `(rgb at full strength, strength 0..1)`; `None` for a slot without LED.
    pub fn glow(&self, page_slot: usize) -> Option<([u8; 3], f32)> {
        let led = self.led_of(page_slot)?;
        let c = self.engine.pwm(self.place[led]?);
        Some(scale(c))
    }

    #[cfg(test)]
    pub fn all(&self) -> [[u8; 3]; nd75_protocol::fwlight::LED_COUNT] {
        self.engine.compose()
    }
}

/// Splits a compare value into a full-strength colour and how strong it is,
/// so it can be laid over the key like any other colour.
fn scale(c: [u8; 3]) -> ([u8; 3], f32) {
    let top = c.into_iter().max().unwrap_or(0);
    if top == 0 {
        return ([0; 3], 0.0);
    }
    let f = 255.0 / f32::from(top);
    let rgb = c.map(|v| (f32::from(v) * f).round().min(255.0) as u8);
    (rgb, (f32::from(top) / FULL).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::rgb::{Color, DEFAULT_RGB_STATE};

    fn state(mode: u8) -> RgbState {
        RgbState {
            mode,
            color: Color {
                r: 200,
                g: 60,
                b: 10,
            },
            rainbow: false,
            brightness: 5,
            speed: 3,
            direction: 0,
        }
    }

    fn run(p: &mut FwPreview, s: &RgbState, from: f64, secs: f64) -> f64 {
        let mut t = from;
        while t < from + secs {
            t += 0.016;
            p.step(s, t);
        }
        t
    }

    #[test]
    fn static_lights_the_whole_board_in_the_chosen_colour() {
        let mut p = FwPreview::new();
        run(&mut p, &state(0), 0.0, 1.0);
        let lit = p.all().iter().filter(|c| **c != [0, 0, 0]).count();
        assert_eq!(lit, nd75_protocol::fwlight::LED_COUNT);
        let (rgb, strength) = p.glow(1).unwrap();
        assert!(strength > 0.7 && rgb[0] == 255 && rgb[0] > rgb[1] && rgb[1] > rgb[2]);
    }

    #[test]
    fn a_long_pause_does_not_make_it_race() {
        let mut p = FwPreview::new();
        p.step(&DEFAULT_RGB_STATE, 0.0);
        p.step(&DEFAULT_RGB_STATE, 3600.0);
        assert!(p.owed < 1.0);
    }

    #[test]
    fn a_click_lights_a_key_in_single_on_and_lets_go_later() {
        let mut p = FwPreview::new();
        let s = state(1);
        let t = run(&mut p, &s, 0.0, 1.0);
        let slot = (0..144)
            .find(|&i| p.led_of(i).and_then(Engine::led_to_kidx).is_some())
            .unwrap();
        let quiet = p.glow(slot).unwrap().1;
        p.press(slot, t);
        assert!(p.glow(slot).unwrap().1 > quiet);
        run(&mut p, &s, t, 0.6);
        assert!(p.held.is_none());
    }

    #[test]
    fn a_real_key_lights_while_down_and_not_twice() {
        let mut p = FwPreview::new();
        let s = state(1);
        let t = run(&mut p, &s, 0.0, 1.0);
        let slot = (0..144)
            .find(|&i| p.led_of(i).and_then(Engine::led_to_kidx).is_some())
            .unwrap();
        let quiet = p.glow(slot).unwrap().1;
        p.key(slot, true);
        p.key(slot, true);
        assert_eq!(p.down.len(), 1);
        assert!(p.glow(slot).unwrap().1 > quiet);
        run(&mut p, &s, t, 0.6);
        assert_eq!(p.down.len(), 1);
        p.release_all();
        assert!(p.down.is_empty());
    }

    #[test]
    fn scale_keeps_the_hue_and_reports_strength() {
        assert_eq!(scale([0, 0, 0]), ([0; 3], 0.0));
        let (rgb, s) = scale([253, 126, 0]);
        assert_eq!(rgb, [255, 127, 0]);
        assert!((s - 1.0).abs() < 1e-6);
    }
}
