use nd75_emu::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = find_firmware(&std::fs::read(&a[1]).unwrap()).expect("no V1.03");
    let mut e = Emu::new(f);
    e.run_ms(1500);
    let mut p = [0u8; 64];
    (p[0], p[1], p[8]) = (4, 5, 2);
    let id = e.host.set_feature(&p);
    e.run_ms(20);
    println!("set {:?}", e.host.reply(id));
    for _ in 0..4 {
        let id = e.host.get_feature();
        e.run_ms(20);
        println!(
            "get {:?}",
            e.host.reply(id).map(|r| r.map(|v| v[..12].to_vec()))
        );
    }
}
