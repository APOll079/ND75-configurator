//! Read-only look at the 2.4G dongle. Run it yourself with the dongle plugged
//! in and the keyboard switched to 2.4G (Fn+R):
//! `cargo run -p nd75-protocol --example probe_dongle 2>&1 | tee dongle.txt`
//! By default it only lists the dongle's interfaces and sends nothing. To send
//! the two reads, add `-- send IFACE` (the interface number to try).
//! Matches 05AC:024F (the driver's dongle) and 0C45:FEFE (Microdia dongle).
//!
//! `-- rgb MODE R G B BRIGHT SPEED` is the one WRITE: it sends the lighting
//! state through the dongle (the radio twin of USB 0x13), first with the
//! brightness changed so you can see it, then again with the values you
//! gave (your current lighting, from the app's Lighting tab). RAM/flash
//! lighting only; no keymap, macro, settings or reset command is sent.
//!
//! `-- music` is a second RAM-only write: it steps the music-bar colour index
//! of the lit LEDs from 0 to 14 (2.5 s each, 15 frames a second, 15 columns
//! at levels 0 to 6) and prints which index is showing, so you can write down
//! the colour of each. The keyboard returns to normal lighting by itself.
//!
//! `-- listen SECONDS` only READS: it opens interfaces 2, 3 and 4 and prints every
//! report the dongle sends on its own (nothing is written). The driver polls
//! for `05 A6 FF 01` / `05 A6 FE 02` (link up / down?) and `05 A6 08..0B`
//! (run-on-PC keys). Try, while it listens: switch the keyboard off and on,
//! Fn+R, let it sleep and wake it, press a run-on-PC key. Interface 2 is the
//! keyboard's own report interface (it also has a vendor page 0xFFFF
//! collection, where the link events are expected), so key presses show up
//! there too. Reading a hidraw node does not take the reports from the system.
//!
//! When sending reads, only two commands, both reads: 0x02 (device info) and 0x20 (battery
//! percent), the same ones the Windows driver uses. Never sends a keymap,
//! settings, lighting, macro, reset (0x0F / 0x1F) or any other write command.
//! Frame (32 bytes, shown without a report id): [0] command, [1] length,
//! [2] chunk, [3..30] data, [31] sum of bytes 0..30.
use hidapi::HidApi;
use std::time::Duration;

const IDS: [(u16, u16); 2] = [(0x05AC, 0x024F), (0x0C45, 0xFEFE)];

fn frame(cmd: u8, len: u8) -> [u8; 33] {
    let mut f = [0u8; 33]; // f[0] is the report id (0)
    f[1] = cmd;
    f[2] = len;
    let sum = f[1..32].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f[32] = sum;
    f
}

fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn main() {
    let api = HidApi::new().expect("hidapi");
    let found: Vec<_> = api
        .device_list()
        .filter(|d| IDS.contains(&(d.vendor_id(), d.product_id())))
        .collect();
    if found.is_empty() {
        println!("no 05AC:024F or 0C45:FEFE visible to hidapi (no hidraw node?)");
        return;
    }
    for d in &found {
        println!(
            "{:04x}:{:04x} interface {} usage {:04x}/{:04x} path {:?} product {:?}",
            d.vendor_id(),
            d.product_id(),
            d.interface_number(),
            d.usage_page(),
            d.usage(),
            d.path(),
            d.product_string()
        );
    }
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "listen") {
        let secs: u64 = args.get(i + 1).and_then(|a| a.parse().ok()).unwrap_or(60);
        let mut devs = Vec::new();
        for want in [2, 3, 4] {
            if let Some(info) = found.iter().find(|d| d.interface_number() == want) {
                match info.open_device(&api) {
                    Ok(d) => devs.push((want, d)),
                    Err(e) => println!("interface {want}: open failed: {e}"),
                }
            }
        }
        println!(
            "listening {secs} s on {} interface(s), nothing is written",
            devs.len()
        );
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < secs {
            for (n, d) in &devs {
                let mut buf = [0u8; 64];
                if let Ok(len) = d.read_timeout(&mut buf, 50) {
                    if len > 0 {
                        println!(
                            "[{:6.1}s] interface {n}: {}",
                            start.elapsed().as_secs_f32(),
                            hex(&buf[..len])
                        );
                    }
                }
            }
        }
        println!("done");
        return;
    }
    if args.iter().any(|a| a == "music") {
        let mut dev = match nd75_protocol::dongle::Dongle::open() {
            Ok(d) => d,
            Err(e) => {
                println!("open failed: {e}");
                return;
            }
        };
        let levels: [u8; 15] = std::array::from_fn(|i| (i % 7) as u8);
        for idx in 0..=14u8 {
            println!("lit colour index {idx} (rest index 0)");
            for _ in 0..38 {
                if let Err(e) = dev.write_music(idx, 0, &levels) {
                    println!("   {e}");
                    return;
                }
                std::thread::sleep(Duration::from_millis(66));
            }
        }
        println!("done; the keyboard should return to normal lighting in a moment");
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "rgb") {
        let n: Vec<u8> = args[i + 1..]
            .iter()
            .filter_map(|a| a.parse().ok())
            .collect();
        let Ok([mode, r, g, b, bright, speed]) = <[u8; 6]>::try_from(n.as_slice()) else {
            println!("usage: -- rgb MODE R G B BRIGHT SPEED (mode 0..19, bright and speed 1..5)");
            return;
        };
        if !found.iter().any(|d| d.interface_number() == 3) {
            println!("no interface 3; nothing sent");
            return;
        }
        let mut dev = match nd75_protocol::dongle::Dongle::open() {
            Ok(d) => d,
            Err(e) => {
                println!("open failed: {e}");
                return;
            }
        };
        let cur = nd75_protocol::rgb::RgbState {
            mode,
            color: nd75_protocol::rgb::Color { r, g, b },
            rainbow: false,
            brightness: bright.clamp(1, 5),
            speed: speed.clamp(1, 5),
            direction: 0,
        };
        let mut changed = cur;
        changed.brightness = if cur.brightness >= 3 { 1 } else { 5 };
        for (name, st) in [("changed brightness", changed), ("your values again", cur)] {
            println!("{name}: brightness {}", st.brightness);
            match dev.write_rgb(&st) {
                Ok(r) => println!("   reply {}", hex(&r)),
                Err(e) => println!("   {e}"),
            }
            std::thread::sleep(Duration::from_secs(4));
        }
        return;
    }
    let Some(want) = args
        .iter()
        .position(|a| a == "send")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse::<i32>().ok())
    else {
        println!("listing only; nothing sent (add `-- send IFACE` to try the reads)");
        return;
    };
    let Some(info) = found.iter().find(|d| d.interface_number() == want) else {
        println!("no interface {want}; nothing sent");
        return;
    };
    let dev = match info.open_device(&api) {
        Ok(d) => d,
        Err(e) => {
            println!("open failed: {e} (a udev rule may be needed for the dongle)");
            return;
        }
    };
    for (name, cmd, len) in [("device info", 0x02u8, 0u8), ("battery", 0x20, 1)] {
        let f = frame(cmd, len);
        println!("{name}: send {}", hex(&f[1..]));
        match dev.write(&f) {
            Ok(n) => println!("   wrote {n} bytes"),
            Err(e) => {
                println!("   write failed: {e}");
                continue;
            }
        }
        let mut got = false;
        for i in 0..20 {
            let mut buf = [0u8; 64];
            match dev.read_timeout(&mut buf, 10) {
                Ok(0) => {}
                Ok(n) => {
                    println!("   read {i}: {n} bytes: {}", hex(&buf[..n]));
                    let at = if buf[0] == cmd { 0 } else { 1 };
                    if buf[at] == cmd {
                        got = true;
                        if cmd == 0x20 {
                            println!("   battery percent byte [3] = {}", buf[at + 3]);
                        }
                        break;
                    }
                }
                Err(e) => {
                    println!("   read failed: {e}");
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !got {
            println!("   no matching reply");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
