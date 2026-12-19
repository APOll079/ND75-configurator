//! Read-only look at the 2.4G dongle (USB 05AC:024F). Run it yourself with the
//! dongle plugged in and the keyboard switched to 2.4G (Fn+R):
//! `cargo run -p nd75-protocol --example probe_dongle 2>&1 | tee dongle.txt`
//!
//! Sends only two commands, both reads: 0x02 (device info) and 0x20 (battery
//! percent), the same ones the Windows driver uses. Never sends a keymap,
//! settings, lighting, macro, reset (0x0F / 0x1F) or any other write command.
//! Frame (32 bytes, shown without a report id): [0] command, [1] length,
//! [2] chunk, [3..30] data, [31] sum of bytes 0..30.
use hidapi::HidApi;
use std::time::Duration;

const VID: u16 = 0x05AC;
const PID: u16 = 0x024F;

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
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .collect();
    if found.is_empty() {
        println!("no 05AC:024F on the bus (dongle not plugged in?)");
        return;
    }
    for d in &found {
        println!(
            "interface {} usage {:04x}/{:04x} path {:?} product {:?}",
            d.interface_number(),
            d.usage_page(),
            d.usage(),
            d.path(),
            d.product_string()
        );
    }
    let Some(info) = found.iter().find(|d| d.interface_number() == 3) else {
        println!("no interface 3 (MI_03); nothing sent");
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
