//! Port of `rgb.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbState {
    /// 0..=19, see LIGHTING_MODE_NAMES.
    pub mode: u8,
    pub color: Color,
    /// Rainbow colours instead of `color`. Byte 8; the official
    /// configurator calls it "Colorfull".
    pub rainbow: bool,
    /// 1..=5
    pub brightness: u8,
    /// 1..=5
    pub speed: u8,
    pub direction: u8,
}

/// Mode index of "Off" (all other fields are zeroed on the wire).
pub const MODE_OFF: u8 = 19;

/// Effect names in mode order, as the official configurator lists them
/// (its "LED OFF" is our Off). Mode n is sent as n + 1.
pub const LIGHTING_MODE_NAMES: [&str; 20] = [
    "Static",
    "Single on",
    "Single off",
    "Glittering",
    "Falling",
    "Colorful",
    "Breath",
    "Spectrum",
    "Outward",
    "Scrolling",
    "Rolling",
    "Rotating",
    "Explode",
    "Launch",
    "Ripples",
    "Flowing",
    "Pulsating",
    "Tilt",
    "Shuttle",
    "Off",
];

/// Effects that ignore the colour (the official tool hides it for these).
pub fn mode_uses_color(mode: u8) -> bool {
    !matches!(mode, 5 | 7 | MODE_OFF)
}

/// Direction choices the official tool offers for an effect: (byte, name).
pub fn mode_directions(mode: u8) -> &'static [(u8, &'static str)] {
    match mode {
        9 => &[(2, "Up"), (3, "Down")],
        10 | 11 | 15 | 17 => &[(0, "Left"), (1, "Right")],
        _ => &[],
    }
}

pub const DEFAULT_RGB_STATE: RgbState = RgbState {
    mode: 0,
    color: Color { r: 255, g: 0, b: 0 },
    rainbow: false,
    brightness: 5,
    speed: 3,
    direction: 0,
};

/// Payload after WRITE_RGB_STATE. `[0]` = mode + 1 (Off = zeros), `[1..4]` RGB,
/// `[8]` rainbow flag (1 = rainbow, 0 = `color`), `[9]` brightness (1-5), `[10]` speed (1-5),
/// `[11]` direction, `[14..16]` = AA 55 (NOT at 62/63).
pub fn encode_rgb_state(s: &RgbState) -> crate::Packet {
    let mut p = crate::packet::empty_packet();
    p[14] = 0xaa;
    p[15] = 0x55;
    if s.mode == MODE_OFF {
        return p;
    }
    p[0] = s.mode.wrapping_add(1);
    p[1] = s.color.r;
    p[2] = s.color.g;
    p[3] = s.color.b;
    p[8] = s.rainbow as u8;
    p[9] = s.brightness.clamp(1, 5);
    p[10] = s.speed.clamp(1, 5);
    p[11] = s.direction;
    p
}
