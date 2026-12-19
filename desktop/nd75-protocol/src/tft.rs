//! Port of `tft.ts`: screen geometry, chunking and RGB565 conversion.
use crate::commands::op;
use crate::packet::command_packet;
use crate::Packet;

pub const SCREEN_WIDTH: usize = 135;
pub const SCREEN_HEIGHT: usize = 240;
pub const SCREEN_BYTES_PER_PIXEL: usize = 2;
/// Bytes in one RGB565 frame (64,800).
pub const FRAME_BYTES: usize = SCREEN_WIDTH * SCREEN_HEIGHT * SCREEN_BYTES_PER_PIXEL;
/// Each screen output report is 4096 bytes.
pub const TFT_CHUNK_BYTES: usize = 4096;
/// Metadata header at the start of chunk 0.
pub const TFT_HEADER_BYTES: usize = 256;
/// Most frames the stock driver sends (`gif_maxframes`); the image area at
/// 0x740000 holds 141 x 64,800 + 256 = 9,137,056 bytes (2,231 chunks), which
/// ends at 0xFF6A20, under 16 MiB.
pub const MAX_FRAMES: usize = 141;

/// TFT_BEGIN packet; the 16-bit little-endian chunk COUNT is at `[8]`/`[9]`.
/// Panics if the count is over 0xFFFF.
pub fn tft_begin_packet(chunk_count: usize) -> Packet {
    assert!(
        chunk_count <= 0xffff,
        "TFT chunk count {chunk_count} is out of the 16-bit range."
    );
    let mut p = command_packet(op::TFT_BEGIN);
    p[2] = 0x02;
    p[8] = (chunk_count & 0xff) as u8;
    p[9] = ((chunk_count >> 8) & 0xff) as u8;
    p
}

/// One firmware delay tick, in milliseconds.
pub const TICK_MS: u32 = 2;
/// Shortest wait the keyboard keeps between frames, in ticks (about 50 ms);
/// anything lower is played as this.
pub const MIN_TICKS: u8 = 25;

/// A wait in milliseconds as the byte the keyboard stores: ticks of
/// [`TICK_MS`], from [`MIN_TICKS`] to 255 (about 510 ms).
pub fn ticks_from_ms(ms: u32) -> u8 {
    (ms / TICK_MS).clamp(MIN_TICKS as u32, 255) as u8
}

/// Split RGB565 pixel data (all frames concatenated) into 4096-byte chunks.
/// Chunk 0 starts with `[frame_count, delay_0.., 0xFF padding]` (256 bytes),
/// then pixels. Unused space is 0xFF. `frame_delays` empty counts as 1 frame.
/// `frame_delays[i]` is how long frame `i` is shown, in ticks. The keyboard
/// reads header byte `1 + k` as the wait before frame `k + 1`, so the list
/// is stored shifted by one (the last wait goes with the loop back to frame 0).
pub fn chunk_image(pixel_data: &[u8], frame_delays: &[u8]) -> Vec<Vec<u8>> {
    let frame_count = frame_delays.len().max(1);
    let chunk_count = (pixel_data.len() + TFT_HEADER_BYTES).div_ceil(TFT_CHUNK_BYTES);
    let mut chunks = vec![vec![0xffu8; TFT_CHUNK_BYTES]; chunk_count];
    chunks[0][0] = (frame_count & 0xff) as u8;
    for i in 0..frame_count {
        // Like the TS, a header slot past 255 would overlap pixel data; the
        // driver caps GIFs at 141 frames.
        let shown = (i + 1) % frame_count;
        chunks[0][1 + i] = frame_delays.get(shown).copied().unwrap_or(0);
    }
    // Pixels start at offset 256 of chunk 0 and are contiguous afterwards.
    for (pos, &b) in (TFT_HEADER_BYTES..).zip(pixel_data) {
        chunks[pos / TFT_CHUNK_BYTES][pos % TFT_CHUNK_BYTES] = b;
    }
    chunks
}

/// RGBA (4 bytes/pixel) to little-endian RGB565 (2 bytes/pixel).
/// Panics if the length is not a multiple of 4.
pub fn rgba_to_rgb565(rgba: &[u8]) -> Vec<u8> {
    assert!(
        rgba.len().is_multiple_of(4),
        "RGBA buffer length must be a multiple of 4."
    );
    let mut out = Vec::with_capacity(rgba.len() / 2);
    for px in rgba.as_chunks::<4>().0 {
        let r5 = (px[0] >> 3) as u16 & 0x1f;
        let g6 = (px[1] >> 2) as u16 & 0x3f;
        let b5 = (px[2] >> 3) as u16 & 0x1f;
        let packed = (r5 << 11) | (g6 << 5) | b5;
        out.push((packed & 0xff) as u8);
        out.push((packed >> 8) as u8);
    }
    out
}
