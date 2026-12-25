//! Load an image or GIF and cover-crop it to the 135x240 screen.
use super::raster::{H, W};
use image::{
    codecs::gif::GifDecoder, imageops, AnimationDecoder, ImageFormat, ImageReader, RgbaImage,
};
use nd75_protocol::tft::ticks_from_ms;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The stock driver caps GIFs at 141 frames; extra frames are dropped.
pub use nd75_protocol::tft::MAX_FRAMES;

/// How the picture sits in the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    /// 1 = fill the screen, up to 4.
    pub zoom: f32,
    /// -1..1 across the room left by the zoom and crop.
    pub pan_x: f32,
    pub pan_y: f32,
    /// Quarter turns clockwise, 0..4.
    pub turns: u8,
    /// -100..100
    pub brightness: i32,
    pub contrast: i32,
}

impl Default for Edit {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            turns: 0,
            brightness: 0,
            contrast: 0,
        }
    }
}

impl Edit {
    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "zoom": self.zoom, "pan_x": self.pan_x, "pan_y": self.pan_y,
            "turns": self.turns, "brightness": self.brightness, "contrast": self.contrast,
        })
    }

    pub fn from_json(v: &serde_json::Value) -> Edit {
        let d = Edit::default();
        let f = |k: &str, lo: f64, hi: f64, dflt: f32| {
            v[k].as_f64().map_or(dflt, |x| x.clamp(lo, hi) as f32)
        };
        Edit {
            zoom: f("zoom", 1.0, 4.0, d.zoom),
            pan_x: f("pan_x", -1.0, 1.0, d.pan_x),
            pan_y: f("pan_y", -1.0, 1.0, d.pan_y),
            turns: (v["turns"].as_u64().unwrap_or(0) % 4) as u8,
            brightness: v["brightness"].as_i64().unwrap_or(0).clamp(-100, 100) as i32,
            contrast: v["contrast"].as_i64().unwrap_or(0).clamp(-100, 100) as i32,
        }
    }
}

pub struct Picture {
    pub name: String,
    /// Where it was read from.
    pub path: PathBuf,
    /// The file as read, unless it is too big to keep copies of.
    pub original: Option<Arc<Vec<u8>>>,
    /// The frames as read, shrunk if large.
    source: Vec<RgbaImage>,
    /// Per-frame delay in keyboard ticks (what it stores, see `tft::ticks_from_ms`).
    pub delays: Vec<u8>,
    pub edit: Edit,
    /// The edited 135x240 RGBA frames, drawn when first needed.
    cache: Vec<Option<Vec<u8>>>,
}

impl Picture {
    pub fn len(&self) -> usize {
        self.source.len()
    }

    pub fn set_edit(&mut self, edit: Edit) {
        if edit != self.edit {
            self.edit = edit;
            self.cache.iter_mut().for_each(|c| *c = None);
        }
    }

    /// One edited frame, 135x240 RGBA.
    pub fn frame(&mut self, i: usize) -> &[u8] {
        let i = i.min(self.source.len() - 1);
        if self.cache[i].is_none() {
            self.cache[i] = Some(render(&self.source[i], &self.edit));
        }
        self.cache[i].as_deref().unwrap_or_default()
    }

    /// Every edited frame, one after the other.
    pub fn all_frames(&mut self) -> Vec<u8> {
        (0..self.len())
            .flat_map(|i| self.frame(i).to_vec())
            .collect()
    }
}

/// Turn, zoom and pan, flatten onto black, then brightness and contrast.
pub fn render(img: &RgbaImage, e: &Edit) -> Vec<u8> {
    let turned;
    let img = match e.turns % 4 {
        1 => {
            turned = imageops::rotate90(img);
            &turned
        }
        2 => {
            turned = imageops::rotate180(img);
            &turned
        }
        3 => {
            turned = imageops::rotate270(img);
            &turned
        }
        _ => img,
    };
    let (sw, sh) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let scale = (W as f32 / sw).max(H as f32 / sh) * e.zoom.clamp(1.0, 4.0);
    // The part of the picture that shows, in its own pixels.
    let (cw, ch) = ((W as f32 / scale).min(sw), (H as f32 / scale).min(sh));
    let x0 = (sw - cw) * (0.5 + e.pan_x.clamp(-1.0, 1.0) / 2.0);
    let y0 = (sh - ch) * (0.5 + e.pan_y.clamp(-1.0, 1.0) / 2.0);
    let view = imageops::crop_imm(
        img,
        x0.round() as u32,
        y0.round() as u32,
        (cw.round() as u32).clamp(1, img.width().max(1)),
        (ch.round() as u32).clamp(1, img.height().max(1)),
    )
    .to_image();
    let scaled = imageops::resize(&view, W as u32, H as u32, imageops::FilterType::CatmullRom);
    let contrast = e.contrast.clamp(-100, 100) as f32 * 2.55;
    let k = 259.0 * (contrast + 255.0) / (255.0 * (259.0 - contrast));
    let shift = e.brightness.clamp(-100, 100) as f32 * 2.55;
    let tone = |v: f32| (k * (v - 128.0) + 128.0 + shift).round().clamp(0.0, 255.0) as u8;
    let mut out = Vec::with_capacity(W * H * 4);
    for p in scaled.pixels() {
        let a = p[3] as f32 / 255.0;
        out.extend([
            tone(p[0] as f32 * a),
            tone(p[1] as f32 * a),
            tone(p[2] as f32 * a),
            255,
        ]);
    }
    out
}

/// Scale to cover the screen, crop the middle, flatten onto black.
#[cfg(test)]
fn cover_fit(img: &RgbaImage) -> Vec<u8> {
    render(img, &Edit::default())
}

/// Keep big pictures from using too much memory.
fn shrink(img: RgbaImage, longest: u32) -> RgbaImage {
    let m = img.width().max(img.height());
    if m <= longest {
        return img;
    }
    let (w, h) = (img.width() * longest / m, img.height() * longest / m);
    imageops::resize(&img, w.max(1), h.max(1), imageops::FilterType::Triangle)
}

/// Files bigger than this aren't opened.
const MAX_FILE: u64 = 200 * 1024 * 1024;
/// Pictures with more pixels than this aren't decoded.
const MAX_PIXELS: u64 = 64_000_000;

pub fn load(path: &Path) -> Result<Picture, String> {
    fn bad<E>(_: E) -> String {
        "That file couldn\u{2019}t be opened as a picture.".to_owned()
    }
    let cant = |e: std::io::Error| format!("Couldn\u{2019}t read that file: {e}.");
    let too_big = || "That picture is too big.".to_owned();
    // Kept in full, so it still opens when started from somewhere else.
    let path = std::path::absolute(path).map_err(cant)?;
    let name = path
        .file_name()
        .map_or_else(|| "picture".into(), |n| n.to_string_lossy().into_owned());
    let meta = std::fs::metadata(&path).map_err(cant)?;
    // A pipe or a device would be read without end.
    if !meta.is_file() {
        return Err(bad(()));
    }
    if meta.len() > MAX_FILE {
        return Err(too_big());
    }
    let data = Arc::new(std::fs::read(&path).map_err(cant)?);
    let reader = || {
        ImageReader::new(Cursor::new(data.as_slice()))
            .with_guessed_format()
            .map_err(bad)
    };
    let format = reader()?.format();
    let (w, h) = reader()?.into_dimensions().map_err(bad)?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(too_big());
    }
    let (source, delays) = if format == Some(ImageFormat::Gif) {
        let dec = GifDecoder::new(Cursor::new(data.as_slice())).map_err(bad)?;
        let mut frames = Vec::new();
        let mut delays = Vec::new();
        for f in dec.into_frames().take(MAX_FRAMES) {
            // A GIF cut off part way shows what there is of it.
            let f = match f {
                Ok(f) => f,
                Err(e) if frames.is_empty() => return Err(bad(e)),
                Err(_) => break,
            };
            let (n, d) = f.delay().numer_denom_ms();
            delays.push(ticks_from_ms((n as f32 / d.max(1) as f32).round() as u32));
            frames.push(shrink(f.into_buffer(), 480));
        }
        (frames, delays)
    } else {
        let img = reader()?.decode().map_err(bad)?.to_rgba8();
        (vec![shrink(img, 1600)], vec![0])
    };
    if source.is_empty() {
        return Err("That file has no pictures in it.".into());
    }
    let cache = vec![None; source.len()];
    Ok(Picture {
        name,
        path,
        original: (data.len() as u64 <= super::store::MAX_COPY).then_some(data),
        source,
        delays,
        edit: Edit::default(),
        cache,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_image_is_cropped_to_screen_size() {
        let img = RgbaImage::from_pixel(400, 100, image::Rgba([10, 20, 30, 255]));
        let out = cover_fit(&img);
        assert_eq!(out.len(), W * H * 4);
        assert_eq!(&out[..4], &[10, 20, 30, 255]);
    }

    fn halves() -> RgbaImage {
        // Left half red, right half blue, 270x240 so the screen shows 135 of 270.
        RgbaImage::from_fn(270, 240, |x, _| {
            if x < 135 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 255])
            }
        })
    }

    fn px(f: &[u8], x: usize, y: usize) -> [u8; 3] {
        let i = (y * W + x) * 4;
        [f[i], f[i + 1], f[i + 2]]
    }

    #[test]
    fn pan_moves_the_window() {
        let img = halves();
        let at = |pan_x| {
            px(
                &render(
                    &img,
                    &Edit {
                        pan_x,
                        ..Default::default()
                    },
                ),
                60,
                100,
            )
        };
        assert_eq!(at(-1.0), [255, 0, 0]);
        assert_eq!(at(1.0), [0, 0, 255]);
    }

    #[test]
    fn zoom_shows_less_of_the_picture() {
        let img = RgbaImage::from_fn(135, 240, |x, y| {
            if x < 20 && y < 20 {
                image::Rgba([255, 255, 255, 255])
            } else {
                image::Rgba([0, 0, 0, 255])
            }
        });
        let plain = render(&img, &Edit::default());
        let zoomed = render(
            &img,
            &Edit {
                zoom: 4.0,
                pan_x: -1.0,
                pan_y: -1.0,
                ..Default::default()
            },
        );
        // The white corner square covers four times as much when zoomed in.
        let white = |f: &[u8]| f.chunks(4).filter(|p| p[0] > 200).count();
        assert!(white(&zoomed) > white(&plain) * 10);
    }

    #[test]
    fn quarter_turns_rotate() {
        let img = RgbaImage::from_fn(240, 135, |x, _| {
            if x < 120 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 255, 0, 255])
            }
        });
        // Turned clockwise, the left (red) half ends up on top.
        let f = render(
            &img,
            &Edit {
                turns: 1,
                ..Default::default()
            },
        );
        assert_eq!(px(&f, 60, 10), [255, 0, 0]);
        assert_eq!(px(&f, 60, 230), [0, 255, 0]);
        let f = render(
            &img,
            &Edit {
                turns: 3,
                ..Default::default()
            },
        );
        assert_eq!(px(&f, 60, 10), [0, 255, 0]);
        let f4 = render(
            &img,
            &Edit {
                turns: 4,
                ..Default::default()
            },
        );
        assert_eq!(f4, render(&img, &Edit::default()));
    }

    #[test]
    fn brightness_and_contrast() {
        let img = RgbaImage::from_pixel(10, 10, image::Rgba([100, 100, 100, 255]));
        let base = px(&render(&img, &Edit::default()), 5, 5);
        assert_eq!(base, [100, 100, 100]);
        let bright = px(
            &render(
                &img,
                &Edit {
                    brightness: 50,
                    ..Default::default()
                },
            ),
            5,
            5,
        );
        let dark = px(
            &render(
                &img,
                &Edit {
                    brightness: -50,
                    ..Default::default()
                },
            ),
            5,
            5,
        );
        assert!(bright[0] > 200 && dark[0] < 10);
        // More contrast pushes a below-middle grey darker, less lifts it.
        let hi = px(
            &render(
                &img,
                &Edit {
                    contrast: 60,
                    ..Default::default()
                },
            ),
            5,
            5,
        );
        let lo = px(
            &render(
                &img,
                &Edit {
                    contrast: -60,
                    ..Default::default()
                },
            ),
            5,
            5,
        );
        assert!(hi[0] < 100 && lo[0] > 100);
    }

    #[test]
    fn edit_json_round_trips_and_clamps() {
        let e = Edit {
            zoom: 2.5,
            pan_x: -0.5,
            pan_y: 0.25,
            turns: 3,
            brightness: -20,
            contrast: 40,
        };
        assert_eq!(Edit::from_json(&e.to_json()), e);
        let wild = serde_json::json!({"zoom": 99, "pan_x": -9, "turns": 7, "brightness": 500});
        let c = Edit::from_json(&wild);
        assert_eq!(
            (c.zoom, c.pan_x, c.turns, c.brightness),
            (4.0, -1.0, 3, 100)
        );
        assert_eq!(Edit::from_json(&serde_json::json!({})), Edit::default());
    }

    #[test]
    fn edited_gif_frames_follow_the_edit() {
        let dir = std::env::temp_dir().join(format!("nd75-gif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.gif");
        {
            let mut enc =
                image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
            for c in [[255u8, 0, 0, 255], [0, 0, 255, 255]] {
                let f = image::Frame::new(RgbaImage::from_pixel(40, 40, image::Rgba(c)));
                enc.encode_frame(f).unwrap();
            }
        }
        let mut p = load(&path).unwrap();
        assert_eq!(p.len(), 2);
        let before = p.frame(0).to_vec();
        p.set_edit(Edit {
            brightness: 60,
            ..Default::default()
        });
        assert_ne!(p.frame(0), &before[..]);
        assert_eq!(p.all_frames().len(), 2 * W * H * 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_gif_is_cut_to_the_frame_cap() {
        let dir = std::env::temp_dir().join(format!("nd75-gif-long-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("long.gif");
        {
            let mut enc =
                image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
            for i in 0..MAX_FRAMES + 9 {
                let c = image::Rgba([(i % 256) as u8, 0, 0, 255]);
                enc.encode_frame(image::Frame::new(RgbaImage::from_pixel(8, 8, c)))
                    .unwrap();
            }
        }
        let p = load(&path).unwrap();
        assert_eq!(p.len(), MAX_FRAMES);
        assert_eq!(p.delays.len(), MAX_FRAMES);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_files_say_why_instead_of_loading() {
        let dir = std::env::temp_dir().join(format!("nd75-badpic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let load_bytes = |name: &str, b: &[u8]| {
            std::fs::write(dir.join(name), b).unwrap();
            load(&dir.join(name)).map(|p| p.len())
        };
        assert!(load(&dir.join("missing.png")).is_err());
        assert!(load(&dir).is_err());
        assert!(load(Path::new("/dev/zero")).is_err());
        assert!(load_bytes("empty.png", b"").is_err());
        assert!(load_bytes("text.gif", b"hello").is_err());
        assert!(load_bytes("head.gif", b"GIF89a").is_err());
        // A GIF that claims to be 65535 by 65535.
        let mut huge = b"GIF89a".to_vec();
        huge.extend([0xff, 0xff, 0xff, 0xff, 0, 0, 0]);
        huge.extend(b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\x3b");
        assert_eq!(
            load_bytes("huge.gif", &huge),
            Err("That picture is too big.".into())
        );
        // Cut off after the first frames: those still show.
        let mut gif = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
            for i in 0..4u8 {
                let img = RgbaImage::from_fn(40, 40, |x, y| {
                    image::Rgba([x as u8 * i, y as u8, i * 60, 255])
                });
                enc.encode_frame(image::Frame::new(img)).unwrap();
            }
        }
        let n = load_bytes("cut.gif", &gif[..gif.len() * 2 / 3]).unwrap();
        assert!((1..4).contains(&n), "{n}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transparent_pixels_become_black() {
        let img = RgbaImage::from_pixel(10, 10, image::Rgba([200, 200, 200, 0]));
        assert_eq!(&cover_fit(&img)[..4], &[0, 0, 0, 255]);
    }
}
