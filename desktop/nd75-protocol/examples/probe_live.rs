//! Staged live-lighting test with every reply printed. SENDS opcode 0x20 (RAM
//! only, reverts by itself). Run it yourself with the keyboard connected:
//! `cargo run -p nd75-protocol --example probe_live 2>&1 | tee live.txt`
//! Stops at the first refused frame. Never writes any config page.
use nd75_protocol::device::Nd75Device;
use nd75_protocol::hid::open_nd75;
use nd75_protocol::perkey::LED_SLOTS;
use std::time::Duration;

fn wait(s: u64, why: &str) {
    println!("   ... waiting {s} s ({why})");
    std::thread::sleep(Duration::from_secs(s));
}

fn frame(dev: &mut Nd75Device, name: &str, leds: &[(usize, [u8; 3])]) -> bool {
    let r = dev.live_frame(leds);
    println!("{name}: {r:?}");
    for t in dev.live_trace() {
        println!("   {t}");
    }
    r.is_ok()
}

/// Frames at the app's pace. Prints the first refusal with its frame number
/// and the replies, then stops. Optionally reads the battery now and then.
fn stream(dev: &mut Nd75Device, n: usize, battery: bool) -> bool {
    stream_gap(dev, n, battery, 80)
}

/// Same, with the idle time after each frame as given (ms).
fn stream_gap(dev: &mut Nd75Device, n: usize, battery: bool, gap_ms: u64) -> bool {
    for i in 0..n {
        let h = (i * 7 % 256) as u8;
        let c = [h, 255 - h, 128];
        let f: Vec<_> = LED_SLOTS.iter().map(|&s| (s, c)).collect();
        match dev.live_frame(&f) {
            Ok(_) => {}
            Err(e) => {
                println!("frame {i} refused: {e}");
                for t in dev.live_trace() {
                    println!("   {t}");
                }
                println!("Stopped. The keyboard needs about 3 s of quiet now.");
                return false;
            }
        }
        if battery && i % 20 == 19 {
            println!("   frame {i}: battery read -> {:?}", dev.battery_level());
        }
        std::thread::sleep(Duration::from_millis(gap_ms));
    }
    println!("   {n} frames accepted (gap {gap_ms} ms)");
    true
}

fn main() {
    let (control, screen) = match open_nd75() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("No keyboard: {e}");
            std::process::exit(1);
        }
    };
    let mut dev = Nd75Device::new(control, screen);
    println!("1. one LED (Esc red)");
    if !frame(&mut dev, "one LED", &[(1, [255, 0, 0])]) {
        return;
    }
    wait(
        7,
        "colour should show about 5 s, then revert; config guard is 6 s",
    );
    println!("2. all LEDs blue");
    let blue: Vec<_> = LED_SLOTS.iter().map(|&s| (s, [0, 0, 255])).collect();
    if !frame(&mut dev, "all blue", &blue) {
        return;
    }
    wait(7, "same");
    println!("3. five frames, 100 ms apart, alternating red and green");
    for i in 0..5 {
        let c = if i % 2 == 0 { [255, 0, 0] } else { [0, 255, 0] };
        let f: Vec<_> = LED_SLOTS.iter().map(|&s| (s, c)).collect();
        if !frame(&mut dev, &format!("frame {i}"), &f) {
            println!("Stopped. The keyboard needs about 3 s of quiet now.");
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    wait(7, "let it revert");
    println!("4. stream: 150 frames, 80 ms apart (the app's pace), colours change");
    if !stream(&mut dev, 150, false) {
        return;
    }
    wait(7, "let it revert");
    println!("5. stream again, with a battery read (04 F6) every 20 frames");
    if !stream(&mut dev, 150, true) {
        return;
    }
    wait(7, "let it revert");
    println!("6. back-to-back frames, shrinking idle time after each frame");
    for gap in [40, 20, 10, 5, 0] {
        if !stream_gap(&mut dev, 30, false, gap) {
            println!("Refused at a gap of {gap} ms.");
            return;
        }
        wait(7, "let it revert");
    }
    println!("Done. Paste this whole output.");
}
