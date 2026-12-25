//! What was sent to the screen and the saved presets, as files in
//! `$XDG_DATA_HOME/nd75` (next to the app's own storage).
use super::picture::Edit;
use super::raster::{H, W};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How many sends are kept.
pub const KEEP: usize = 20;
/// Pictures bigger than this are not copied.
pub const MAX_COPY: u64 = 8 * 1024 * 1024;
const THUMB: (u32, u32) = (54, 96);

/// Put a copy of the picture at `dir`/`name` (plus its extension) and point
/// at that, relative to `base`. Left as it was when that can't be done.
fn keep_copy(p: &mut PictureRef, base: &Path, sub: &str, name: &str) {
    let data = p.data.take();
    let src = PathBuf::from(&p.path);
    let ext = src
        .extension()
        .map_or("img".into(), |e| e.to_string_lossy().into_owned());
    let kept = format!("{sub}{name}.{ext}");
    let to = base.join(&kept);
    let _ = to.parent().map(std::fs::create_dir_all);
    let done = match data {
        Some(d) => std::fs::write(&to, d.as_slice()).is_ok(),
        None => {
            let small = std::fs::metadata(&src).is_ok_and(|m| m.len() <= MAX_COPY);
            src.is_absolute() && small && std::fs::copy(&src, &to).is_ok()
        }
    };
    if done {
        p.path = kept;
    }
}

pub fn data_dir() -> PathBuf {
    crate::paths::data_dir()
}

/// A picture and how it was edited.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureRef {
    /// Absolute, or relative to the history folder for a kept copy.
    pub path: String,
    pub name: String,
    pub edit: Edit,
    /// The file as it was read, to copy from even when it is gone by now.
    /// Not written to the list.
    pub data: Option<Arc<Vec<u8>>>,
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
                data: None,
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
            keep_copy(p, &self.dir, "", &format!("{id}-src"));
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

/// Where presets keep their pictures, next to the list.
const PRESET_PICTURES: &str = "presets/";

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
        let mut presets = Self { path, items };
        presets.own_the_pictures();
        presets
    }

    fn dir(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    /// Presets saved before they had copies may point into the history,
    /// which drops its files.
    fn own_the_pictures(&mut self) {
        let dir = self.dir().to_owned();
        let history = dir.join("history");
        let mut moved = false;
        for i in 0..self.items.len() {
            let Some(p) = &mut self.items[i].saved.picture else {
                continue;
            };
            if Path::new(&p.path).starts_with(&history) {
                let before = p.path.clone();
                keep_copy(p, &dir, PRESET_PICTURES, &unique(i));
                moved |= p.path != before;
            }
        }
        if moved {
            self.save();
        }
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

    /// A preset's settings with its picture where it can be opened.
    pub fn saved(&self, name: &str) -> Option<Saved> {
        let mut s = self.items.iter().find(|p| p.name == name)?.saved.clone();
        if let Some(p) = &mut s.picture {
            p.path = self.dir().join(&p.path).to_string_lossy().into_owned();
        }
        Some(s)
    }

    /// Add a preset, or replace the one with the same name. Its picture is
    /// copied, so it lasts as long as the preset.
    pub fn put(&mut self, name: &str, mut saved: Saved) {
        let name = name.trim().to_owned();
        if let Some(p) = &mut saved.picture {
            let n = unique(self.items.len());
            keep_copy(p, self.dir(), PRESET_PICTURES, &n);
        }
        let old = match self.items.iter_mut().find(|p| p.name == name) {
            Some(p) => Some(std::mem::replace(&mut p.saved, saved)),
            None => {
                self.items.push(Preset { name, saved });
                None
            }
        };
        if let Some(old) = old {
            self.delete_copy(&old);
        }
        self.save();
    }

    pub fn remove(&mut self, name: &str) {
        if let Some(i) = self.items.iter().position(|p| p.name == name) {
            let old = self.items.remove(i);
            self.delete_copy(&old.saved);
            self.save();
        }
    }

    fn delete_copy(&self, s: &Saved) {
        if let Some(p) = &s.picture {
            if p.path.starts_with(PRESET_PICTURES) {
                let _ = std::fs::remove_file(self.dir().join(&p.path));
            }
        }
    }
}

/// A file name no preset picture has yet.
fn unique(i: usize) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{t}-{i}")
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
            data: None,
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
            data: None,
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
    fn presets_keep_their_own_copy_of_a_picture() {
        let dir = tmp("pre-pic");
        std::fs::create_dir_all(dir.join("history")).unwrap();
        let from_history = dir.join("history/7-src.png");
        std::fs::write(&from_history, b"picture").unwrap();
        let with = |path: &Path, data: Option<&[u8]>| {
            let mut s = saved("picture");
            s.picture = Some(PictureRef {
                path: path.to_string_lossy().into_owned(),
                name: "p".into(),
                edit: Edit::default(),
                data: data.map(|d| Arc::new(d.to_vec())),
            });
            s
        };
        let open = |p: &Presets, name: &str| {
            std::fs::read(p.saved(name).unwrap().picture.unwrap().path).ok()
        };
        let mut p = Presets::load(dir.join("presets.json"));
        p.put("a", with(&from_history, None));
        // The file is gone already, but was read while it was there.
        p.put("b", with(&dir.join("gone.png"), Some(b"read before")));
        std::fs::remove_file(&from_history).unwrap();
        let mut again = Presets::load(dir.join("presets.json"));
        assert_eq!(open(&again, "a").unwrap(), b"picture");
        assert_eq!(open(&again, "b").unwrap(), b"read before");
        // Saving over and deleting take the old copy along.
        let count = || std::fs::read_dir(dir.join("presets")).unwrap().count();
        assert_eq!(count(), 2);
        let same = again.saved("a").unwrap();
        again.put("a", same);
        assert_eq!(
            (count(), open(&again, "a").unwrap()),
            (2, b"picture".to_vec())
        );
        again.remove("a");
        again.remove("b");
        assert_eq!(count(), 0);
        // One saved by an older version, pointing into the history.
        std::fs::write(&from_history, b"old").unwrap();
        let list = serde_json::json!([{"name": "o", "settings": {},
            "picture": {"path": from_history, "name": "p", "edit": {}}}]);
        std::fs::write(dir.join("presets.json"), list.to_string()).unwrap();
        let old = Presets::load(dir.join("presets.json"));
        std::fs::remove_file(&from_history).unwrap();
        assert_eq!(open(&old, "o").unwrap(), b"old");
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
