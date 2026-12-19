//! Named profiles: the keyboard's whole setup in one JSON file under
//! `<configs folder>/profiles/`. Each holds both keymap layers, the lighting
//! (effect and per-key colours), the macros and the settings-page values.
//! Applying one is done by the worker (`Cmd::ApplyProfile`).

use crate::config_file;
use crate::lighting::{perkey_from_json, perkey_json, state_from_json, state_json, PerKeyMap};
use crate::macros::{self, Macro};
use nd75_protocol::keymap::Layer9;
use nd75_protocol::rgb::RgbState;
use std::path::{Path, PathBuf};

const FORMAT: &str = "control-room/nd75-profile";

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub base: Layer9,
    pub fn_layer: Layer9,
    pub rgb: RgbState,
    pub perkey: PerKeyMap,
    pub macros: Vec<Macro>,
    /// 1..=5
    pub debounce: u8,
    /// 0 (off), 1..=3
    pub sleep: u8,
    /// In `Flag::ALL` order.
    pub flags: [bool; 4],
}

impl Profile {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "format": FORMAT,
            "version": 1,
            "name": self.name,
            "createdAt": chrono::Local::now().to_rfc3339(),
            "keyboardJson": config_file::layer_to_value(&self.base),
            "keyboardJson1": config_file::layer_to_value(&self.fn_layer),
            "lighting": {
                "state": state_json(&self.rgb),
                "perkey": perkey_json(&self.perkey),
            },
            "macros": macros::list_to_json(&self.macros),
            "settings": {
                "debounce": self.debounce,
                "sleep": self.sleep,
                "flags": self.flags,
            },
        })
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|_| "this isn't a JSON file".to_string())?;
        if v.get("format").and_then(|f| f.as_str()) != Some(FORMAT) {
            return Err("not a profile file".into());
        }
        let name = v
            .get("name")
            .and_then(|n| n.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .ok_or("the profile has no name")?
            .to_owned();
        let layer = |k: &str| {
            config_file::layer_from_value(v.get(k).ok_or(format!("missing {k}"))?)
                .map_err(|e| format!("{k}: {e}"))
        };
        let light = v.get("lighting").ok_or("missing lighting")?;
        let rgb = light
            .get("state")
            .and_then(state_from_json)
            .ok_or("bad lighting state")?;
        let perkey = light
            .get("perkey")
            .and_then(perkey_from_json)
            .ok_or("bad per-key colours")?;
        let macros = macros::from_json(&v.get("macros").ok_or("missing macros")?.to_string());
        let s = v.get("settings").ok_or("missing settings")?;
        let num = |k: &str| s.get(k).and_then(|x| x.as_u64());
        let debounce = num("debounce")
            .filter(|d| (1..=5).contains(d))
            .ok_or("bad debounce")? as u8;
        let sleep = num("sleep").filter(|d| *d <= 3).ok_or("bad sleep")? as u8;
        let fl = s
            .get("flags")
            .and_then(|f| f.as_array())
            .ok_or("bad flags")?;
        let mut flags = [false; 4];
        if fl.len() != 4 {
            return Err("bad flags".into());
        }
        for (i, f) in fl.iter().enumerate() {
            flags[i] = f.as_bool().ok_or("bad flags")?;
        }
        Ok(Self {
            name,
            base: layer("keyboardJson")?,
            fn_layer: layer("keyboardJson1")?,
            rgb,
            perkey,
            macros,
            debounce,
            sleep,
            flags,
        })
    }
}

pub fn dir() -> PathBuf {
    config_file::folder().join("profiles")
}

fn path_for(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    Ok(dir.join(format!("{}.json", config_file::file_stem(name)?)))
}

/// All valid profiles in `dir`, by name.
pub fn list_in(dir: &Path) -> Vec<Profile> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Profile> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Profile::from_json(&std::fs::read_to_string(p).ok()?).ok())
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

pub fn list() -> Vec<Profile> {
    list_in(&dir())
}

/// A saved profile by its name.
pub fn load_in(dir: &Path, name: &str) -> Option<Profile> {
    let text = std::fs::read_to_string(path_for(dir, name).ok()?).ok()?;
    Profile::from_json(&text).ok().filter(|p| p.name == name)
}

pub fn load(name: &str) -> Option<Profile> {
    load_in(&dir(), name)
}

/// Saves under the profile's name, replacing a profile of that name.
pub fn save_in(dir: &Path, p: &Profile) -> std::io::Result<()> {
    let path = path_for(dir, &p.name)?;
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(&p.to_json()).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

pub fn save(p: &Profile) -> std::io::Result<()> {
    save_in(&dir(), p)
}

pub fn delete_in(dir: &Path, name: &str) -> std::io::Result<()> {
    std::fs::remove_file(path_for(dir, name)?)
}

pub fn rename_in(dir: &Path, old: &str, new: &str) -> Result<(), String> {
    let new = new.trim();
    if new == old {
        return Ok(());
    }
    let mut p = load_in(dir, old).ok_or("profile not found")?;
    if load_in(dir, new).is_some() {
        return Err("that name is taken".into());
    }
    p.name = new.to_owned();
    save_in(dir, &p).map_err(|e| e.to_string())?;
    delete_in(dir, old).map_err(|e| e.to_string())
}

/// Writes a profile file anywhere.
pub fn export(p: &Profile, to: &Path) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(&p.to_json()).map_err(std::io::Error::other)?;
    std::fs::write(to, text)
}

/// Reads a profile file from anywhere and saves it. Returns its name.
pub fn import_in(dir: &Path, from: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(from).map_err(|e| e.to_string())?;
    let p = Profile::from_json(&text)?;
    save_in(dir, &p).map_err(|e| e.to_string())?;
    Ok(p.name)
}

#[cfg(test)]
pub fn sample(name: &str) -> Profile {
    use nd75_protocol::fake::default_base_layer;
    let base = default_base_layer();
    Profile {
        name: name.into(),
        base,
        fn_layer: base,
        rgb: nd75_protocol::rgb::DEFAULT_RGB_STATE,
        perkey: PerKeyMap::new(),
        macros: Vec::new(),
        debounce: 2,
        sleep: 2,
        flags: [false; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nd75-prof-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn save_list_rename_delete_export_import() {
        let d = tmp("files");
        let mut p = sample("Work");
        p.flags = [true, false, true, false];
        p.perkey.insert(1, [1, 2, 3]);
        save_in(&d, &p).unwrap();
        save_in(&d, &sample("Game")).unwrap();
        let names: Vec<_> = list_in(&d).into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Game", "Work"]);
        assert_eq!(load_in(&d, "Work").unwrap(), p);

        assert!(rename_in(&d, "Work", "Game").is_err());
        rename_in(&d, "Work", "Office").unwrap();
        assert!(load_in(&d, "Work").is_none());
        let mut office = p.clone();
        office.name = "Office".into();
        assert_eq!(load_in(&d, "Office").unwrap(), office);

        let out = d.join("out.json");
        export(&office, &out).unwrap();
        delete_in(&d, "Office").unwrap();
        assert_eq!(import_in(&d, &out).unwrap(), "Office");
        assert_eq!(load_in(&d, "Office").unwrap(), office);
        assert!(import_in(&d, &d.join("Game.json")).is_ok());
        std::fs::write(d.join("bad.json"), "{}").unwrap();
        assert!(import_in(&d, &d.join("bad.json")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
