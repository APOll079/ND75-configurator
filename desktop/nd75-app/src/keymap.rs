//! Keymap tab. Port of `KeymapView.tsx` + `IsoRemap.tsx`: click a key to pick
//! what it does; it is written at once, read back, and can be undone.

use crate::actions;
use crate::keyboard::Keyboard;
use crate::macros::rekey;
use crate::run_editor::{Do, RunEdit};
use crate::theme::{self, semibold, MUTED, TEXT_2};
use crate::worker::{Change, Cmd, Source, Written};
use eframe::egui::{self, Align2, RichText, ScrollArea, Ui, Vec2};
use nd75_data::catalog::{
    build_catalog, entry_matches, with_modifiers, CatalogEntry, CatalogGroup, COMBO_MODIFIERS,
};
use nd75_data::fn_defaults::{fn_default, fn_media, is_fn_locked};
use nd75_data::labels::{binding_label, is_unbound};
use nd75_data::layout::{LayoutDef, PhysicalKey, FN_SLOT};
use nd75_data::legends::{printed_legend, LegendSet};
use nd75_protocol::keymap::{
    changed_slots, decode_keymap, encode_binding, patch_slot, raw_layer_problems, read_slot_bytes,
    stock_layer, Layer9,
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

fn is_damaged(r: &Read) -> bool {
    [Layer::Base, Layer::Fn]
        .iter()
        .any(|l| !raw_layer_problems(r.raw(*l)).is_empty())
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
        to: [u8; 4],
    },
    Undo {
        layer: Layer,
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
    /// Stock keys over a damaged layer.
    Repair {
        layer: Layer,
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
            | Self::Repair { layer }
            | Self::Rebind { layer, .. } => *layer,
            Self::Reset { .. } => Layer::Base,
            Self::Load { layer, .. } => *layer,
        }
    }
    /// Asks before it writes. One key, a swap and an undo don't.
    fn asks(&self) -> bool {
        matches!(
            self,
            Self::Reset { .. } | Self::Repair { .. } | Self::Rebind { .. } | Self::Load { .. }
        )
    }
    /// Puts a whole layer on the keyboard, so it may replace a damaged one.
    fn replaces_layer(&self) -> bool {
        matches!(
            self,
            Self::Undo { .. } | Self::Repair { .. } | Self::Load { .. }
        )
    }
}

enum WriteStatus {
    Idle,
    Busy(&'static str),
    Error(String),
}

/// The last change written, shown above the board until the next one.
struct Done {
    lines: Vec<Line>,
    layer: Layer,
    before: Box<Layer9>,
    after: Box<Layer9>,
    can_undo: bool,
}

/// What happened, and for one key its bytes before and after.
struct Line {
    text: String,
    bytes: Option<([u8; 4], [u8; 4])>,
}

/// A macro from the Macros tab, offered in the picker.
pub struct MacroChoice {
    pub name: String,
    pub mode: RunMode,
    pub count: u8,
    /// The keyboard holds it under its number in this list.
    pub written: bool,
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
    done: Option<Done>,
    /// Open the picker for this slot once the read finishes.
    open_after_read: Option<usize>,
    /// The newest good backup, looked up when a read finds damage.
    backup: Option<std::path::PathBuf>,
    catalog: Option<(LegendSet, Vec<CatalogGroup>)>,
    /// Macros from the Macros tab, offered in the picker.
    pub macros: Vec<MacroChoice>,
    /// Keys a macro write that didn't finish left cleared.
    pub waiting: usize,
    /// A macro was picked that isn't on the keyboard: ask to write it first.
    ask_macro: Option<rekey::Bind>,
    /// Asked for: write the macros and give this key one of them.
    pub macro_bind: Option<rekey::Bind>,
    config_note: Option<(bool, String)>,
    /// A file dialog for Load config, running on its own thread.
    file_rx: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    /// A write failed: read the keyboard on the next frame.
    read_after_error: bool,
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
    /// The keyboard shown is the emulated or pretend one.
    pub emulated: bool,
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
            done: None,
            open_after_read: None,
            backup: None,
            catalog: None,
            macros: Vec::new(),
            waiting: 0,
            ask_macro: None,
            macro_bind: None,
            config_note: None,
            file_rx: None,
            read_after_error: false,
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
            emulated: false,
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
                let read = Read::new(b, f);
                // Undo puts a whole layer back, so only while nothing else
                // has changed it.
                self.done = self.done.take().filter(|d| *read.raw(d.layer) == *d.after);
                self.backup = is_damaged(&read)
                    .then(crate::config_file::last_backup)
                    .flatten();
                self.read = ReadState::Ok(read);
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
        if std::mem::take(&mut self.load_next) {
            if let Some(p) = self.pending.take() {
                self.send_write(p, send);
            }
        }
        if std::mem::take(&mut self.read_after_error) {
            self.start_read(send);
        }
    }

    /// Backs the keymap up and writes. The result comes to `on_written`.
    fn start_write(&mut self, p: Pending, send: &dyn Fn(Cmd)) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        self.pending = None;
        self.config_note = None;
        let problems = raw_layer_problems(r.raw(p.layer()));
        let damaged = is_damaged(r);
        if !problems.is_empty() && !p.replaces_layer() {
            self.write = WriteStatus::Error(format!(
                "Changes are off: the layer read looks wrong ({}).",
                problems.join("; ")
            ));
        // A damaged layer is not worth keeping, and would push out good copies.
        } else if let Some(Err(e)) =
            (!damaged).then(|| crate::config_file::auto_backup(&r.raw_base, &r.raw_fn))
        {
            self.write = WriteStatus::Error(format!("Not writing: couldn't back up first ({e})."));
        } else {
            self.send_write(p, send);
        }
    }

    fn send_write(&mut self, p: Pending, send: &dyn Fn(Cmd)) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        let layer = p.layer();
        let change = match &p {
            Pending::Change { slot, to, .. } => Change::Slot {
                slot: *slot,
                bytes: *to,
            },
            Pending::Undo { before, .. } => Change::Restore(before.clone()),
            Pending::Load { target, .. } => Change::Restore(target.clone()),
            Pending::Repair { .. } => Change::Restore(Box::new(stock_layer())),
            Pending::Reset { patches }
            | Pending::Swap { patches, .. }
            | Pending::Rebind { patches, .. } => {
                Change::Slots(patches.iter().map(|(s, _, new)| (*s, *new)).collect())
            }
        };
        self.write = WriteStatus::Busy("Starting");
        send(Cmd::Write {
            source: Source::Keymap,
            layer,
            expect: Box::new(*r.raw(layer)),
            change,
        });
        self.pending = Some(p);
    }

    /// Writes one key, unless it already is that.
    fn change_key(&mut self, slot: usize, to: [u8; 4], send: &dyn Fn(Cmd)) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        if self.busy() || read_slot_bytes(r.raw(self.layer), slot) == to {
            return;
        }
        let layer = self.layer;
        self.start_write(Pending::Change { layer, slot, to }, send);
    }

    /// An error goes when something else is done; the last change stays.
    fn clear_error(&mut self) {
        if matches!(self.write, WriteStatus::Error(_)) {
            self.write = WriteStatus::Idle;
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
        let Some(p) = self.pending.take() else {
            return;
        };
        let w = match r {
            Err(e) => {
                self.write = WriteStatus::Error(e);
                // Show the keys as they are on the keyboard now.
                self.read_after_error = true;
                return;
            }
            Ok(w) => w,
        };
        let mismatch = changed_slots(&w.target, &w.after);
        if let ReadState::Ok(read) = &mut self.read {
            read.set(w.layer, w.after.clone());
        }
        let wrong: Vec<String> = mismatch
            .iter()
            .map(|s| self.key_name(layout, legends, *s))
            .collect();
        let load = matches!(p, Pending::Load { .. });
        if wrong.is_empty() {
            if let Pending::Load {
                file,
                next: Some((target, changed)),
                skipped,
                official,
                ..
            } = p
            {
                self.pending = Some(Pending::Load {
                    file,
                    layer: Layer::Fn,
                    target,
                    changed,
                    next: None,
                    skipped,
                    official,
                });
                self.load_next = true;
                return;
            }
        }
        self.write = if wrong.is_empty() {
            WriteStatus::Idle
        } else {
            WriteStatus::Error(format!(
                "{} read back differently. Showing what the keyboard has.",
                wrong.join(", ")
            ))
        };
        let changed = changed_slots(&w.before, &w.after);
        let say = |text: String| vec![Line { text, bytes: None }];
        let lines = match &p {
            Pending::Load { file, .. } if wrong.is_empty() => say(format!("Loaded {file}.")),
            Pending::Rebind { layer, patches } => say(format!(
                "{} layer: {} macro key{} updated.",
                layer_name(*layer),
                patches.len(),
                if patches.len() == 1 { "" } else { "s" }
            )),
            _ if changed.len() <= 2 => {
                self.key_lines(layout, legends, w.layer, &w.before, &w.after)
            }
            Pending::Undo { layer, .. } => say(format!("{} layer restored.", layer_name(*layer))),
            Pending::Reset { .. } => say(format!(
                "Base layer reset: {} keys back to stock.",
                changed.len()
            )),
            Pending::Repair { layer } => say(format!(
                "{} layer reset to the stock keys.",
                layer_name(*layer)
            )),
            _ => say(format!("{} keys changed.", changed.len())),
        };
        // Undo would put a damaged layer back.
        let was_good = raw_layer_problems(&w.before[..]).is_empty();
        self.done = Some(Done {
            lines,
            layer: w.layer,
            before: w.before,
            after: w.after,
            can_undo: !load
                && !changed.is_empty()
                && !matches!(p, Pending::Undo { .. } | Pending::Repair { .. })
                && was_good,
        });
    }

    /// "Q is now W" with the bytes, for every key that differs.
    fn key_lines(
        &self,
        layout: &LayoutDef,
        legends: LegendSet,
        layer: Layer,
        before: &Layer9,
        after: &Layer9,
    ) -> Vec<Line> {
        changed_slots(before, after)
            .into_iter()
            .map(|slot| {
                let (old, new) = (read_slot_bytes(before, slot), read_slot_bytes(after, slot));
                let name = self.key_name(layout, legends, slot);
                let b = nd75_protocol::keymap::decode_binding(new);
                let now = match (is_unbound(&b), layer) {
                    (false, _) => binding_label(&b, legends),
                    (true, Layer::Base) => name.clone(),
                    (true, Layer::Fn) => fn_empty(slot).unwrap_or_else(|| "Default".into()),
                };
                let fn_ = if layer == Layer::Fn { "Fn+" } else { "" };
                Line {
                    text: format!("{fn_}{name} is now {now}"),
                    bytes: Some((old, new)),
                }
            })
            .collect()
    }

    fn key_name(&self, layout: &LayoutDef, legends: LegendSet, slot: usize) -> String {
        layout
            .keys
            .iter()
            .find(|k| k.slot == slot)
            .map(|k| printed_legend(k, legends).label)
            .unwrap_or_else(|| format!("slot {slot}"))
    }

    /// A key was dragged onto another: they trade places.
    fn start_swap(&mut self, layout: &LayoutDef, a: usize, b: usize, send: &dyn Fn(Cmd)) {
        if self.busy() || self.pending.is_some() {
            return;
        }
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        self.selected = None;
        self.picker = None;
        self.config_note = None;
        self.write = WriteStatus::Idle;
        match swap_patches(layout, self.layer, r.raw(self.layer), a, b) {
            Some(patches) => {
                let layer = self.layer;
                self.start_write(Pending::Swap { layer, patches }, send);
            }
            None => {
                self.config_note = Some((true, "Those two keys already do the same thing.".into()));
            }
        }
    }

    /// Whether a key may be dragged: not the built-in Fn-layer functions, whose
    /// flash entries the firmware never reads.
    fn can_swap(layer: Layer, slot: usize) -> bool {
        !fixed(layer, slot)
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
        self.clear_error();
        self.config_note = None;
        if fixed(self.layer, slot) {
            return;
        }
        if matches!(self.read, ReadState::Ok(_)) {
            self.open_picker(slot);
        } else {
            self.open_after_read = Some(slot);
            self.start_read(send);
        }
    }

    /// The keys that play macros, on both layers: (macro number from 0, key
    /// name, "Fn+" first for the Fn layer). None before the keymap is read.
    pub fn macro_keys(
        &self,
        layout: &LayoutDef,
        legends: LegendSet,
    ) -> Option<Vec<(usize, String)>> {
        let ReadState::Ok(r) = &self.read else {
            return None;
        };
        let mut keys = Vec::new();
        for (layer, prefix) in [(Layer::Base, ""), (Layer::Fn, "Fn+")] {
            for k in &layout.keys {
                // The firmware never reads these Fn-layer entries.
                if layer == Layer::Fn && is_fn_locked(k.slot) {
                    continue;
                }
                let now = read_slot_bytes(r.raw(layer), k.slot);
                if now[0] == 6 {
                    let name = printed_legend(k, legends).label;
                    keys.push((now[1] as usize, format!("{prefix}{name}")));
                }
            }
        }
        Some(keys)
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
                let m = self
                    .macros
                    .get(now[1] as usize)
                    .filter(|m| now[0] == 6 && m.written)?;
                let count = if m.mode == RunMode::PlayTimes {
                    m.count
                } else {
                    0
                };
                let new = [6, now[1], m.mode as u8, count];
                (new != now).then_some((k.slot, now, new))
            })
            .collect()
    }

    /// Keys on the shown layer bound to a macro number past the macros known
    /// from the Macros tab. The keyboard reads an erased entry for those and
    /// can reset when one is pressed. Nothing is reported while the list and
    /// the keyboard aren't known to agree.
    fn missing_macro_keys(&self, layout: &LayoutDef) -> usize {
        let ReadState::Ok(r) = &self.read else {
            return 0;
        };
        if self.macros.is_empty() || !self.macros.iter().all(|m| m.written) {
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

    /// Put one base-layer key back to stock.
    fn start_reset_key(&mut self, k: &nd75_data::layout::PhysicalKey, send: &dyn Fn(Cmd)) {
        self.picker = None;
        self.change_key(k.slot, default_bytes(&k.default_base), send);
    }

    fn start_reset(&mut self, layout: &LayoutDef) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        let damaged = !raw_layer_problems(&r.raw_base[..]).is_empty();
        let patches = reset_patches(layout, &r.raw_base);
        self.config_note = None;
        self.clear_error();
        if damaged {
            self.picker = None;
            self.pending = Some(Pending::Repair { layer: Layer::Base });
        } else if patches.is_empty() {
            self.config_note = Some((true, "Nothing to reset.".into()));
        } else {
            self.picker = None;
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
        let mut close = escaped(ctx);
        let mut save_as: Option<String> = None;
        let title = if d.official {
            "Import official profile"
        } else {
            "Load config"
        };
        theme::dialog(ctx, "open-config", title, 480.0, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(
                    theme::field(&mut d.path)
                        .hint_text("Path to a .json file")
                        .desired_width(ui.available_width() - 158.0),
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
            ui.add_space(6.0);
            theme::heading(ui, "Saved configs");
            if d.files.is_empty() {
                ui.label(RichText::new("None").color(MUTED));
            } else {
                ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    let names: Vec<&str> = d.files.iter().map(|(_, n)| n.as_str()).collect();
                    if let Some(i) = theme::list_box(ui, "saved-configs", &names, None, 1) {
                        open = Some(d.files[i].0.clone());
                    }
                });
            }
            if !d.official {
                ui.add_space(6.0);
                theme::heading(ui, "Save current keymap");
                ui.horizontal(|ui| {
                    ui.add(
                        theme::field(&mut d.name)
                            .hint_text("Name")
                            .desired_width(ui.available_width() - 119.0),
                    );
                    if theme::secondary(ui, "Save preset", !d.name.trim().is_empty()).clicked() {
                        save_as = Some(d.name.trim().to_string());
                    }
                });
            }
            theme::dialog_buttons(ui, |ui| {
                if theme::secondary(ui, "Cancel", true).clicked() {
                    close = true;
                }
            });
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
        self.clear_error();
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
                // Keys left alone come from the keyboard, unless damaged there.
                let kept = |l: &Layer9| {
                    if raw_layer_problems(l).is_empty() {
                        *l
                    } else {
                        stock_layer()
                    }
                };
                let (now_base, now_fn) = (kept(&r.raw_base), kept(&r.raw_fn));
                let (base, mut skipped) = official_target(layout, Layer::Base, &now_base, &base);
                let (fn_layer, more) = official_target(layout, Layer::Fn, &now_fn, &fn_layer);
                skipped.extend(more);
                self.begin_load(file, base, fn_layer, skipped, true);
            }
            Ok((base, fn_layer)) => {
                let ReadState::Ok(r) = &self.read else {
                    return;
                };
                let base = keep_fn_key(&r.raw_base, base);
                let fn_layer = keep_fn_key(&r.raw_fn, fn_layer);
                self.begin_load(file, base, fn_layer, Vec::new(), false);
            }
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

    /// Layer and tester at the left; reading, configs and reset at the right.
    pub fn toolbar(&mut self, ui: &mut Ui, layout: &LayoutDef, send: &dyn Fn(Cmd)) {
        theme::segmented(
            ui,
            &mut self.layer,
            &[(Layer::Base, "Base"), (Layer::Fn, "Fn")],
        );
        ui.add_space(8.0);
        ui.label(RichText::new("Key tester").color(TEXT_2));
        if theme::segmented(ui, &mut self.testing, &[(false, "Off"), (true, "On")]) {
            self.down.clear();
            self.seen.clear();
            self.pulses.clear();
            self.watcher = (self.testing && !fake_mode() && !self.emulated)
                .then(nd75_protocol::input::Watcher::start);
        }
        let idle = !self.busy();
        theme::at_right(ui, |ui| {
            let at = match &self.read {
                ReadState::Ok(r) => Some(r.at.clone()),
                _ => None,
            };
            let Some(at) = at else {
                if theme::primary(ui, "Read from keyboard", idle).clicked() {
                    self.clear_error();
                    self.start_read(send);
                }
                match self.read {
                    ReadState::Reading => theme::state(ui, theme::ACCENT, "Reading"),
                    _ => theme::state(ui, theme::WAITING, "Not read from the keyboard"),
                }
                return;
            };
            if theme::secondary(ui, "Reset base layer", idle).clicked() {
                self.start_reset(layout);
            }
            theme::menu(ui, "Config", true, |ui| {
                if ui.button("Save").clicked() {
                    self.save_config();
                    ui.close();
                }
                let can = idle && self.file_rx.is_none();
                for (text, official) in [("Load", false), ("Import official profile", true)] {
                    if ui.add_enabled(can, egui::Button::new(text)).clicked() {
                        self.open_dialog = Some(OpenDialog::new(official));
                        ui.close();
                    }
                }
            });
            if theme::secondary(ui, "Read again", idle).clicked() {
                // The new read says how things are; an old error no longer does.
                self.clear_error();
                self.start_read(send);
            }
            if ui.available_width() > 130.0 {
                theme::state(ui, theme::ACCENT, &format!("Read at {at}"));
            }
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, layout: &LayoutDef, legends: LegendSet, send: &dyn Fn(Cmd)) {
        let ok = matches!(self.read, ReadState::Ok(_));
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
        // The editor belongs to one layer's key.
        if self.run.as_ref().is_some_and(|r| r.layer != self.layer) {
            self.run = None;
            self.selected = None;
        }
        self.open_dialog_ui(ui.ctx(), layout);
        // Messages go above the board, where they're seen without scrolling.
        if let ReadState::Error(e) = &self.read {
            theme::note(ui, false, &format!("Couldn't read the keymap: {e}"));
        }
        if let Some((ok, t)) = &self.config_note {
            theme::note(ui, *ok, t);
        }
        self.damage_ui(ui, layout);
        if self.waiting > 0 && !self.busy() {
            let (s, are) = if self.waiting == 1 {
                ("", "is")
            } else {
                ("s", "are")
            };
            theme::note(
                ui,
                false,
                &format!(
                    "{} key{s} {are} cleared until the macros are written: write them on the Macros tab.",
                    self.waiting
                ),
            );
        }
        let missing = self.missing_macro_keys(layout);
        if missing > 0 {
            theme::note(
                ui,
                false,
                &format!(
                    "{missing} key{} on the {} layer play a missing macro. Rebind {}.",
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
                        "{} key{} on the {} layer use an old run mode.",
                        stale.len(),
                        if stale.len() == 1 { "" } else { "s" },
                        layer_name(self.layer).to_lowercase()
                    ))
                    .color(TEXT_2),
                );
                if theme::secondary(ui, "Update keys", true).clicked() {
                    self.picker = None;
                    self.clear_error();
                    self.pending = Some(Pending::Rebind {
                        layer: self.layer,
                        patches: stale,
                    });
                }
            });
        }
        self.done_ui(ui, send);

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
                let cap = fn_default(k.slot)
                    .map(|d| d.cap)
                    .or_else(|| fn_media(k.slot).map(|m| m.cap));
                if let Some(cap) = cap {
                    let empty = match &self.read {
                        ReadState::Ok(r) => r.fn_layer.get(k.slot).is_none_or(is_unbound),
                        _ => true,
                    };
                    if empty {
                        built_in.insert(k.slot, cap.to_owned());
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
            self.start_swap(layout, a, b, send);
        }

        if let (Some(slot), None, None) = (self.selected, &self.pending, &self.picker) {
            if !matches!(self.read, ReadState::Reading) {
                if let Some(k) = layout.keys.iter().find(|k| k.slot == slot) {
                    let k = k.clone();
                    ui.add_space(8.0);
                    self.details(ui, &k, legends, send);
                }
            }
        }

        self.picker_ui(ui.ctx(), layout, legends, send);
        self.confirm_ui(ui.ctx(), layout, legends, send);
        self.ask_macro_ui(ui.ctx(), layout, legends);
        // With no picker or dialog to take it, Escape closes the key's panel.
        if (self.run.is_some() || self.selected.is_some()) && escaped(ui.ctx()) {
            self.run = None;
            self.selected = None;
        }
    }

    fn ask_macro_ui(&mut self, ctx: &egui::Context, layout: &LayoutDef, legends: LegendSet) {
        let Some((layer, slot, n)) = self.ask_macro else {
            return;
        };
        let Some(m) = self.macros.get(n) else {
            self.ask_macro = None;
            return;
        };
        let fn_ = if layer == Layer::Fn { "Fn+" } else { "" };
        let key = format!("{fn_}{}", self.key_name(layout, legends, slot));
        let text = format!(
            "\u{201c}{}\u{201d} isn't on the keyboard yet. This replaces every macro on the keyboard with the {} on the Macros tab, then sets {key}.",
            m.name,
            self.macros.len()
        );
        let mut yes = false;
        let mut no = escaped(ctx);
        theme::dialog(ctx, "ask-macro", "Write the macros first?", 420.0, |ui| {
            ui.label(text);
            theme::dialog_buttons(ui, |ui| {
                if theme::primary(ui, "Write and set", true).clicked() {
                    yes = true;
                }
                if theme::secondary(ui, "Cancel", true).clicked() {
                    no = true;
                }
            });
        });
        if yes {
            self.ask_macro = None;
            self.macro_bind = Some((layer, slot, n));
            self.write = WriteStatus::Busy("Writing the macros");
        } else if no {
            self.ask_macro = None;
        }
    }

    /// The macros were written, maybe to give a picked key one of them.
    pub fn on_macros_written(
        &mut self,
        picked: Option<(rekey::Bind, String)>,
        error: Option<String>,
        layout: &LayoutDef,
        legends: LegendSet,
    ) {
        // An undo would put back macro numbers from before this write.
        let numbered = |l: &Layer9| (0..143).any(|s| read_slot_bytes(l, s)[0] == 6);
        if self.done.as_ref().is_some_and(|d| numbered(&d.before)) {
            self.done = None;
        }
        let Some(((layer, slot, _), name)) = picked else {
            return;
        };
        self.write = WriteStatus::Idle;
        let fn_ = if layer == Layer::Fn { "Fn+" } else { "" };
        let key = format!("{fn_}{}", self.key_name(layout, legends, slot));
        match error {
            None => self.config_note = Some((true, format!("{key} now plays {name}."))),
            Some(e) => self.write = WriteStatus::Error(format!("{key} wasn't set: {e}")),
        }
    }

    /// The last change with its Undo, an error, or the write in progress.
    /// A damaged layer is pointed out as soon as it is read, with the ways out.
    fn damage_ui(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        let ReadState::Ok(r) = &self.read else {
            return;
        };
        if raw_layer_problems(r.raw(self.layer)).is_empty() {
            return;
        }
        let layer = self.layer;
        theme::note(
            ui,
            false,
            &format!(
                "The {} layer on the keyboard is damaged: a write was cut off.",
                layer_name(layer)
            ),
        );
        let idle = !self.busy() && self.pending.is_none();
        let (mut reset, mut restore) = (false, false);
        ui.horizontal(|ui| {
            reset = theme::secondary(ui, "Reset this layer", idle).clicked();
            if self.backup.is_some() {
                restore = theme::secondary(ui, "Restore last backup", idle).clicked();
            }
        });
        if reset {
            self.picker = None;
            self.clear_error();
            self.config_note = None;
            self.pending = Some(Pending::Repair { layer });
        }
        if restore {
            if let Some(path) = self.backup.clone() {
                self.official_next = false;
                self.start_load(&path, layout);
            }
        }
    }

    fn done_ui(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        // One line fits in the room above the board, which then stays put.
        const FIT: f32 = -6.0;
        match &self.write {
            WriteStatus::Error(e) => theme::note(ui, false, e),
            WriteStatus::Busy(step) if !self.pending.as_ref().is_some_and(Pending::asks) => {
                ui.horizontal(|ui| {
                    ui.set_min_height(theme::CTL_H);
                    ui.label(RichText::new(*step).color(MUTED));
                });
                ui.add_space(FIT);
                return;
            }
            _ => {}
        }
        let Some(d) = &self.done else { return };
        let idle = !self.busy();
        let undo = ui.horizontal_wrapped(|ui| {
            ui.set_min_height(theme::CTL_H);
            for l in &d.lines {
                ui.label(RichText::new(&l.text).color(TEXT_2));
                if let Some((old, new)) = l.bytes {
                    let t = format!("{} → {}", hex(old), hex(new));
                    ui.label(RichText::new(t).monospace().size(12.5).color(MUTED));
                }
                ui.add_space(8.0);
            }
            d.can_undo && theme::secondary(ui, "Undo", idle).clicked()
        });
        ui.add_space(FIT);
        if undo.inner {
            let (layer, before) = (d.layer, d.before.clone());
            self.picker = None;
            self.start_write(Pending::Undo { layer, before }, send);
        }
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

    fn details(&mut self, ui: &mut Ui, k: &PhysicalKey, legends: LegendSet, send: &dyn Fn(Cmd)) {
        let printed = printed_legend(k, legends);
        let read = match &self.read {
            ReadState::Ok(r) => Some(r),
            _ => None,
        };
        let mut close = false;
        let mut change = false;
        let mut open_run = false;
        let mut reset_key = false;
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(660.0));
            theme::panel(ui, |ui| {
                ui.horizontal(|ui| {
                    let name = match &printed.sublabel {
                        Some(s) => format!("{} {s}", printed.label),
                        None => printed.label.clone(),
                    };
                    ui.label(RichText::new(name).font(semibold(14.0)));
                    theme::small(
                        ui,
                        &format!(
                            "Slot {}, page {}, position {}",
                            k.slot, k.page, k.page_number
                        ),
                    );
                    theme::at_right(ui, |ui| {
                        if theme::quiet(ui, "Close", true).clicked() {
                            close = true;
                        }
                    });
                });
                let rows: Vec<Vec<String>> = [(Layer::Base, None), (Layer::Fn, fn_empty(k.slot))]
                    .into_iter()
                    .map(|(layer, built)| {
                        let mut row = vec![layer_name(layer).to_owned()];
                        match read {
                            None => row.push("Not read".into()),
                            Some(r) => {
                                row.push(match r.map(layer).get(k.slot) {
                                    Some(b) if !is_unbound(b) => binding_label(b, legends),
                                    _ => built.unwrap_or_else(|| "Default".into()),
                                });
                                row.push(hex(read_slot_bytes(r.raw(layer), k.slot)));
                            }
                        }
                        row
                    })
                    .collect();
                theme::table(
                    ui,
                    &[
                        ("Layer", 0.6, false),
                        ("Sends", 2.0, false),
                        ("Bytes", 1.0, true),
                    ],
                    &rows,
                );
                ui.add_space(8.0);
                let disabled: Option<String> = if k.slot == FN_SLOT {
                    Some(
                        "The Fn key can't be changed: the keyboard's own shortcuts need it.".into(),
                    )
                } else if fixed(self.layer, k.slot) {
                    Some("Built into the keyboard. Only the base layer can change.".into())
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
                        // An Fn key that was changed elsewhere can be put back.
                        if k.slot == FN_SLOT
                            && off_stock(read, self.layer, k)
                            && theme::secondary(ui, "Reset to stock", true).clicked()
                        {
                            reset_key = true;
                        }
                    }
                    None => {
                        ui.horizontal(|ui| {
                            if theme::secondary(ui, "Change", true).clicked() {
                                change = true;
                            }
                            if off_stock(read, self.layer, k)
                                && theme::secondary(ui, "Reset to stock", true).clicked()
                            {
                                reset_key = true;
                            }
                            if theme::secondary(ui, "Run on this PC", true).clicked() {
                                open_run = true;
                            }
                        });
                    }
                }
            });
        });
        if open_run {
            let existing = self.bound_action(k.slot);
            self.open_picker(k.slot);
            self.run = Some(RunEdit::new(self.layer, existing.as_ref()));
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
            self.selected = None;
            self.start_reset_key(k, send);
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
        actions::load(self.emulated)
            .into_iter()
            .find(|a| a.code == b.usage_low)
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

    fn save_run(&mut self, slot: usize, send: &dyn Fn(Cmd)) {
        let Some(edit) = self.run.as_ref() else {
            return;
        };
        if edit.layer != self.layer || fixed(edit.layer, slot) || self.busy() {
            return;
        }
        let (kind, text) = (edit.kind, edit.text.clone());
        let list = actions::load(self.emulated);
        let code = self
            .bound_action(slot)
            .map(|a| a.code)
            .or_else(|| actions::free_code(&self.codes_in_keymap(), &list));
        let Some(code) = code else {
            self.note_run((false, "All of F13 to F24 are in use.".to_string()));
            return;
        };
        let action = actions::Action::new(code, kind, &text);
        let list = actions::with_action(list, action.clone());
        if let Err(e) = actions::save(&list, self.emulated) {
            self.note_run((false, format!("Not saved: {e}")));
            return;
        }
        let to = KeyBinding::key(code);
        let note = actions::saved_note(&action, self.emulated);
        if self.binding_at(slot) == Some(to) {
            self.note_run(note);
        } else {
            self.change_key(slot, encode_binding(&to), send);
            self.run = None;
            self.selected = None;
            // Above the board, with the change itself.
            self.config_note = Some(note);
        }
    }

    fn note_run(&mut self, note: (bool, String)) {
        if let Some(r) = self.run.as_mut() {
            r.note = Some(note);
        }
    }

    fn export_run(&mut self) {
        let list = actions::load(self.emulated);
        let note = if list.is_empty() {
            (false, "No actions yet.".to_string())
        } else {
            match actions::export_binds(&list) {
                Ok((_, p)) => (
                    true,
                    format!(
                        "Saved to {}. ND75 runs the keys by itself: the file is only for adding them to your desktop's config.",
                        p.display()
                    ),
                ),
                Err(e) => (false, format!("Not saved: {e}")),
            }
        };
        if let Some(r) = self.run.as_mut() {
            r.note = Some(note);
        }
    }

    fn picker_ui(
        &mut self,
        ctx: &egui::Context,
        layout: &LayoutDef,
        legends: LegendSet,
        send: &dyn Fn(Cmd),
    ) {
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
            note: Some("A macro that isn't on the keyboard yet is written first."),
            entries: self
                .macros
                .iter()
                .enumerate()
                .map(|(i, m)| CatalogEntry {
                    id: format!("macro-{i}"),
                    label: {
                        let (name, mode) = (&m.name, m.mode.name().to_lowercase());
                        if m.mode == RunMode::PlayTimes {
                            format!("{name} ({mode}, {} times)", m.count)
                        } else {
                            format!("{name} ({mode})")
                        }
                    },
                    binding: KeyBinding {
                        page: KeyPage::Macro,
                        usage_low: i as u8,
                        usage_high: m.mode as u8,
                        modifiers: if m.mode == RunMode::PlayTimes {
                            m.count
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

        let stock = match &self.read {
            ReadState::Ok(r) => off_stock(Some(r), self.layer, k),
            _ => false,
        };
        let mut picked: Option<KeyBinding> = None;
        let mut close = false;
        let mut reset_key = false;
        let mut open_run = false;
        let mut run_do = Do::Nothing;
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
                    .inner_margin(egui::Margin::symmetric(20, 14)),
            )
            .backdrop_color(egui::Color32::from_black_alpha(60))
            .show(ctx, |ui| {
                ui.set_width(width - 40.0);
                ui.set_height(screen.height() - 28.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}, {} layer",
                            printed.label,
                            layer_name(self.layer)
                        ))
                        .font(semibold(16.0)),
                    );
                    theme::at_right(ui, |ui| {
                        if theme::secondary(ui, "Close", true).clicked() {
                            close = true;
                        }
                        if self.run.is_none()
                            && theme::secondary(ui, "Run on this PC", true).clicked()
                        {
                            open_run = true;
                        }
                        if stock && theme::secondary(ui, "Reset to stock", true).clicked() {
                            reset_key = true;
                        }
                    });
                });
                ui.add_space(4.0);
                let now = match current {
                    Some(b) if !is_unbound(&b) => binding_label(&b, legends),
                    _ => "Default".into(),
                };
                theme::row(ui, "Now", |ui| {
                    ui.horizontal(|ui| ui.label(now));
                });
                if let Some(edit) = self.run.as_mut() {
                    ui.add_space(4.0);
                    theme::rule(ui);
                    ui.add_space(4.0);
                    run_do = edit.ui(ui);
                    return;
                }
                theme::row(ui, "Hold with", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        for (name, bit) in COMBO_MODIFIERS {
                            let mut on = pk.mods & bit != 0;
                            if theme::check(ui, &mut on, name).changed() {
                                pk.mods ^= bit;
                            }
                        }
                    });
                });
                let r = ui.add(
                    theme::field(&mut pk.search)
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
                theme::rule(ui);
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
                            theme::row(ui, g.name, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                                    for e in entries {
                                        let b = with_modifiers(e, mods);
                                        let mut btn =
                                            egui::Button::new(format!("{mod_prefix}{}", e.label))
                                                .min_size(Vec2::new(36.0, theme::CTL_H));
                                        if current == Some(b) {
                                            btn = btn.fill(theme::SELECT);
                                        }
                                        let mut r = ui.add(btn);
                                        if let Some(n) = &e.note {
                                            r = r.on_hover_text(n);
                                        }
                                        if r.clicked() {
                                            picked = Some(b);
                                        }
                                    }
                                });
                            });
                            ui.add_space(2.0);
                            theme::rule(ui);
                        }
                        if mods == 0 && pk.search.is_empty() {
                            theme::row(ui, "Three taps", |ui| {
                                ui.horizontal(|ui| {
                                    for (i, tap) in pk.taps.iter_mut().enumerate() {
                                        let shown = tap_keys
                                            .iter()
                                            .find(|(_, u)| u == tap)
                                            .map_or("None", |(l, _)| l.as_str());
                                        egui::ComboBox::from_id_salt(("tap", i))
                                            .selected_text(shown)
                                            .width(100.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(tap, 0, "None");
                                                for (l, u) in &tap_keys {
                                                    ui.selectable_value(tap, *u, l);
                                                }
                                            });
                                    }
                                    let any = pk.taps.iter().any(|u| *u != 0);
                                    if theme::secondary(ui, "Use", any).clicked() {
                                        picked = Some(KeyBinding {
                                            page: KeyPage::TapSequence,
                                            usage_low: pk.taps[0],
                                            usage_high: pk.taps[1],
                                            modifiers: pk.taps[2],
                                        });
                                    }
                                });
                                theme::small(ui, "Experimental, untested on hardware.");
                            });
                        }
                        if total == 0 {
                            ui.label(RichText::new("No matches").color(MUTED));
                        }
                    });
            });
        if modal.should_close() {
            close = true;
        }
        if let Some(to) = picked {
            let n = usize::from(to.usage_low);
            if to.page == KeyPage::Macro && self.macros.get(n).is_some_and(|m| !m.written) {
                self.ask_macro = Some((self.layer, k.slot, n));
            } else {
                self.change_key(k.slot, encode_binding(&to), send);
            }
            close = true;
        }
        let slot = k.slot;
        match run_do {
            Do::Save => {
                self.save_run(slot, send);
                close |= self.run.is_none();
            }
            Do::Export => self.export_run(),
            Do::Close => self.run = None,
            Do::Nothing => {}
        }
        if close {
            self.picker = None;
            self.selected = None;
            self.run = None;
        } else if reset_key {
            let k = k.clone();
            self.start_reset_key(&k, send);
            self.selected = None;
            self.run = None;
        } else if open_run {
            // In the same panel, in place of the keys.
            let existing = self.bound_action(slot);
            self.run = Some(RunEdit::new(self.layer, existing.as_ref()));
        }
    }

    fn confirm_ui(
        &mut self,
        ctx: &egui::Context,
        layout: &LayoutDef,
        legends: LegendSet,
        send: &dyn Fn(Cmd),
    ) {
        let Some(p) = self.pending.clone().filter(Pending::asks) else {
            return;
        };
        let ReadState::Ok(read) = &self.read else {
            self.pending = None;
            return;
        };
        let busy = matches!(self.write, WriteStatus::Busy(_));
        // A damaged layer can't be saved as a config.
        let can_save = !is_damaged(read);
        // What a Load changes on the layer being written: key, now, new.
        let load_rows: Vec<(String, String, String)> = match &p {
            Pending::Load { layer, target, .. } => {
                let now = read.raw(*layer);
                let whole = raw_layer_problems(now).is_empty();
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
                    // A damaged layer differs in bytes that mean nothing.
                    .filter(|(_, now, new)| whole || now != new)
                    .collect()
            }
            _ => Vec::new(),
        };
        let mut confirm = false;
        let mut cancel = !matches!(self.write, WriteStatus::Busy(_)) && escaped(ctx);
        let mut save = false;
        let title = match &p {
            Pending::Reset { .. } => "Reset the base layer?",
            Pending::Repair { layer: Layer::Base } => "Reset the base layer?",
            Pending::Repair { layer: Layer::Fn } => "Reset the Fn layer?",
            Pending::Rebind { .. } => "Update the macro keys?",
            Pending::Load { official: true, .. } => "Import this profile?",
            _ => "Load this config?",
        };
        theme::dialog(ctx, "confirm-change", title, 460.0, |ui| {
            let layer = layer_name(p.layer());
            const DIFF: [(&str, f32, bool); 3] = [
                ("Key", 0.8, false),
                ("Now", 1.0, false),
                ("New", 1.0, false),
            ];
            const BYTES: [(&str, f32, bool); 3] =
                [("Key", 1.0, false), ("Now", 1.0, true), ("New", 1.0, true)];
            match &p {
                Pending::Load {
                    file,
                    changed,
                    next,
                    skipped,
                    ..
                } => {
                    let keys = |n: usize| format!("{n} key{}", if n == 1 { "" } else { "s" });
                    ui.label(RichText::new(file).color(TEXT_2));
                    ui.label(match next {
                        Some((_, n)) => {
                            format!("{layer} layer: {}. Fn layer: {}.", keys(*changed), keys(*n))
                        }
                        None => format!("{layer} layer: {}.", keys(*changed)),
                    });
                    if !load_rows.is_empty() {
                        let rows: Vec<Vec<String>> = load_rows
                            .iter()
                            .map(|(k, a, b)| vec![k.clone(), a.clone(), b.clone()])
                            .collect();
                        ScrollArea::vertical()
                            .id_salt("load-diff")
                            .max_height(200.0)
                            .show(ui, |ui| theme::table(ui, &DIFF, &rows));
                    }
                    if !skipped.is_empty() {
                        ui.add_space(4.0);
                        theme::heading(ui, "Left as they are");
                        ScrollArea::vertical()
                            .id_salt("load-skipped")
                            .max_height(110.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                for t in skipped {
                                    ui.label(RichText::new(t).size(13.0));
                                }
                            });
                    }
                    ui.add_space(4.0);
                    if can_save {
                        ui.label("This can't be undone. Save the current config first.");
                    }
                }
                Pending::Reset { patches } | Pending::Rebind { patches, .. } => {
                    ui.label(RichText::new(format!("{layer} layer")).color(TEXT_2));
                    let rows: Vec<Vec<String>> = patches
                        .iter()
                        .map(|(slot, old, new)| {
                            vec![self.key_name(layout, legends, *slot), hex(*old), hex(*new)]
                        })
                        .collect();
                    ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| theme::table(ui, &BYTES, &rows));
                }
                Pending::Repair { .. } => {
                    ui.label(format!(
                        "Every key on the {} layer goes back to what it does on a new keyboard.",
                        layer.to_lowercase()
                    ));
                }
                _ => {}
            }
            if let WriteStatus::Busy(step) = &self.write {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(*step).color(MUTED));
                });
            }
            if let Some((ok, t)) = &self.config_note {
                theme::note(ui, *ok, t);
            }
            theme::dialog_buttons(ui, |ui| {
                if theme::primary(ui, "Write to keyboard", !busy).clicked() {
                    confirm = true;
                }
                if can_save && theme::secondary(ui, "Save config first", !busy).clicked() {
                    save = true;
                }
                if theme::secondary(ui, "Cancel", !busy).clicked() {
                    cancel = true;
                }
            });
        });
        if save {
            self.save_config();
        }
        if cancel {
            self.pending = None;
        }
        if confirm {
            self.start_write(p, send);
        }
    }
}

/// A base-layer key that sends something other than its stock binding.
fn off_stock(read: Option<&Read>, layer: Layer, k: &PhysicalKey) -> bool {
    layer == Layer::Base
        && read.is_some_and(|r| {
            let now = read_slot_bytes(&r.raw_base, k.slot);
            now != [0; 4] && now != default_bytes(&k.default_base)
        })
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

/// What a swap writes: [(slot, now, new); 2]. An empty slot counts as what
/// its key sends then (on the Fn layer some have a shortcut of their own),
/// and a key that ends up with that goes back to 00 00 00 00 like the
/// official tool stores it. None when both keys already do the same thing.
fn swap_patches(
    layout: &LayoutDef,
    layer: Layer,
    raw: &Layer9,
    a: usize,
    b: usize,
) -> Option<Vec<Patch>> {
    let key = |slot| layout.keys.iter().find(|k| k.slot == slot);
    let (ka, kb) = (key(a)?, key(b)?);
    if a == b || fixed(layer, a) || fixed(layer, b) {
        return None;
    }
    let (now_a, now_b) = (read_slot_bytes(raw, a), read_slot_bytes(raw, b));
    let empty = |k: &PhysicalKey| match fn_media(k.slot).filter(|_| layer == Layer::Fn) {
        Some(m) => m.bytes(),
        None => default_bytes(&k.default_base),
    };
    let effective = |k: &PhysicalKey, now: [u8; 4]| if now == [0; 4] { empty(k) } else { now };
    let (ea, eb) = (effective(ka, now_a), effective(kb, now_b));
    if ea == eb {
        return None;
    }
    let settle = |k: &PhysicalKey, bytes: [u8; 4]| if bytes == empty(k) { [0; 4] } else { bytes };
    Some(vec![(a, now_a, settle(ka, eb)), (b, now_b, settle(kb, ea))])
}

/// Escape was pressed: for the dialogs, which close like the key picker.
pub fn escaped(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

/// A key no layer change can touch: the Fn key itself, and on the Fn layer
/// the ones the keyboard never reads.
fn fixed(layer: Layer, slot: usize) -> bool {
    slot == FN_SLOT || (layer == Layer::Fn && is_fn_locked(slot))
}

/// What Fn + an empty key does, when that isn't the same as without Fn.
fn fn_empty(slot: usize) -> Option<String> {
    fn_default(slot)
        .map(|d| format!("{} (built in)", d.name))
        .or_else(|| fn_media(slot).map(|m| format!("{} (default)", m.name)))
}

/// A loaded config may not move the Fn key: only clear it.
fn keep_fn_key(now: &Layer9, mut target: Layer9) -> Layer9 {
    if read_slot_bytes(&target, FN_SLOT) != [0; 4] {
        target = patch_slot(&target, FN_SLOT, read_slot_bytes(now, FN_SLOT));
    }
    target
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

    /// The tab with a default keymap read, and the commands it sent.
    fn read_tab() -> KeymapTab {
        let mut t = KeymapTab::new();
        let l = Box::new(default_base_layer());
        t.on_read(Ok((l.clone(), l)));
        t
    }

    #[test]
    fn a_damaged_layer_is_reset_whole() {
        let l = layout(Variant::Iso);
        let mut t = read_tab();
        let mut base = default_base_layer();
        base[3..].fill([0xff; 64]);
        let damaged = Box::new(base);
        t.on_read(Ok((damaged.clone(), Box::new(default_base_layer()))));
        t.start_reset(&l);
        assert!(matches!(
            t.pending,
            Some(Pending::Repair { layer: Layer::Base })
        ));
        let sent = std::cell::RefCell::new(None);
        let p = t.pending.clone().unwrap();
        t.start_write(p, &|c| {
            if let Cmd::Write { change, .. } = c {
                *sent.borrow_mut() = Some(change);
            }
        });
        assert!(matches!(
            sent.into_inner(),
            Some(Change::Restore(t)) if *t == stock_layer()
        ));
    }

    /// Writes `p` and answers with what the keyboard then holds.
    fn write(t: &mut KeymapTab, l: &LayoutDef, p: Pending, spoil: bool) {
        t.send_write(p, &|_| {});
        assert!(t.writing());
        let (Some(p), ReadState::Ok(r)) = (&t.pending, &t.read) else {
            panic!("nothing in flight")
        };
        let before = *r.raw(p.layer());
        let target = match p {
            Pending::Change { slot, to, .. } => patch_slot(&before, *slot, *to),
            Pending::Swap { patches, .. } => apply(&before, patches),
            Pending::Undo { before, .. } => **before,
            _ => panic!("not used here"),
        };
        let after = if spoil { before } else { target };
        let w = Written {
            layer: p.layer(),
            before: Box::new(before),
            target: Box::new(target),
            after: Box::new(after),
        };
        t.on_written(Ok(w), l, LegendSet::Us);
    }

    fn texts(t: &KeymapTab) -> Vec<&str> {
        let d = t.done.as_ref().unwrap();
        d.lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn a_change_can_be_undone_until_the_next_one() {
        let l = layout(Variant::Iso);
        let (q, a) = (slot_of(&l, "Q"), slot_of(&l, "A"));
        let mut t = read_tab();
        let (layer, to) = (Layer::Base, [2, 0, 0x1a, 0]);
        write(&mut t, &l, Pending::Change { layer, slot: q, to }, false);
        assert_eq!(texts(&t), ["Q is now W"]);
        let d = t.done.as_ref().unwrap();
        assert_eq!(d.lines[0].bytes, Some(([2, 0, 0x14, 0], to)));
        // Clicking keys doesn't take it away, and neither does a read that
        // finds the same keymap.
        t.open_key(a, &|_| {});
        assert!(t.done.as_ref().unwrap().can_undo);
        let ReadState::Ok(r) = &t.read else { panic!() };
        let now = (r.raw_base.clone(), r.raw_fn.clone());
        t.on_read(Ok(now.clone()));
        assert!(t.done.is_some());
        let before = t.done.as_ref().unwrap().before.clone();
        write(&mut t, &l, Pending::Undo { layer, before }, false);
        assert_eq!(texts(&t), ["Q is now Q"]);
        assert!(!t.done.as_ref().unwrap().can_undo);
        // Something else changed the layer: undoing would take that back too.
        t.on_read(Ok(now));
        assert!(t.done.is_none());
    }

    #[test]
    fn run_on_this_pc_saves_only_to_the_layer_it_was_opened_on() {
        let q = slot_of(&layout(Variant::Iso), "Q");
        let mut t = read_tab();
        t.run = Some(RunEdit::new(Layer::Base, None));
        t.layer = Layer::Fn;
        t.save_run(q, &|_| panic!("wrote to the other layer"));
    }

    #[test]
    fn a_swap_names_both_keys() {
        let l = layout(Variant::Iso);
        let (a, b) = (slot_of(&l, "A"), slot_of(&l, "B"));
        let mut t = read_tab();
        let layer = Layer::Base;
        let patches = swap_patches(&l, layer, &default_base_layer(), a, b).unwrap();
        write(&mut t, &l, Pending::Swap { layer, patches }, false);
        assert_eq!(texts(&t), ["A is now B", "B is now A"]);
    }

    #[test]
    fn a_failed_write_says_so_and_reads_the_keyboard() {
        let l = layout(Variant::Iso);
        let q = slot_of(&l, "Q");
        let mut t = read_tab();
        let change = Pending::Change {
            layer: Layer::Base,
            slot: q,
            to: [2, 0, 0x1a, 0],
        };
        t.send_write(change.clone(), &|_| {});
        t.on_written(Err("USB error".into()), &l, LegendSet::Us);
        assert!(matches!(&t.write, WriteStatus::Error(e) if e == "USB error"));
        let reads = std::cell::Cell::new(0);
        t.pump(&|c| reads.set(reads.get() + usize::from(matches!(c, Cmd::ReadBoth))));
        assert_eq!(reads.get(), 1);
        // Written, but not what was read back.
        let mut t = read_tab();
        write(&mut t, &l, change, true);
        assert!(matches!(&t.write, WriteStatus::Error(e) if e.starts_with("Q read back")));
        assert!(!t.done.as_ref().unwrap().can_undo);
    }

    #[test]
    fn macro_keys_lists_both_layers_once_read() {
        let l = layout(Variant::Iso);
        let (a, f3) = (slot_of(&l, "A"), slot_of(&l, "F3"));
        let locked = l.keys.iter().find(|k| is_fn_locked(k.slot)).unwrap().slot;
        let mut t = KeymapTab::new();
        assert!(t.macro_keys(&l, LegendSet::Us).is_none());
        let base = patch_slot(&default_base_layer(), a, [6, 0, 0, 0]);
        let fn_layer = patch_slot(&default_base_layer(), f3, [6, 1, 2, 0]);
        let fn_layer = patch_slot(&fn_layer, locked, [6, 0, 0, 0]);
        t.read = ReadState::Ok(Read::new(Box::new(base), Box::new(fn_layer)));
        assert_eq!(
            t.macro_keys(&l, LegendSet::Us).unwrap(),
            [(0, "A".to_owned()), (1, "Fn+F3".to_owned())]
        );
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
    fn the_fn_key_cannot_be_moved_or_loaded_over() {
        let mut t = read_tab();
        for layer in [Layer::Base, Layer::Fn] {
            assert!(!KeymapTab::can_swap(layer, FN_SLOT));
            t.layer = layer;
            t.open_key(FN_SLOT, &|_| {});
            assert!(t.picker.is_none(), "{layer:?}");
        }
        let now = default_base_layer();
        let moved = patch_slot(&now, FN_SLOT, [2, 0, 4, 0]);
        assert_eq!(keep_fn_key(&now, moved), now);
        // One that is already changed can still be cleared by a file.
        assert_eq!(
            keep_fn_key(&moved, patch_slot(&now, FN_SLOT, [0; 4]))[6][0..4],
            [0; 4]
        );
        assert_eq!(keep_fn_key(&moved, moved), moved);
    }

    #[test]
    fn swapping_empty_fn_keys_trades_their_shortcuts() {
        let l = layout(Variant::Iso);
        let (f7, f8) = (slot_of(&l, "F7"), slot_of(&l, "F8"));
        let empty = [[0u8; 64]; 9];
        let patches = swap_patches(&l, Layer::Fn, &empty, f7, f8).unwrap();
        // Fn+F7 is previous track and Fn+F8 play/pause while empty.
        assert_eq!(patches[0].2, [3, 0xcd, 0, 0]);
        assert_eq!(patches[1].2, [3, 0xb6, 0, 0]);
        let swapped = patch_slot(&patch_slot(&empty, f7, patches[0].2), f8, patches[1].2);
        let back = swap_patches(&l, Layer::Fn, &swapped, f7, f8).unwrap();
        assert_eq!((back[0].2, back[1].2), ([0; 4], [0; 4]));
    }

    #[test]
    fn swap_refuses_same_and_unknown_slots_and_the_fn_key() {
        let l = layout(Variant::Iso);
        let a = slot_of(&l, "A");
        let raw = default_base_layer();
        assert!(swap_patches(&l, Layer::Base, &raw, a, FN_SLOT).is_none());
        assert!(swap_patches(&l, Layer::Base, &raw, a, a).is_none());
        assert!(swap_patches(&l, Layer::Base, &raw, a, 143).is_none());
        assert!(!KeymapTab::can_swap(Layer::Base, FN_SLOT));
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
