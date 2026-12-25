use nd75_data::fn_defaults::{fn_default, is_fn_locked};
use serde_json::Value;
use std::collections::BTreeMap;

const BASE: &str = include_str!("data/nd75-layout-base.json");
const FN: &str = include_str!("data/nd75-layout-fn.json");

fn entries(json: &str) -> BTreeMap<usize, String> {
    let rows: Value = serde_json::from_str(json).unwrap();
    let mut out = BTreeMap::new();
    for r in rows.as_array().unwrap() {
        for k in r["keys"].as_array().unwrap() {
            let slot = k["page"].as_u64().unwrap() * 16 + k["pageNumber"].as_u64().unwrap();
            out.insert(slot as usize, k["key"].as_str().unwrap().to_string());
        }
    }
    out
}

#[test]
fn cover_exactly_the_keys_whose_fn_function_differs() {
    let b = entries(BASE);
    let f = entries(FN);
    // The official layout file leaves out the keys the firmware takes for
    // itself without a second label.
    let built_in = [6, 7, 30, 31, 65, 67, 81, 82, 85, 92, 107, 119];
    let mut differing: Vec<usize> = f
        .iter()
        .filter(|(s, k)| b.get(s) != Some(k))
        .map(|(s, _)| *s)
        .chain(built_in)
        .collect();
    differing.sort_unstable();
    differing.dedup();
    let defaults: Vec<usize> = (0..9 * 16).filter(|s| fn_default(*s).is_some()).collect();
    assert_eq!(defaults, differing);
}

#[test]
fn use_the_official_names() {
    let f = entries(FN);
    assert_eq!(f[&1], "Reset");
    assert_eq!(fn_default(2 * 16 + 6).unwrap().cap, "BT1");
    assert_eq!(f[&(7 * 16 + 6)], "RGB\nEffect");
    assert_eq!(f[&(6 * 16 + 5)], "+\nBright");
    assert_eq!(fn_default(6 * 16 + 5).unwrap().cap, "Bright +");
}

#[test]
fn lock_those_keys_and_x_but_not_normal_keys() {
    assert!(is_fn_locked(2 * 16 + 6));
    assert!(is_fn_locked(4 * 16 + 11));
    assert!(!is_fn_locked(4 * 16 + 10)); // Z
    assert!(!is_fn_locked(7 * 16 + 4)); // Fn+Del = Insert
}
