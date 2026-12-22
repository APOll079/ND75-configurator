use nd75_emu::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = find_firmware(&std::fs::read(&a[1]).unwrap()).expect("no V1.03");
    let mut e = Emu::new(f);
    let t = std::time::Instant::now();
    for _ in 0..8 {
        e.run_ms(500);
        let lit = (0..108).filter(|s| e.light(*s) != [0; 3]).count();
        println!(
            "{} ms gen {} stop {:?} lit {lit} S {:x?} ui {}",
            e.millis(),
            e.screen_generation(),
            e.stopped(),
            &(0x140..0x15c).map(|a| e.peek(a)).collect::<Vec<_>>(),
            e.peek(0x1d9)
        );
    }
    println!("{:?} real", t.elapsed());
    let mut o = format!("P6 {LCD_W} {LCD_H} 255\n").into_bytes();
    for p in e.screen() {
        o.extend([(p >> 8 & 0xF8) as u8, (p >> 3 & 0xFC) as u8, (p << 3) as u8]);
    }
    std::fs::write("/tmp/s.ppm", o).unwrap();
}
