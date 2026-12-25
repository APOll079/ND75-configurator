//! What the tab sends, compared pixel by pixel with what the screen of the
//! emulated keyboard then shows. Needs `ND75_FIRMWARE`.
use super::*;
use nd75_emu::{find_firmware, Emu, Emulator};
use nd75_protocol::Nd75Device;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// An emulated keyboard running no faster than a real one, as in the app.
pub(crate) struct Keyboard {
    pub(crate) emu: Emulator,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Keyboard {
    pub(crate) fn new() -> Self {
        let path = std::env::var_os("ND75_FIRMWARE").expect("ND75_FIRMWARE is not set");
        let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
        let mut emu = Emu::new(find_firmware(&file).expect("no V1.03 image"));
        emu.run_ms(3000);
        Self::running(emu)
    }

    /// One that shows a picture and was switched on just now.
    pub(crate) fn just_started() -> Self {
        let used = Self::new();
        used.device()
            .upload_image_cancel(&[0x10; 64_800], &[1], &mut |_, _| {}, &|| false)
            .expect("upload");
        std::thread::sleep(Duration::from_secs(1));
        let memory = used.emu.lock().memory();
        let path = std::env::var_os("ND75_FIRMWARE").expect("ND75_FIRMWARE is not set");
        let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
        let mut emu = Emu::new(find_firmware(&file).expect("no V1.03 image"));
        assert!(emu.restore(&memory));
        Self::running(emu)
    }

    fn running(emu: Emu) -> Self {
        let emu = Emulator::new(emu);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (emu, stop) = (emu.clone(), stop.clone());
            move || {
                let began = Instant::now();
                let base = emu.lock().millis();
                while !stop.load(Ordering::Relaxed) {
                    let due = base + began.elapsed().as_millis() as u64;
                    let behind = due.saturating_sub(emu.lock().millis()).min(20);
                    emu.lock().run_ms(behind);
                    std::thread::sleep(Duration::from_micros(500));
                }
            }
        });
        Self {
            emu,
            stop,
            thread: Some(thread),
        }
    }

    pub(crate) fn device(&self) -> Nd75Device {
        let (control, screen) = self.emu.open();
        Nd75Device::new(control, Some(screen))
    }

    /// Send what a button of the tab handed to the USB thread.
    fn upload(&self, cmd: Cmd) {
        let Cmd::Upload {
            rgb565,
            frame_delays,
        } = cmd
        else {
            panic!("not an upload");
        };
        self.device()
            .upload_image_cancel(&rgb565, &frame_delays, &mut |_, _| {}, &|| false)
            .expect("upload");
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn pixels(rgba: &[u8]) -> Vec<u16> {
    rgba_to_rgb565(rgba)
        .chunks(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect()
}

/// Which of `want` the screen shows, sampled for a while.
fn watch(k: &Keyboard, want: &[Vec<u16>], how_long: Duration) -> Vec<usize> {
    let mut seen: Vec<usize> = Vec::new();
    let end = Instant::now() + how_long;
    while Instant::now() < end {
        let now = k.emu.lock().screen().to_vec();
        if let Some(i) = want.iter().position(|w| *w == now) {
            if seen.last() != Some(&i) {
                seen.push(i);
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    seen
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn the_screen_shows_what_the_preview_does() {
    let k = Keyboard::new();
    let dir = std::env::temp_dir().join(format!("nd75-emu-screen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = ScreenTab::with_dir(dir.clone());
    let sent = std::cell::RefCell::new(None);
    let send = |c: Cmd| *sent.borrow_mut() = Some(c);

    // A still picture: text in a theme's colours.
    t.text = "Pixel by pixel".into();
    let preview = pixels(&t.render().unwrap().rgba);
    t.push_widget(&send);
    k.upload(sent.take().unwrap());
    assert_eq!(watch(&k, &[preview], Duration::from_secs(3)), [0]);

    // An animation: three pictures with shapes that show a shifted row.
    let path = dir.join("three.gif");
    {
        let mut enc = image::codecs::gif::GifEncoder::new(std::fs::File::create(&path).unwrap());
        for i in 0..3u32 {
            let img = image::RgbaImage::from_fn(135, 240, |x, y| {
                let on = (x + y * 2 + i * 40) / 40 % 3;
                image::Rgba([255 * u8::from(on == 0), 255 * u8::from(on == 1), 255, 255])
            });
            let delay = image::Delay::from_numer_denom_ms(400, 1);
            enc.encode_frame(image::Frame::from_parts(img, 0, 0, delay))
                .unwrap();
        }
    }
    let mut p = picture::load(&path).unwrap();
    let want: Vec<Vec<u16>> = (0..3).map(|i| pixels(p.frame(i))).collect();
    t.mode = Mode::Picture;
    t.picture = Some(p);
    t.push_picture(&send);
    k.upload(sent.take().unwrap());
    let seen = watch(&k, &want, Duration::from_secs(5));
    assert!(
        seen.windows(3).any(|w| w == [0, 1, 2]),
        "frames seen: {seen:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each picture replaces one that the screen keeps redrawing from the same
/// flash chip.
#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_new_picture_replaces_the_old_one_whole() {
    let k = Keyboard::new();
    let mut d = k.device();
    for n in 0..8u64 {
        let v = if n % 2 == 0 { 0x10 } else { 0xFF };
        d.upload_image_cancel(&[v; 64_800], &[1], &mut |_, _| {}, &|| false)
            .expect("upload");
        std::thread::sleep(Duration::from_millis(400 + 7 * n));
        let want = u16::from_le_bytes([v; 2]);
        let wrong = k.emu.lock().screen().iter().filter(|p| **p != want).count();
        assert_eq!(wrong, 0, "picture {n}");
    }
}
