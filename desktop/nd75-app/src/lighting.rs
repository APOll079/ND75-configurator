//! Lighting tab. Port of `LightingView.tsx`.

use crate::colour_picker::{self, colour_button, PickerState};
use crate::fw_preview::{self, FwPreview};
use crate::keyboard::{Keyboard, ShowOpts};
use crate::lighting_tools::{self, Direction, Quick};
use crate::profiles_ui::{item_row, rest_of_row};
use crate::theme::{self, MUTED};
use crate::worker::Cmd;
use eframe::egui::{self, Color32, RichText, Ui};
use nd75_data::layout::LayoutDef;
use nd75_data::legends::LegendSet;
use nd75_protocol::keymap::Layer9;
use nd75_protocol::perkey::{decode_perkey, led_slot, LED_SLOTS};
use nd75_protocol::rgb::{
    mode_directions, mode_uses_color, Color, RgbState, DEFAULT_RGB_STATE, LIGHTING_MODE_NAMES,
    MODE_PER_KEY,
};
use nd75_protocol::KeyBinding;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const STORAGE_KEY: &str = "lighting";
/// Per-key colours, remembered between runs.
pub const PERKEY_KEY: &str = "perkey";

/// The swatches offered for painting.
pub(crate) const PRESETS: [[u8; 3]; 9] = [
    [255, 255, 255],
    [255, 0, 0],
    [255, 96, 0],
    [255, 200, 0],
    [0, 200, 60],
    [0, 180, 255],
    [40, 60, 255],
    [170, 0, 255],
    [255, 0, 140],
];

/// Colours by LED slot (the per-key page's slot numbers).
pub(crate) type PerKeyMap = BTreeMap<usize, [u8; 3]>;

/// The effect left out of the picker (Single off).
const HIDDEN_MODE: usize = 2;

fn mode_name(mode: u8) -> &'static str {
    if mode == MODE_PER_KEY {
        "Per key"
    } else {
        LIGHTING_MODE_NAMES[mode as usize % 20]
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Favourite {
    name: String,
    state: RgbState,
    /// The per-key colours, for a Per key favourite.
    perkey: Option<PerKeyMap>,
}

pub struct LightingTab {
    pub(crate) state: RgbState,
    pub status: Option<Result<(), String>>,
    pub sending: bool,
    favourites: Vec<Favourite>,
    fav_name: String,
    picking: bool,
    picker: PickerState,
    /// Per-key colours by LED slot.
    perkey: PerKeyMap,
    /// Selected keys (keymap slots; the ISO `<` key uses its LED slot).
    selection: HashSet<usize>,
    /// Read the keyboard's per-key page on the next frame.
    pub need_read: bool,
    /// The keyboard's per-key page has been read since connecting.
    perkey_loaded: bool,
    /// Over the 2.4G dongle: reads come from the saved copy, and live lighting is not available.
    pub(crate) wireless: bool,
    /// Per-key colours were changed here, so a late read won't replace them.
    perkey_edited: bool,
    /// Read the keyboard's lighting on the next frame.
    need_rgb: bool,
    /// The user changed a control since connecting; a late read won't overwrite it.
    touched: bool,
    /// What the keyboard holds (as far as we know), to tell what is unwritten.
    baseline_state: RgbState,
    baseline_perkey: PerKeyMap,
    /// What the last write sent; becomes the baseline when it succeeds.
    /// The colours only when they were sent too.
    sent: Option<(RgbState, Option<PerKeyMap>)>,
    /// The effect to return to when leaving Per key.
    last_effect: u8,
    /// The colour painted with in Per key.
    brush: [u8; 3],
    /// Per-key colour history for undo and redo.
    undo: Vec<PerKeyMap>,
    redo: Vec<PerKeyMap>,
    /// The colours before the edit in progress.
    edit_base: Option<PerKeyMap>,
    /// The last colours painted, newest first.
    recent: Vec<[u8; 3]>,
    pending_recent: Option<[u8; 3]>,
    /// Named selections.
    groups: Vec<(String, Vec<usize>)>,
    group_name: String,
    /// The colour a gradient ends on.
    grad_end: [u8; 3],
    pub live: crate::live_ui::LiveUi,
    preview: FwPreview,
    icons: crate::effect_icon::Icons,
    /// Read-only reader of the keyboard's own input reports; runs only while a
    /// reactive mode is showing.
    watcher: Option<nd75_protocol::input::Watcher>,
    /// Board slots lit by the watcher on the last frame.
    watched: HashSet<usize>,
    /// The Fn layer as last read from the board; empty until read.
    fn_map: Vec<KeyBinding>,
}

impl LightingTab {
    pub fn new(stored: Option<String>, perkey: Option<String>) -> Self {
        let (state, favourites) = stored
            .as_deref()
            .and_then(parse_stored)
            .unwrap_or((DEFAULT_RGB_STATE, Vec::new()));
        let extras = stored.as_deref().map(parse_extras).unwrap_or_default();
        let perkey: PerKeyMap = perkey.as_deref().and_then(parse_perkey).unwrap_or_default();
        Self {
            picker: PickerState::new([state.color.r, state.color.g, state.color.b]),
            brush: [state.color.r, state.color.g, state.color.b],
            state,
            status: None,
            sending: false,
            favourites,
            fav_name: String::new(),
            picking: false,
            baseline_perkey: extras.written.unwrap_or_else(|| perkey.clone()),
            perkey,
            selection: HashSet::new(),
            need_read: state.mode == MODE_PER_KEY,
            perkey_loaded: false,
            wireless: false,
            perkey_edited: false,
            need_rgb: false,
            touched: false,
            baseline_state: state,
            sent: None,
            last_effect: extras.last_effect,
            undo: Vec::new(),
            redo: Vec::new(),
            edit_base: None,
            recent: extras.recent,
            pending_recent: None,
            groups: extras.groups,
            group_name: String::new(),
            grad_end: [0, 120, 255],
            live: Default::default(),
            preview: FwPreview::new(),
            icons: Default::default(),
            watcher: None,
            watched: HashSet::new(),
            fn_map: Vec::new(),
        }
    }

    fn mark_dirty(&mut self) {
        self.touched = true;
        self.status = None;
    }

    /// Something is changed here that the keyboard doesn't have yet.
    pub fn unwritten(&self) -> bool {
        self.state != self.baseline_state
            || (self.state.mode == MODE_PER_KEY && self.perkey != self.baseline_perkey)
    }

    /// A profile with these colours would replace something that isn't on the
    /// keyboard, also colours painted before switching to an effect.
    pub fn replaced_by(&self, perkey: &PerKeyMap) -> bool {
        self.unwritten() || (self.perkey != self.baseline_perkey && self.perkey != *perkey)
    }

    /// The result of a write.
    pub fn on_done(&mut self, result: Result<(), String>) {
        self.sending = false;
        if let (Ok(()), Some((state, perkey))) = (&result, self.sent.take()) {
            self.baseline_state = state;
            if let Some(p) = perkey {
                self.baseline_perkey = p;
            }
        }
        self.status = Some(result);
    }

    /// Start an edit of the per-key colours; the undo step is recorded when it ends.
    fn begin_edit(&mut self) {
        if self.edit_base.is_none() {
            self.edit_base = Some(self.perkey.clone());
        }
    }

    /// Finish the edit in progress: one undo step if anything changed.
    fn end_edit(&mut self) {
        if let Some(base) = self.edit_base.take() {
            if base != self.perkey {
                self.undo.push(base);
                if self.undo.len() > 60 {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.perkey_edited = true;
                self.mark_dirty();
            }
        }
    }

    fn undo_step(&mut self) {
        self.end_edit();
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.perkey, prev));
            self.perkey_edited = true;
            self.mark_dirty();
        }
    }

    fn redo_step(&mut self) {
        self.end_edit();
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.perkey, next));
            self.perkey_edited = true;
            self.mark_dirty();
        }
    }

    /// Paint one LED; black switches it off.
    fn put(&mut self, led: usize, c: [u8; 3]) {
        if c == [0, 0, 0] {
            self.perkey.remove(&led);
        } else {
            self.perkey.insert(led, c);
        }
    }

    fn paint_selection(&mut self, c: [u8; 3]) {
        self.begin_edit();
        for led in self.selection.clone().iter().filter_map(|s| led_slot(*s)) {
            self.put(led, c);
        }
        self.remember_later(c);
    }

    fn remember_later(&mut self, c: [u8; 3]) {
        if c != [0, 0, 0] {
            self.pending_recent = Some(c);
        }
    }

    fn remember(&mut self, c: [u8; 3]) {
        self.recent.retain(|x| *x != c);
        self.recent.insert(0, c);
        self.recent.truncate(8);
    }

    /// A colour was chosen: it becomes the brush and recolours the selection.
    fn choose(&mut self, c: [u8; 3]) {
        self.set_brush(c);
        if !self.selection.is_empty() {
            self.paint_selection(c);
        }
    }

    fn set_brush(&mut self, c: [u8; 3]) {
        self.brush = c;
        self.picker.set(c);
    }

    /// Linked over 2.4G: same as a USB connect (reads come from the app's
    /// saved copy), with live lighting hidden.
    pub(crate) fn enter_wireless(&mut self) {
        self.on_connect();
        self.wireless = true;
        self.status = None;
    }

    /// What was said about the keyboard that was here before.
    pub fn new_keyboard(&mut self) {
        self.status = None;
        self.sending = false;
        self.sent = None;
    }

    /// A keyboard connected: load its lighting when the tab is shown.
    pub fn on_connect(&mut self) {
        self.wireless = false;
        self.need_rgb = true;
        // Unwritten edits survive a reconnect.
        self.touched = self.unwritten();
        self.perkey_loaded = false;
        self.perkey_edited = self.perkey != self.baseline_perkey;
    }

    /// The keyboard's current lighting; ignored once the user has changed something.
    pub fn on_rgb(&mut self, r: Result<RgbState, String>) {
        let Ok(s) = r else { return }; // keep the remembered settings
        self.baseline_state = s;
        if self.touched {
            return;
        }
        if s.mode == MODE_PER_KEY && !self.perkey_loaded {
            self.need_read = true;
        }
        self.picker = PickerState::new([s.color.r, s.color.g, s.color.b]);
        self.state = s;
    }

    /// A profile was applied: the keyboard now holds exactly this. With `keep`,
    /// what is unwritten here stays. Undo brings back the colours it replaces.
    pub fn on_profile(&mut self, s: RgbState, perkey: &PerKeyMap, keep: bool) {
        self.end_edit();
        let keep_state = keep && self.unwritten();
        let keep_colours = keep && self.replaced_by(perkey);
        self.baseline_state = s;
        self.baseline_perkey = perkey.clone();
        self.perkey_loaded = true;
        self.need_rgb = false;
        self.sending = false;
        self.sent = None;
        if !keep_colours {
            if self.perkey != *perkey {
                self.undo
                    .push(std::mem::replace(&mut self.perkey, perkey.clone()));
                self.redo.clear();
            }
            self.perkey_edited = false;
        }
        if !keep_state {
            self.state = s;
            self.picker = PickerState::new([s.color.r, s.color.g, s.color.b]);
            self.touched = false;
            self.status = None;
            if s.mode != MODE_PER_KEY {
                self.last_effect = s.mode;
            }
        }
    }

    /// The per-key colours as JSON for storage.
    pub fn perkey_json(&self) -> String {
        perkey_json(&self.perkey).to_string()
    }

    /// The keyboard's per-key page. An empty page keeps what the app remembers.
    pub fn on_perkey(&mut self, r: Result<Box<Layer9>, String>) {
        match r {
            Ok(page) => {
                self.perkey_loaded = true;
                if self.perkey_edited {
                    return;
                }
                let read: PerKeyMap = decode_perkey(&page)
                    .into_iter()
                    .enumerate()
                    .filter(|(s, _)| LED_SLOTS.contains(s))
                    .filter_map(|(s, c)| Some((s, c?)))
                    .filter(|(_, c)| *c != [0, 0, 0])
                    .collect();
                if !read.is_empty() {
                    self.perkey = read;
                    self.undo.clear();
                    self.redo.clear();
                    self.baseline_perkey = self.perkey.clone();
                } else {
                    self.baseline_perkey.clear();
                }
            }
            // Over 2.4G with no saved copy: keep the colours the app holds.
            Err(_) if self.wireless => self.perkey_loaded = true,
            Err(e) => self.status = Some(Err(format!("Couldn't read the key colours: {e}"))),
        }
    }

    /// Settings and favourites as JSON for storage.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "state": state_json(&self.state),
            "favourites": self.favourites.iter().map(|f| {
                let mut v = serde_json::json!({
                    "name": f.name,
                    "state": state_json(&f.state),
                });
                if let Some(p) = &f.perkey {
                    v["perkey"] = perkey_json(p);
                }
                v
            }).collect::<Vec<_>>(),
            "recent": self.recent,
            "last_effect": self.last_effect,
            "written": perkey_json(&self.baseline_perkey),
            "groups": self.groups.iter()
                .map(|(n, s)| serde_json::json!({"name": n, "slots": s}))
                .collect::<Vec<_>>(),
        })
        .to_string()
    }

    /// The Fn layer read from the board, for keys that only exist there.
    pub fn set_fn_map(&mut self, map: Option<&[KeyBinding]>) {
        let map = map.unwrap_or(&[]);
        if self.fn_map != map {
            self.fn_map = map.to_vec();
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut Ui,
        layout: &LayoutDef,
        legends: LegendSet,
        keymap: Option<&[KeyBinding]>,
        send: &dyn Fn(Cmd),
    ) {
        if self.need_rgb {
            self.need_rgb = false;
            send(Cmd::ReadRgb);
        }
        let before = self.state;
        self.ui_inner(ui, layout, legends, keymap, send);
        if self.state != before {
            self.mark_dirty();
        }
    }

    /// Effects or per key at the left, writing at the right.
    pub fn toolbar(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        let before = self.state;
        let mut mode_tab = self.state.mode == MODE_PER_KEY;
        if theme::segmented(ui, &mut mode_tab, &[(false, "Effects"), (true, "Per key")]) {
            if mode_tab {
                self.last_effect = self.state.mode;
                self.state.mode = MODE_PER_KEY;
                if !self.perkey_loaded {
                    self.need_read = true;
                }
                self.picker.set(self.brush);
            } else {
                self.state.mode = self.last_effect;
                let c = self.state.color;
                self.picker.set([c.r, c.g, c.b]);
            }
            self.picking = false;
        }
        if self.state != before {
            self.mark_dirty();
        }
        let per_key = self.state.mode == MODE_PER_KEY;
        let unsaved = self.unwritten() && !self.sending;
        let mut go = false;
        theme::at_right(ui, |ui| {
            let can = !self.sending && (!per_key || self.perkey_loaded);
            go = theme::primary(ui, "Write to keyboard", can).clicked();
            if unsaved {
                theme::state(ui, theme::WAITING, "Not written");
            }
        });
        if go {
            self.end_edit();
            self.sent = Some((self.state, per_key.then(|| self.perkey.clone())));
            self.sending = true;
            self.status = None;
            if per_key {
                send(Cmd::WritePerKey {
                    changes: LED_SLOTS
                        .iter()
                        .map(|s| (*s, self.perkey.get(s).copied()))
                        .collect(),
                    state: self.state,
                });
            } else {
                send(Cmd::SetRgb(self.state));
            }
        }
    }

    fn ui_inner(
        &mut self,
        ui: &mut Ui,
        layout: &LayoutDef,
        legends: LegendSet,
        keymap: Option<&[KeyBinding]>,
        send: &dyn Fn(Cmd),
    ) {
        let valid = lighting_tools::all_keys(layout);
        self.selection.retain(|s| valid.contains(s));

        let per_key = self.state.mode == MODE_PER_KEY;
        if per_key && self.need_read {
            self.need_read = false;
            send(Cmd::ReadPerKey);
        }
        // The line above the board; its place is kept when it is empty.
        match &self.status {
            Some(Ok(())) => theme::note(ui, true, "Saved to the keyboard."),
            Some(Err(e)) => theme::note(ui, false, &format!("Couldn't send: {e}")),
            None if per_key => {
                theme::small(
                    ui,
                    "Drag to paint. Shift-click to select. Right-click to pick up a colour.",
                );
            }
            None => {}
        }

        let s = self.state;
        let off = mode_name(s.mode).eq_ignore_ascii_case("off");
        let t = ui.input(|i| i.time);
        let a = 60.0 + 195.0 * (s.brightness as f32 / 5.0);
        let colors: Option<HashMap<usize, Color32>> = if per_key {
            let paint = |led: usize| {
                let [r, g, b] = *self.perkey.get(&led)?;
                Some(Color32::from_rgba_unmultiplied(r, g, b, a as u8))
            };
            let mut m: HashMap<usize, Color32> = layout
                .keys
                .iter()
                .filter_map(|k| Some((k.slot, paint(led_slot(k.slot)?)?)))
                .collect();
            for f in &layout.fixed_keys {
                if let Some(led) = f.led {
                    if let Some(c) = paint(led) {
                        m.insert(led, c);
                    }
                }
            }
            Some(m)
        } else if !off && fw_preview::is_effect(s.mode) {
            self.preview.step(&s, t);
            let paint = |led: usize| {
                let (rgb, strength) = self.preview.glow(led)?;
                let [r, g, b] = rgb;
                Some(Color32::from_rgba_unmultiplied(
                    r,
                    g,
                    b,
                    (strength * 255.0) as u8,
                ))
            };
            let mut m: HashMap<usize, Color32> = layout
                .keys
                .iter()
                .filter_map(|k| Some((k.slot, paint(led_slot(k.slot)?)?)))
                .collect();
            for f in &layout.fixed_keys {
                if let Some(led) = f.led {
                    if let Some(c) = paint(led) {
                        m.insert(led, c);
                    }
                }
            }
            Some(m)
        } else {
            None
        };
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(if per_key {
                500
            } else {
                33
            }));
        let reactive = !per_key && !off && fw_preview::reacts_to_keys(s.mode);
        let empty = HashMap::new();
        // On a very wide window the controls sit in the empty margins
        // beside the board, so the board keeps its size and place.
        let side = side_room(ui);
        let selection = self.selection.clone();
        let board = |ui: &mut Ui| {
            Keyboard {
                layout,
                legends,
                selected: None,
                overrides: &empty,
                built_in: &empty,
                colors: colors.as_ref(),
                clickable: per_key || reactive,
                swappable: None,
            }
            .show_with(
                ui,
                ShowOpts {
                    selection: per_key.then_some(&selection),
                    click_lit: true,
                    enabled: |slot| led_slot(slot).is_some(),
                    brush: per_key,
                    lighting: true,
                    ..ShowOpts::default()
                },
            )
        };
        let clicked = board(ui);
        if let Some((left, right)) = side {
            let top = egui::Layout::top_down(egui::Align::Min);
            let mut l = ui.new_child(egui::UiBuilder::new().max_rect(left).layout(top));
            let mut r = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(top));
            if per_key {
                theme::panel(&mut l, |ui| self.per_key_tools(ui, layout));
                l.add_space(theme::GAP);
                theme::panel(&mut l, |ui| self.groups(ui, layout));
                theme::panel(&mut r, |ui| self.per_key_colour(ui));
                r.add_space(theme::GAP);
                theme::panel(&mut r, |ui| self.fills(ui, layout));
            } else {
                theme::panel(&mut l, |ui| self.effect_list(ui, layout, 2));
                theme::panel(&mut r, |ui| self.effect_colour(ui));
                r.add_space(theme::GAP);
                theme::panel(&mut r, |ui| self.levels(ui));
            }
        }
        if per_key {
            self.stop_watcher();
            self.preview.release_all();
            self.board_input(ui, layout, clicked);
            if side.is_none() {
                ui.add_space(6.0);
                self.per_key_ui(ui, layout);
            }
        } else {
            if let Some(led) = clicked.filter(|_| reactive).and_then(led_slot) {
                self.preview.press(led, t);
            }
            if reactive {
                self.real_keys(ui, layout, legends, keymap, t);
            } else {
                self.stop_watcher();
                self.preview.release_all();
            }
            if side.is_none() {
                ui.add_space(6.0);
                self.effects_ui(ui, layout);
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.end_edit();
            if let Some(c) = self.pending_recent.take() {
                self.remember(c);
            }
        }
        ui.add_space(theme::GAP);
        if self.wireless {
            theme::panel(ui, |ui| self.favourites_ui(ui));
            return;
        }
        theme::columns(ui, &[400.0, 560.0], theme::GAP, |ui, i| {
            theme::panel(ui, |ui| match i {
                0 => self.favourites_ui(ui),
                _ => self.live.ui(ui, layout),
            })
        });
    }

    /// Key presses light the matching board key. The keyboard's own reports
    /// (read-only) cover every key, also Caps Lock, Win, left and right
    /// modifiers, and work without focus; their layout is not confirmed on
    /// hardware, so key events in this window stay as the fallback. The two ISO
    /// keys without a key event are known by what they type.
    fn real_keys(
        &mut self,
        ui: &Ui,
        layout: &LayoutDef,
        legends: LegendSet,
        keymap: Option<&[KeyBinding]>,
        now: f64,
    ) {
        if ui.ctx().wants_keyboard_input() {
            // Typing in one of this app's text fields is not a key test.
            self.release_watched();
            self.preview.release_all();
            return;
        }
        if self.poll_watcher(layout, keymap) {
            // Reports are exact; only the typed-character keys need the window.
            self.text_keys(ui, layout, legends, now);
            return;
        }
        for e in ui.input(|i| i.events.clone()) {
            match e {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat: false,
                    ..
                } => {
                    let Some(u) = crate::key_tester::usage_of(physical_key.unwrap_or(key)) else {
                        continue;
                    };
                    for led in crate::key_tester::slots_for(layout, keymap, u)
                        .into_iter()
                        .filter_map(led_slot)
                    {
                        self.preview.key(led, pressed);
                    }
                }
                egui::Event::WindowFocused(false) => self.preview.release_all(),
                _ => {}
            }
        }
        self.text_keys(ui, layout, legends, now);
    }

    /// Keys known by the character they type (ISO `<` and `#`), as a flash.
    fn text_keys(&mut self, ui: &Ui, layout: &LayoutDef, legends: LegendSet, now: f64) {
        if ui.ctx().wants_keyboard_input() {
            return;
        }
        for e in ui.input(|i| i.events.clone()) {
            if let egui::Event::Text(t) = e {
                for c in t.chars() {
                    if let Some(u @ (0x32 | 0x64)) = nd75_data::typing::usage_of_char(c, legends) {
                        for led in crate::key_tester::slots_for(layout, None, u)
                            .into_iter()
                            .filter_map(led_slot)
                        {
                            self.preview.press(led, now);
                        }
                    }
                }
            }
        }
    }

    /// Start the reader if needed and apply its report to the board. Returns
    /// true while reports are arriving.
    fn poll_watcher(&mut self, layout: &LayoutDef, keymap: Option<&[KeyBinding]>) -> bool {
        if fake_mode() {
            return false;
        }
        // The thread ends when idle or on failure; a failed one is not retried.
        if self.watcher.as_ref().is_some_and(|w| w.done()) {
            if self.watcher.as_ref().is_some_and(|w| w.failed()) {
                return false;
            }
            self.watcher = None;
        }
        let w = self
            .watcher
            .get_or_insert_with(nd75_protocol::input::Watcher::start);
        if !w.reporting() {
            return false;
        }
        let now = lit_slots(layout, keymap, &self.fn_map, &w.held());
        for s in self.watched.difference(&now) {
            if let Some(led) = led_slot(*s) {
                self.preview.key(led, false);
            }
        }
        for s in &now {
            if let Some(led) = led_slot(*s) {
                self.preview.key(led, true);
            }
        }
        self.watched = now;
        true
    }

    /// Stop reading the keyboard and let go of the keys it held.
    fn stop_watcher(&mut self) {
        self.watcher = None;
        self.release_watched();
    }

    fn release_watched(&mut self) {
        for s in std::mem::take(&mut self.watched) {
            if let Some(led) = led_slot(s) {
                self.preview.key(led, false);
            }
        }
    }

    /// Clicks, strokes and shortcuts on the board.
    fn board_input(&mut self, ui: &mut Ui, layout: &LayoutDef, clicked: Option<usize>) {
        let m = ui.input(|i| i.modifiers);
        let (hits, began) = crate::keyboard::take_brush(ui.ctx());
        if m.shift || m.command || m.ctrl {
            if let Some(slot) = clicked {
                if !self.selection.remove(&slot) {
                    self.selection.insert(slot);
                }
            }
        } else {
            // A new stroke replaces the selection; the keys it passes over
            // are painted and stay selected.
            if began {
                self.selection.clear();
            }
            if !hits.is_empty() {
                let c = self.brush;
                self.begin_edit();
                for slot in hits {
                    self.selection.insert(slot);
                    if let Some(led) = led_slot(slot) {
                        self.put(led, c);
                    }
                }
                self.remember_later(c);
            }
        }
        if let Some(slot) = crate::keyboard::take_secondary(ui.ctx()) {
            if let Some(c) = led_slot(slot).and_then(|l| self.perkey.get(&l)).copied() {
                self.set_brush(c);
            }
        }
        if !ui.ctx().wants_keyboard_input() {
            let (undo_key, redo_key, all, none, del) = ui.input(|i| {
                let cmd = i.modifiers.command;
                (
                    cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                    cmd && (i.key_pressed(egui::Key::Y)
                        || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                    cmd && i.key_pressed(egui::Key::A),
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::Delete),
                )
            });
            if undo_key {
                self.undo_step();
            }
            if redo_key {
                self.redo_step();
            }
            if all {
                self.selection = lighting_tools::all_keys(layout);
            }
            if none {
                self.selection.clear();
            }
            if del {
                self.clear_selected();
            }
        }
    }

    fn clear_selected(&mut self) {
        self.begin_edit();
        for led in self.selection.clone().iter().filter_map(|s| led_slot(*s)) {
            self.perkey.remove(&led);
        }
    }

    /// Below the board: three panels, or two columns when the window is narrow.
    fn effects_ui(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        if ui.available_width() >= 1140.0 {
            theme::columns(ui, &[508.0, 330.0, 330.0], theme::GAP, |ui, i| {
                theme::panel(ui, |ui| match i {
                    0 => self.effect_list(ui, layout, 3),
                    1 => self.effect_colour(ui),
                    _ => self.levels(ui),
                })
            });
        } else {
            theme::columns(ui, &[340.0, 330.0], theme::GAP, |ui, i| match i {
                0 => theme::panel(ui, |ui| self.effect_list(ui, layout, 2)),
                _ => {
                    theme::panel(ui, |ui| self.effect_colour(ui));
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.levels(ui));
                }
            });
        }
    }

    fn effect_list(&mut self, ui: &mut Ui, layout: &LayoutDef, cols: usize) {
        theme::heading(ui, "Effect");
        // Single off is left out of the list: it is too faint to be useful.
        // A board that already uses it keeps it.
        let (modes, names): (Vec<usize>, Vec<&str>) = LIGHTING_MODE_NAMES
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != HIDDEN_MODE || self.state.mode as usize == *i)
            .map(|(i, n)| (i, *n))
            .unzip();
        let at = modes.iter().position(|m| *m == self.state.mode as usize);
        // Each tile shows its effect on a small board, in the chosen colour.
        let now = ui.input(|i| i.time);
        self.icons.begin(&self.state, now);
        let icons = &mut self.icons;
        let lead = crate::effect_icon::SIZE.x + 8.0;
        let hit = theme::tiles(
            ui,
            "effects",
            &names,
            at,
            cols,
            lead,
            |ui, n, room, hover| {
                let moving = hover || at == Some(n);
                icons.show(ui, layout, modes[n] as u8, room, moving, now);
            },
        );
        if let Some(i) = hit.map(|n| modes[n]) {
            self.state.mode = i as u8;
            let dirs = mode_directions(i as u8);
            if !dirs.is_empty() && !dirs.iter().any(|(d, _)| *d == self.state.direction) {
                // The official tool's defaults: Down for Scrolling, Left for
                // the others.
                self.state.direction = if i == 9 { 3 } else { 0 };
            }
        }
    }

    fn effect_colour(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Colour");
        let uses_color = mode_uses_color(self.state.mode);
        ui.add_enabled_ui(uses_color, |ui| {
            theme::segmented(
                ui,
                &mut self.state.rainbow,
                &[(false, "Single colour"), (true, "Rainbow")],
            );
        });
        ui.add_enabled_ui(uses_color && !self.state.rainbow, |ui| {
            let cur = [self.state.color.r, self.state.color.g, self.state.color.b];
            let mut rgb = cur;
            if let Some(c) = swatches(ui, &PRESETS, Some(cur)) {
                rgb = c;
                self.picker.set(c);
            }
            if colour_button(ui, "Custom", cur, self.picking).clicked() {
                self.picking = !self.picking;
                self.picker.set(cur);
            }
            if self.picking {
                let (_, done) = colour_picker::picker(ui, &mut self.picker, &mut rgb);
                if done {
                    self.picking = false;
                }
            }
            self.state.color = Color {
                r: rgb[0],
                g: rgb[1],
                b: rgb[2],
            };
        });
    }

    fn levels(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Levels");
        theme::row(ui, "Brightness", |ui| {
            steps(ui, "brightness", &mut self.state.brightness)
        });
        theme::row(ui, "Speed", |ui| steps(ui, "speed", &mut self.state.speed));
        let dirs = mode_directions(self.state.mode);
        if !dirs.is_empty() {
            theme::row(ui, "Direction", |ui| {
                theme::segmented(ui, &mut self.state.direction, dirs)
            });
        }
    }

    /// Everything under the board in Per key: selecting, colour, fills, groups.
    fn per_key_ui(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        if ui.available_width() >= 1140.0 {
            theme::columns(ui, &[370.0, 390.0, 400.0], theme::GAP, |ui, i| match i {
                0 => theme::panel(ui, |ui| self.per_key_colour(ui)),
                1 => theme::panel(ui, |ui| self.per_key_tools(ui, layout)),
                _ => {
                    theme::panel(ui, |ui| self.fills(ui, layout));
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.groups(ui, layout));
                }
            });
        } else {
            theme::columns(ui, &[340.0, 340.0], theme::GAP, |ui, i| match i {
                0 => {
                    theme::panel(ui, |ui| self.per_key_colour(ui));
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.groups(ui, layout));
                }
                _ => {
                    theme::panel(ui, |ui| self.per_key_tools(ui, layout));
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.fills(ui, layout));
                }
            });
        }
    }

    /// Select, clear and undo.
    fn per_key_tools(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        let n = self.selection.len();
        let count = match n {
            0 => String::new(),
            1 => "1 key".to_owned(),
            n => format!("{n} keys"),
        };
        theme::heading_with(ui, "Selection", &count);
        ui.horizontal_wrapped(|ui| {
            if theme::secondary(ui, "All", true).clicked() {
                self.selection = lighting_tools::all_keys(layout);
            }
            if theme::secondary(ui, "None", n > 0).clicked() {
                self.selection.clear();
            }
            if theme::secondary(ui, "Invert", true).clicked() {
                self.selection = lighting_tools::invert(layout, &self.selection);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for q in Quick::ALL {
                if theme::secondary(ui, q.name(), true).clicked() {
                    let group = lighting_tools::quick_select(layout, q);
                    if group.is_subset(&self.selection) {
                        self.selection.retain(|s| !group.contains(s));
                    } else {
                        self.selection.extend(group);
                    }
                }
            }
        });
        ui.add_space(4.0);
        theme::heading(ui, "Edit");
        ui.horizontal_wrapped(|ui| {
            if theme::secondary(ui, "Undo", !self.undo.is_empty()).clicked() {
                self.undo_step();
            }
            if theme::secondary(ui, "Redo", !self.redo.is_empty()).clicked() {
                self.redo_step();
            }
            if theme::secondary(ui, "Clear selected", n > 0).clicked() {
                self.clear_selected();
            }
            if theme::secondary(ui, "Clear all", !self.perkey.is_empty()).clicked() {
                self.begin_edit();
                self.perkey.clear();
            }
        });
    }

    /// Brush colour, recent colours, custom colour and brightness.
    fn per_key_colour(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Colour");
        let mut row: Vec<[u8; 3]> = PRESETS.to_vec();
        row.push([0, 0, 0]);
        if let Some(c) = swatches(ui, &row, Some(self.brush)) {
            self.choose(c);
        }
        if !self.recent.is_empty() {
            theme::row(ui, "Recent", |ui| {
                if let Some(c) = swatches(ui, &self.recent.clone(), Some(self.brush)) {
                    self.choose(c);
                }
            });
        }
        let mut rgb = self.brush;
        if colour_button(ui, "Custom", rgb, self.picking).clicked() {
            self.picking = !self.picking;
            self.picker.set(rgb);
        }
        if self.picking {
            let (changed, done) = colour_picker::picker(ui, &mut self.picker, &mut rgb);
            if changed {
                self.choose(rgb);
            }
            if done {
                self.picking = false;
            }
        }
        theme::row(ui, "Brightness", |ui| {
            steps(ui, "brightness", &mut self.state.brightness)
        });
    }

    /// Gradient and rainbow over the selected keys.
    fn fills(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        let some = !self.selection.is_empty();
        const ACROSS: [(&str, Direction); 4] = [
            ("Across", Direction::Horizontal),
            ("Down", Direction::Vertical),
            ("Diagonal", Direction::Diagonal),
            ("Centre", Direction::Radial),
        ];
        theme::heading(ui, "Gradient");
        let mut ends: Vec<[u8; 3]> = PRESETS.to_vec();
        for c in &self.recent {
            if !ends.contains(c) {
                ends.push(*c);
            }
        }
        ui.horizontal(|ui| {
            swatch(ui, self.brush, 20.0, false, None);
            ui.label("to");
            ui.vertical(|ui| {
                if let Some(c) = swatches(ui, &ends, Some(self.grad_end)) {
                    self.grad_end = c;
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            for (text, dir) in ACROSS {
                if theme::secondary(ui, text, some).clicked() {
                    self.begin_edit();
                    let (from, to) = (self.brush, self.grad_end);
                    for (slot, c) in
                        lighting_tools::gradient(layout, &self.selection, from, to, dir)
                    {
                        if let Some(led) = led_slot(slot) {
                            self.put(led, c);
                        }
                    }
                    self.remember_later(from);
                }
            }
        });
        ui.add_space(4.0);
        theme::heading(ui, "Rainbow");
        ui.push_id("rainbow", |ui| {
            ui.horizontal_wrapped(|ui| {
                for (text, dir) in ACROSS {
                    if dir == Direction::Diagonal {
                        continue;
                    }
                    if theme::secondary(ui, text, some).clicked() {
                        self.begin_edit();
                        for (slot, c) in lighting_tools::rainbow(layout, &self.selection, dir) {
                            if let Some(led) = led_slot(slot) {
                                self.put(led, c);
                            }
                        }
                    }
                }
            });
        });
    }

    /// Named selections.
    fn groups(&mut self, ui: &mut Ui, layout: &LayoutDef) {
        theme::heading(ui, "Groups");
        ui.horizontal(|ui| {
            ui.add(
                theme::field(&mut self.group_name)
                    .hint_text("Name")
                    .char_limit(24)
                    .desired_width(160.0),
            );
            let ok = !self.group_name.trim().is_empty() && !self.selection.is_empty();
            if theme::secondary(ui, "Save", ok).clicked() {
                let name = self.group_name.trim().to_owned();
                let mut slots: Vec<usize> = self.selection.iter().copied().collect();
                slots.sort_unstable();
                self.groups.retain(|(n, _)| *n != name);
                self.groups.push((name, slots));
                self.group_name.clear();
            }
        });
        let valid = lighting_tools::all_keys(layout);
        let mut remove = None;
        for (i, (name, slots)) in self.groups.iter().enumerate() {
            item_row(ui, |ui| {
                theme::at_right(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if theme::quiet(ui, "Delete", true).clicked() {
                        remove = Some(i);
                    }
                    if theme::quiet(ui, "Select", true).clicked() {
                        self.selection = slots
                            .iter()
                            .copied()
                            .filter(|s| valid.contains(s))
                            .collect();
                    }
                    rest_of_row(ui, name);
                });
            });
        }
        if let Some(i) = remove {
            self.groups.remove(i);
        }
    }

    fn favourites_ui(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Favourites");
        ui.horizontal(|ui| {
            ui.add(
                theme::field(&mut self.fav_name)
                    .hint_text("Name")
                    .char_limit(40)
                    .desired_width(160.0),
            );
            let name = self.fav_name.trim().to_owned();
            if theme::secondary(ui, "Save", !name.is_empty()).clicked() {
                let pk = (self.state.mode == MODE_PER_KEY).then(|| self.perkey.clone());
                save_favourite(&mut self.favourites, &name, self.state, pk);
                self.fav_name.clear();
            }
        });
        let mut apply = None;
        let mut delete = None;
        for (i, f) in self.favourites.iter().enumerate() {
            item_row(ui, |ui| {
                favourite_chip(ui, f);
                theme::at_right(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if theme::quiet(ui, "Delete", true).clicked() {
                        delete = Some(i);
                    }
                    if theme::quiet(ui, "Use", true).clicked() {
                        apply = Some(i);
                    }
                    ui.label(RichText::new(mode_name(f.state.mode)).color(MUTED));
                    ui.add_space(8.0);
                    rest_of_row(ui, &f.name);
                });
            });
        }
        if let Some(i) = apply {
            self.state = self.favourites[i].state;
            if let Some(p) = self.favourites[i].perkey.clone() {
                self.begin_edit();
                self.perkey = p;
                self.perkey_loaded = true;
                self.perkey_edited = true;
            }
            let c = self.state.color;
            if self.state.mode == MODE_PER_KEY {
                self.picker.set(self.brush);
            } else {
                self.picker.set([c.r, c.g, c.b]);
            }
        }
        if let Some(i) = delete {
            self.favourites.remove(i);
        }
    }
}

/// The colours of a favourite as a small strip.
fn favourite_chip(ui: &mut Ui, f: &Favourite) {
    let c = f.state.color;
    let mut cols: Vec<[u8; 3]> = Vec::new();
    if let Some(p) = &f.perkey {
        for c in p.values() {
            if !cols.contains(c) && cols.len() < 6 {
                cols.push(*c);
            }
        }
    }
    if cols.is_empty() {
        cols.push([c.r, c.g, c.b]);
    }
    let size = egui::vec2(24.0, 14.0);
    let seg = size.x / cols.len() as f32;
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    for (n, c) in cols.iter().enumerate() {
        let r = egui::Rect::from_min_size(
            rect.min + egui::vec2(seg * n as f32, 0.0),
            egui::vec2(seg, size.y),
        );
        ui.painter()
            .rect_filled(r, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
    }
    ui.painter().rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0_f32, Color32::from_black_alpha(60)),
        egui::StrokeKind::Inside,
    );
}

/// A run of colour squares; the clicked one. Black is the Off swatch.
pub(crate) fn swatches(ui: &mut Ui, list: &[[u8; 3]], chosen: Option<[u8; 3]>) -> Option<[u8; 3]> {
    let mut hit = None;
    // A little smaller where that keeps them on one line.
    let each = (ui.available_width() + 6.0) / list.len().max(1) as f32 - 6.0;
    let size = if each < 20.0 {
        24.0
    } else {
        each.min(26.0).floor()
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for c in list {
            let label = (*c == [0, 0, 0]).then_some("Off");
            if swatch(ui, *c, size, chosen == Some(*c), label).clicked() {
                hit = Some(*c);
            }
        }
    });
    hit
}

/// A colour square; `label` is drawn on it (for the Off swatch).
pub(crate) fn swatch(
    ui: &mut Ui,
    c: [u8; 3],
    size: f32,
    chosen: bool,
    label: Option<&str>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let p = ui.painter();
    if chosen {
        p.rect_stroke(
            rect.expand(1.0),
            theme::RADIUS,
            egui::Stroke::new(2.0_f32, theme::TEXT),
            egui::StrokeKind::Outside,
        );
    }
    p.rect(
        rect,
        5.0,
        Color32::from_rgb(c[0], c[1], c[2]),
        egui::Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
        egui::StrokeKind::Inside,
    );
    if let Some(t) = label {
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            t,
            egui::FontId::proportional(11.0),
            Color32::from_gray(210),
        );
    }
    resp
}

fn save_favourite(
    list: &mut Vec<Favourite>,
    name: &str,
    state: RgbState,
    perkey: Option<PerKeyMap>,
) {
    match list.iter_mut().find(|f| f.name == name) {
        Some(f) => {
            f.state = state;
            f.perkey = perkey;
        }
        None => list.push(Favourite {
            name: name.to_owned(),
            state,
            perkey,
        }),
    }
}

pub(crate) fn perkey_json(m: &PerKeyMap) -> serde_json::Value {
    serde_json::Value::Array(
        m.iter()
            .map(|(s, c)| serde_json::json!([s, colour_picker::hex(*c)]))
            .collect(),
    )
}

pub(crate) fn perkey_from_json(v: &serde_json::Value) -> Option<PerKeyMap> {
    let mut out = PerKeyMap::new();
    for e in v.as_array()? {
        let slot = e.get(0)?.as_u64()? as usize;
        let c = colour_picker::parse_hex(e.get(1)?.as_str()?)?;
        if LED_SLOTS.contains(&slot) {
            out.insert(slot, c);
        }
    }
    Some(out)
}

fn parse_perkey(s: &str) -> Option<PerKeyMap> {
    perkey_from_json(&serde_json::from_str(s).ok()?)
}

pub(crate) fn state_json(s: &RgbState) -> serde_json::Value {
    serde_json::json!({
        "mode": s.mode,
        "color": format!("#{:02x}{:02x}{:02x}", s.color.r, s.color.g, s.color.b),
        "rainbow": s.rainbow,
        "brightness": s.brightness,
        "speed": s.speed,
        "direction": s.direction,
    })
}

pub(crate) fn state_from_json(v: &serde_json::Value) -> Option<RgbState> {
    let n = |k: &str| v.get(k).and_then(|x| x.as_u64());
    let [r, g, b] = colour_picker::parse_hex(v.get("color")?.as_str()?)?;
    let mode = n("mode")? as u8;
    if mode > MODE_PER_KEY {
        return None;
    }
    let direction = n("direction")? as u8;
    // Keep only directions the effect offers.
    let dirs = mode_directions(mode);
    let direction = if dirs.is_empty() || dirs.iter().any(|(d, _)| *d == direction) {
        direction
    } else {
        dirs[0].0
    };
    Some(RgbState {
        mode,
        color: Color { r, g, b },
        rainbow: v.get("rainbow")?.as_bool()?,
        brightness: (n("brightness")? as u8).clamp(1, 5),
        speed: (n("speed")? as u8).clamp(1, 5),
        direction,
    })
}

fn parse_stored(s: &str) -> Option<(RgbState, Vec<Favourite>)> {
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let state = state_from_json(v.get("state")?)?;
    let favs = v
        .get("favourites")
        .and_then(|f| f.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|f| {
                    Some(Favourite {
                        name: f.get("name")?.as_str()?.to_owned(),
                        state: state_from_json(f.get("state")?)?,
                        perkey: f.get("perkey").and_then(perkey_from_json),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some((state, favs))
}

#[derive(Default)]
struct Extras {
    recent: Vec<[u8; 3]>,
    groups: Vec<(String, Vec<usize>)>,
    last_effect: u8,
    /// The per-key colours last written.
    written: Option<PerKeyMap>,
}

fn parse_extras(s: &str) -> Extras {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else {
        return Extras::default();
    };
    let recent = v
        .get("recent")
        .and_then(|r| serde_json::from_value::<Vec<[u8; 3]>>(r.clone()).ok())
        .unwrap_or_default();
    let groups = v
        .get("groups")
        .and_then(|g| g.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|g| {
                    let name = g.get("name")?.as_str()?.to_owned();
                    let slots = serde_json::from_value(g.get("slots")?.clone()).ok()?;
                    Some((name, slots))
                })
                .collect()
        })
        .unwrap_or_default();
    let last_effect = v
        .get("last_effect")
        .and_then(|x| x.as_u64())
        .filter(|m| *m < MODE_PER_KEY as u64)
        .unwrap_or(0) as u8;
    Extras {
        recent,
        groups,
        last_effect,
        written: v.get("written").and_then(perkey_from_json),
    }
}

/// Levels 1 to 5 as joined boxes, like the keyboard's own five steps.
pub(crate) fn steps(ui: &mut Ui, id: &str, value: &mut u8) -> bool {
    let opts: Vec<(u8, String)> = (1..=5).map(|v| (v, v.to_string())).collect();
    let refs: Vec<(u8, &str)> = opts.iter().map(|(v, t)| (*v, t.as_str())).collect();
    ui.push_id(id, |ui| theme::segmented(ui, value, &refs))
        .inner
}

/// Keymap slots whose current binding sends one of the held usages. The
/// keyboard reports the usage a key sends, so a remap is undone by looking
/// the usage up in the keymap read from the board (default keymap until read).
/// A usage no base-layer key sends is looked up on the Fn layer. Whether Fn is
/// held is not reported, so a usage that exists on both layers counts as base.
fn lit_slots(
    layout: &LayoutDef,
    keymap: Option<&[KeyBinding]>,
    fn_map: &[KeyBinding],
    held: &std::collections::BTreeSet<u8>,
) -> HashSet<usize> {
    held.iter()
        .flat_map(|u| {
            let base = crate::key_tester::slots_for(layout, keymap, *u);
            if base.is_empty() {
                crate::key_tester::slots_for_fn(layout, fn_map, *u)
            } else {
                base
            }
        })
        .collect()
}

fn fake_mode() -> bool {
    std::env::var_os("ND75_FAKE").is_some_and(|v| v != "0")
}

/// Page margins (left, right) free for control panels beside the board, as
/// rectangles starting at the board's top. `None` unless both margins are
/// wide enough.
fn side_room(ui: &Ui) -> Option<(egui::Rect, egui::Rect)> {
    const MIN_PANEL: f32 = 290.0;
    const GAP: f32 = 24.0;
    const EDGE: f32 = 4.0;
    let (outer_l, outer_r) = ui
        .ctx()
        .data(|d| d.get_temp::<(f32, f32)>(egui::Id::new(crate::keyboard::PAGE_OUTER)))?;
    let col = ui.max_rect();
    let room = (col.left() - outer_l).min(outer_r - col.right()) - GAP - EDGE;
    if room < MIN_PANEL {
        return None;
    }
    let w = room.min(360.0);
    let top = ui.cursor().top() + 8.0;
    let size = egui::vec2(w, 4000.0);
    let left = egui::Rect::from_min_size(egui::pos2(col.left() - GAP - w, top), size);
    let right = egui::Rect::from_min_size(egui::pos2(col.right() + GAP, top), size);
    Some((left, right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_usage_only_on_the_fn_layer_lights_its_fn_key() {
        let l = nd75_data::layout::layout(nd75_data::layout::Variant::Iso);
        let q = l.keys[0].slot;
        let mut fn_map = vec![KeyBinding::default(); 144];
        // Media-page-free check: bind a key on Fn to F20 (usage 0x6f), which
        // no base key sends.
        fn_map[q] = KeyBinding {
            page: nd75_protocol::keycodes::KeyPage::Keyboard,
            usage_low: 0x6f,
            ..KeyBinding::default()
        };
        let held = std::collections::BTreeSet::from([0x6f]);
        assert!(lit_slots(&l, None, &[], &held).is_empty());
        assert!(lit_slots(&l, None, &fn_map, &held).contains(&q));
    }

    #[test]
    fn held_usages_light_the_slot_that_sends_them() {
        let l = nd75_data::layout::layout(nd75_data::layout::Variant::Iso);
        let held: std::collections::BTreeSet<u8> = [0xe1, 0xe5, 0x39].into();
        let lit = lit_slots(&l, None, &[], &held);
        assert_eq!(lit.len(), 3);
        let q = l
            .keys
            .iter()
            .find(|k| k.default_base == KeyBinding::key(0x14))
            .unwrap()
            .slot;
        let mut map = vec![KeyBinding::default(); 144];
        map[q] = KeyBinding::key(0x04);
        let a: std::collections::BTreeSet<u8> = [0x04].into();
        assert!(lit_slots(&l, Some(&map), &[], &a).contains(&q));
    }

    #[test]
    fn settings_and_favourites_round_trip() {
        let mut t = LightingTab::new(None, None);
        t.state = RgbState {
            mode: 9,
            color: Color { r: 1, g: 2, b: 3 },
            rainbow: true,
            brightness: 2,
            speed: 4,
            direction: 2,
        };
        save_favourite(&mut t.favourites, "Night", t.state, None);
        let back = LightingTab::new(Some(t.to_json()), Some(t.perkey_json()));
        assert_eq!(back.state, t.state);
        assert_eq!(back.favourites, t.favourites);
    }

    #[test]
    fn saving_under_an_existing_name_replaces_it() {
        let mut l = Vec::new();
        save_favourite(&mut l, "A", DEFAULT_RGB_STATE, None);
        let other = RgbState {
            mode: 3,
            ..DEFAULT_RGB_STATE
        };
        save_favourite(&mut l, "A", other, None);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].state, other);
    }

    #[test]
    fn bad_storage_falls_back_to_defaults() {
        for bad in ["", "nope", "{}", r#"{"state":{"mode":99}}"#] {
            let t = LightingTab::new(Some(bad.into()), None);
            assert_eq!(t.state, DEFAULT_RGB_STATE);
            assert!(t.favourites.is_empty());
        }
    }

    #[test]
    fn stored_values_are_clamped() {
        let j = r##"{"state":{"mode":9,"color":"#ffffff","rainbow":false,"brightness":0,"speed":99,"direction":0}}"##;
        let t = LightingTab::new(Some(j.into()), None);
        assert_eq!(t.state.brightness, 1);
        assert_eq!(t.state.speed, 5);
        assert_eq!(t.state.direction, 2);
    }

    #[test]
    fn perkey_colours_and_favourites_round_trip() {
        let mut t = LightingTab::new(None, None);
        t.state.mode = MODE_PER_KEY;
        t.perkey.insert(1, [255, 0, 0]);
        t.perkey.insert(121, [1, 2, 3]);
        save_favourite(&mut t.favourites, "Mine", t.state, Some(t.perkey.clone()));
        let back = LightingTab::new(Some(t.to_json()), Some(t.perkey_json()));
        assert_eq!(back.perkey, t.perkey);
        assert_eq!(back.favourites, t.favourites);
        assert!(back.need_read);
    }

    #[test]
    fn stored_perkey_drops_slots_without_an_led() {
        let m = parse_perkey(r##"[[1,"#ff0000"],[0,"#00ff00"],[200,"#0000ff"],[107,"#ffffff"]]"##)
            .unwrap();
        assert_eq!(m.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert!(parse_perkey("nope").is_none());
    }

    #[test]
    fn a_read_page_replaces_the_map_unless_it_is_empty() {
        use nd75_protocol::perkey::{blank_perkey, patch_perkey};
        let mut t = LightingTab::new(None, None);
        t.perkey.insert(5, [9, 9, 9]);
        t.on_perkey(Ok(Box::new(blank_perkey())));
        assert_eq!(t.perkey.get(&5), Some(&[9, 9, 9]));
        let page = patch_perkey(
            &blank_perkey(),
            &[(2, Some([1, 2, 3])), (14, Some([4, 4, 4]))],
        );
        t.on_perkey(Ok(Box::new(page)));
        // Slot 14 has no LED, slot 5 is gone.
        assert_eq!(
            t.perkey.into_iter().collect::<Vec<_>>(),
            vec![(2, [1, 2, 3])]
        );
    }

    #[test]
    fn keyboard_state_loads_until_the_user_changes_something() {
        let mut t = LightingTab::new(None, None);
        t.on_connect();
        let read = RgbState {
            mode: 6,
            brightness: 2,
            ..DEFAULT_RGB_STATE
        };
        t.on_rgb(Ok(read));
        assert_eq!(t.state, read);
        t.touched = true;
        t.on_rgb(Ok(DEFAULT_RGB_STATE));
        assert_eq!(t.state, read);
        t.on_connect();
        assert!(t.touched, "unwritten edits survive a reconnect");
        t.state = t.baseline_state;
        t.on_connect();
        assert!(!t.touched);
        t.on_rgb(Ok(RgbState {
            mode: MODE_PER_KEY,
            ..read
        }));
        assert!(t.need_read && t.state.mode == MODE_PER_KEY);
    }

    fn paint(t: &mut LightingTab, led: usize, c: [u8; 3]) {
        t.begin_edit();
        t.put(led, c);
        t.end_edit();
    }

    #[test]
    fn writing_an_effect_leaves_the_painting_unwritten() {
        let mut t = LightingTab::new(None, None);
        paint(&mut t, 2, [1, 2, 3]);
        t.state.mode = 6;
        t.sent = Some((t.state, None));
        t.on_done(Ok(()));
        assert!(!t.unwritten(), "the effect is written");
        t.state.mode = MODE_PER_KEY;
        // Also after a restart.
        let mut t = LightingTab::new(Some(t.to_json()), Some(t.perkey_json()));
        t.baseline_state = t.state;
        assert!(t.unwritten());
        t.on_connect();
        t.sent = Some((t.state, Some(t.perkey.clone())));
        t.on_done(Ok(()));
        assert!(!t.unwritten());
        let mut t = LightingTab::new(Some(t.to_json()), Some(t.perkey_json()));
        t.baseline_state = t.state;
        assert!(!t.unwritten());
    }

    #[test]
    fn a_failed_write_stays_unwritten() {
        let mut t = LightingTab::new(None, None);
        t.state.mode = 6;
        t.sent = Some((t.state, None));
        t.on_done(Err("x".into()));
        assert!(t.unwritten() && t.sent.is_none());
    }

    #[test]
    fn a_profile_keeps_or_gives_back_what_it_would_replace() {
        let new = PerKeyMap::from([(3, [4, 5, 6])]);
        let per_key = RgbState {
            mode: MODE_PER_KEY,
            ..DEFAULT_RGB_STATE
        };
        let mut t = LightingTab::new(None, None);
        t.state = per_key;
        paint(&mut t, 2, [1, 2, 3]);
        assert!(t.replaced_by(&new));
        // By itself it only notes what the keyboard has.
        t.on_profile(per_key, &new, true);
        assert_eq!(t.perkey.get(&2), Some(&[1, 2, 3]));
        assert!(t.unwritten());
        // By hand it replaces, and Undo has the old colours.
        t.on_profile(per_key, &new, false);
        assert_eq!(t.perkey, new);
        assert!(!t.unwritten());
        t.undo_step();
        assert_eq!(t.perkey.get(&2), Some(&[1, 2, 3]));
    }

    #[test]
    fn undo_and_redo_restore_per_key_colours() {
        let mut t = LightingTab::new(None, None);
        t.begin_edit();
        t.perkey.insert(1, [1, 2, 3]);
        t.end_edit();
        t.begin_edit();
        t.perkey.insert(2, [4, 5, 6]);
        t.end_edit();
        t.undo_step();
        assert_eq!(t.perkey.len(), 1);
        t.undo_step();
        assert!(t.perkey.is_empty());
        t.redo_step();
        assert_eq!(t.perkey.get(&1), Some(&[1, 2, 3]));
        t.begin_edit();
        t.perkey.insert(3, [7, 7, 7]);
        t.end_edit();
        assert!(t.redo.is_empty());
    }

    #[test]
    fn an_edit_that_changes_nothing_leaves_no_undo_step() {
        let mut t = LightingTab::new(None, None);
        t.begin_edit();
        t.end_edit();
        assert!(t.undo.is_empty() && !t.unwritten());
        t.begin_edit();
        t.put(1, [0, 0, 0]);
        t.end_edit();
        assert!(t.undo.is_empty());
        t.begin_edit();
        t.put(1, [9, 0, 0]);
        t.put(1, [0, 0, 0]);
        t.end_edit();
        assert!(t.undo.is_empty());
    }

    #[test]
    fn unwritten_follows_the_keyboard_not_the_clicks() {
        let mut t = LightingTab::new(None, None);
        assert!(!t.unwritten());
        t.state.mode = MODE_PER_KEY;
        assert!(t.unwritten());
        t.state.mode = DEFAULT_RGB_STATE.mode;
        assert!(!t.unwritten());
        t.on_rgb(Ok(RgbState {
            mode: MODE_PER_KEY,
            ..DEFAULT_RGB_STATE
        }));
        t.begin_edit();
        t.put(2, [1, 2, 3]);
        t.end_edit();
        assert!(t.unwritten());
        t.undo_step();
        assert!(!t.unwritten());
    }

    #[test]
    fn choosing_a_colour_recolours_the_selection_in_one_undo_step() {
        let mut t = LightingTab::new(None, None);
        t.selection.insert(2);
        t.selection.insert(3);
        t.choose([9, 0, 0]);
        t.choose([0, 9, 0]);
        t.end_edit();
        assert_eq!(t.perkey.get(&2), Some(&[0, 9, 0]));
        assert_eq!(t.undo.len(), 1);
        assert_eq!(t.brush, [0, 9, 0]);
    }

    #[test]
    fn painting_black_removes_the_colour() {
        let mut t = LightingTab::new(None, None);
        t.put(4, [1, 2, 3]);
        t.put(4, [0, 0, 0]);
        assert!(t.perkey.is_empty());
    }

    #[test]
    fn a_late_read_does_not_replace_unsaved_edits() {
        use nd75_protocol::perkey::{blank_perkey, patch_perkey};
        let mut t = LightingTab::new(None, None);
        t.begin_edit();
        t.put(2, [9, 9, 9]);
        t.end_edit();
        let page = patch_perkey(&blank_perkey(), &[(3, Some([1, 2, 3]))]);
        t.on_perkey(Ok(Box::new(page)));
        assert_eq!(t.perkey.get(&2), Some(&[9, 9, 9]));
        assert!(t.perkey_loaded);
    }

    #[test]
    fn recent_colours_keep_eight_newest_first_and_round_trip() {
        let mut t = LightingTab::new(None, None);
        for i in 0..10u8 {
            t.remember([i, 0, 0]);
        }
        t.remember([5, 0, 0]);
        assert_eq!(t.recent.len(), 8);
        assert_eq!(t.recent[0], [5, 0, 0]);
        t.groups.push(("WASD".into(), vec![1, 2, 3]));
        t.last_effect = 6;
        let back = LightingTab::new(Some(t.to_json()), None);
        assert_eq!(back.recent, t.recent);
        assert_eq!(back.groups, t.groups);
        assert_eq!(back.last_effect, 6);
    }
}
