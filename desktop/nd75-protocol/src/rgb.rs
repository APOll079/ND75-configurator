//! Port of `rgb.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RgbState {
    /// 0..=19, see LIGHTING_MODE_NAMES; 20 = `MODE_PER_KEY`.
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

/// Mode index of "Off". Sent as Static, black, brightness 0: byte 0 = 0 would
/// show the per-key colours instead (see `MODE_PER_KEY`).
pub const MODE_OFF: u8 = 19;

/// "Per key": the keyboard shows the per-key page (`perkey.rs`). On the wire
/// it is byte 0 = 0. Not one of the official 20 effects.
pub const MODE_PER_KEY: u8 = 20;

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

/// Decode a READ_RGB_STATE payload (same layout as [`encode_rgb_state`]).
/// Byte 0 = 0 or 0x80 is Per key; Static with brightness 0 is Off. `None` for
/// a mode byte beyond the known effects.
pub fn decode_rgb_state(p: &crate::Packet) -> Option<RgbState> {
    let mode = match p[0] {
        0 | 0x80 => MODE_PER_KEY,
        n @ 1..=20 => n - 1,
        _ => return None,
    };
    let brightness = p[9];
    Some(RgbState {
        mode: if mode == 0 && brightness == 0 {
            MODE_OFF
        } else {
            mode
        },
        color: Color {
            r: p[1],
            g: p[2],
            b: p[3],
        },
        rainbow: p[8] != 0,
        brightness: brightness.clamp(1, 5),
        speed: p[10].clamp(1, 5),
        direction: p[11],
    })
}

/// Payload after WRITE_RGB_STATE. `[0]` = mode + 1 (Per key = 0; Off = Static
/// with black and brightness 0, because the firmware's LED output multiplies
/// every colour by the brightness level and level 0 is 0), `[1..4]` RGB,
/// `[8]` rainbow flag (1 = rainbow, 0 = `color`), `[9]` brightness (1-5), `[10]` speed (1-5),
/// `[11]` direction, `[14..16]` = AA 55 (NOT at 62/63).
pub fn encode_rgb_state(s: &RgbState) -> crate::Packet {
    let mut p = crate::packet::empty_packet();
    p[14] = 0xaa;
    p[15] = 0x55;
    if s.mode == MODE_OFF {
        p[0] = 1;
        return p;
    }
    if s.mode == MODE_PER_KEY {
        p[9] = s.brightness.clamp(1, 5);
        p[10] = s.speed.clamp(1, 5);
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

#[cfg(test)]
mod read_tests {
    use super::*;
    use crate::packet::empty_packet;

    #[test]
    fn decodes_the_hardware_dump() {
        let mut p = empty_packet();
        p[..16].copy_from_slice(&[1, 255, 255, 255, 0, 0, 0, 0, 0, 5, 5, 0, 0, 0, 0xaa, 0x55]);
        let s = decode_rgb_state(&p).unwrap();
        assert_eq!(s.mode, 0);
        assert_eq!(
            s.color,
            Color {
                r: 255,
                g: 255,
                b: 255
            }
        );
        assert_eq!((s.brightness, s.speed, s.rainbow), (5, 5, false));
    }

    #[test]
    fn round_trips_and_handles_special_modes() {
        let s = RgbState {
            mode: 9,
            color: Color { r: 1, g: 2, b: 3 },
            rainbow: true,
            brightness: 2,
            speed: 4,
            direction: 3,
        };
        assert_eq!(decode_rgb_state(&encode_rgb_state(&s)), Some(s));
        let off = RgbState {
            mode: MODE_OFF,
            ..s
        };
        assert_eq!(
            decode_rgb_state(&encode_rgb_state(&off)).unwrap().mode,
            MODE_OFF
        );
        let pk = RgbState {
            mode: MODE_PER_KEY,
            ..s
        };
        let d = decode_rgb_state(&encode_rgb_state(&pk)).unwrap();
        assert_eq!((d.mode, d.brightness, d.speed), (MODE_PER_KEY, 2, 4));
        let mut p = encode_rgb_state(&s);
        p[0] = 0x80;
        assert_eq!(decode_rgb_state(&p).unwrap().mode, MODE_PER_KEY);
        p[0] = 0x55;
        assert!(decode_rgb_state(&p).is_none());
    }
}
