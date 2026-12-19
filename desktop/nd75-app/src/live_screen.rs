//! Ambilight: screen colours onto the keys. The mapping is pure; the Wayland
//! source runs `grim` (ppm to stdout, scaled down) and averages it to a grid.

use crate::live_fx::{brightness_factor, scale, Frame, LiveKey};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

/// Grid columns and rows the screen is reduced to.
pub const GRID_W: usize = 18;
pub const GRID_H: usize = 6;

/// Screen colours, row by row from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub cells: Vec<[u8; 3]>,
}

impl Grid {
    pub fn blank() -> Self {
        Self {
            w: GRID_W,
            h: GRID_H,
            cells: vec![[0; 3]; GRID_W * GRID_H],
        }
    }
}

/// A binary PPM (P6, maxval 255): width, height, RGB bytes.
pub fn parse_ppm(data: &[u8]) -> Option<(usize, usize, &[u8])> {
    let mut pos = 0;
    let mut fields = [0usize; 3];
    let mut magic = [0u8; 2];
    magic.copy_from_slice(data.get(..2)?);
    if &magic != b"P6" {
        return None;
    }
    pos += 2;
    for f in fields.iter_mut() {
        // Skip whitespace and comments.
        loop {
            match *data.get(pos)? {
                b'#' => {
                    while *data.get(pos)? != b'\n' {
                        pos += 1;
                    }
                }
                c if c.is_ascii_whitespace() => pos += 1,
                _ => break,
            }
        }
        let start = pos;
        while data.get(pos)?.is_ascii_digit() {
            pos += 1;
        }
        *f = std::str::from_utf8(&data[start..pos]).ok()?.parse().ok()?;
    }
    pos += 1; // one whitespace byte after maxval
    let [w, h, max] = fields;
    if max != 255 || w == 0 || h == 0 {
        return None;
    }
    let px = data.get(pos..pos + w * h * 3)?;
    Some((w, h, px))
}

/// Average an RGB image into `gw` x `gh` cells.
pub fn downscale(w: usize, h: usize, px: &[u8], gw: usize, gh: usize) -> Grid {
    let mut sum = vec![[0u64; 3]; gw * gh];
    let mut n = vec![0u64; gw * gh];
    for y in 0..h {
        let gy = y * gh / h;
        for x in 0..w {
            let gx = x * gw / w;
            let i = (y * w + x) * 3;
            let c = gy * gw + gx;
            for k in 0..3 {
                sum[c][k] += px[i + k] as u64;
            }
            n[c] += 1;
        }
    }
    Grid {
        w: gw,
        h: gh,
        cells: sum
            .iter()
            .zip(&n)
            .map(|(s, &n)| std::array::from_fn(|k| (s[k] / n.max(1)) as u8))
            .collect(),
    }
}

/// Raise saturation by `amount` (0 = unchanged) so TV-like images read on the keys.
pub fn saturate(c: [u8; 3], amount: f32) -> [u8; 3] {
    let m = (c[0] as f32 + c[1] as f32 + c[2] as f32) / 3.0;
    c.map(|v| {
        (m + (v as f32 - m) * (1.0 + amount))
            .clamp(0.0, 255.0)
            .round() as u8
    })
}

/// The key colours for a screen grid: each key takes the cell under its place.
pub fn ambilight_frame(grid: &Grid, keys: &[LiveKey], brightness: u8, saturation: f32) -> Frame {
    let b = brightness_factor(brightness);
    keys.iter()
        .map(|k| {
            let gx = ((k.x * grid.w as f32) as usize).min(grid.w - 1);
            let gy = ((k.y * grid.h as f32) as usize).min(grid.h - 1);
            let c = grid.cells[gy * grid.w + gx];
            (k.led, scale(saturate(c, saturation), b))
        })
        .collect()
}

/// One capture with `grim`, reduced to the grid.
pub fn grab(region: Option<&str>) -> Result<Grid, String> {
    let mut cmd = Command::new("grim");
    cmd.args(["-t", "ppm", "-s", "0.1"]);
    if let Some(r) = region {
        cmd.args(["-g", r]);
    }
    let out = cmd
        .arg("-")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("grim: {e}"))?;
    if !out.status.success() {
        return Err("grim failed (needs a Wayland session)".into());
    }
    let (w, h, px) = parse_ppm(&out.stdout).ok_or("grim gave an unreadable image")?;
    Ok(downscale(w, h, px, GRID_W, GRID_H))
}

pub type SharedGrid = Arc<Mutex<Grid>>;

/// Keeps `out` current until `stop` is set; the first error ends the thread
/// and is stored in `err`.
pub fn spawn_sampler(
    out: SharedGrid,
    err: Arc<Mutex<Option<String>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    region: Option<String>,
) {
    use std::sync::atomic::Ordering;
    let _ = std::thread::Builder::new()
        .name("nd75-screen".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match grab(region.as_deref()) {
                    Ok(g) => {
                        if let Ok(mut o) = out.lock() {
                            *o = g;
                        }
                    }
                    Err(e) => {
                        if let Ok(mut o) = err.lock() {
                            *o = Some(e);
                        }
                        return;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ppm(w: usize, h: usize, px: &[u8]) -> Vec<u8> {
        let mut v = format!("P6\n# c\n{w} {h}\n255\n").into_bytes();
        v.extend_from_slice(px);
        v
    }

    #[test]
    fn parses_a_ppm_with_a_comment() {
        let d = ppm(2, 1, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(parse_ppm(&d), Some((2, 1, &[1u8, 2, 3, 4, 5, 6][..])));
        assert!(parse_ppm(b"P5\n1 1\n255\nx").is_none());
        assert!(parse_ppm(&d[..d.len() - 1]).is_none());
        assert!(parse_ppm(b"P6\n1 1\n65535\nxxxxxx").is_none());
    }

    #[test]
    fn downscale_averages_cells() {
        // 4x2 image: left half red, right half blue, to a 2x1 grid.
        let mut px = vec![];
        for _ in 0..2 {
            px.extend([255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255]);
        }
        let g = downscale(4, 2, &px, 2, 1);
        assert_eq!(g.cells, vec![[255, 0, 0], [0, 0, 255]]);
        let g = downscale(2, 1, &[255, 0, 0, 0, 0, 255], 1, 1);
        assert_eq!(g.cells, vec![[127, 0, 127]]);
    }

    #[test]
    fn keys_take_the_cell_under_them() {
        let mut g = Grid {
            w: 2,
            h: 2,
            cells: vec![[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]],
        };
        let keys = [
            LiveKey {
                led: 1,
                x: 0.1,
                y: 0.1,
            },
            LiveKey {
                led: 2,
                x: 0.9,
                y: 0.1,
            },
            LiveKey {
                led: 3,
                x: 0.1,
                y: 1.0,
            },
            LiveKey {
                led: 4,
                x: 1.0,
                y: 1.0,
            },
        ];
        let f = ambilight_frame(&g, &keys, 5, 0.0);
        assert_eq!(f[0], (1, [255, 0, 0]));
        assert_eq!(f[1], (2, [0, 255, 0]));
        assert_eq!(f[2], (3, [0, 0, 255]));
        assert_eq!(f[3], (4, [255, 255, 255]));
        g.cells[0] = [200, 100, 100];
        let f = ambilight_frame(&g, &keys[..1], 5, 1.0);
        assert_eq!(f[0].1, [255, 67, 67]);
        let f = ambilight_frame(&g, &keys[..1], 1, 0.0);
        assert_eq!(f[0].1, [40, 20, 20]);
    }

    #[test]
    fn saturate_keeps_grey() {
        assert_eq!(saturate([90, 90, 90], 1.5), [90, 90, 90]);
    }
}
