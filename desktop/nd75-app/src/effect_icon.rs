//! The small boards on the effect tiles. Each one runs the firmware's own
//! effect code ([`crate::fw_preview`]): the chosen effect and the one under the
//! pointer move, the others hold a still.

use crate::fw_preview::{self, FwPreview};
use eframe::egui::{pos2, vec2, Color32, Rect, Ui, Vec2};
use nd75_data::layout::LayoutDef;
use nd75_protocol::perkey::led_slot;
use nd75_protocol::rgb::{mode_directions, RgbState};
use std::collections::BTreeMap;

pub const SIZE: Vec2 = vec2(48.0, 22.0);
/// How far into the effect the still is taken, in seconds.
const STILL_AT: f64 = 1.0;
/// Stills made per frame, so a new colour does not stall the window.
const PER_FRAME: usize = 2;
/// Between two presses shown on the effects that react to keys.
const PRESS_EVERY: f64 = 1.2;

struct Icon {
    preview: FwPreview,
    /// The settings it was made with.
    made: RgbState,
    /// The effect's own clock, which stops while the icon is still.
    clock: f64,
    seen: f64,
    pressed: f64,
}

#[derive(Default)]
pub struct Icons {
    icons: BTreeMap<u8, Icon>,
    base: Option<RgbState>,
    left: usize,
}

/// The state an icon shows: the page's colour and speed at full brightness.
fn shown(base: &RgbState, mode: u8) -> RgbState {
    let mut s = *base;
    s.brightness = 5;
    if s.mode != mode {
        s.direction = mode_directions(mode).first().map_or(0, |d| d.0);
    }
    s.mode = mode;
    s
}

fn press(icon: &mut Icon, layout: &LayoutDef) {
    // A different letter each time, near the middle of the board.
    let row: Vec<usize> = layout
        .keys
        .iter()
        .filter(|k| k.row == 3)
        .map(|k| k.slot)
        .collect();
    if row.is_empty() {
        return;
    }
    let n = (icon.clock / PRESS_EVERY) as usize * 5 + 6;
    if let Some(led) = led_slot(row[n % row.len()]) {
        icon.preview.press(led, icon.clock);
    }
    icon.pressed = icon.clock;
}

fn advance(icon: &mut Icon, layout: &LayoutDef, dt: f64) {
    let reacts = fw_preview::reacts_to_keys(icon.made.mode);
    if reacts && icon.clock - icon.pressed >= PRESS_EVERY {
        press(icon, layout);
    }
    icon.clock += dt;
    let s = icon.made;
    icon.preview.step(&s, icon.clock);
}

impl Icons {
    /// Once a frame, before the tiles.
    pub fn begin(&mut self, state: &RgbState, _now: f64) {
        self.base = Some(*state);
        self.left = PER_FRAME;
    }

    pub fn show(
        &mut self,
        ui: &Ui,
        layout: &LayoutDef,
        mode: u8,
        room: Rect,
        moving: bool,
        now: f64,
    ) {
        let rect = Rect::from_center_size(room.center() + vec2(2.0, 0.0), SIZE);
        ui.painter()
            .rect_filled(rect, 3.0, Color32::from_rgb(0x1d, 0x1f, 0x20));
        let Some(base) = self.base else { return };
        if !fw_preview::is_effect(mode) {
            return;
        }
        let want = shown(&base, mode);
        let stale = self.icons.get(&mode).is_none_or(|i| i.made != want);
        if stale {
            if self.left == 0 {
                ui.ctx().request_repaint();
            } else {
                self.left -= 1;
                let mut icon = Icon {
                    preview: FwPreview::new(),
                    made: want,
                    clock: 0.0,
                    seen: now,
                    pressed: -PRESS_EVERY,
                };
                // The last press of a reacting effect lands just before the still.
                if fw_preview::reacts_to_keys(mode) {
                    icon.pressed = STILL_AT - 0.2 - PRESS_EVERY;
                }
                while icon.clock < STILL_AT {
                    advance(&mut icon, layout, 0.05);
                }
                self.icons.insert(mode, icon);
            }
        }
        let Some(icon) = self.icons.get_mut(&mode) else {
            return;
        };
        if moving && !stale {
            let dt = (now - icon.seen).clamp(0.0, 0.1);
            advance(icon, layout, dt);
        }
        icon.seen = now;

        let inner = rect.shrink(2.0);
        let cols = layout
            .keys
            .iter()
            .map(|k| (k.col + k.width) as f32)
            .fold(1.0_f32, f32::max);
        let rows = layout.keys.iter().map(|k| k.row).max().unwrap_or(0) as f32 + 1.0;
        let (cw, ch) = (inner.width() / cols, inner.height() / rows);
        for k in &layout.keys {
            let Some((rgb, strength)) = led_slot(k.slot).and_then(|l| icon.preview.glow(l)) else {
                continue;
            };
            let at = pos2(
                inner.left() + k.col as f32 * cw,
                inner.top() + k.row as f32 * ch,
            );
            let r = Rect::from_min_size(at, vec2(k.width as f32 * cw - 0.6, ch - 0.6));
            let lit = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
            let c = Color32::from_rgb(0x3a, 0x3e, 0x3f).lerp_to_gamma(lit, strength);
            ui.painter().rect_filled(r, 0.0, c);
        }
    }
}
