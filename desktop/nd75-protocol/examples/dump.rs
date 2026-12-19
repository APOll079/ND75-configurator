//! Reads (never writes) the keyboard's data blocks and prints them as hex.
//! `cargo run -p nd75-protocol --example dump > nd75-dump.txt`
use nd75_protocol::device::Nd75Device;
use nd75_protocol::hid::open_nd75;
use nd75_protocol::packet::to_hex;

/// (opcode, packet count, name). Counts come from the firmware.
const READS: &[(u8, u8, &str)] = &[
    (0x05, 2, "device info"),
    (0x10, 9, "base keymap (raw, wire numbering)"),
    (0x26, 9, "Fn keymap (raw, wire numbering)"),
    (0x12, 1, "lighting"),
    (0x14, 48, "macros"),
    (0x16, 1, "unknown 0x16"),
    (0x22, 9, "unknown 0x22"),
];

fn main() {
    let (control, screen) = match open_nd75() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("No keyboard: {e}");
            std::process::exit(1);
        }
    };
    let mut dev = Nd75Device::new(control, screen);
    for &(op, n, name) in READS {
        println!("== 0x{op:02x} {name}");
        match dev.read_raw(op, n) {
            Ok(packets) => {
                for (i, p) in packets.iter().enumerate() {
                    println!("{i:2} {}", to_hex(p));
                }
            }
            Err(e) => println!("error: {e}"),
        }
    }
}
