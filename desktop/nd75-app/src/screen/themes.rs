//! Colour themes for the clock, text and weather screens. Port of
//! `widget-themes.ts`.
use super::raster::Rgb;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colors {
    pub bg: Rgb,
    pub fg: Rgb,
    pub accent: Rgb,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Classic,
    Brand,
    Neon,
    Animated,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Classic, Group::Brand, Group::Neon, Group::Animated];
    pub fn name(self) -> &'static str {
        match self {
            Group::Classic => "Classic",
            Group::Brand => "Brand",
            Group::Neon => "Neon",
            Group::Animated => "Animated",
        }
    }
}

pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    /// Flat colours; for animated themes, the swatch colours.
    pub colors: Colors,
    /// Animated themes give their colours for a phase in [0, 1).
    pub animate: Option<fn(f32) -> Colors>,
}

pub const DEFAULT_THEME: usize = 0;

pub fn rgb(hex: u32) -> Rgb {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

fn hsl(h: f32, s: f32, l: f32) -> Rgb {
    let h = h.rem_euclid(360.0).round();
    let (s, l) = (s / 100.0, l / 100.0);
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v * 255.0).round() as u8
    };
    [f(0.0), f(8.0), f(4.0)]
}

fn ping_pong(t: f32) -> f32 {
    ((t * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2).sin() + 1.0) / 2.0
}

const fn st(
    id: &'static str,
    name: &'static str,
    group: Group,
    bg: u32,
    fg: u32,
    accent: u32,
) -> Theme {
    Theme {
        id,
        name,
        group,
        colors: Colors {
            bg: [(bg >> 16) as u8, (bg >> 8) as u8, bg as u8],
            fg: [(fg >> 16) as u8, (fg >> 8) as u8, fg as u8],
            accent: [(accent >> 16) as u8, (accent >> 8) as u8, accent as u8],
        },
        animate: None,
    }
}

const fn an(
    id: &'static str,
    name: &'static str,
    bg: u32,
    fg: u32,
    accent: u32,
    animate: fn(f32) -> Colors,
) -> Theme {
    let mut t = st(id, name, Group::Animated, bg, fg, accent);
    t.animate = Some(animate);
    t
}

fn c(bg: u32, fg: Rgb, accent: u32) -> Colors {
    Colors {
        bg: rgb(bg),
        fg,
        accent: rgb(accent),
    }
}

pub static THEMES: [Theme; 21] = [
    st(
        "phosphor",
        "Phosphor",
        Group::Classic,
        0x000000,
        0x00ff66,
        0xffffff,
    ),
    st(
        "amber",
        "Amber CRT",
        Group::Classic,
        0x000000,
        0xffb000,
        0xffd27f,
    ),
    st(
        "gameboy",
        "Game Boy",
        Group::Classic,
        0x0f380f,
        0x9bbc0f,
        0x8bac0f,
    ),
    st("gold", "Gold", Group::Classic, 0x000000, 0xd4af37, 0xffffff),
    st(
        "paper",
        "Paper",
        Group::Classic,
        0xffffff,
        0x000000,
        0x555555,
    ),
    st(
        "nike",
        "Nike Volt",
        Group::Brand,
        0x000000,
        0xe6ff00,
        0xffffff,
    ),
    st(
        "hermes",
        "Hermès",
        Group::Brand,
        0x000000,
        0xf37021,
        0xffffff,
    ),
    st(
        "tiffany",
        "Tiffany",
        Group::Brand,
        0x000000,
        0x0abab5,
        0xffffff,
    ),
    st(
        "ferrari",
        "Ferrari",
        Group::Brand,
        0x000000,
        0xff2800,
        0xffd700,
    ),
    st(
        "barbie",
        "Barbie",
        Group::Brand,
        0x000000,
        0xe0218a,
        0xffffff,
    ),
    st(
        "lakers",
        "Lakers",
        Group::Brand,
        0x1d1160,
        0xfdb927,
        0xffffff,
    ),
    st("cyber", "Cyber", Group::Neon, 0x0d0221, 0x00f0ff, 0xff003c),
    st("vice", "Vice", Group::Neon, 0x2a0a3a, 0xff6ec7, 0x00e5ff),
    st("ice", "Ice", Group::Neon, 0x001018, 0x7fdbff, 0xffffff),
    st("mint", "Mint", Group::Neon, 0x001a12, 0x3ef0a0, 0xffffff),
    st(
        "crimson",
        "Crimson",
        Group::Neon,
        0x0a0000,
        0xff1e1e,
        0xffffff,
    ),
    an("rainbow", "Rainbow", 0x000000, 0x00ff66, 0xffffff, |t| {
        c(0x000000, hsl(t * 360.0, 100.0, 55.0), 0xffffff)
    }),
    an(
        "neon-pulse",
        "Neon Pulse",
        0x000000,
        0xe6ff00,
        0xffffff,
        |t| {
            c(
                0x000000,
                hsl(75.0, 100.0, 35.0 + ping_pong(t) * 30.0),
                0xffffff,
            )
        },
    ),
    an("aurora", "Aurora", 0x00140f, 0x3ef0a0, 0xcdebff, |t| {
        c(
            0x00140f,
            hsl(150.0 + ping_pong(t) * 130.0, 90.0, 60.0),
            0xcdebff,
        )
    }),
    an("fire", "Fire", 0x0a0000, 0xff6a00, 0xffd27f, |t| {
        c(0x0a0000, hsl(ping_pong(t) * 45.0, 100.0, 50.0), 0xffd27f)
    }),
    an("ocean", "Ocean", 0x001020, 0x33c6ff, 0xaeefff, |t| {
        c(
            0x001020,
            hsl(185.0 + ping_pong(t) * 45.0, 95.0, 58.0),
            0xaeefff,
        )
    }),
];

/// Swap background and ink, keeping the accent unless it now matches the
/// background.
pub fn invert(c: Colors) -> Colors {
    let (bg, fg) = (c.fg, c.bg);
    Colors {
        bg,
        fg,
        accent: if c.accent == bg { fg } else { c.accent },
    }
}

/// The colours to draw with at a given animation phase.
pub fn colors_at(theme: &Theme, inverted: bool, phase: f32) -> Colors {
    let base = theme.animate.map_or(theme.colors, |f| f(phase));
    if inverted {
        invert(base)
    } else {
        base
    }
}

/// "#rrggbb,#rrggbb,#rrggbb" (background, text, accent).
pub fn to_hex(c: Colors) -> String {
    let h = |x: Rgb| format!("#{:02x}{:02x}{:02x}", x[0], x[1], x[2]);
    format!("{},{},{}", h(c.bg), h(c.fg), h(c.accent))
}

pub fn from_hex(s: &str) -> Option<Colors> {
    let mut it = s.split(',').map(|p| {
        let p = p.trim().strip_prefix('#')?;
        (p.len() == 6).then(|| u32::from_str_radix(p, 16).ok().map(rgb))?
    });
    let c = Colors {
        bg: it.next()??,
        fg: it.next()??,
        accent: it.next()??,
    };
    it.next().is_none().then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = Colors {
            bg: [1, 2, 3],
            fg: [0xff, 0x80, 0],
            accent: [0x12, 0x34, 0x56],
        };
        assert_eq!(from_hex(&to_hex(c)), Some(c));
        assert_eq!(from_hex("#000000,#ffffff"), None);
        assert_eq!(from_hex("nonsense"), None);
    }
}
