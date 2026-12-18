//! Load an image or GIF and cover-crop it to the 135x240 screen.
use super::raster::{H, W};
use image::{
    codecs::gif::GifDecoder, imageops, AnimationDecoder, ImageFormat, ImageReader, RgbaImage,
};
use std::io::BufReader;
use std::path::Path;

/// The firmware caps GIFs at 60 frames; extra frames are dropped.
pub const MAX_FRAMES: usize = 60;

pub struct Picture {
    pub name: String,
    /// RGBA frames, 135x240 each.
    pub frames: Vec<Vec<u8>>,
    /// Per-frame delay in ms, clamped to a byte (what the keyboard stores).
    pub delays: Vec<u8>,
}

/// Scale to cover the screen, crop the middle, flatten onto black.
pub fn cover_fit(img: &RgbaImage) -> Vec<u8> {
    let (sw, sh) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let scale = (W as f32 / sw).max(H as f32 / sh);
    let nw = ((sw * scale).round() as u32).max(W as u32);
    let nh = ((sh * scale).round() as u32).max(H as u32);
    let scaled = imageops::resize(img, nw, nh, imageops::FilterType::Lanczos3);
    let (x0, y0) = ((nw - W as u32) / 2, (nh - H as u32) / 2);
    let mut out = Vec::with_capacity(W * H * 4);
    for y in 0..H as u32 {
        for x in 0..W as u32 {
            let p = scaled.get_pixel(x0 + x, y0 + y).0;
            let a = p[3] as u32;
            out.extend([
                (p[0] as u32 * a / 255) as u8,
                (p[1] as u32 * a / 255) as u8,
                (p[2] as u32 * a / 255) as u8,
                255,
            ]);
        }
    }
    out
}

pub fn load(path: &Path) -> Result<Picture, String> {
    fn bad<E>(_: E) -> String {
        "That file couldn\u{2019}t be opened as a picture.".to_owned()
    }
    let name = path
        .file_name()
        .map_or_else(|| "picture".into(), |n| n.to_string_lossy().into_owned());
    let reader = ImageReader::open(path)
        .map_err(|e| format!("Couldn\u{2019}t read that file: {e}."))?
        .with_guessed_format()
        .map_err(bad)?;
    let (frames, delays) = if reader.format() == Some(ImageFormat::Gif) {
        let file = std::fs::File::open(path).map_err(bad)?;
        let dec = GifDecoder::new(BufReader::new(file)).map_err(bad)?;
        let mut frames = Vec::new();
        let mut delays = Vec::new();
        for f in dec.into_frames().take(MAX_FRAMES) {
            let f = f.map_err(bad)?;
            let (n, d) = f.delay().numer_denom_ms();
            delays.push((n as f32 / d.max(1) as f32).round().clamp(0.0, 255.0) as u8);
            frames.push(cover_fit(f.buffer()));
        }
        (frames, delays)
    } else {
        let img = reader.decode().map_err(bad)?.to_rgba8();
        (vec![cover_fit(&img)], vec![0])
    };
    if frames.is_empty() {
        return Err("That file has no pictures in it.".into());
    }
    Ok(Picture {
        name,
        frames,
        delays,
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

    #[test]
    fn transparent_pixels_become_black() {
        let img = RgbaImage::from_pixel(10, 10, image::Rgba([200, 200, 200, 0]));
        assert_eq!(&cover_fit(&img)[..4], &[0, 0, 0, 255]);
    }
}
