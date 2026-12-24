//! Walks every screen of the real firmware and checks each picture it asks the
//! picture chip for has a stand-in. Needs `ND75_FIRMWARE`; set `ND75_SHOTS` to
//! a directory to also save each screen there as a PPM file.

use nd75_emu::{find_firmware, DumpError, Emu, Emulator, Time, LCD_H, LCD_W};
use nd75_protocol::tft::FRAME_BYTES;
use nd75_protocol::Nd75Device;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

// Matrix positions (column, row).
const FN: (usize, usize) = (10, 5);
const LGUI: (usize, usize) = (1, 5);
const Q: (usize, usize) = (1, 2);
const W: (usize, usize) = (2, 2);
const E: (usize, usize) = (3, 2);
const R: (usize, usize) = (4, 2);

// The firmware's working memory, as offsets into it.
const EFFECT: usize = 0x146;
const STATE: usize = 0x1D9;
const LANG: usize = 0x1DA;
const CURSOR: usize = 0x1DB;

struct Walk {
    emu: Emu,
    /// Slots of the keys for Fn+Enter, Fn+=, Fn+- and the ISO # key.
    enter: usize,
    next: usize,
    previous: usize,
    hash: usize,
    slots: [usize; 90],
    shots: Vec<(String, Vec<u16>)>,
}

fn firmware() -> Vec<u8> {
    let path = std::env::var_os("ND75_FIRMWARE").expect("ND75_FIRMWARE is not set");
    let file = std::fs::read(path).expect("ND75_FIRMWARE cannot be read");
    find_firmware(&file).expect("no V1.03 image in ND75_FIRMWARE")
}

/// The slot of the key that types a HID usage, found by pressing keys.
fn find(emu: &mut Emu, slots: &[usize; 90], usage: u8) -> usize {
    for &slot in slots {
        emu.host.reports[1].clear();
        emu.key(slot, true);
        emu.run_ms(40);
        let typed = emu.host.reports[1].iter().any(|r| r[2..].contains(&usage));
        emu.key(slot, false);
        emu.run_ms(40);
        if typed {
            return slot;
        }
    }
    panic!("no key types {usage:#x}");
}

impl Walk {
    fn new() -> Self {
        let fw = firmware();
        let mut slots = [0; 90];
        for (i, s) in slots.iter_mut().enumerate() {
            *s = usize::from(fw[0x1462C + i / 6 * 8 + i % 6]);
        }
        let mut emu = Emu::new(fw);
        emu.set_time(Time {
            year: 26,
            month: 12,
            day: 20,
            weekday: 0,
            hour: 10,
            minute: 24,
            second: 37,
        });
        // The start-up picture is the first thing asked for.
        while emu.pictures_asked().next().is_none() {
            emu.run_ms(10);
        }
        emu.run_ms(100);
        let mut shots = vec![("boot_picture".into(), emu.screen().to_vec())];
        emu.run_ms(3000);
        // Enter, =, -, and the # key of the ISO layout.
        let [enter, next, previous, hash] =
            [0x28, 0x2E, 0x2D, 0x32].map(|u| find(&mut emu, &slots, u));
        emu.run_ms(500);
        shots.push(("home_usb".into(), emu.screen().to_vec()));
        Self {
            emu,
            enter,
            next,
            previous,
            hash,
            slots,
            shots,
        }
    }

    fn slot(&self, (c, r): (usize, usize)) -> usize {
        self.slots[c * 6 + r]
    }

    fn run(&mut self, ms: u64) {
        self.emu.run_ms(ms);
        assert_eq!(self.emu.stopped(), None);
    }

    fn shot(&mut self, name: impl Into<String>) {
        self.shots.push((name.into(), self.emu.screen().to_vec()));
    }

    /// Fn held, one key tapped.
    fn fn_tap(&mut self, slot: usize) {
        let f = self.slot(FN);
        self.emu.key(f, true);
        self.run(30);
        self.emu.key(slot, true);
        self.run(60);
        self.emu.key(slot, false);
        self.run(60);
        self.emu.key(f, false);
        self.run(250);
    }

    fn next(&mut self) {
        self.fn_tap(self.next);
    }

    fn previous(&mut self) {
        self.fn_tap(self.previous);
    }

    fn enter(&mut self) {
        self.fn_tap(self.enter);
    }

    fn state(&self) -> u8 {
        self.emu.peek(STATE)
    }

    /// Fn+= and Fn+- until the menu's cursor is on item `n`.
    fn menu(&mut self, n: u8) {
        if self.state() == 1 {
            self.next();
        }
        assert_eq!(self.state(), 2, "not in the menu");
        while self.emu.peek(CURSOR) != n {
            if self.emu.peek(CURSOR) < n {
                self.next();
            } else {
                self.previous();
            }
        }
    }

    fn home(&mut self) {
        while self.state() == 2 {
            self.previous();
        }
        assert_eq!(self.state(), 1, "not at home");
    }

    /// Back to the home page from wherever a link change left the screen.
    fn leave(&mut self) {
        for _ in 0..8 {
            match (self.state(), self.emu.peek(0x1E4)) {
                (1, _) => return,
                (2, _) => self.previous(),
                (8, 0) => {
                    while self.emu.peek(0x1E0) != 5 {
                        self.next();
                    }
                    self.enter();
                }
                _ => self.run(3000),
            }
        }
        self.home();
    }

    /// Every menu page and every page below it.
    fn menus(&mut self, tag: &str) {
        for n in 1..=8 {
            self.menu(n);
            self.shot(format!("{tag}_menu_{n}"));
        }
        self.menu(2);
        self.enter();
        for k in 0..2 {
            self.shot(format!("{tag}_os_{k}"));
            self.next();
        }
        self.enter();

        self.menu(3);
        self.enter();
        for _ in 0..20 {
            let effect = self.emu.peek(EFFECT);
            self.shot(format!("{tag}_effect_{effect:02}"));
            self.next();
        }
        self.enter();

        self.menu(4);
        self.enter();
        for k in 0..9 {
            self.shot(format!("{tag}_colour_{k}"));
            self.next();
        }
        self.enter();

        for (n, what) in [(5, "brightness"), (6, "speed")] {
            self.menu(n);
            self.enter();
            for _ in 0..6 {
                self.previous();
            }
            for level in 0..6 {
                self.shot(format!("{tag}_{what}_{level}"));
                self.next();
            }
            // Past the end the lights flash, and keys wait for it.
            self.run(2000);
            self.enter();
        }

        self.menu(7);
        self.enter();
        self.shot(format!("{tag}_volume"));
        let f = self.slot(FN);
        for (key, what) in [(self.next, "up"), (self.previous, "down")] {
            self.emu.key(f, true);
            self.emu.key(key, true);
            self.run(80);
            self.shot(format!("{tag}_volume_{what}"));
            self.emu.release_all();
            self.run(300);
        }
        self.enter();

        self.menu(8);
        self.enter();
        self.shot(format!("{tag}_language"));
        self.enter();

        // Past the last item: the pictures sent to the keyboard.
        self.menu(8);
        self.next();
        self.shot(format!("{tag}_user_picture"));
        self.previous();
        self.home();

        // The colour page with an effect that has no colour.
        self.menu(3);
        self.enter();
        while self.emu.peek(EFFECT) != 5 {
            self.next();
        }
        self.enter();
        self.menu(4);
        self.enter();
        if self.state() == 4 {
            self.next();
        }
        self.shot(format!("{tag}_colour_refused"));
        if self.state() == 4 {
            self.enter();
        }
        self.menu(3);
        self.enter();
        while self.emu.peek(EFFECT) != 10 {
            self.next();
        }
        self.enter();
        self.home();
    }

    /// Picks an entry of the connection page: USB, 2.4G, BT1 to BT3, back.
    fn choose(&mut self, entry: usize) {
        if self.state() != 8 {
            self.menu(1);
            self.enter();
        }
        assert_eq!(self.state(), 8);
        // It opens on the link in use.
        while usize::from(self.emu.peek(0x1E0)) != entry {
            self.next();
        }
        self.enter();
    }

    /// Runs while a byte of working memory is held at a value.
    fn hold(&mut self, at: usize, v: u8, ms: u64) {
        for _ in 0..ms / 5 {
            self.emu.poke_ram(at, v);
            self.run(5);
        }
    }

    fn links(&mut self, tag: &str) {
        self.menu(1);
        self.enter();
        for k in 0..6 {
            self.shot(format!("{tag}_connection_{k}"));
            self.next();
        }
        self.leave();

        for (entry, name) in [(1, "24g"), (2, "bt1"), (3, "bt2"), (4, "bt3")] {
            self.choose(entry);
            self.shot(format!("{tag}_{name}_linking"));
            self.run(450);
            self.shot(format!("{tag}_{name}_linking_later"));
            // Stage 4 of the connection page is the result.
            while self.emu.peek(0x1E4) != 4 {
                self.run(100);
            }
            assert_eq!(self.emu.peek(0xEB), 1, "{tag} {name} did not link");
            self.run(300);
            self.shot(format!("{tag}_{name}_success"));
            self.run(3000);
            self.leave();
            self.run(500);
            self.shot(format!("{tag}_home_{name}"));
        }
        // No answer from the module: its link flag stays down.
        for (entry, name) in [(1, "24g"), (2, "bt1")] {
            self.choose(entry);
            self.hold(0xEB, 0, 9500);
            self.shot(format!("{tag}_{name}_fail"));
            self.run(3000);
            self.leave();
        }
        self.choose(0);
        self.shot(format!("{tag}_usb_prompt"));
        self.run(2500);
        self.shot(format!("{tag}_usb_success"));
        self.run(3000);
        self.leave();
        // Picking the link in use does nothing, so go to 2.4G first.
        self.choose(1);
        self.run(6000);
        self.leave();
        self.choose(0);
        self.hold(0x12E0, 0, 5200);
        self.shot(format!("{tag}_usb_fail"));
        self.run(3000);
        self.leave();

        // The module asks for pairing (5B 31), as its receive interrupt would.
        // Once is enough for the minute it takes to time out.
        for &ok in if tag == "cn" {
            &[true, false][..]
        } else {
            &[true][..]
        } {
            self.fn_tap(self.slot(W));
            self.run(4000);
            for (i, b) in [0x5B, 0x31, 0x8C].into_iter().enumerate() {
                self.emu.poke_ram(0x25EC + i, b);
            }
            self.emu.poke_ram(0x25B, 3);
            self.emu.poke_ram(0x25E, 1);
            self.hold(0xEB, 0, 500);
            self.shot(format!("{tag}_pairing"));
            if ok {
                self.emu.poke_ram(0xEB, 1);
                self.emu.poke_ram(0xE0, 0);
                self.run(500);
                self.shot(format!("{tag}_pairing_success"));
            } else {
                self.hold(0xEB, 0, 60_000);
                self.shot(format!("{tag}_pairing_timeout"));
            }
            self.run(3000);
            // No module here to say that pairing is over.
            self.emu.poke_ram(0xE0, 0);
        }
        self.choose(0);
        self.run(6000);
        self.leave();
    }

    fn home_pages(&mut self) {
        for (key, name) in [(Q, "bt1"), (W, "bt2"), (E, "bt3"), (R, "24g")] {
            self.fn_tap(self.slot(key));
            self.run(8000);
            self.leave();
            self.run(500);
            self.shot(format!("home_fn_{name}"));
        }
        self.choose(0);
        self.run(6000);
        self.leave();
        self.fn_tap(self.slot(LGUI));
        self.run(500);
        self.shot("home_windows_lock");
        self.fn_tap(self.slot(LGUI));
        self.run(500);
        // Num and Caps lock, lit by their draw commands.
        self.draw_event(1);
        self.draw_event(3);
        self.shot("home_num_caps");
        // Without the charger the firmware only lets the figure fall.
        for percent in [60, 30, 1] {
            self.emu.set_battery(percent, false);
            self.run(31_000);
            self.shot(format!("home_battery_{percent:03}"));
        }
        self.emu.set_battery(40, true);
        self.run(31_000);
        self.shot("home_charging");
        self.emu.set_battery(100, true);
        self.run(31_000);
        self.shot("home_charged");
    }

    /// Puts a command in the screen's queue.
    fn draw_event(&mut self, event: u8) {
        let head = self.emu.peek(0x1B8);
        self.emu.poke_ram(0x2075 + usize::from(head), event);
        self.emu.poke_ram(0x1B8, (head + 1) % 100);
        self.run(40);
    }

    /// The progress screen while a picture is sent over the cable.
    fn upload(&mut self) {
        let emu = Emulator::new(std::mem::replace(&mut self.emu, Emu::new(firmware())));
        let (control, screen) = emu.open();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let (emu, stop) = (emu.clone(), stop.clone());
            move || {
                while !stop.load(Ordering::Relaxed) {
                    emu.lock().run_ms(2);
                    std::thread::sleep(Duration::from_micros(100));
                }
            }
        });
        let mut shot = None;
        Nd75Device::new(control, Some(screen))
            .upload_image(&vec![0x55; FRAME_BYTES], &[100], &mut |i, _| {
                if i == 8 {
                    shot = Some(emu.lock().screen().to_vec());
                }
            })
            .unwrap();
        stop.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        std::mem::swap(&mut self.emu, &mut emu.lock());
        self.shots
            .push(("loading".into(), shot.expect("no progress")));
        self.run(1000);
        self.shot("user_picture_sent");
    }

    /// Every draw command the firmware has, under each setting that changes
    /// what it draws.
    fn every_draw_event(&mut self) {
        for lang in 0..2 {
            self.emu.poke_ram(LANG, lang);
            for e in 0..=0x6C {
                self.draw_event(e);
            }
        }
        for os in 0..4 {
            self.emu.poke_ram(0x4C, os);
            self.draw_event(7);
        }
        for slot in [1, 2, 4] {
            self.emu.poke_ram(0xDF, slot);
            for link in 0..3 {
                self.emu.poke_ram(0xDE, link);
                for e in [9, 10, 11] {
                    self.draw_event(e);
                }
            }
        }
    }

    fn save(&self) {
        let Some(dir) = std::env::var_os("ND75_SHOTS") else {
            return;
        };
        for (name, screen) in &self.shots {
            let mut out = format!("P6\n{LCD_W} {LCD_H}\n255\n").into_bytes();
            for p in screen {
                out.extend([(p >> 11) << 3, (p >> 5 & 63) << 2, (p & 31) << 3].map(|c| c as u8));
            }
            let path = std::path::Path::new(&dir).join(format!("{name}.ppm"));
            std::fs::write(path, out).expect("cannot save a screen");
        }
    }
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn every_screen_has_a_stand_in() {
    let mut w = Walk::new();
    // A new keyboard is Chinese.
    for tag in ["cn", "en"] {
        w.menus(tag);
        w.links(tag);
        w.menu(8);
        w.enter();
        w.next();
        w.enter();
        w.home();
    }
    assert_eq!(w.emu.peek(LANG), 0);
    w.menu(8);
    w.enter();
    w.next();
    w.enter();
    w.home();
    w.home_pages();
    w.upload();

    // The factory colour test: Fn and the # key held for three seconds.
    let f = w.slot(FN);
    w.emu.key(f, true);
    w.run(100);
    w.emu.key(w.hash, true);
    w.run(8000);
    assert_eq!(w.state(), 13);
    w.shot("factory_test");
    w.emu.release_all();
    w.fn_tap(w.slot(Q));
    w.run(3000);

    let walked = w.emu.pictures_asked().count();
    w.every_draw_event();
    w.save();
    let asked: Vec<_> = w.emu.pictures_asked().collect();
    for (a, x, y) in &asked {
        println!("{a:06X} {x}x{y}");
    }
    println!("{walked} pictures on the walk, {} in all", asked.len());
    // The walk reaches the backgrounds of the pages that need the radio.
    for a in [0x12_0874, 0x13_B6C4, 0x16_2724, 0x15_2A04] {
        assert!(asked.iter().any(|p| p.0 == a), "never asked for {a:06X}");
    }
    assert!(asked.len() > 80, "the walk went nowhere");
    let bare: Vec<_> = w
        .emu
        .unlabelled_pictures()
        .iter()
        .map(|(a, x, y)| format!("{a:06X} {x}x{y}"))
        .collect();
    assert!(bare.is_empty(), "no stand-in for {bare:?}");
}

/// A read of the chip that shows one colour for every full page it must hold.
fn dump(size: usize) -> Vec<u8> {
    let mut d = vec![0xFF; size];
    for a in [0x27_5FBC, 0x22_6E1C, 0x17_2444] {
        // Green, low byte first.
        for p in d[a..a + 2 * LCD_W * LCD_H].chunks_mut(2) {
            p.copy_from_slice(&[0xE0, 0x07]);
        }
    }
    d[0x29_0000] = 1;
    d[0x29_0001] = 50;
    d
}

#[test]
#[ignore = "needs ND75_FIRMWARE"]
fn a_dump_of_the_chip_is_shown() {
    let mut emu = Emu::new(firmware());
    for size in [0, 4 << 20, (8 << 20) + 1] {
        assert_eq!(emu.load_chip(&vec![0; size]), Err(DumpError::Size(size)));
    }
    for blank in [0, 0xFF] {
        assert_eq!(
            emu.load_chip(&vec![blank; 8 << 20]),
            Err(DumpError::NoPictures)
        );
    }
    assert_eq!(emu.flash_chip().len(), 16 << 20);
    for size in [8 << 20, 16 << 20] {
        let d = dump(size);
        emu.load_chip(&d).unwrap();
        emu.run_ms(4000);
        assert_eq!(emu.stopped(), None);
        // The home page is the dump's, with the clock written over it.
        let green = emu.screen().iter().filter(|p| **p == 0x07E0).count();
        assert!(green > LCD_W * LCD_H / 3, "{green}");
        assert_eq!(emu.flash_chip(), d);
        // Nothing of the dump is in what gets saved.
        assert!(emu.memory().len() < 4096);
    }
    emu.forget_chip();
    emu.run_ms(4000);
    assert!(emu.screen().iter().all(|p| *p != 0x07E0));
    assert_eq!(emu.flash_chip().len(), 16 << 20);
}
