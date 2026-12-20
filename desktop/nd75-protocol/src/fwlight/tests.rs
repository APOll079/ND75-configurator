//! Replays `docs/led_vectors.json`: output of the real firmware (in an
//! emulator) for every mode, compared with this port tick for tick.
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;

fn load() -> Option<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/led_vectors.json");
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn params(mode: u8, p: &Value) -> Params {
    let n = |k: &str| p[k].as_u64().unwrap() as u8;
    let rgb = p["rgb"].as_array().unwrap();
    Params {
        mode,
        rgb: [
            rgb[0].as_u64().unwrap() as u8,
            rgb[1].as_u64().unwrap() as u8,
            rgb[2].as_u64().unwrap() as u8,
        ],
        rainbow: n("rainbow") == 1,
        brightness: n("brightness"),
        speed: n("speed"),
        direction: n("direction"),
        colour_index: p
            .get("colour_index")
            .and_then(Value::as_u64)
            .map(|v| v as u8),
    }
}

/// The expected output by tick: `same` repeats the previous entry of its list.
fn expected(v: &Value) -> BTreeMap<u64, Vec<u8>> {
    let mut out: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let mut put = |tick: u64, bytes: Vec<u8>, name: &str| {
        if let Some(old) = out.get(&tick) {
            assert_eq!(old, &bytes, "{name}: two expectations for tick {tick}");
        }
        out.insert(tick, bytes);
    };
    let name = v["name"].as_str().unwrap();
    put(0, hex(v["tick0_pwm"].as_str().unwrap()), name);
    for list in ["post_frame", "pre_frame"] {
        let mut last: Vec<u8> = Vec::new();
        for e in v[list].as_array().unwrap() {
            let pwm = e["pwm"].as_str().unwrap();
            if pwm != "same" {
                last = hex(pwm);
            }
            put(e["tick"].as_u64().unwrap(), last.clone(), name);
        }
    }
    out
}

fn flat(c: &[[u8; 3]; LED_COUNT]) -> Vec<u8> {
    c.iter().flatten().copied().collect()
}

#[test]
fn every_golden_vector_matches_tick_for_tick() {
    let Some(d) = load() else {
        eprintln!("docs/led_vectors.json not found, skipping");
        return;
    };
    let vectors = d["vectors"].as_array().unwrap();
    assert_eq!(vectors.len(), 74);
    let mut checked = 0usize;
    for v in vectors {
        let name = v["name"].as_str().unwrap();
        let mode = v["mode"].as_u64().unwrap() as u8;
        let mut e = Engine::new(Random::Stub);
        if let Some(pk) = v.get("perkey").and_then(Value::as_object) {
            let mut page = [None; 144];
            for (slot, c) in pk {
                let c = c.as_array().unwrap();
                page[slot.parse::<usize>().unwrap()] = Some([
                    c[0].as_u64().unwrap() as u8,
                    c[1].as_u64().unwrap() as u8,
                    c[2].as_u64().unwrap() as u8,
                ]);
            }
            e.set_perkey(&page);
        }
        let mut first = params(mode, &v["params"]);
        let forced = first.colour_index.take();
        e.apply(&first);
        if let Some(c) = forced {
            e.force_colour(c);
        }
        let want = expected(v);
        let mut script: BTreeMap<u64, Vec<&Value>> = BTreeMap::new();
        for op in v["script"].as_array().unwrap() {
            script
                .entry(op["tick"].as_u64().unwrap())
                .or_default()
                .push(op);
        }
        for t in 0..v["ticks_run"].as_u64().unwrap() {
            for op in script.get(&t).into_iter().flatten() {
                match op["op"].as_str().unwrap() {
                    "key" => e.key(
                        op["kidx"].as_u64().unwrap() as usize,
                        op["down"].as_u64().unwrap() != 0,
                    ),
                    "apply" => e.apply(&params(op["mode"].as_u64().unwrap() as u8, &op["params"])),
                    other => panic!("{name}: unknown op {other}"),
                }
            }
            e.tick();
            if let Some(w) = want.get(&t) {
                assert_eq!(&flat(&e.compose()), w, "{name}: output differs at tick {t}");
                checked += 1;
            }
        }
    }
    assert!(checked > 5000, "only {checked} comparisons");
}

#[test]
fn geometry_and_timing_helpers_match_the_vector_file() {
    let Some(d) = load() else { return };
    let t = &d["tables"];
    for (led, kidx) in t["led_to_matrix_index"].as_object().unwrap() {
        let led: usize = led.parse().unwrap();
        assert_eq!(
            Engine::led_to_kidx(led),
            Some(kidx[0].as_u64().unwrap() as usize),
            "LED {led}"
        );
    }
    for fp in d["frame_periods"].as_array().unwrap() {
        let mode = fp["mode"].as_u64().unwrap() as u8;
        for (rainbow, key) in [
            (false, "frame_ms_by_speed_index"),
            (true, "frame_ms_by_speed_index_rainbow_variant"),
        ] {
            let Some(ms) = fp.get(key).and_then(Value::as_array) else {
                continue;
            };
            for (s, m) in ms.iter().enumerate().take(6) {
                assert_eq!(
                    Engine::frame_ms(mode, rainbow, s as u8),
                    m.as_f64().unwrap() as f32,
                    "mode {mode} rainbow {rainbow} speed {s}"
                );
            }
        }
    }
}

#[test]
fn off_black_and_plane_zero_give_no_light() {
    let mut e = Engine::new(Random::Stub);
    e.apply(&Params {
        mode: 0,
        rgb: [255, 255, 255],
        rainbow: false,
        brightness: 0,
        speed: 3,
        direction: 0,
        colour_index: None,
    });
    for _ in 0..2000 {
        e.tick();
    }
    assert!(e.compose().iter().all(|c| *c == [0, 0, 0]));
}
