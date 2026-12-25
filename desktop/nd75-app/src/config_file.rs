//! Keymap configs: both raw layers as JSON. `keyboardJson` / `keyboardJson1`
//! hold the bytes in the official configurator's export layout (base / Fn).
//! Files saved as "backups" by earlier versions and the web app load too.

use nd75_protocol::keymap::{raw_layer_problems, Layer9};
use std::path::{Path, PathBuf};

const FORMAT: &str = "control-room/nd75-config";
const OLD_FORMAT: &str = "control-room/nd75-keymap-backup";

fn as_official(layer: &Layer9) -> serde_json::Value {
    serde_json::Value::Array(
        layer
            .iter()
            .map(|p| {
                let m: serde_json::Map<String, serde_json::Value> = p
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (i.to_string(), (*v).into()))
                    .collect();
                serde_json::Value::Object(m)
            })
            .collect(),
    )
}

/// A layer in the official export's layout, for other JSON files.
pub fn layer_to_value(layer: &Layer9) -> serde_json::Value {
    as_official(layer)
}

/// A layer from [`layer_to_value`]'s layout, checked like a keyboard read.
pub fn layer_from_value(v: &serde_json::Value) -> Result<Layer9, String> {
    from_official(v)
}

/// One layer from the official layout: 9 packets, each an array of 64 bytes
/// or an object {"0": b, "1": b, ...}.
fn from_official(v: &serde_json::Value) -> Result<Layer9, String> {
    layer_from_json(v, false)
}

/// `terminator`: put the AA 55 end marker back first. The official tool does
/// the same when it loads a profile (its `keysShow2`), so exports don't need it.
fn layer_from_json(v: &serde_json::Value, terminator: bool) -> Result<Layer9, String> {
    let packets = v.as_array().ok_or("a layer isn't a list of packets")?;
    if packets.len() != 9 {
        return Err(format!("a layer has {} packets, not 9", packets.len()));
    }
    let mut out: Layer9 = [[0; 64]; 9];
    for (pi, p) in packets.iter().enumerate() {
        for (i, slot) in out[pi].iter_mut().enumerate() {
            let b = match p {
                serde_json::Value::Array(a) => a.get(i),
                serde_json::Value::Object(o) => o.get(&i.to_string()),
                _ => None,
            };
            *slot = b
                .and_then(|b| b.as_u64())
                .filter(|b| *b <= 255)
                .ok_or(format!(
                    "packet {} byte {i} is missing or not a byte",
                    pi + 1
                ))? as u8;
        }
    }
    if terminator {
        out[8][62] = 0xaa;
        out[8][63] = 0x55;
    }
    let problems = raw_layer_problems(&out);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    Ok(out)
}

/// (base, Fn) from a profile exported by the official configurator: the
/// browser's `JSON.stringify` of `{id, text, keyboardJson, keyboardJson1,
/// rowList0, rowList1}`. The two layers are the key bytes in wire order (each
/// `Uint8Array` becomes `{"0": b, ...}`); the rowLists only feed its own
/// drawing, so they're ignored.
pub fn load_official(path: &Path) -> Result<(Layer9, Layer9), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_official(&text)
}

fn parse_official(text: &str) -> Result<(Layer9, Layer9), String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "this isn't a JSON file".to_string())?;
    if !v.is_object() || v.get("keyboardJson").is_none() || v.get("keyboardJson1").is_none() {
        return Err("not an official profile (no keyboardJson / keyboardJson1)".into());
    }
    let base = layer_from_json(&v["keyboardJson"], true).map_err(|e| format!("base layer: {e}"))?;
    let fn_layer =
        layer_from_json(&v["keyboardJson1"], true).map_err(|e| format!("Fn layer: {e}"))?;
    Ok((base, fn_layer))
}

/// `~/Documents/ND75 configs` (or `~/ND75 configs` without Documents).
pub fn folder() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| ".".into());
    let docs = std::env::var_os("XDG_DOCUMENTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("Documents"));
    let base = if docs.is_dir() { docs } else { home };
    base.join("ND75 configs")
}

pub fn save(base: &Layer9, fn_layer: &Layer9) -> std::io::Result<PathBuf> {
    write_config(&folder(), "nd75-config", "%Y%m%d%H%M%S", base, fn_layer)
}

/// A named preset: `<folder>/<name>.json`. Characters a file name can't hold
/// become `-`; an existing preset of that name is replaced.
pub fn save_named(name: &str, base: &Layer9, fn_layer: &Layer9) -> std::io::Result<PathBuf> {
    let clean = file_stem(name)?;
    let path = write_config(&folder(), &clean, "", base, fn_layer)?;
    let target = folder().join(format!("{clean}.json"));
    std::fs::rename(&path, &target)?;
    Ok(target)
}

/// A file name for `name`: characters a file name can't hold become `-`.
pub fn file_stem(name: &str) -> std::io::Result<String> {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || " -_.()".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    if clean.is_empty() {
        return Err(std::io::Error::other("give it a name"));
    }
    Ok(clean.to_owned())
}

/// How many automatic backups are kept.
const KEEP_BACKUPS: usize = 10;

/// Saves the layers as they are on the keyboard, in `backups` next to the
/// saved configs, and deletes all but the newest ten.
pub fn auto_backup(base: &Layer9, fn_layer: &Layer9) -> std::io::Result<PathBuf> {
    let dir = folder().join("backups");
    let path = write_config(&dir, "nd75-backup", "%Y%m%d%H%M%S%3f", base, fn_layer)?;
    prune(&dir, "nd75-backup", KEEP_BACKUPS);
    Ok(path)
}

/// The newest automatic backup that loads.
pub fn last_backup() -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder().join("backups"))
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("nd75-backup") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    files.into_iter().rev().find(|p| load(p).is_ok())
}

/// Deletes the oldest `prefix*.json` files in `dir` beyond `keep`.
fn prune(dir: &Path, prefix: &str, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "json")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(prefix))
        })
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(keep);
    for p in files.into_iter().take(extra) {
        let _ = std::fs::remove_file(p);
    }
}

fn write_config(
    dir: &Path,
    prefix: &str,
    stamp: &str,
    base: &Layer9,
    fn_layer: &Layer9,
) -> std::io::Result<PathBuf> {
    let now = chrono::Local::now();
    let data = serde_json::json!({
        "format": FORMAT,
        "version": 1,
        "createdAt": now.to_rfc3339(),
        "note": "Raw bytes read from the keyboard. keyboardJson / keyboardJson1 use the official export\u{2019}s layout (base / Fn layer).",
        "keyboardJson": as_official(base),
        "keyboardJson1": as_official(fn_layer),
    });
    std::fs::create_dir_all(dir)?;
    let path = if stamp.is_empty() {
        dir.join(format!("{prefix}.tmp.json"))
    } else {
        dir.join(format!("{prefix}-{}.json", now.format(stamp)))
    };
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&data).unwrap_or_default(),
    )?;
    Ok(path)
}

/// (base, fn) from a saved config. Checked like a read from the keyboard.
pub fn load(path: &Path) -> Result<(Layer9, Layer9), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&text)
}

fn parse(text: &str) -> Result<(Layer9, Layer9), String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "this isn't a JSON file".to_string())?;
    match v["format"].as_str() {
        Some(FORMAT) | Some(OLD_FORMAT) | None => {}
        Some(other) => return Err(format!("unknown format \u{201c}{other}\u{201d}")),
    }
    if v.get("keyboardJson").is_none() {
        return Err("no keyboardJson in this file".into());
    }
    let base = from_official(&v["keyboardJson"]).map_err(|e| format!("base layer: {e}"))?;
    let fn_layer = match v.get("keyboardJson1") {
        Some(l) => from_official(l).map_err(|e| format!("Fn layer: {e}"))?,
        None => return Err("no keyboardJson1 (Fn layer) in this file".into()),
    };
    Ok((base, fn_layer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::fake::{default_base_layer, default_fn_layer};

    #[test]
    fn saved_config_loads_back() {
        let (b, f) = (default_base_layer(), default_fn_layer());
        let text = serde_json::json!({
            "format": FORMAT,
            "keyboardJson": as_official(&b),
            "keyboardJson1": as_official(&f),
        })
        .to_string();
        assert_eq!(parse(&text).unwrap(), (b, f));
    }

    #[test]
    fn arrays_and_old_backups_load() {
        let b = default_base_layer();
        let arr: Vec<Vec<u8>> = b.iter().map(|p| p.to_vec()).collect();
        let text = serde_json::json!({
            "format": OLD_FORMAT,
            "keyboardJson": arr,
            "keyboardJson1": arr,
        })
        .to_string();
        assert_eq!(parse(&text).unwrap().0, b);
    }

    /// Built the way the official app's export does it (bundle, `G()`):
    /// `JSON.stringify(profile)` where each layer is 9 `Uint8Array(64)`, which
    /// JSON turns into `{"0":..,"63":..}`. The rowLists are the UI's lists of
    /// rows of `{page, pageNumber, key, ...}`; one stand-in row is enough.
    fn official_profile(base: &Layer9, fn_layer: &Layer9) -> String {
        serde_json::json!({
            "id": 1,
            "text": "1",
            "keyboardJson": as_official(base),
            "keyboardJson1": as_official(fn_layer),
            "rowList0": [[{"page": 0, "pageNumber": 1, "key": "Esc"}]],
            "rowList1": [[{"page": 0, "pageNumber": 1, "key": ""}]],
        })
        .to_string()
    }

    #[test]
    fn official_profile_imports() {
        let (mut b, f) = (default_base_layer(), default_fn_layer());
        b[2][0..4].copy_from_slice(&[2, 0, 0x68, 0]);
        let (ib, i_f) = parse_official(&official_profile(&b, &f)).unwrap();
        assert_eq!((ib, i_f), (b, f));
    }

    #[test]
    fn official_profile_without_terminator_still_imports() {
        let mut b = default_base_layer();
        b[8][62] = 0;
        b[8][63] = 0;
        let f = default_fn_layer();
        let (ib, _) = parse_official(&official_profile(&b, &f)).unwrap();
        assert_eq!(ib[8][62..], [0xaa, 0x55]);
    }

    #[test]
    fn official_profile_rejects_other_files() {
        assert!(parse_official("[]").is_err());
        assert!(parse_official(r#"{"keyboardJson": []}"#).is_err());
        let one = serde_json::json!({"keyboardJson": [[0]], "keyboardJson1": [[0]]});
        assert!(parse_official(&one.to_string()).is_err());
    }

    #[test]
    fn rejects_broken_files() {
        assert!(parse("nope").is_err());
        assert!(parse("{}").is_err());
        let short = serde_json::json!({"keyboardJson": [[0]], "keyboardJson1": [[0]]});
        assert!(parse(&short.to_string()).is_err());
    }

    #[test]
    fn only_the_newest_backups_are_kept() {
        let dir = std::env::temp_dir().join(format!("nd75-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..14 {
            std::fs::write(dir.join(format!("nd75-backup-{i:02}.json")), "{}").unwrap();
        }
        std::fs::write(dir.join("other.json"), "{}").unwrap();
        prune(&dir, "nd75-backup", 10);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left.len(), 11);
        assert_eq!(left[0], "nd75-backup-04.json");
        assert!(left.contains(&"other.json".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
