//! What was sent to the screen and the saved presets, as files in
//! `$XDG_DATA_HOME/nd75` (next to the app's own storage).
use super::picture::Edit;
use super::raster::{H, W};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// How many sends are kept.
pub const KEEP: usize = 20;
/// Pictures bigger than this are not copied into the history.
const MAX_COPY: u64 = 8 * 1024 * 1024;
const THUMB: (u32, u32) = (54, 96);

pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| ".".into())
        .join("nd75")
}

/// A picture and how it was edited.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureRef {
    /// Absolute, or relative to the history folder for a kept copy.
    pub path: String,
    pub name: String,
    pub edit: Edit,
}

/// Enough to show the same thing again: the Screen tab's settings, and the
/// picture if there is one.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub settings: String,
    pub picture: Option<PictureRef>,
}

impl Saved {
    fn to_json(&self) -> Value {
        json!({
            "settings": serde_json::from_str::<Value>(&self.settings).unwrap_or_default(),
            "picture": self.picture.as_ref().map(|p| json!({
                "path": p.path, "name": p.name, "edit": p.edit.to_json(),
            })),
        })
    }

    fn from_json(v: &Value) -> Option<Saved> {
        if !v["settings"].is_object() {
            return None;
        }
        Some(Saved {
            settings: v["settings"].to_string(),
            picture: v["picture"]["path"].as_str().map(|path| PictureRef {
                path: path.to_owned(),
                name: v["picture"]["name"]
                    .as_str()
                    .unwrap_or("picture")
                    .to_owned(),
                edit: Edit::from_json(&v["picture"]["edit"]),
            }),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryItem {
    pub id: u64,
    /// Unix seconds.
    pub at: i64,
    pub title: String,
    pub saved: Saved,
}

pub struct History {
    dir: PathBuf,
    /// Newest first.
    pub items: Vec<HistoryItem>,
}

fn write_json(path: &Path, v: &Value) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(path, v.to_string());
}

impl History {
    pub fn load(dir: PathBuf) -> Self {
        let items = std::fs::read_to_string(dir.join("index.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| {
                Some(
                    v.as_array()?
                        .iter()
                        .filter_map(|i| {
                            Some(HistoryItem {
                                id: i["id"].as_u64()?,
                                at: i["at"].as_i64().unwrap_or(0),
                                title: i["title"].as_str()?.to_owned(),
                                saved: Saved::from_json(i)?,
                            })
                        })
                        .take(KEEP)
                        .collect(),
                )
            })
            .unwrap_or_default();
        Self { dir, items }
    }

    fn save(&self) {
        let list: Vec<Value> = self
            .items
            .iter()
            .map(|i| {
                let mut v = i.saved.to_json();
                v["id"] = i.id.into();
                v["at"] = i.at.into();
                v["title"] = i.title.clone().into();
                v
            })
            .collect();
        write_json(&self.dir.join("index.json"), &Value::Array(list));
    }

    pub fn thumb_file(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.png"))
    }

    /// Where a saved picture is, whether kept here or elsewhere.
    pub fn resolve(&self, p: &PictureRef) -> PathBuf {
        let path = Path::new(&p.path);
        if path.is_absolute() {
            path.to_owned()
        } else {
            self.dir.join(path)
        }
    }

    /// Remember a send. `rgba` is the first frame, 135x240.
    pub fn add(&mut self, title: String, mut saved: Saved, rgba: &[u8], at: i64, id: u64) {
        let id = id.max(self.items.first().map_or(0, |i| i.id + 1));
        let _ = std::fs::create_dir_all(&self.dir);
        if let Some(p) = &mut saved.picture {
            let src = PathBuf::from(&p.path);
            let ext = src
                .extension()
                .map_or("img".into(), |e| e.to_string_lossy().into_owned());
            let kept = format!("{id}-src.{ext}");
            let small = std::fs::metadata(&src).is_ok_and(|m| m.len() <= MAX_COPY);
            if src.is_absolute() && small && std::fs::copy(&src, self.dir.join(&kept)).is_ok() {
                p.path = kept;
            }
        }
        if let Some(img) = image::RgbaImage::from_raw(W as u32, H as u32, rgba.to_vec()) {
            let t = image::imageops::resize(
                &img,
                THUMB.0,
                THUMB.1,
                image::imageops::FilterType::Triangle,
            );
            let _ = t.save(self.thumb_file(id));
        }
        self.items.insert(
            0,
            HistoryItem {
                id,
                at,
                title,
                saved,
            },
        );
        while self.items.len() > KEEP {
            if let Some(old) = self.items.pop() {
                self.delete_files(&old);
            }
        }
        self.save();
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.items.iter().position(|i| i.id == id) {
            let old = self.items.remove(i);
            self.delete_files(&old);
            self.save();
        }
    }

    fn delete_files(&self, item: &HistoryItem) {
        let _ = std::fs::remove_file(self.thumb_file(item.id));
        if let Some(p) = &item.saved.picture {
            if !Path::new(&p.path).is_absolute() {
                let _ = std::fs::remove_file(self.dir.join(&p.path));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub saved: Saved,
}

pub struct Presets {
    path: PathBuf,
    pub items: Vec<Preset>,
}

impl Presets {
    pub fn load(path: PathBuf) -> Self {
        let items = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| {
                Some(
                    v.as_array()?
                        .iter()
                        .filter_map(|i| {
                            Some(Preset {
                                name: i["name"].as_str()?.to_owned(),
                                saved: Saved::from_json(i)?,
                            })
                        })
                        .collect(),
                )
            })
            .unwrap_or_default();
        Self { path, items }
    }

    fn save(&self) {
        let list: Vec<Value> = self
            .items
            .iter()
            .map(|p| {
                let mut v = p.saved.to_json();
                v["name"] = p.name.clone().into();
                v
            })
            .collect();
        write_json(&self.path, &Value::Array(list));
    }

    /// Add a preset, or replace the one with the same name.
    pub fn put(&mut self, name: &str, saved: Saved) {
        let name = name.trim().to_owned();
        match self.items.iter_mut().find(|p| p.name == name) {
            Some(p) => p.saved = saved,
            None => self.items.push(Preset { name, saved }),
        }
        self.save();
    }

    pub fn remove(&mut self, name: &str) {
        self.items.retain(|p| p.name != name);
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nd75-store-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn saved(mode: &str) -> Saved {
        Saved {
            settings: json!({"mode": "clock", "ui_mode": mode}).to_string(),
            picture: None,
        }
    }

    fn frame() -> Vec<u8> {
        vec![200; W * H * 4]
    }

    #[test]
    fn history_keeps_the_newest_twenty_and_survives_a_reload() {
        let dir = tmp("hist");
        let mut h = History::load(dir.clone());
        h.add("first".into(), saved("clock"), &frame(), 1, 100);
        assert!(
            h.thumb_file(100).exists(),
            "a fresh folder gets its thumbnail too"
        );
        h.remove(100);
        for n in 0..25u64 {
            h.add(
                format!("item {n}"),
                saved("clock"),
                &frame(),
                1000 + n as i64,
                n,
            );
        }
        assert_eq!(h.items.len(), KEEP);
        assert_eq!(h.items[0].title, "item 24");
        assert_eq!(h.items[KEEP - 1].title, "item 5");
        assert!(h.thumb_file(h.items[0].id).exists());
        // Thumbnails of dropped items are gone.
        assert!(!h.thumb_file(0).exists());
        let again = History::load(dir.clone());
        assert_eq!(again.items, h.items);
        let id = h.items[3].id;
        h.remove(id);
        assert_eq!(h.items.len(), KEEP - 1);
        assert!(!h.thumb_file(id).exists());
        assert_eq!(History::load(dir.clone()).items.len(), KEEP - 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pictures_are_copied_and_cleaned_up() {
        let dir = tmp("pic");
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("original.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]))
            .save(&src)
            .unwrap();
        let mut h = History::load(dir.join("history"));
        let mut s = saved("picture");
        let edit = Edit {
            zoom: 2.0,
            turns: 1,
            ..Default::default()
        };
        s.picture = Some(PictureRef {
            path: src.to_string_lossy().into_owned(),
            name: "original.png".into(),
            edit,
        });
        h.add("pic".into(), s, &frame(), 5, 7);
        let item = h.items[0].clone();
        let p = item.saved.picture.clone().unwrap();
        assert_eq!(p.path, "7-src.png");
        assert!(h.resolve(&p).exists());
        // The original can go away; the copy remains.
        std::fs::remove_file(&src).unwrap();
        assert!(h.resolve(&p).exists());
        let reloaded = History::load(dir.join("history"));
        assert_eq!(reloaded.items[0].saved.picture.as_ref().unwrap().edit, edit);
        h.remove(item.id);
        assert!(!h.resolve(&p).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_picture_keeps_its_path() {
        let dir = tmp("gone");
        let mut h = History::load(dir.clone());
        let mut s = saved("picture");
        s.picture = Some(PictureRef {
            path: "/nonexistent/x.png".into(),
            name: "x".into(),
            edit: Edit::default(),
        });
        h.add("x".into(), s, &frame(), 1, 1);
        assert_eq!(
            h.items[0].saved.picture.as_ref().unwrap().path,
            "/nonexistent/x.png"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_save_replace_and_delete() {
        let dir = tmp("pre");
        let path = dir.join("presets.json");
        let mut p = Presets::load(path.clone());
        assert!(p.items.is_empty());
        p.put("Work", saved("clock"));
        p.put(" Night ", saved("weather"));
        p.put("Work", saved("timer"));
        assert_eq!(p.items.len(), 2);
        let again = Presets::load(path.clone());
        assert_eq!(again.items, p.items);
        assert_eq!(again.items[0].saved, saved("timer"));
        p.remove("Work");
        let last = Presets::load(path);
        assert_eq!(last.items.len(), 1);
        assert_eq!(last.items[0].name, "Night");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_files_load_as_empty() {
        let dir = tmp("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.json"), "{{{").unwrap();
        std::fs::write(dir.join("presets.json"), r#"[{"name": 3}]"#).unwrap();
        assert!(History::load(dir.clone()).items.is_empty());
        assert!(Presets::load(dir.join("presets.json")).items.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
