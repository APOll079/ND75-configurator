//! Keymap tab. Port of `KeymapView.tsx` + `IsoRemap.tsx`: click a key to pick
//! what it does, confirm the exact bytes, write one slot, read back, undo.

use crate::actions;
use crate::keyboard::Keyboard;
use crate::run_editor::{Do, RunEdit};
use crate::theme::{self, medium, semibold, MUTED, TEXT_2};
use crate::worker::{Change, Cmd, Source, Written};
use eframe::egui::{self, Align2, RichText, ScrollArea, Ui, Vec2};
use nd75_data::catalog::{
    build_catalog, entry_matches, with_modifiers, CatalogEntry, CatalogGroup, COMBO_MODIFIERS,
};
use nd75_data::fn_defaults::{fn_default, is_fn_locked};
use nd75_data::labels::{binding_label, is_unbound};
use nd75_data::layout::{LayoutDef, PhysicalKey, FN_SLOT};
use nd75_data::legends::{printed_legend, LegendSet};
use nd75_protocol::keymap::{
    changed_slots, decode_keymap, encode_binding, patch_slot, raw_layer_problems, read_slot_bytes,
    Layer9,
};
use nd75_protocol::macros::RunMode;
use nd75_protocol::{KeyBinding, KeyPage, Layer};
use std::collections::HashMap;

pub struct Read {
    pub raw_base: Box<Layer9>,
    pub raw_fn: Box<Layer9>,
    pub base: Vec<KeyBinding>,
    pub fn_layer: Vec<KeyBinding>,
    pub at: String,
}

impl Read {
    pub fn new(raw_base: Box<Layer9>, raw_fn: Box<Layer9>) -> Self {
        Self {
            base: decode_keymap(&raw_base),
            fn_layer: decode_keymap(&raw_fn),
            raw_base,
            raw_fn,
            at: chrono::Local::now().format("%H:%M").to_string(),
        }
    }
    fn raw(&self, l: Layer) -> &Layer9 {
        match l {
            Layer::Base => &self.raw_base,
            Layer::Fn => &self.raw_fn,
        }
    }
    fn map(&self, l: Layer) -> &[KeyBinding] {
        match l {
            Layer::Base => &self.base,
            Layer::Fn => &self.fn_layer,
        }
    }
    fn set(&mut self, l: Layer, raw: Box<Layer9>) {
        let map = decode_keymap(&raw);
        match l {
            Layer::Base => (self.raw_base, self.base) = (raw, map),
            Layer::Fn => (self.raw_fn, self.fn_layer) = (raw, map),
        }
    }
}

pub enum ReadState {
    Idle,
    Reading,
    Ok(Read),
    Error(String),
}

#[derive(Clone)]
enum Pending {
    Change {
        layer: Layer,
        slot: usize,
        to: KeyBinding,
    },
    Undo {
        layer: Layer,
        /// The key the undone change was on; None after a reset.
        slot: Option<usize>,
        before: Box<Layer9>,
    },
    /// Put changed base-layer keys back to stock: (slot, now, new).
    Reset {
        patches: Vec<(usize, [u8; 4], [u8; 4])>,
    },
    /// Two keys trade places: (slot, now, new) for each.
    Swap {
        layer: Layer,
        patches: Vec<(usize, [u8; 4], [u8; 4])>,
    },
    /// Keys bound to a macro get the macro's current run mode and count.
    Rebind {
        layer: Layer,
        patches: Vec<(usize, [u8; 4], [u8; 4])>,
    },
    /// Write a saved config, one layer at a time (base first, then Fn).
    Load {
        file: String,
        layer: Layer,
        target: Box<Layer9>,
        changed: usize,
        next: Option<(Box<Layer9>, usize)>,
        /// Keys an import left as they are, with the reason.
        skipped: Vec<String>,
        official: bool,
    },
}

impl Pending {
    fn layer(&self) -> Layer {
        match self {
            Self::Change { layer, .. }
            | Self::Undo { layer, .. }
            | Self::Swap { layer, .. }
            | Self::Rebind { layer, .. } => *layer,
            Self::Reset { .. } => Layer::Base,
            Self::Load { layer, .. } => *layer,
        }
    }
    fn slot(&self) -> Option<usize> {
        match self {
            Self::Change { slot, .. } => Some(*slot),
            Self::Undo { slot, .. } => *slot,
            Self::Reset { .. } | Self::Swap { .. } | Self::Rebind { .. } | Self::Load { .. } => {
                None
            }
        }
    }
}

enum WriteStatus {
    Idle,
    Busy(&'static str),
    Ok(String),
    Error(String),
}

struct Picker {
    slot: usize,
    mods: u8,
    search: String,
    focus: bool,
    /// Experimental three-tap picks (HID usages, 0 = none).
    taps: [u8; 3],
}

pub struct KeymapTab {
    layer: Layer,
    selected: Option<usize>,
    pub read: ReadState,
    picker: Option<Picker>,
    pending: Option<Pending>,
    write: WriteStatus,
    undo: Option<(Layer, Option<usize>, Box<Layer9>)>,
    /// Open the picker for this slot once the read finishes.
    open_after_read: Option<usize>,
    catalog: Option<(LegendSet, Vec<CatalogGroup>)>,
    /// Macros from the Macros tab, offered in the picker: (name, mode, count).
    pub macros: Vec<(String, RunMode, u8)>,
    config_note: Option<(bool, String)>,
    /// A file dialog for Load config, running on its own thread.
    file_rx: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    /// Send the pending Load's next layer without asking again.
    load_next: bool,
    /// The file being picked is an official profile, not one of our configs.
    official_next: bool,
    /// The built-in Open window (path box and saved configs).
    open_dialog: Option<OpenDialog>,
    /// When the system file dialog was started.
    pick_started: Option<std::time::Instant>,
    /// Key tester: keys held now and keys pressed since it was switched on.
    testing: bool,
    down: std::collections::HashSet<usize>,
    seen: std::collections::HashSet<usize>,
    /// Keys only known from the character they typed, held for a moment.
    pulses: HashMap<usize, std::time::Instant>,
    /// Reads the keyboard's own input reports while the tester is on.
    watcher: Option<nd75_protocol::input::Watcher>,
    /// The "Run on this PC" editor for the selected key.
    run: Option<RunEdit>,
}

/// Open config: type a path, or pick from the saved configs.
struct OpenDialog {
    official: bool,
    path: String,
    /// Name for saving the keyboard's current keymap as a preset.
    name: String,
    files: Vec<(std::path::PathBuf, String)>,
}

impl OpenDialog {
    fn new(official: bool) -> Self {
        let dir = crate::config_file::folder();
        let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        let files = files
            .into_iter()
            .take(30)
            .map(|(_, p)| {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (p, name)
            })
            .collect();
        Self {
            official,
            path: String::new(),
            name: String::new(),
            files,
        }
    }
}

pub fn layer_name(l: Layer) -> &'static str {
    match l {
        Layer::Base => "Base",
        Layer::Fn => "Fn",
    }
}

/// Equal, counting a modifier usage (Left Shift, 0xE1) and the modifier byte
/// the official tool stores for it ([2, 0x02, 0, 0]) as the same thing.
fn same_effect(a: &KeyBinding, b: &KeyBinding) -> bool {
    let norm = |x: &KeyBinding| {
        if x.page == KeyPage::Keyboard && (0xe0..=0xe7).contains(&x.usage_low) && x.modifiers == 0 {
            KeyBinding {
                modifiers: 1 << (x.usage_low - 0xe0),
                usage_low: 0,
                ..*x
            }
        } else {
            *x
        }
    };
    norm(a) == norm(b)
}

fn hex(b: [u8; 4]) -> String {
    b.iter()
        .map(|x| format!("{x:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The fake keyboard must not open any hardware.
fn fake_mode() -> bool {
    std::env::var_os("ND75_FAKE").is_some_and(|v| v != "0")
}

impl KeymapTab {
    pub fn new() -> Self {
        Self {
            layer: Layer::Base,
            selected: None,
            read: ReadState::Idle,
            picker: None,
            pending: None,
            write: WriteStatus::Idle,
            undo: None,
            open_after_read: None,
            catalog: None,
            macros: Vec::new(),
            config_note: None,
            file_rx: None,
            load_next: false,
            official_next: false,
            open_dialog: None,
            pick_started: None,
            testing: false,
            down: Default::default(),
            seen: Default::default(),
            pulses: Default::default(),
            watcher: None,
            run: None,
        }
    }

    /// A write to the keyboard is in progress.
    pub fn writing(&self) -> bool {
        matches!(self.write, WriteStatus::Busy(_))
    }

    pub fn busy(&self) -> bool {
        matches!(self.write, WriteStatus::Busy(_)) || matches!(self.read, ReadState::Reading)
    }

    pub fn start_read(&mut self, send: &dyn Fn(Cmd)) {
        self.read = ReadState::Reading;
        send(Cmd::ReadBoth);
    }

    pub fn on_read(&mut self, r: Result<(Box<Layer9>, Box<Layer9>), String>) {
        match r {
            Ok((b, f)) => {
                self.undo = None;
                self.read = ReadState::Ok(Read::new(b, f));
                if let Some(slot) = self.open_after_read.take() {
                    self.open_picker(slot);
                }
            }
            Err(e) => {
                self.open_after_read = None;
                self.read = ReadState::Error(e);
            }
        }
    }

    /// Runs even when the Keymap tab is not shown: the second layer of a load.
    pub fn pump(&mut self, send: &dyn Fn(Cmd)) {
        if self.load_next {
            self.load_next = false;
            if let (Some(Pending::Load { layer, target, .. }), ReadState::Ok(r)) =
                (&self.pending, &self.read)
            {
                self.write = WriteStatus::Busy("Starting");
                send(Cmd::Write {
                    source: Source::Keymap,
                    layer: *layer,
                    expect: Box::new(*r.raw(*layer)),
                    change: Change::Restore(target.clone()),
                });
            }
        }
    }

    pub fn on_step(&mut self, step: &'static str) {
        self.write = WriteStatus::Busy(step);
    }

    pub fn on_written(
        &mut self,
        r: Result<Written, String>,
        layout: &LayoutDef,
        legends: LegendSet,
    ) {
        let Some(p) = self.pending.clone() else {
            return;
        };
        match r {
            Err(e) => self.write = WriteStatus::Error(e),
            Ok(w) => {
                let mismatch = changed_slots(&w.target, &w.after);
                if let ReadState::Ok(read) = &mut self.read {
                    read.set(w.layer, w.after);
                }
                self.undo = match &p {
                    Pending::Change { layer, slot, .. } => Some((*layer, Some(*slot), w.before)),
                    Pending::Reset { .. } => Some((Layer::Base, None, w.before)),
                    Pending::Swap { layer, .. } | Pending::Rebind { layer, .. } => {
                        Some((*layer, None, w.before))
                    }
                    Pending::Undo { .. } | Pending::Load { .. } => None,
                };
                if mismatch.is_empty() {
                    if let Pending::Load {
                        file,
                        next: Some((target, changed)),
                        skipped,
                        official,
                        ..
                    } = &p
                    {
                        self.pending = Some(Pending::Load {
                            file: file.clone(),
                            layer: Layer::Fn,
                            target: target.clone(),
                            changed: *changed,
                            next: None,
                            skipped: skipped.clone(),
                            official: *official,
                        });
                        self.load_next = true;
                        return;
                    }
                }
                let name = layout
                    .keys
                    .iter()
                    .find(|k| Some(k.slot) == p.slot())
                    .map(|k| printed_legend(k, legends).label)
                    .unwrap_or_default();
                self.write = if !mismatch.is_empty() {
                    WriteStatus::Error(format!(
                        "Written, but slot(s) {} read back differently. Showing what the keyboard has.",
                        mismatch.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", ")
                    ))
                } else {
                    WriteStatus::Ok(match &p {
                        Pending::Change { layer, to, .. } => format!(
                            "{} layer: {name} is now {}. Checked by reading it back.",
                            layer_name(*layer),
                            binding_label(to, legends)
                        ),
                        Pending::Undo { layer, .. } => format!(
                            "{} layer restored to how it was before the last change. Checked by reading it back.",
                            layer_name(*layer)
                        ),
                        Pending::Swap { layer, patches } => format!(
                            "{} layer: {} and {} swapped. Checked by reading it back.",
                            layer_name(*layer),
                            self.key_name(layout, legends, patches[0].0),
                            self.key_name(layout, legends, patches[1].0)
                        ),
                        Pending::Reset { patches } => format!(
                            "Base layer reset: {} key{} back to stock.",
                            patches.len(),
                            if patches.len() == 1 { "" } else { "s" }
                        ),
                        Pending::Rebind { layer, patches } => format!(
                            "{} layer: {} macro key{} updated. Checked by reading it back.",
                            layer_name(*layer),
                            patches.len(),
                            if patches.len() == 1 { "" } else { "s" }
                        ),
                        Pending::Load { file, .. } => format!(
                            "Loaded {file}. Checked by reading it back."
                        ),
                    })
                };
                self.pending = None;
            }
        }
    }

    fn key_name(&self, layout: &LayoutDef, legends: LegendSet, slot: usize) -> String {
        layout
            .keys
            .iter()
            .find(|k| k.slot == slot)
            .map(|k| printed_legend(k, legends).label)
            .unwrap_or_else(|| format!("slot {slot}"))
    }

    /// A key was dragged onto another: ask before swapping them.
    fn start_swap(&mut self, layout: &LayoutDef, a: usize, b: usize) {
        if self.busy() || self.pending.is_some() {
            return;
        }
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        self.selected = None;
        self.picker = None;
        self.config_note = None;
        if !raw_layer_problems(r.raw(self.layer)).is_empty() {
            self.write = WriteStatus::Error("Swapping is off: the layer read looks wrong.".into());
            return;
        }
        match swap_patches(layout, self.layer, r.raw(self.layer), a, b) {
            Some(patches) => {
                self.write = WriteStatus::Idle;
                self.pending = Some(Pending::Swap {
                    layer: self.layer,
                    patches,
                });
            }
            None => {
                self.write = WriteStatus::Ok("Those two keys already do the same thing.".into());
                self.undo = None;
            }
        }
    }

    /// Whether a key may be dragged: not the built-in Fn-layer functions, whose
    /// flash entries the firmware never reads.
    fn can_swap(layer: Layer, slot: usize) -> bool {
        !(layer == Layer::Fn && is_fn_locked(slot))
    }

    fn open_picker(&mut self, slot: usize) {
        self.picker = Some(Picker {
            slot,
            mods: 0,
            search: String::new(),
            focus: true,
            taps: [0; 3],
        });
    }

    fn open_key(&mut self, slot: usize, send: &dyn Fn(Cmd)) {
        if self.busy() {
            return;
        }
        self.selected = Some(slot);
        self.pending = None;
        self.write = WriteStatus::Idle;
        self.config_note = None;
        if self.layer == Layer::Fn && is_fn_locked(slot) {
            return;
        }
        if matches!(self.read, ReadState::Ok(_)) {
            self.open_picker(slot);
        } else {
            self.open_after_read = Some(slot);
            self.start_read(send);
        }
    }

    /// Keys on the shown layer bound to a macro whose run mode or count differs
    /// from the Macros tab: (slot, now, new).
    fn stale_macro_keys(&self, layout: &LayoutDef) -> Vec<(usize, [u8; 4], [u8; 4])> {
        let ReadState::Ok(r) = &self.read else {
            return Vec::new();
        };
        let raw = r.raw(self.layer);
        layout
            .keys
            .iter()
            .filter_map(|k| {
                let now = read_slot_bytes(raw, k.slot);
                let (_, mode, count) = self.macros.get(now[1] as usize).filter(|_| now[0] == 6)?;
                let new = [
                    6,
                    now[1],
                    *mode as u8,
                    if *mode == RunMode::PlayTimes {
                        *count
                    } else {
                        0
                    },
                ];
                (new != now).then_some((k.slot, now, new))
            })
            .collect()
    }

    /// Keys on the shown layer bound to a macro number past the macros known
    /// from the Macros tab. The keyboard reads an erased entry for those and
    /// can reset when one is pressed. Nothing is reported while no macros are
    /// known (they may just not have been read yet).
    fn missing_macro_keys(&self, layout: &LayoutDef) -> usize {
        let ReadState::Ok(r) = &self.read else {
            return 0;
        };
        if self.macros.is_empty() {
            return 0;
        }
        let raw = r.raw(self.layer);
        layout
            .keys
            .iter()
            .filter(|k| {
                let now = read_slot_bytes(raw, k.slot);
                now[0] == 6 && now[1] as usize >= self.macros.len()
            })
            .count()
    }

    /// Put one base-layer key back to stock (same confirm and write as Reset).
    fn start_reset_key(&mut self, k: &nd75_data::layout::PhysicalKey) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        let old = read_slot_bytes(&r.raw_base, k.slot);
        let new = default_bytes(&k.default_base);
        if old == new || old == [0; 4] {
            return;
        }
        self.config_note = None;
        self.picker = None;
        self.write = WriteStatus::Idle;
        self.pending = Some(Pending::Reset {
            patches: vec![(k.slot, old, new)],
        });
    }

    fn start_reset(&mut self, layout: &LayoutDef) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        let patches = reset_patches(layout, &r.raw_base);
        self.config_note = None;
        if patches.is_empty() {
            self.write = WriteStatus::Ok("Nothing to reset.".into());
            self.undo = None;
        } else {
            self.picker = None;
            self.write = WriteStatus::Idle;
            self.pending = Some(Pending::Reset { patches });
        }
    }

    fn pick_config(&mut self, ctx: &egui::Context, official: bool) {
        self.official_next = official;
        let (tx, rx) = std::sync::mpsc::channel();
        self.file_rx = Some(rx);
        self.pick_started = Some(std::time::Instant::now());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let path = rfd::FileDialog::new()
                .set_directory(crate::config_file::folder())
                .add_filter("Config", &["json"])
                .pick_file();
            let _ = tx.send(path);
            ctx.request_repaint();
        });
    }

    fn open_dialog_ui(&mut self, ctx: &egui::Context, layout: &LayoutDef) {
        let Some(mut d) = self.open_dialog.take() else {
            return;
        };
        let mut open: Option<std::path::PathBuf> = None;
        let mut browse = false;
        let mut close = false;
        let mut save_as: Option<String> = None;
        let title = if d.official {
            "Import official profile"
        } else {
            "Open config"
        };
        egui::Window::new(title)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([520.0, 0.0])
            .show(ctx, |ui| {
                ui.label(RichText::new(title).font(semibold(18.0)));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut d.path)
                            .hint_text("Path to a .json file")
                            .desired_width(340.0),
                    );
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (theme::primary(ui, "Open", !d.path.trim().is_empty()).clicked() || enter)
                        && !d.path.trim().is_empty()
                    {
                        open = Some(std::path::PathBuf::from(d.path.trim().trim_matches('"')));
                    }
                    if theme::secondary(ui, "Browse", true).clicked() {
                        browse = true;
                    }
                });
                ui.add_space(8.0);
                if !d.official {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut d.name)
                                .hint_text("Save the keyboard's keymap as…")
                                .desired_width(340.0),
                        );
                        if theme::secondary(ui, "Save preset", !d.name.trim().is_empty()).clicked()
                        {
                            save_as = Some(d.name.trim().to_string());
                        }
                    });
                    ui.add_space(8.0);
                }
                ui.label(RichText::new("Saved configs").color(MUTED).size(13.5));
                if d.files.is_empty() {
                    ui.label(RichText::new("None yet.").color(MUTED));
                }
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for (p, name) in &d.files {
                            if theme::link(ui, name).clicked() {
                                open = Some(p.clone());
                            }
                        }
                    });
                ui.add_space(8.0);
                if theme::secondary(ui, "Cancel", true).clicked() {
                    close = true;
                }
            });
        if let Some(name) = save_as {
            if let ReadState::Ok(r) = &self.read {
                self.config_note = Some(
                    match crate::config_file::save_named(&name, &r.raw_base, &r.raw_fn) {
                        Ok(p) => (true, format!("Preset saved to {}", p.display())),
                        Err(e) => (false, format!("Couldn't save the preset: {e}")),
                    },
                );
            }
            close = true;
        }
        if browse {
            self.pick_config(ctx, d.official);
        } else if let Some(p) = open {
            self.official_next = d.official;
            self.start_load(&p, layout);
        } else if !close {
            self.open_dialog = Some(d);
        }
    }

    /// A file was picked: check it and ask before writing.
    fn start_load(&mut self, path: &std::path::Path, layout: &LayoutDef) {
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.write = WriteStatus::Idle;
        self.config_note = None;
        if !matches!(self.read, ReadState::Ok(_)) {
            return;
        }
        let official = std::mem::take(&mut self.official_next);
        let loaded = if official {
            crate::config_file::load_official(path)
        } else {
            crate::config_file::load(path)
        };
        match loaded {
            Err(e) => self.config_note = Some((false, format!("Couldn't load {file}: {e}"))),
            Ok((base, fn_layer)) if official => {
                let ReadState::Ok(r) = &self.read else {
                    return;
                };
                let (base, mut skipped) = official_target(layout, Layer::Base, &r.raw_base, &base);
                let (fn_layer, more) = official_target(layout, Layer::Fn, &r.raw_fn, &fn_layer);
                skipped.extend(more);
                self.begin_load(file, base, fn_layer, skipped, true);
            }
            Ok((base, fn_layer)) => self.begin_load(file, base, fn_layer, Vec::new(), false),
        }
    }

    fn begin_load(
        &mut self,
        file: String,
        base: Layer9,
        fn_layer: Layer9,
        skipped: Vec<String>,
        official: bool,
    ) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        let nb = changed_slots(&r.raw_base, &base).len();
        let nf = changed_slots(&r.raw_fn, &fn_layer).len();
        let fn_part = (nf > 0).then(|| (Box::new(fn_layer), nf));
        self.picker = None;
        self.pending = match (nb, fn_part) {
            (0, None) => {
                self.config_note = Some((
                    true,
                    format!("{file} matches the keyboard. Nothing to load."),
                ));
                None
            }
            (0, Some((target, changed))) => Some(Pending::Load {
                file,
                layer: Layer::Fn,
                target,
                changed,
                next: None,
                skipped,
                official,
            }),
            (_, next) => Some(Pending::Load {
                file,
                layer: Layer::Base,
                target: Box::new(base),
                changed: nb,
                next,
                skipped,
                official,
            }),
        };
    }

    fn save_config(&mut self) {
        if let ReadState::Ok(r) = &self.read {
            self.config_note = Some(match crate::config_file::save(&r.raw_base, &r.raw_fn) {
                Ok(path) => (true, format!("Config saved to {}", path.display())),
                Err(e) => (false, format!("Couldn't save the config: {e}")),
            });
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, layout: &LayoutDef, legends: LegendSet, send: &dyn Fn(Cmd)) {
        let ok = matches!(self.read, ReadState::Ok(_));
        let mut do_read = false;
        let mut do_save = false;
        let mut do_reset = false;
        let mut do_load = false;
        let mut do_official = false;
        if let Some(rx) = &self.file_rx {
            if let Ok(path) = rx.try_recv() {
                self.file_rx = None;
                let quick = self
                    .pick_started
                    .take()
                    .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1500));
                if let Some(path) = path {
                    self.start_load(&path, layout);
                } else if quick {
                    // No system file dialog here: use the built-in window.
                    self.open_dialog = Some(OpenDialog::new(self.official_next));
                    self.official_next = false;
                    self.config_note = Some((
                        false,
                        "No file dialog is available. Type the path instead.".into(),
                    ));
                } else {
                    self.official_next = false;
                }
            }
        }
        self.pump(send);
        theme::page_header(ui, "Keymap", "", |ui| {
            if ok && theme::secondary(ui, "Reset base layer", !self.busy()).clicked() {
                do_reset = true;
            }
            if ok
                && theme::secondary(ui, "Load config", !self.busy() && self.file_rx.is_none())
                    .clicked()
            {
                do_load = true;
            }
            if ok
                && theme::secondary(
                    ui,
                    "Import official profile",
                    !self.busy() && self.file_rx.is_none(),
                )
                .clicked()
            {
                do_official = true;
            }
            if ok && theme::secondary(ui, "Save config", true).clicked() {
                do_save = true;
            }
            let label = if ok {
                "Read again"
            } else {
                "Read from keyboard"
            };
            if theme::secondary(ui, label, !self.busy()).clicked() {
                do_read = true;
            }
        });
        if do_read {
            self.start_read(send);
        }
        if do_save {
            self.save_config();
        }
        if do_reset {
            self.start_reset(layout);
        }
        if do_load || do_official {
            self.open_dialog = Some(OpenDialog::new(do_official));
        }
        self.open_dialog_ui(ui.ctx(), layout);
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            let mut fn_on = self.layer == Layer::Fn;
            if theme::segmented(ui, "Layer", &mut fn_on, &[(false, "Base"), (true, "Fn")]) {
                self.layer = if fn_on { Layer::Fn } else { Layer::Base };
            }
            let mut tester = self.testing;
            if theme::segmented(
                ui,
                "Key tester",
                &mut tester,
                &[(false, "Off"), (true, "On")],
            ) {
                self.testing = tester;
                self.down.clear();
                self.seen.clear();
                self.pulses.clear();
                self.watcher = (tester && !fake_mode()).then(nd75_protocol::input::Watcher::start);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let t = match &self.read {
                    ReadState::Ok(r) => format!("Read from the keyboard at {}", r.at),
                    ReadState::Reading => "Reading…".into(),
                    ReadState::Error(_) => String::new(),
                    ReadState::Idle => "Not read from the keyboard yet".into(),
                };
                ui.label(RichText::new(t).color(MUTED));
            });
        });
        ui.add_space(6.0);
        // Messages go above the board, where they're seen without scrolling.
        if let ReadState::Error(e) = &self.read {
            theme::note(ui, false, &format!("Couldn't read the keymap: {e}"));
        }
        if let Some((ok, t)) = &self.config_note {
            theme::note(ui, *ok, t);
        }
        let missing = self.missing_macro_keys(layout);
        if missing > 0 {
            theme::note(
                ui,
                false,
                &format!(
                    "{missing} key{} on the {} layer play a macro that isn't there. Rebind {} or write more macros.",
                    if missing == 1 { "" } else { "s" },
                    layer_name(self.layer).to_lowercase(),
                    if missing == 1 { "it" } else { "them" },
                ),
            );
        }
        let stale = self.stale_macro_keys(layout);
        if !stale.is_empty() && !self.busy() && self.pending.is_none() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} key{} on the {} layer play a macro with an older run mode.",
                        stale.len(),
                        if stale.len() == 1 { "" } else { "s" },
                        layer_name(self.layer).to_lowercase()
                    ))
                    .color(MUTED),
                );
                if theme::secondary(ui, "Update keys", true).clicked() {
                    self.picker = None;
                    self.write = WriteStatus::Idle;
                    self.pending = Some(Pending::Rebind {
                        layer: self.layer,
                        patches: stale,
                    });
                }
            });
        }
        if self.pending.is_none() {
            let mut undo_clicked = false;
            match &self.write {
                WriteStatus::Ok(m) | WriteStatus::Error(m) => {
                    let good = matches!(self.write, WriteStatus::Ok(_));
                    ui.horizontal_wrapped(|ui| {
                        theme::note(ui, good, m);
                        if self.undo.is_some() && theme::secondary(ui, "Undo", true).clicked() {
                            undo_clicked = true;
                        }
                    });
                }
                _ => {}
            }
            if undo_clicked {
                if let Some((layer, slot, before)) = self.undo.clone() {
                    self.write = WriteStatus::Idle;
                    self.config_note = None;
                    self.pending = Some(Pending::Undo {
                        layer,
                        slot,
                        before,
                    });
                }
            }
        }

        ui.add_space(4.0);

        // Labels from the keyboard: an empty slot keeps its printed legend.
        let mut overrides = HashMap::new();
        let mut built_in = HashMap::new();
        if let ReadState::Ok(r) = &self.read {
            let map = r.map(self.layer);
            for k in &layout.keys {
                let Some(b) = map.get(k.slot) else { continue };
                // Unchanged keys keep their printed legend. On the Fn layer the
                // official tool stores the plain key too (Fn+A sends A).
                if is_unbound(b) || same_effect(b, &k.default_base) {
                    continue;
                }
                overrides.insert(k.slot, binding_label(b, legends));
            }
        }
        if self.layer == Layer::Fn {
            for k in &layout.keys {
                if let Some(d) = fn_default(k.slot) {
                    let empty = match &self.read {
                        ReadState::Ok(r) => r.fn_layer.get(k.slot).is_none_or(is_unbound),
                        _ => true,
                    };
                    if empty {
                        built_in.insert(k.slot, d.cap.to_owned());
                    }
                }
            }
        }

        let mut test_colors: HashMap<usize, egui::Color32> = HashMap::new();
        if self.testing {
            self.track_keys(ui.ctx(), layout, legends);
            for s in &self.seen {
                test_colors.insert(*s, egui::Color32::from_rgba_unmultiplied(0, 139, 119, 150));
            }
            for s in &self.down {
                test_colors.insert(*s, egui::Color32::from_rgb(0xff, 0x7a, 0x00));
            }
            ui.ctx().request_repaint();
        }
        let layer_now = self.layer;
        let can_swap = move |slot: usize| Self::can_swap(layer_now, slot);
        let swappable = (ok && !self.busy() && self.pending.is_none() && self.picker.is_none())
            .then_some(&can_swap as &dyn Fn(usize) -> bool);
        let (clicked, swapped) = Keyboard {
            layout,
            legends,
            selected: self.selected,
            overrides: &overrides,
            built_in: &built_in,
            colors: self.testing.then_some(&test_colors),
            clickable: !self.testing,
            swappable: if self.testing { None } else { swappable },
        }
        .show_drag(ui);
        if let Some(slot) = clicked {
            self.open_key(slot, send);
        }
        if let Some((a, b)) = swapped {
            self.start_swap(layout, a, b);
        }

        if let (Some(slot), None, None) = (self.selected, &self.pending, &self.picker) {
            if !matches!(self.read, ReadState::Reading) {
                if let Some(k) = layout.keys.iter().find(|k| k.slot == slot) {
                    let k = k.clone();
                    ui.add_space(18.0);
                    self.details(ui, &k, legends);
                }
            }
        }

        self.picker_ui(ui.ctx(), layout, legends);
        self.confirm_ui(ui.ctx(), layout, legends, send);
    }

    /// Follow the OS key events: which board keys are held, and which have
    /// been pressed since the tester was switched on.
    fn track_keys(&mut self, ctx: &egui::Context, layout: &LayoutDef, legends: LegendSet) {
        let map = match &self.read {
            ReadState::Ok(r) => Some(r.map(self.layer)),
            _ => None,
        };
        let (events, mods) = ctx.input(|i| (i.events.clone(), i.modifiers));
        // The thread ends when idle (tab left open elsewhere); start it again.
        if self
            .watcher
            .as_ref()
            .is_some_and(|w| w.done() && !w.failed())
        {
            self.watcher = Some(nd75_protocol::input::Watcher::start());
        }
        let reports = self
            .watcher
            .as_ref()
            .filter(|w| w.reporting())
            .map(|w| w.held());
        // The two ISO keys have no key event; they are known by what they type.
        let now = std::time::Instant::now();
        for e in &events {
            if let egui::Event::Text(t) = e {
                for c in t.chars() {
                    let u = nd75_data::typing::usage_of_char(c, legends);
                    if let Some(u @ (0x32 | 0x64)) = u {
                        for s in crate::key_tester::slots_for(layout, map, u) {
                            self.pulses.insert(s, now);
                            self.seen.insert(s);
                        }
                    }
                }
            }
        }
        let gone: Vec<usize> = self
            .pulses
            .iter()
            .filter(|(_, t)| now.duration_since(**t) >= std::time::Duration::from_millis(250))
            .map(|(s, _)| *s)
            .collect();
        for s in gone {
            self.pulses.remove(&s);
            self.down.remove(&s);
        }
        for s in self.pulses.keys() {
            self.down.insert(*s);
        }
        if let Some(held) = reports {
            // The keyboard's own reports: exact keys, left and right, Caps, Win.
            let mut down: std::collections::HashSet<usize> = self.pulses.keys().copied().collect();
            for u in held {
                down.extend(crate::key_tester::slots_for(layout, map, u));
            }
            self.seen.extend(down.iter().copied());
            self.down = down;
            return;
        }
        for e in events {
            if let egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat: false,
                ..
            } = e
            {
                let Some(u) = crate::key_tester::usage_of(physical_key.unwrap_or(key)) else {
                    continue;
                };
                for s in crate::key_tester::slots_for(layout, map, u) {
                    if pressed {
                        self.down.insert(s);
                        self.seen.insert(s);
                    } else {
                        self.down.remove(&s);
                    }
                }
            }
        }
        // The OS reports modifiers as a state, not as key events, and not per side.
        let mut held = Vec::new();
        for (on, pair) in [
            (mods.shift, [0xe1, 0xe5]),
            (mods.ctrl, [0xe0, 0xe4]),
            (mods.alt, [0xe2, 0xe6]),
        ] {
            let slots: Vec<usize> = pair
                .iter()
                .flat_map(|u| crate::key_tester::slots_for(layout, map, *u))
                .collect();
            for s in slots {
                if on {
                    held.push(s);
                } else {
                    self.down.remove(&s);
                }
            }
        }
        for s in held {
            self.down.insert(s);
            self.seen.insert(s);
        }
    }

    fn details(&mut self, ui: &mut Ui, k: &PhysicalKey, legends: LegendSet) {
        let printed = printed_legend(k, legends);
        let read = match &self.read {
            ReadState::Ok(r) => Some(r),
            _ => None,
        };
        let mut close = false;
        let mut change = false;
        let mut open_run = false;
        let mut reset_key = false;
        let mut run_do = Do::Nothing;
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{}{}",
                        printed.label,
                        printed
                            .sublabel
                            .as_deref()
                            .map(|s| format!(" {s}"))
                            .unwrap_or_default()
                    ))
                    .font(semibold(17.0)),
                );
                ui.label(
                    RichText::new(format!(
                        "slot {} (page {}, position {})",
                        k.slot, k.page, k.page_number
                    ))
                    .color(MUTED)
                    .size(13.5),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::link(ui, "Close").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(6.0);
            egui::Grid::new("key-details")
                .num_columns(2)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    for (name, layer, built) in [
                        ("Base layer", Layer::Base, None),
                        ("Fn layer", Layer::Fn, fn_default(k.slot).map(|d| d.name)),
                    ] {
                        ui.label(RichText::new(name).color(MUTED));
                        match read.map(|r| (r.map(layer).get(k.slot).copied(), r.raw(layer))) {
                            None => {
                                ui.label(RichText::new("not read").color(theme::FAINT));
                            }
                            Some((b, raw)) => {
                                let bytes = hex(read_slot_bytes(raw, k.slot));
                                ui.horizontal(|ui| {
                                    match b {
                                        Some(b) if !is_unbound(&b) => {
                                            ui.label(binding_label(&b, legends));
                                        }
                                        _ => {
                                            let t = built
                                                .map(|n| format!("{n} (built in)"))
                                                .unwrap_or_else(|| "default".into());
                                            ui.label(RichText::new(t).color(TEXT_2));
                                        }
                                    }
                                    ui.label(RichText::new(bytes).monospace().color(theme::FAINT));
                                });
                            }
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(10.0);
            let disabled: Option<String> = if self.layer == Layer::Fn && is_fn_locked(k.slot) {
                Some(match fn_default(k.slot) {
                    Some(d) => format!(
                        "Fn + this key is {}, built into the keyboard and can't be changed. The base layer can.",
                        d.name
                    ),
                    None => "Built into the keyboard and can't be changed. The base layer can.".into(),
                })
            } else if read.is_none() {
                Some("Read from the keyboard first.".into())
            } else {
                let problems = read
                    .map(|r| raw_layer_problems(r.raw(self.layer)))
                    .unwrap_or_default();
                (!problems.is_empty()).then(|| {
                    format!(
                        "Changes are off: the layer read looks wrong ({}).",
                        problems.join("; ")
                    )
                })
            };
            match disabled {
                Some(t) => {
                    ui.label(RichText::new(t).color(MUTED));
                }
                None => {
                    let label =
                        format!("Change on {} layer", layer_name(self.layer).to_lowercase());
                    let off_stock = self.layer == Layer::Base
                        && read.is_some_and(|r| {
                            let now = read_slot_bytes(&r.raw_base, k.slot);
                            now != [0; 4] && now != default_bytes(&k.default_base)
                        });
                    ui.horizontal(|ui| {
                        if theme::primary(ui, &label, true).clicked() {
                            change = true;
                        }
                        if off_stock && theme::secondary(ui, "Reset to stock", true).clicked() {
                            reset_key = true;
                        }
                        if theme::secondary(ui, "Run on this PC", true).clicked() {
                            open_run = true;
                        }
                    });
                }
            }
            if let Some(r) = self.run.as_mut().filter(|r| r.slot == k.slot) {
                run_do = r.ui(ui);
            }
        });
        if open_run {
            let existing = self.bound_action(k.slot);
            self.run = Some(RunEdit::new(k.slot, existing.as_ref()));
        }
        match run_do {
            Do::Save => self.save_run(k.slot),
            Do::Export => self.export_run(),
            Do::Close => self.run = None,
            Do::Nothing => {}
        }
        if close {
            self.selected = None;
            self.run = None;
        }
        if change {
            self.run = None;
            self.open_picker(k.slot);
        }
        if reset_key {
            self.run = None;
            self.start_reset_key(k);
        }
    }

    /// The binding on the selected layer for a slot.
    fn binding_at(&self, slot: usize) -> Option<KeyBinding> {
        match &self.read {
            ReadState::Ok(r) => r.map(self.layer).get(slot).copied(),
            _ => None,
        }
    }

    /// The saved action for the F13..F24 code a slot sends now, if any.
    fn bound_action(&self, slot: usize) -> Option<actions::Action> {
        let b = self.binding_at(slot)?;
        if b.page != KeyPage::Keyboard || b.modifiers != 0 {
            return None;
        }
        actions::load().into_iter().find(|a| a.code == b.usage_low)
    }

    /// F13..F24 codes any key sends on either layer.
    fn codes_in_keymap(&self) -> Vec<u8> {
        match &self.read {
            ReadState::Ok(r) => r
                .base
                .iter()
                .chain(r.fn_layer.iter())
                .filter(|b| b.page == KeyPage::Keyboard && actions::CODES.contains(&b.usage_low))
                .map(|b| b.usage_low)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn save_run(&mut self, slot: usize) {
        let Some(edit) = self.run.as_ref() else {
            return;
        };
        let (kind, text) = (edit.kind, edit.text.clone());
        let list = actions::load();
        let have = self.bound_action(slot).map(|a| a.code);
        let code = have.or_else(|| {
            let mut used = self.codes_in_keymap();
            used.extend(list.iter().map(|a| a.code));
            actions::free_code(&used)
        });
        let note = match code {
            None => (false, "All of F13 to F24 are in use.".to_string()),
            Some(code) => {
                let list = actions::with_action(list, actions::Action::new(code, kind, &text));
                match actions::save(&list) {
                    Err(e) => (false, format!("Not saved: {e}")),
                    Ok(()) => {
                        let now = self.binding_at(slot);
                        let to = KeyBinding::key(code);
                        if now != Some(to) {
                            self.pending = Some(Pending::Change {
                                layer: self.layer,
                                slot,
                                to,
                            });
                            self.write = WriteStatus::Idle;
                            self.run = None;
                            self.selected = None;
                            return;
                        }
                        (true, format!("Saved. {} runs it.", actions::key_name(code)))
                    }
                }
            }
        };
        if let Some(r) = self.run.as_mut() {
            r.note = Some(note);
        }
    }

    fn export_run(&mut self) {
        let list = actions::load();
        let note = if list.is_empty() {
            (false, "No actions yet.".to_string())
        } else {
            match actions::export_binds(&list) {
                Ok((_, p)) => (true, format!("Saved to {}", p.display())),
                Err(e) => (false, format!("Not saved: {e}")),
            }
        };
        if let Some(r) = self.run.as_mut() {
            r.note = Some(note);
        }
    }

    fn picker_ui(&mut self, ctx: &egui::Context, layout: &LayoutDef, legends: LegendSet) {
        let Some(pk) = self.picker.as_mut() else {
            return;
        };
        let Some(k) = layout.keys.iter().find(|k| k.slot == pk.slot) else {
            self.picker = None;
            return;
        };
        if self.catalog.as_ref().is_none_or(|(l, _)| *l != legends) {
            self.catalog = Some((legends, build_catalog(legends)));
        }
        let macro_group = (!self.macros.is_empty()).then(|| CatalogGroup {
            name: "Macros",
            note: Some("Plays the macro as it was last written from the Macros tab."),
            entries: self
                .macros
                .iter()
                .enumerate()
                .map(|(i, (name, mode, count))| CatalogEntry {
                    id: format!("macro-{i}"),
                    label: if *mode == RunMode::PlayTimes {
                        format!("{name} ({}, {count} times)", mode.name().to_lowercase())
                    } else {
                        format!("{name} ({})", mode.name().to_lowercase())
                    },
                    binding: KeyBinding {
                        page: KeyPage::Macro,
                        usage_low: i as u8,
                        usage_high: *mode as u8,
                        modifiers: if *mode == RunMode::PlayTimes {
                            *count
                        } else {
                            0
                        },
                    },
                    combinable: false,
                    note: None,
                })
                .collect(),
        });
        let groups: Vec<&CatalogGroup> = self
            .catalog
            .as_ref()
            .unwrap()
            .1
            .iter()
            .chain(macro_group.as_ref())
            .collect();
        let tap_keys: Vec<(String, u8)> = {
            let mut v: Vec<(String, u8)> = Vec::new();
            for e in groups.iter().flat_map(|g| g.entries.iter()) {
                let b = e.binding;
                if b.page == KeyPage::Keyboard
                    && b.modifiers == 0
                    && b.usage_low != 0
                    && !(0xe0..=0xe7).contains(&b.usage_low)
                    && !v.iter().any(|(_, u)| *u == b.usage_low)
                {
                    v.push((e.label.clone(), b.usage_low));
                }
            }
            v
        };
        let current = match &self.read {
            ReadState::Ok(r) => r.map(self.layer).get(k.slot).copied(),
            _ => None,
        };
        let printed = printed_legend(k, legends);
        let screen = ctx.content_rect();
        let width = 600.0_f32.min(screen.width() - 40.0);

        let mut picked: Option<KeyBinding> = None;
        let mut close = false;
        let id = egui::Id::new("key-picker");
        let modal = egui::Modal::new(id)
            .area(
                egui::Modal::default_area(id)
                    .anchor(Align2::RIGHT_TOP, Vec2::ZERO)
                    .default_size(Vec2::new(width, screen.height())),
            )
            .frame(
                egui::Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, theme::LINE))
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .backdrop_color(egui::Color32::from_black_alpha(60))
            .show(ctx, |ui| {
                ui.set_width(width - 48.0);
                ui.set_height(screen.height() - 40.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Change {}", printed.label)).font(semibold(22.0)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::link(ui, "Close").clicked() {
                            close = true;
                        }
                    });
                });
                let now = match current {
                    Some(b) if !is_unbound(&b) => format!("sends {}", binding_label(&b, legends)),
                    _ => "does its default".into(),
                };
                ui.label(
                    RichText::new(format!(
                        "{} layer, slot {}. Right now it {now}.",
                        layer_name(self.layer),
                        k.slot
                    ))
                    .color(TEXT_2),
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Hold with").color(MUTED));
                    for (name, bit) in COMBO_MODIFIERS {
                        let mut on = pk.mods & bit != 0;
                        if ui.checkbox(&mut on, name).changed() {
                            pk.mods ^= bit;
                        }
                    }
                });
                ui.add_space(4.0);
                let r = ui.add(
                    egui::TextEdit::singleline(&mut pk.search)
                        .hint_text("Search: esc, vol, play, F13")
                        .desired_width(f32::INFINITY),
                );
                // Ask until it sticks: the first frame of a modal can lose it.
                if pk.focus {
                    if r.has_focus() {
                        pk.focus = false;
                    } else {
                        r.request_focus();
                        ui.ctx().request_repaint();
                    }
                }
                ui.add_space(4.0);
                egui::CollapsingHeader::new(
                    RichText::new("Three taps (experimental)").color(MUTED),
                )
                .id_salt("tap-seq")
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "Taps up to three keys in a row. Untested on hardware; undo if it misbehaves.",
                        )
                        .color(theme::FAINT)
                        .size(13.0),
                    );
                    ui.horizontal(|ui| {
                        for (i, tap) in pk.taps.iter_mut().enumerate() {
                            let shown = tap_keys
                                .iter()
                                .find(|(_, u)| u == tap)
                                .map_or("none", |(l, _)| l.as_str());
                            egui::ComboBox::from_id_salt(("tap", i))
                                .selected_text(shown)
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(tap, 0, "none");
                                    for (l, u) in &tap_keys {
                                        ui.selectable_value(tap, *u, l);
                                    }
                                });
                        }
                        let any = pk.taps.iter().any(|u| *u != 0);
                        if ui
                            .add_enabled(any, egui::Button::new("Use these taps"))
                            .clicked()
                        {
                            picked = Some(KeyBinding {
                                page: KeyPage::TapSequence,
                                usage_low: pk.taps[0],
                                usage_high: pk.taps[1],
                                modifiers: pk.taps[2],
                            });
                        }
                    });
                });
                ui.add_space(8.0);
                let mods = pk.mods;
                let shown: Vec<(&CatalogGroup, Vec<&CatalogEntry>)> = groups
                    .into_iter()
                    .map(|g| {
                        let es = g
                            .entries
                            .iter()
                            .filter(|e| mods == 0 || e.combinable)
                            .filter(|e| entry_matches(e, &pk.search))
                            .collect::<Vec<_>>();
                        (g, es)
                    })
                    .filter(|(_, es)| !es.is_empty())
                    .collect();
                let total: usize = shown.iter().map(|(_, es)| es.len()).sum();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && total == 1 {
                    picked = Some(with_modifiers(shown[0].1[0], mods));
                }
                let mod_prefix: String = COMBO_MODIFIERS
                    .iter()
                    .filter(|(_, b)| mods & b != 0)
                    .map(|(n, _)| format!("{n}+"))
                    .collect();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (g, entries) in shown {
                            ui.add_space(6.0);
                            ui.label(RichText::new(g.name).font(medium(14.0)).color(MUTED));
                            if let Some(n) = g.note {
                                ui.label(RichText::new(n).color(theme::FAINT).size(13.0));
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                for e in entries {
                                    let label = format!("{mod_prefix}{}", e.label);
                                    let b = with_modifiers(e, mods);
                                    let is_now = current == Some(b);
                                    let btn = egui::Button::new(RichText::new(label).size(14.0))
                                        .min_size(Vec2::new(44.0, 30.0))
                                        .fill(if is_now {
                                            egui::Color32::from_rgb(0xf6, 0xd8, 0xc6)
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        });
                                    let mut r = ui.add(btn);
                                    if let Some(n) = &e.note {
                                        r = r.on_hover_text(n);
                                    }
                                    if r.clicked() {
                                        picked = Some(b);
                                    }
                                }
                            });
                        }
                        if total == 0 {
                            ui.label(RichText::new("Nothing matches.").color(MUTED));
                        }
                    });
            });
        if modal.should_close() {
            close = true;
        }
        if let Some(to) = picked {
            self.pending = Some(Pending::Change {
                layer: self.layer,
                slot: k.slot,
                to,
            });
            self.write = WriteStatus::Idle;
            close = true;
        }
        if close {
            self.picker = None;
            self.selected = None;
        }
    }

    fn confirm_ui(
        &mut self,
        ctx: &egui::Context,
        layout: &LayoutDef,
        legends: LegendSet,
        send: &dyn Fn(Cmd),
    ) {
        let Some(p) = self.pending.clone() else {
            return;
        };
        let ReadState::Ok(read) = &self.read else {
            self.pending = None;
            return;
        };
        let key = p
            .slot()
            .and_then(|s| layout.keys.iter().find(|k| k.slot == s));
        if p.slot().is_some() && key.is_none() {
            self.pending = None;
            return;
        }
        let busy = matches!(self.write, WriteStatus::Busy(_));
        let from = key.map(|k| read_slot_bytes(read.raw(p.layer()), k.slot));
        let expect = Box::new(*read.raw(p.layer()));
        // What a Load changes on the layer being written: key, now, new.
        let load_rows: Vec<(String, String, String)> = match &p {
            Pending::Load { layer, target, .. } => {
                let now = read.raw(*layer);
                changed_slots(now, target)
                    .into_iter()
                    .map(|s| {
                        let name = layout
                            .keys
                            .iter()
                            .find(|k| k.slot == s)
                            .map(|k| printed_legend(k, legends).label)
                            .unwrap_or_else(|| format!("slot {s}"));
                        let show = |l: &Layer9| {
                            binding_label(
                                &nd75_protocol::keymap::decode_binding(read_slot_bytes(l, s)),
                                legends,
                            )
                        };
                        (name, show(now), show(target))
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let mut confirm = false;
        let mut cancel = false;
        let mut save = false;
        egui::Modal::new(egui::Id::new("confirm-change"))
            .frame(theme::card_frame().inner_margin(egui::Margin::same(26)))
            .show(ctx, |ui| {
                ui.set_width(520.0);
                let title = match &p {
                    Pending::Change { .. } => "Change this key?",
                    Pending::Undo { .. } => "Undo the last change?",
                    Pending::Reset { patches } if patches.len() == 1 => "Reset this key?",
                    Pending::Reset { .. } => "Reset the base layer?",
                    Pending::Swap { .. } => "Swap these keys?",
                    Pending::Rebind { .. } => "Update the macro keys?",
                    Pending::Load { official: true, .. } => "Import this profile?",
                    Pending::Load { .. } => "Load this config?",
                };
                ui.label(RichText::new(title).font(semibold(20.0)));
                if let Some(k) = key {
                    ui.label(
                        RichText::new(format!(
                            "{} on the {} layer (slot {}, page {}, position {})",
                            printed_legend(k, legends).label,
                            layer_name(p.layer()).to_lowercase(),
                            k.slot,
                            k.page,
                            k.page_number
                        ))
                        .color(TEXT_2),
                    );
                }
                ui.add_space(12.0);
                if let Pending::Load { file, layer, changed, next, skipped, .. } = &p {
                    ui.label(RichText::new(file).color(TEXT_2));
                    ui.add_space(6.0);
                    let keys = |n: usize| format!("{n} key{}", if n == 1 { "" } else { "s" });
                    let mut lines = vec![format!("{} layer: {} change.", layer_name(*layer), keys(*changed))];
                    if let Some((_, n)) = next {
                        lines.push(format!("Fn layer: {} change, written right after.", keys(*n)));
                    }
                    if busy && next.is_none() && *layer == Layer::Fn {
                        lines.push("Base layer written.".into());
                    }
                    for l in lines {
                        ui.label(l);
                    }
                    if !load_rows.is_empty() {
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                            egui::Grid::new("load-diff").num_columns(3).spacing([20.0, 5.0]).show(ui, |ui| {
                                ui.label(RichText::new("Key").color(MUTED));
                                ui.label(RichText::new("Now").color(MUTED));
                                ui.label(RichText::new("New").color(MUTED));
                                ui.end_row();
                                for (k, a, b) in &load_rows {
                                    ui.label(k);
                                    ui.label(a);
                                    ui.label(b);
                                    ui.end_row();
                                }
                            });
                        });
                    }
                    if !skipped.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Left as they are:").color(MUTED));
                        egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                            for t in skipped {
                                ui.label(RichText::new(t).size(13.5));
                            }
                        });
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("No undo. Save the current config first.").color(MUTED).size(13.5));
                } else if let Some(patches) = match &p {
                    Pending::Reset { patches }
                    | Pending::Swap { patches, .. }
                    | Pending::Rebind { patches, .. } => Some(patches),
                    _ => None,
                } {
                    let text = if matches!(p, Pending::Rebind { .. }) {
                        format!(
                            "These keys play their macro with the run mode set in the Macros tab. {} layer.",
                            layer_name(p.layer())
                        )
                    } else if matches!(p, Pending::Swap { .. }) {
                        format!(
                            "These two keys trade places on the {} layer.",
                            layer_name(p.layer()).to_lowercase()
                        )
                    } else {
                        format!(
                            "{} key{} on the base layer {} back to stock. The Fn layer isn't touched.",
                            patches.len(),
                            if patches.len() == 1 { "" } else { "s" },
                            if patches.len() == 1 { "goes" } else { "go" }
                        )
                    };
                    ui.label(RichText::new(text).color(TEXT_2));
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                        egui::Grid::new("reset-grid").num_columns(3).spacing([20.0, 5.0]).show(ui, |ui| {
                            ui.label(RichText::new("Key").color(MUTED));
                            ui.label(RichText::new("Now").color(MUTED));
                            ui.label(RichText::new("New").color(MUTED));
                            ui.end_row();
                            for (slot, old, new) in patches {
                                let name = layout
                                    .keys
                                    .iter()
                                    .find(|k| k.slot == *slot)
                                    .map(|k| printed_legend(k, legends).label)
                                    .unwrap_or_else(|| format!("slot {slot}"));
                                ui.label(name);
                                ui.label(RichText::new(hex(*old)).monospace());
                                ui.label(RichText::new(hex(*new)).monospace());
                                ui.end_row();
                            }
                        });
                    });
                } else {
                    egui::Grid::new("confirm-grid").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                        if let Some(from) = from {
                            ui.label(RichText::new("Now").color(MUTED));
                            ui.label(RichText::new(hex(from)).monospace());
                            ui.end_row();
                        }
                        ui.label(RichText::new("New").color(MUTED));
                        match &p {
                            Pending::Change { to, .. } => {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(hex(encode_binding(to))).monospace());
                                    ui.add_space(8.0);
                                    ui.label(RichText::new(binding_label(to, legends)).font(medium(15.0)));
                                });
                            }
                            _ => {
                                ui.label("the whole layer as it was before your last change");
                            }
                        }
                        ui.end_row();
                    });
                }
                ui.add_space(12.0);
                let how = match p {
                    Pending::Change { .. } => "Only these 4 bytes change.",
                    _ => "",
                };
                if !how.is_empty() {
                    ui.label(RichText::new(how).color(MUTED).size(13.5));
                }
                match &self.write {
                    WriteStatus::Busy(step) => {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(format!("{step}…")).color(MUTED));
                        });
                    }
                    WriteStatus::Error(e) => {
                        ui.add_space(6.0);
                        theme::note(ui, false, e);
                    }
                    _ => {}
                }
                if let Some((ok, t)) = &self.config_note {
                    ui.add_space(4.0);
                    theme::note(ui, *ok, t);
                }
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if theme::primary(ui, "Write to keyboard", !busy).clicked() {
                        confirm = true;
                    }
                    if theme::secondary(ui, "Save config first", !busy).clicked() {
                        save = true;
                    }
                    if !busy && theme::link(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if save {
            self.save_config();
        }
        if cancel {
            self.pending = None;
            self.write = WriteStatus::Idle;
        }
        if confirm {
            if let ReadState::Ok(r) = &self.read {
                if let Err(e) = crate::config_file::auto_backup(&r.raw_base, &r.raw_fn) {
                    self.write =
                        WriteStatus::Error(format!("Not writing: couldn't back up first ({e})."));
                    return;
                }
            }
            self.write = WriteStatus::Busy("Starting");
            let layer = p.layer();
            let change = match p {
                Pending::Change { slot, to, .. } => Change::Slot {
                    slot,
                    bytes: encode_binding(&to),
                },
                Pending::Undo { before, .. } => Change::Restore(before),
                Pending::Load { target, .. } => Change::Restore(target),
                Pending::Reset { patches }
                | Pending::Swap { patches, .. }
                | Pending::Rebind { patches, .. } => {
                    Change::Slots(patches.into_iter().map(|(s, _, new)| (s, new)).collect())
                }
            };
            send(Cmd::Write {
                source: Source::Keymap,
                layer,
                expect,
                change,
            });
        }
    }
}

/// The bytes the official tool stores for a key's default: modifiers as a
/// modifier mask, everything else as a plain key.
fn default_bytes(b: &KeyBinding) -> [u8; 4] {
    if b.page == KeyPage::Keyboard && (0xe0..=0xe7).contains(&b.usage_low) && b.modifiers == 0 {
        return [0x02, 1 << (b.usage_low - 0xe0), 0, 0];
    }
    encode_binding(b)
}

/// (slot, bytes now, bytes after).
type Patch = (usize, [u8; 4], [u8; 4]);

/// Merge one layer of an official profile into what the keyboard has now.
/// Only keys on this board that can be changed are taken, and only when
/// their bytes are a kind this app knows (empty, keyboard, consumer, mouse
/// button or wheel, macro). Everything else stays as it is on the keyboard.
/// Returns the new layer and a line for each key left alone.
fn official_target(
    layout: &LayoutDef,
    layer: Layer,
    now: &Layer9,
    profile: &Layer9,
) -> (Layer9, Vec<String>) {
    let lname = layer_name(layer);
    let mut out = *now;
    let mut skipped = Vec::new();
    let mut taken = std::collections::HashSet::new();
    for k in &layout.keys {
        // Importing a file never touches the Fn key (the official file stores
        // it differently) or the built-in Fn-layer keys.
        if k.slot == FN_SLOT || !KeymapTab::can_swap(layer, k.slot) {
            continue;
        }
        taken.insert(k.slot);
        let b = read_slot_bytes(profile, k.slot);
        let known = match b[0] {
            0 => b == [0; 4],
            1 => b[1] == 1 || b[1] == nd75_protocol::keycodes::MOUSE_WHEEL,
            2 | 3 | 6 => true,
            _ => false,
        };
        if known {
            out = patch_slot(&out, k.slot, b);
        } else {
            skipped.push(format!(
                "{lname}: {} ({}), kind {:02X} unknown",
                k.label,
                hex(b),
                b[0]
            ));
        }
    }
    // Entries for keys this board doesn't have, or that can't be changed.
    let other = (0..143)
        .filter(|s| !taken.contains(s))
        .filter(|s| read_slot_bytes(profile, *s) != read_slot_bytes(now, *s))
        .filter(|s| read_slot_bytes(profile, *s) != [0; 4])
        .count();
    if other > 0 {
        skipped.push(format!(
            "{lname}: {other} entr{} for keys that can't be changed here",
            if other == 1 { "y" } else { "ies" }
        ));
    }
    (out, skipped)
}

/// What a swap writes: [(slot, now, new); 2]. On the base layer an empty slot
/// (firmware default) counts as the key's stock binding, and a key that ends
/// up with its own stock binding goes back to 00 00 00 00 like the official
/// tool stores it. None when both keys already do the same thing.
fn swap_patches(
    layout: &LayoutDef,
    layer: Layer,
    raw: &Layer9,
    a: usize,
    b: usize,
) -> Option<Vec<Patch>> {
    let key = |slot| layout.keys.iter().find(|k| k.slot == slot);
    let (ka, kb) = (key(a)?, key(b)?);
    if a == b {
        return None;
    }
    let (now_a, now_b) = (read_slot_bytes(raw, a), read_slot_bytes(raw, b));
    let effective = |k: &PhysicalKey, now: [u8; 4]| {
        if layer == Layer::Base && now == [0; 4] {
            default_bytes(&k.default_base)
        } else {
            now
        }
    };
    let (ea, eb) = (effective(ka, now_a), effective(kb, now_b));
    if ea == eb {
        return None;
    }
    let settle = |k: &PhysicalKey, bytes: [u8; 4]| {
        if layer == Layer::Base && bytes == default_bytes(&k.default_base) {
            [0; 4]
        } else {
            bytes
        }
    };
    Some(vec![(a, now_a, settle(ka, eb)), (b, now_b, settle(kb, ea))])
}

/// Base-layer keys that differ from stock: (slot, now, stock). The Fn key is
/// skipped, and so is 00 00 00 00, which is how the official tool stores an
/// untouched key (the firmware default), so it's already reset.
fn reset_patches(layout: &LayoutDef, raw: &Layer9) -> Vec<(usize, [u8; 4], [u8; 4])> {
    layout
        .keys
        .iter()
        .filter_map(|k| {
            let old = read_slot_bytes(raw, k.slot);
            let new = default_bytes(&k.default_base);
            (old != new && old != [0; 4]).then_some((k.slot, old, new))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_data::layout::{layout, Variant};
    use nd75_protocol::fake::default_base_layer;
    use nd75_protocol::keymap::patch_slot;

    fn slot_of(l: &LayoutDef, label: &str) -> usize {
        l.keys.iter().find(|k| k.label == label).unwrap().slot
    }

    #[test]
    fn official_import_takes_known_keys_and_lists_the_rest() {
        let l = layout(Variant::Iso);
        let (a, b, c) = (slot_of(&l, "A"), slot_of(&l, "B"), slot_of(&l, "C"));
        let now = default_base_layer();
        let mut prof = default_base_layer();
        prof = patch_slot(&prof, a, [2, 0, 0x68, 0]); // F13
        prof = patch_slot(&prof, b, [9, 1, 2, 3]); // a kind we don't know
        prof = patch_slot(&prof, c, [1, 3, 0xff, 0]); // scroll up
        prof = patch_slot(&prof, FN_SLOT, [2, 0, 0x04, 0]); // never taken
        let (out, skipped) = official_target(&l, Layer::Base, &now, &prof);
        assert_eq!(read_slot_bytes(&out, a), [2, 0, 0x68, 0]);
        assert_eq!(read_slot_bytes(&out, c), [1, 3, 0xff, 0]);
        assert_eq!(read_slot_bytes(&out, b), read_slot_bytes(&now, b));
        assert_eq!(
            read_slot_bytes(&out, FN_SLOT),
            read_slot_bytes(&now, FN_SLOT)
        );
        assert_eq!(changed_slots(&now, &out), vec![a.min(c), a.max(c)]);
        assert_eq!(skipped.len(), 2, "{skipped:?}");
        assert!(skipped[0].contains("B (09 01 02 03)"));
        assert!(skipped[1].contains("1 entry"));
    }

    #[test]
    fn official_import_of_the_keyboards_own_layers_changes_nothing() {
        use nd75_protocol::fake::default_fn_layer;
        for v in [Variant::Ansi, Variant::Iso] {
            let l = layout(v);
            let (b, f) = (default_base_layer(), default_fn_layer());
            let (ob, sb) = official_target(&l, Layer::Base, &b, &b);
            let (of, sf) = official_target(&l, Layer::Fn, &f, &f);
            assert_eq!((ob, of), (b, f));
            assert!(sb.is_empty() && sf.is_empty());
        }
    }

    #[test]
    fn official_import_leaves_locked_fn_keys_alone() {
        use nd75_protocol::fake::default_fn_layer;
        let l = layout(Variant::Iso);
        let locked = l.keys.iter().find(|k| is_fn_locked(k.slot)).unwrap().slot;
        let now = default_fn_layer();
        let prof = patch_slot(&now, locked, [2, 0, 0x68, 0]);
        let (out, skipped) = official_target(&l, Layer::Fn, &now, &prof);
        assert_eq!(out, now);
        assert_eq!(skipped.len(), 1);
    }

    fn apply(raw: &Layer9, patches: &[(usize, [u8; 4], [u8; 4])]) -> Layer9 {
        patches
            .iter()
            .fold(*raw, |acc, (s, _, new)| patch_slot(&acc, *s, *new))
    }

    #[test]
    fn swap_trades_two_slots_and_touches_nothing_else() {
        for v in [Variant::Ansi, Variant::Iso] {
            let l = layout(v);
            let (a, b) = (slot_of(&l, "A"), slot_of(&l, "B"));
            let raw = default_base_layer();
            let (na, nb) = (read_slot_bytes(&raw, a), read_slot_bytes(&raw, b));
            let p = swap_patches(&l, Layer::Base, &raw, a, b).unwrap();
            assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![a, b]);
            let after = apply(&raw, &p);
            assert_eq!(read_slot_bytes(&after, a), nb);
            assert_eq!(read_slot_bytes(&after, b), na);
            assert_eq!(changed_slots(&raw, &after), vec![a.min(b), a.max(b)]);
            // Swapping again puts both back to stock, stored as empty.
            let p2 = swap_patches(&l, Layer::Base, &after, a, b).unwrap();
            assert!(p2.iter().all(|x| x.2 == [0; 4]));
        }
    }

    #[test]
    fn swap_treats_empty_slots_as_stock_and_settles_back_to_empty() {
        let l = layout(Variant::Iso);
        let (a, b) = (slot_of(&l, "A"), slot_of(&l, "B"));
        let raw = patch_slot(&patch_slot(&default_base_layer(), a, [0; 4]), b, [0; 4]);
        let p = swap_patches(&l, Layer::Base, &raw, a, b).unwrap();
        assert_eq!(p[0].2, [2, 0, 0x05, 0]); // A now sends B
        assert_eq!(p[1].2, [2, 0, 0x04, 0]);
        // A empty, B remapped to A's stock: the swap leaves A as B was and B empty.
        let raw = patch_slot(
            &patch_slot(&default_base_layer(), a, [0; 4]),
            b,
            [2, 0, 0x04, 0],
        );
        assert!(swap_patches(&l, Layer::Base, &raw, a, b).is_none());
        let raw = patch_slot(&default_base_layer(), b, [2, 0, 0x68, 0]);
        let p = swap_patches(&l, Layer::Base, &raw, a, b).unwrap();
        assert_eq!(p[0].2, [2, 0, 0x68, 0]);
        assert_eq!(p[1].2, [2, 0, 0x04, 0]);
    }

    #[test]
    fn swap_on_the_fn_layer_swaps_raw_bytes() {
        let l = layout(Variant::Ansi);
        let (a, b) = (slot_of(&l, "A"), slot_of(&l, "B"));
        let raw = patch_slot(&nd75_protocol::fake::default_fn_layer(), a, [3, 0xe9, 0, 0]);
        let p = swap_patches(&l, Layer::Fn, &raw, a, b).unwrap();
        let after = apply(&raw, &p);
        assert_eq!(read_slot_bytes(&after, b), [3, 0xe9, 0, 0]);
        assert_eq!(read_slot_bytes(&after, a), read_slot_bytes(&raw, b));
    }

    #[test]
    fn swap_refuses_same_and_unknown_slots_but_allows_fn() {
        let l = layout(Variant::Iso);
        let a = slot_of(&l, "A");
        let raw = default_base_layer();
        assert!(swap_patches(&l, Layer::Base, &raw, a, FN_SLOT).is_some());
        assert!(swap_patches(&l, Layer::Base, &raw, a, a).is_none());
        assert!(swap_patches(&l, Layer::Base, &raw, a, 143).is_none());
        assert!(KeymapTab::can_swap(Layer::Base, FN_SLOT));
        let bt1 = (0..143).find(|s| is_fn_locked(*s)).unwrap();
        assert!(!KeymapTab::can_swap(Layer::Fn, bt1));
        assert!(KeymapTab::can_swap(Layer::Base, bt1));
    }

    #[test]
    fn reset_leaves_firmware_default_slots_alone() {
        let l = layout(Variant::Iso);
        let a = slot_of(&l, "A");
        let b = slot_of(&l, "B");
        let mut raw = patch_slot(&default_base_layer(), a, [0; 4]);
        raw = patch_slot(&raw, b, [2, 0, 0x68, 0]);
        let p = reset_patches(&l, &raw);
        assert_eq!(p.iter().map(|p| p.0).collect::<Vec<_>>(), vec![b]);
    }

    #[test]
    fn reset_lists_only_differing_slots_including_fn() {
        for v in [Variant::Ansi, Variant::Iso] {
            let l = layout(v);
            let ins = slot_of(&l, "INS");
            let dirty = patch_slot(
                &patch_slot(&default_base_layer(), ins, [3, 0, 0xe2, 0]),
                FN_SLOT,
                [1, 2, 3, 4],
            );
            let p = reset_patches(&l, &dirty);
            assert!(p.iter().any(|c| c.0 == FN_SLOT));
            assert!(p.iter().any(|c| c.0 == ins));
            let mut fixed = dirty;
            for c in &p {
                fixed = patch_slot(&fixed, c.0, c.2);
            }
            assert!(reset_patches(&l, &fixed).is_empty());
        }
    }

    #[test]
    fn reset_of_a_default_layer_is_empty() {
        for v in [Variant::Ansi, Variant::Iso] {
            assert!(reset_patches(&layout(v), &default_base_layer()).is_empty());
        }
    }

    #[test]
    fn v103_stock_iso_layer_needs_no_reset() {
        use nd75_protocol::{fake::FakeNd75, Layer, Nd75Device};
        let (c, sc, _st) = FakeNd75::with_version(13);
        let mut d = Nd75Device::new(c, Some(sc));
        d.firmware_version().unwrap();
        let raw = d.read_keymap_raw(Layer::Base).unwrap();
        assert!(reset_patches(&layout(Variant::Iso), &raw).is_empty());
        let moved = patch_slot(&raw, 108, [2, 0, 0x1d, 0]);
        let p = reset_patches(&layout(Variant::Iso), &moved);
        assert_eq!(p.iter().map(|c| c.0).collect::<Vec<_>>(), vec![108]);
    }
}
