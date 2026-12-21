//! Frames for the 2.4G screen-image upload (`7F` begin, `8x` chunks), built
//! from what FIRMWARE_RADIO_IMAGE.md decodes. **Nothing here sends anything.**
//! It only makes bytes, so they can be checked against the decoded firmware.
//! Nothing in the app calls it, and it should not be wired to a send path
//! until the open points in that doc (does the dongle forward these frames,
//! what a lost frame does) are settled on hardware, because every chunk erases
//! and writes the keyboard's external flash and the firmware checks nothing.

use crate::tft::{chunk_image, FRAME_BYTES, MAX_FRAMES, TFT_HEADER_BYTES as HEADER_BYTES};

/// Image bytes carried by one chunk frame.
pub const CHUNK: usize = 28;
/// Where the image starts in the keyboard's external flash.
pub const FLASH_BASE: u32 = 0x74_0000;
/// Flash end (the chip is very probably 16 MB, FIRMWARE_RADIO_IMAGE 7).
pub const FLASH_END: u32 = 0x100_0000;
/// Most chunks that stay inside the flash. Index 327,680 would wrap to address
/// 0 and overwrite the factory screen assets.
pub const MAX_CHUNKS: u32 = (FLASH_END - FLASH_BASE) / CHUNK as u32;

/// What the host sends: `cmd len chunk d0..d27 sum`.
pub type HostFrame = [u8; 32];

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("the image data is not a 256-byte header plus whole 64,800-byte frames")]
    BadSize,
    #[error("the header frame count does not match the data")]
    BadHeader,
    #[error("between 1 and {MAX_FRAMES} frames are allowed")]
    FrameCount,
    #[error("the image would run past the end of the flash")]
    TooLarge,
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b))
}

/// `7F 03 00 sel n0 n1 n2 ..`: begin an upload of `chunks` chunks. `sel` is the
/// driver's list selection plus one; the firmware ignores it. The count is
/// little-endian in three bytes.
pub fn begin_frame(chunks: u32, sel: u8) -> HostFrame {
    let mut f = [0u8; 32];
    f[0] = 0x7F;
    f[1] = 0x03;
    f[3] = sel;
    f[4] = chunks as u8;
    f[5] = (chunks >> 8) as u8;
    f[6] = (chunks >> 16) as u8;
    f[31] = sum(&f[..31]);
    f
}

/// One chunk: `80 | idx>>16`, `idx & FF`, `idx>>8 & FF`, 28 bytes (short data is
/// padded with `FF`), sum. The index is 20 bits and is built from the three
/// leading bytes, there is no length field.
pub fn chunk_frame(index: u32, data: &[u8]) -> HostFrame {
    let mut f = [0xFFu8; 32];
    f[0] = 0x80 | ((index >> 16) & 0x0F) as u8;
    f[1] = index as u8;
    f[2] = (index >> 8) as u8;
    let n = data.len().min(CHUNK);
    f[3..3 + n].copy_from_slice(&data[..n]);
    f[31] = sum(&f[..31]);
    f
}

/// The 34 bytes the radio module hands the keyboard: `81`, the host frame, a
/// sum of those 33 bytes. Only for checking against the firmware.
pub fn module_frame(host: &HostFrame) -> [u8; 34] {
    let mut f = [0u8; 34];
    f[0] = 0x81;
    f[1..33].copy_from_slice(host);
    f[33] = sum(&f[..33]);
    f
}

/// Number of chunks for `len` bytes.
pub fn chunk_count(len: usize) -> u32 {
    len.div_ceil(CHUNK) as u32
}

/// The upload image, the same bytes the USB `0x72` upload sends: the 256-byte
/// header from [`chunk_image`] (frame count and delays, `FF` fill), then the
/// RGB565 frames (64,800 bytes each, low byte first). `delay_ticks` holds one
/// entry per frame, in 2 ms ticks (see `tft::ticks_from_ms`).
pub fn build_image(pixels: &[u8], delay_ticks: &[u8]) -> Result<Vec<u8>, ImageError> {
    if pixels.is_empty() || !pixels.len().is_multiple_of(FRAME_BYTES) {
        return Err(ImageError::BadSize);
    }
    let frames = pixels.len() / FRAME_BYTES;
    if frames > MAX_FRAMES {
        return Err(ImageError::FrameCount);
    }
    if delay_ticks.len() != frames {
        return Err(ImageError::BadHeader);
    }
    let mut out = chunk_image(pixels, delay_ticks).concat();
    out.truncate(HEADER_BYTES + pixels.len());
    Ok(out)
}

/// All frames of an upload of `image`, in order: the begin frame, then one chunk
/// frame per 28 bytes. Refuses an image that is not a valid header plus whole
/// frames, or that would reach past the flash.
pub fn upload_frames(image: &[u8], sel: u8) -> Result<Vec<HostFrame>, ImageError> {
    if image.len() < HEADER_BYTES || !(image.len() - HEADER_BYTES).is_multiple_of(FRAME_BYTES) {
        return Err(ImageError::BadSize);
    }
    let frames = (image.len() - HEADER_BYTES) / FRAME_BYTES;
    if frames == 0 || frames > MAX_FRAMES {
        return Err(ImageError::FrameCount);
    }
    if image[0] as usize != frames {
        return Err(ImageError::BadHeader);
    }
    let chunks = chunk_count(image.len());
    if chunks > MAX_CHUNKS {
        return Err(ImageError::TooLarge);
    }
    let mut out = Vec::with_capacity(chunks as usize + 1);
    out.push(begin_frame(chunks, sel));
    for (i, piece) in image.chunks(CHUNK).enumerate() {
        out.push(chunk_frame(i as u32, piece));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Vec<u8> {
        [0x00u8, 0xF8].repeat(FRAME_BYTES / 2)
    }

    fn image() -> Vec<u8> {
        build_image(&red(), &[25]).unwrap()
    }

    #[test]
    fn one_red_frame_is_2324_chunks() {
        let img = image();
        assert_eq!(img.len(), 65_056);
        assert_eq!(chunk_count(img.len()), 0x914);
        assert_eq!(upload_frames(&img, 1).unwrap().len(), 0x914 + 1);
        assert_eq!(&img[..3], &[1, 0x19, 0xFF]);
    }

    #[test]
    fn begin_frame_matches_the_documented_bytes() {
        let f = begin_frame(0x914, 1);
        assert_eq!(&f[..7], &[0x7F, 3, 0, 1, 0x14, 0x09, 0]);
        assert!(f[7..31].iter().all(|b| *b == 0));
        assert_eq!(f[31], 0xA0);
        // The UART frame the module passes on ends in c1.
        let m = module_frame(&f);
        assert_eq!(m[0], 0x81);
        assert_eq!(m[33], 0xC1);
    }

    #[test]
    fn chunk_frames_match_the_documented_bytes() {
        let frames = upload_frames(&image(), 1).unwrap();
        // Chunk 0: header bytes then FF; frames[0] is the begin frame.
        let c0 = frames[1];
        assert_eq!(&c0[..5], &[0x80, 0, 0, 1, 0x19]);
        assert!(c0[5..31].iter().all(|b| *b == 0xFF));
        assert_eq!(c0[31], 0x80);
        assert_eq!(module_frame(&c0)[33], 0x81);
        // Chunk 9: FF x4 then the first pixels.
        let c9 = frames[1 + 9];
        assert_eq!(&c9[..3], &[0x80, 0x09, 0]);
        assert_eq!(&c9[3..7], &[0xFF; 4]);
        assert_eq!(&c9[7..9], &[0x00, 0xF8]);
        assert_eq!(c9[31], 0x25);
        // Chunk 291 = 0x123.
        let c = frames[1 + 291];
        assert_eq!(&c[..3], &[0x80, 0x23, 0x01]);
        assert_eq!(c[31], 0x34);
        // Last chunk 2323 = 0x913: six pixels, then FF padding.
        let last = frames[frames.len() - 1];
        assert_eq!(&last[..3], &[0x80, 0x13, 0x09]);
        assert_eq!(&last[3..15], &[0x00, 0xF8].repeat(6)[..]);
        assert!(last[15..31].iter().all(|b| *b == 0xFF));
        assert_eq!(last[31], 0x5C);
    }

    #[test]
    fn index_above_16_bits_goes_in_the_command_nibble() {
        let f = chunk_frame(0x10203, &[0; 28]);
        assert_eq!(&f[..3], &[0x81, 0x03, 0x02]);
    }

    #[test]
    fn the_chunks_rebuild_the_image() {
        let img = image();
        let frames = upload_frames(&img, 1).unwrap();
        let mut back = Vec::new();
        for f in &frames[1..] {
            back.extend_from_slice(&f[3..31]);
        }
        back.truncate(img.len());
        assert_eq!(back, img);
        let n = u32::from_le_bytes([frames[0][4], frames[0][5], frames[0][6], 0]);
        assert_eq!(n as usize, frames.len() - 1);
    }

    #[test]
    fn bad_images_are_refused() {
        assert_eq!(upload_frames(&[0; 10], 1), Err(ImageError::BadSize));
        let mut img = image();
        img.push(0);
        assert_eq!(upload_frames(&img, 1), Err(ImageError::BadSize));
        let mut img = image();
        img[0] = 2;
        assert_eq!(upload_frames(&img, 1), Err(ImageError::BadHeader));
        assert_eq!(build_image(&[], &[]), Err(ImageError::BadSize));
        assert_eq!(build_image(&[0; 4], &[10]), Err(ImageError::BadSize));
        assert_eq!(build_image(&red(), &[]), Err(ImageError::BadHeader));
        let many = vec![0u8; FRAME_BYTES * (MAX_FRAMES + 1)];
        assert_eq!(
            build_image(&many, &[25; MAX_FRAMES + 1]),
            Err(ImageError::FrameCount)
        );
    }

    #[test]
    fn the_largest_image_stays_inside_the_flash() {
        assert_eq!(MAX_CHUNKS, 327_680);
        let longest = (HEADER_BYTES + MAX_FRAMES * FRAME_BYTES) as u32;
        assert!(chunk_count(longest as usize) < MAX_CHUNKS);
    }
}
