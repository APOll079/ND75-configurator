//! Prints the keyboard's own input reports as hex. Read only: never writes,
//! never opens the config (0xFF13) or screen (0xFF68) interfaces.
//! `cargo run -p nd75-protocol --example probe_input`
//! Press LShift, RShift, Caps Lock, LWin, Fn+F12; Ctrl+C to stop.
use hidapi::HidApi;

fn main() {
    let api = HidApi::new().expect("hidapi");
    let mut devs = Vec::new();
    for info in api.device_list() {
        if info.vendor_id() != 0x36b5 || info.product_id() != 0x2ba7 {
            continue;
        }
        if info.usage_page() >= 0xFF00 {
            continue;
        }
        let n = info.interface_number();
        match info.open_device(&api) {
            Ok(d) => {
                eprintln!("open interface {n} (usage page {:#x})", info.usage_page());
                devs.push((n, d));
            }
            Err(e) => eprintln!("interface {n}: {e}"),
        }
    }
    if devs.is_empty() {
        eprintln!("nothing opened (is the udev rule installed?)");
        std::process::exit(1);
    }
    let mut buf = [0u8; 64];
    loop {
        for (n, d) in &devs {
            if let Ok(len) = d.read_timeout(&mut buf, 20) {
                if len > 0 {
                    let hex: Vec<String> = buf[..len].iter().map(|b| format!("{b:02x}")).collect();
                    println!("if{n} {}", hex.join(" "));
                }
            }
        }
    }
}
