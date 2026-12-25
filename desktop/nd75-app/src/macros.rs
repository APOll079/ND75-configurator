//! Macros tab: record key presses, edit them, write them to the keyboard.
//! Works like the official configurator's Macro tab. The list is kept here
//! (saved with the app's settings); names aren't stored on the keyboard.
use crate::keymap::MacroChoice;
use crate::theme::{self, medium, MUTED, TEXT_2};
use crate::worker::Cmd;
use eframe::egui::{self, Key, Modifiers, RichText, Ui};
use nd75_data::labels::binding_label;
use nd75_data::legends::LegendSet;
use nd75_data::typing::text_to_steps;
use nd75_protocol::macros::{
    encode_macros, encoded_len, packets_needed, MacroStep, RunMode, StepKind, MAX_MACROS,
    MAX_PACKETS, MAX_STEPS, MOUSE_BUTTONS,
};
use nd75_protocol::{KeyBinding, Layer};
use std::time::Instant;

#[cfg(test)]
mod played;
pub mod rekey;
mod reset;

pub const STORAGE_KEY: &str = "macros";

/// Longest wait the editor takes for one step, in ms.
const MAX_DELAY_MS: u32 = 300_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Macro {
    pub name: String,
    pub steps: Vec<MacroStep>,
    pub mode: RunMode,
    /// For RunMode::PlayTimes, 1..=255.
    pub count: u8,
    /// The number it has on the keyboard, as last written or read.
    pub slot: Option<u8>,
    /// Keys (Fn layer?, slot) cleared for a write that didn't finish; they
    /// get this macro with the next one.
    pub waiting: Vec<(bool, u8)>,
}

/// How long the recorder waits between recorded steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intervals {
    /// The time that passed while recording.
    Default,
    /// The shortest wait.
    None,
    /// The same wait after every step (ms).
    Fixed,
}

impl Intervals {
    fn name(self) -> &'static str {
        match self {
            Intervals::Default => "Default",
            Intervals::None => "None",
            Intervals::Fixed => "Fixed",
        }
    }
}

/// The wait to store after a recorded step, in 10 ms ticks.
fn interval_ticks(mode: Intervals, fixed_ms: u32, elapsed_ms: u128) -> u16 {
    match mode {
        Intervals::Default => (elapsed_ms / 10).clamp(1, 255) as u16,
        Intervals::None => 1,
        Intervals::Fixed => (fixed_ms / 10).clamp(1, MAX_DELAY_MS / 10) as u16,
    }
}

/// How full the macro space is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fill {
    Roomy,
    /// 90 % of the events in this macro or of the packets in all.
    Nearly,
    Full,
}

fn steps_of(list: &[Macro]) -> Vec<Vec<MacroStep>> {
    list.iter().map(|m| m.steps.clone()).collect()
}

fn fill(list: &[Macro], sel: usize) -> Fill {
    let events = list.get(sel).map_or(0, |m| encoded_len(&m.steps));
    let packets = packets_needed(&steps_of(list));
    if events >= MAX_STEPS || packets >= MAX_PACKETS {
        Fill::Full
    } else if events * 100 >= MAX_STEPS * 90 || packets * 100 >= MAX_PACKETS * 90 {
        Fill::Nearly
    } else {
        Fill::Roomy
    }
}

/// Can `extra` more events go into macro `sel`? The error says why not.
fn fits(list: &[Macro], sel: usize, extra: usize) -> Result<(), String> {
    let mut all = steps_of(list);
    let Some(m) = all.get_mut(sel) else {
        return Ok(());
    };
    let events = encoded_len(m);
    if events + extra > MAX_STEPS {
        return Err(format!(
            "Macro is full: {events} of {MAX_STEPS} events used."
        ));
    }
    let filler = MacroStep {
        usage: 0,
        down: true,
        delay: 1,
        kind: StepKind::Key,
    };
    m.extend(std::iter::repeat_n(filler, extra));
    if packets_needed(&all) > MAX_PACKETS {
        return Err(format!(
            "Macro space is full: all {MAX_PACKETS} packets are used."
        ));
    }
    Ok(())
}

/// The keys that play macros as (macro number from 0, key name).
type MacroKeys = [(usize, String)];

/// The keys that play macro `n`.
fn keys_of(keys: &MacroKeys, n: usize) -> Vec<&str> {
    keys.iter()
        .filter(|(m, _)| *m == n)
        .map(|(_, k)| k.as_str())
        .collect()
}

/// The keys that play this macro, by the number it has on the keyboard.
fn keys_on<'a>(keys: &'a MacroKeys, m: &Macro) -> Vec<&'a str> {
    m.slot.map_or_else(Vec::new, |n| keys_of(keys, n.into()))
}

/// The first `max` names, then how many more.
fn short_list(names: &[&str], max: usize) -> String {
    let mut s = names[..names.len().min(max)].join(", ");
    if names.len() > max {
        s += &format!(" +{}", names.len() - max);
    }
    s
}

/// What another macro key does to a macro in this run mode
/// (docs/FIRMWARE_DECODE_6.md section 4). Only said when there can be another:
/// two keys play macros, or, with the keymap unread, there are two macros.
fn disturb_warning(mode: RunMode, keys: Option<&MacroKeys>, macros: usize) -> Option<&'static str> {
    let text = match mode {
        RunMode::StopOnNextPress => "Pressing another macro key stops it.",
        RunMode::ReleaseToStop => "Releasing another macro key ends it after this round.",
        RunMode::ClickToPlay => "Releasing another macro key plays one more step.",
        RunMode::PlayOnce | RunMode::PlayTimes => return None,
    };
    (keys.map_or(macros, <[_]>::len) >= 2).then_some(text)
}

/// A renamed macro: trimmed, never empty.
fn settle_name(typed: &str) -> Result<String, String> {
    let t = typed.trim();
    if t.is_empty() {
        Err("Name cannot be empty.".into())
    } else {
        Ok(t.to_owned())
    }
}

const EXPORT_FORMAT: &str = "nd75-macros/1";

fn export_json(list: &[Macro]) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "format": EXPORT_FORMAT,
        "macros": list_to_json(list),
    }))
    .unwrap_or_default()
}

fn import_json(text: &str) -> Result<Vec<Macro>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "This isn't a JSON file.".to_string())?;
    if v["format"].as_str() != Some(EXPORT_FORMAT) {
        return Err("This isn't an ND75 macro file.".into());
    }
    let asked = v["macros"].as_array().map_or(0, Vec::len);
    let mut list = from_json(&v["macros"].to_string());
    for m in &mut list {
        m.slot = None;
        m.waiting.clear();
    }
    if list.is_empty() || list.len() != asked {
        return Err("The file has no usable macros.".into());
    }
    for (i, m) in list.iter_mut().enumerate() {
        m.name = settle_name(&m.name).unwrap_or_else(|_| format!("Macro {}", i + 1));
    }
    Ok(list)
}

struct Recording {
    last: Instant,
    mods: Modifiers,
    /// Key capture from every window (else only this window's keys count).
    global: Option<crate::global_keys::GlobalKeys>,
}

pub struct MacrosTab {
    pub list: Vec<Macro>,
    selected: usize,
    recording: Option<Recording>,
    /// Record keys typed in other windows too.
    outside: bool,
    confirm: bool,
    text: String,
    text_note: Option<(bool, String)>,
    pub sending: bool,
    /// Linked over 2.4G: a macro set that doesn't fit the radio's frames
    /// can't be written.
    pub wireless: bool,
    /// Keys that play macros, from the keymap; None before it is read.
    pub keys: Option<Vec<(usize, String)>>,
    pub status: Option<Result<(), String>>,
    /// The list as last written, to tell whether the keyboard is behind.
    written: Option<Vec<Vec<MacroStep>>>,
    pub reading: bool,
    read_note: Option<Result<(), String>>,
    /// Read from the keyboard, waiting for the OK to replace the list.
    pending: Option<Vec<Vec<MacroStep>>>,
    intervals: Intervals,
    fixed_ms: u32,
    /// Selected row in the step list.
    step_sel: Option<usize>,
    /// Insert from the next frame: true = above the selected step.
    insert: Option<bool>,
    name_before: Option<String>,
    name_note: Option<String>,
    /// Message about space, import and export.
    io_note: Option<(bool, String)>,
    import_rx: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    /// The list and the selected macro before each change, newest last.
    undo: Vec<(Vec<Macro>, usize)>,
    /// The list as it was when the last change was finished.
    settled: (Vec<Macro>, usize),
    reset: reset::ResetBox,
    /// The list has been written to or read from a keyboard.
    synced: bool,
    /// What the keyboard holds now, as far as this run has seen.
    on_keyboard: Option<Vec<Vec<MacroStep>>>,
    /// A write failed after the keys were cleared: what their numbers refer
    /// to.
    failed: Option<Vec<Vec<MacroStep>>>,
    /// What the write in flight was asked to do.
    job: Option<(Vec<Macro>, Option<rekey::Bind>)>,
    /// Keys the last write moved along.
    moved: usize,
    /// Run mode and count of each macro as its keys were last written.
    modes: Option<Vec<(RunMode, u8)>>,
}

/// Forgets which number and keys a macro has on the keyboard.
fn unplaced(m: &mut Macro) {
    m.slot = None;
    m.waiting.clear();
}

impl MacrosTab {
    pub fn new(saved: Option<String>) -> Self {
        let (list, synced) = saved.as_deref().map(from_saved).unwrap_or_default();
        Self {
            synced,
            on_keyboard: None,
            failed: None,
            job: None,
            moved: 0,
            modes: None,
            undo: Vec::new(),
            settled: (list.clone(), 0),
            list,
            selected: 0,
            recording: None,
            outside: false,
            confirm: false,
            text: String::new(),
            text_note: None,
            sending: false,
            wireless: false,
            keys: None,
            status: None,
            written: None,
            reading: false,
            read_note: None,
            pending: None,
            intervals: Intervals::Default,
            fixed_ms: 100,
            step_sel: None,
            insert: None,
            name_before: None,
            name_note: None,
            io_note: None,
            import_rx: None,
            reset: reset::ResetBox::default(),
        }
    }

    /// Result of a profile write (the reset button sends one).
    pub fn on_applied(&mut self, r: Result<(), String>) {
        self.reset.on_applied(r);
    }

    /// Forgets what was said about, and read from, the keyboard that was here
    /// before. `another`: it isn't the same keyboard, so what that one held
    /// says nothing about this one.
    pub fn new_keyboard(&mut self, another: bool) {
        self.status = None;
        self.read_note = None;
        self.pending = None;
        self.sending = false;
        self.reading = false;
        self.on_keyboard = None;
        if another {
            self.written = None;
            self.failed = None;
            self.synced = false;
            self.each_macro(unplaced);
        }
    }

    /// `emulated`: the emulated keyboard is in use. Where the macros are on
    /// that one says nothing about the keyboard the next start finds.
    pub fn to_json(&self, emulated: bool) -> String {
        let mut list = self.list.clone();
        if emulated {
            list.iter_mut().for_each(unplaced);
        }
        serde_json::json!({
            "synced": self.synced && !emulated,
            "macros": list_to_json(&list),
        })
        .to_string()
    }

    /// A profile was applied: the keyboard now holds these macros. After an
    /// automatic one, `before` is what it held until then: a list here that
    /// has unwritten changes stays.
    pub fn on_profile(&mut self, list: Vec<Macro>, before: Option<&[Vec<MacroStep>]>) {
        self.settle();
        let steps = steps_of(&list);
        let known = self.written.as_deref().or(before);
        self.on_keyboard = Some(steps.clone());
        self.failed = None;
        self.synced = true;
        let keep = before.is_some()
            && (self.recording.is_some()
                || steps_of(&self.list) != steps && known != Some(&steps_of(&self.list)[..]));
        self.written = Some(steps);
        self.modes = Some(list.iter().map(|m| (m.mode, m.count)).collect());
        self.pending = None;
        self.status = None;
        if !keep {
            self.recording = None;
            self.list = numbered(list);
            self.selected = self.selected.min(self.list.len().saturating_sub(1));
            self.settle();
        }
    }

    /// The keyboard is behind the list here, or a recording is on.
    pub fn unwritten(&self) -> bool {
        self.recording.is_some() || self.behind()
    }

    fn behind(&self) -> bool {
        self.written
            .as_ref()
            .is_some_and(|w| *w != steps_of(&self.list))
            || self.waiting() > 0
            || self.mode_changed()
    }

    /// A macro that keys play has another run mode than they were written
    /// with.
    fn mode_changed(&self) -> bool {
        let (Some(modes), Some(keys)) = (&self.modes, &self.keys) else {
            return false;
        };
        self.list.iter().any(|m| {
            !keys_on(keys, m).is_empty()
                && m.slot
                    .and_then(|n| modes.get(usize::from(n)))
                    .is_some_and(|w| {
                        w.0 != m.mode || (m.mode == RunMode::PlayTimes && w.1 != m.count)
                    })
        })
    }

    /// Keys cleared by a write that didn't finish.
    pub fn waiting(&self) -> usize {
        self.list.iter().map(|m| m.waiting.len()).sum()
    }

    /// The keyboard holds macro `n` of the list at that number.
    pub fn is_on_keyboard(&self, n: usize) -> bool {
        self.on_keyboard
            .as_ref()
            .and_then(|k| k.get(n))
            .zip(self.list.get(n))
            .is_some_and(|(k, m)| *k == m.steps)
    }

    /// What the keyboard holds, read without touching the list.
    pub fn on_seen(&mut self, steps: Vec<Vec<MacroStep>>) {
        if self.failed.is_none() {
            // The same macros here and there have these numbers.
            for (i, m) in self.list.iter_mut().enumerate() {
                if steps.get(i) == Some(&m.steps) {
                    m.slot = Some(i as u8);
                }
            }
        }
        self.on_keyboard = Some(steps);
    }

    /// These macros would replace some that may not be on the keyboard.
    pub fn replaced_by(&self, list: &[Macro]) -> bool {
        let here = steps_of(&self.list);
        !here.is_empty()
            && here != steps_of(list)
            && self.written.as_ref().is_none_or(|w| *w != here)
    }

    pub fn stop_recording(&mut self) {
        self.recording = None;
    }

    /// The change since the last call becomes one undo step.
    fn settle(&mut self) {
        if self.list != self.settled.0 {
            let now = (self.list.clone(), self.selected);
            self.undo.push(std::mem::replace(&mut self.settled, now));
            if self.undo.len() > 60 {
                self.undo.remove(0);
            }
        }
        self.settled.1 = self.selected;
    }

    fn undo_step(&mut self) {
        self.settle();
        if let Some(prev) = self.undo.pop() {
            self.settled = prev;
            (self.list, self.selected) = self.settled.clone();
            self.step_sel = None;
            self.io_note = None;
            self.name_note = None;
        }
    }

    /// The macros for the Keymap picker.
    pub fn summary(&self) -> Vec<MacroChoice> {
        self.list
            .iter()
            .enumerate()
            .map(|(i, m)| MacroChoice {
                name: m.name.clone(),
                mode: m.mode,
                count: m.count,
                written: self.is_on_keyboard(i),
            })
            .collect()
    }

    /// Over 2.4G and the whole set doesn't fit the radio's 109 frames.
    pub fn too_big_for_radio(&self) -> bool {
        self.wireless && !self.fits_radio()
    }

    fn fits_radio(&self) -> bool {
        let steps: Vec<Vec<MacroStep>> = self.list.iter().map(|m| m.steps.clone()).collect();
        encode_macros(&steps).is_ok_and(|p| nd75_protocol::dongle::macros_fit(&p))
    }

    /// Writes the list, taking the keys that play macros along. `bind` also
    /// gives one key a macro. False when it can't be started.
    pub fn write(&mut self, bind: Option<rekey::Bind>, send: &dyn Fn(Cmd)) -> bool {
        if self.sending || self.recording.is_some() {
            return false;
        }
        if let Err(e) = encode_macros(&steps_of(&self.list)) {
            self.status = Some(Err(format!("{e}.")));
            return false;
        }
        self.confirm = false;
        self.sending = true;
        self.status = None;
        let job = rekey::Job {
            list: self.list.clone(),
            synced: self.synced,
            old: self.failed.clone(),
            bind,
        };
        self.job = Some((job.list.clone(), bind));
        send(Cmd::WriteMacros(Box::new(job)));
        true
    }

    /// The write ended. Returns the key it was asked to give a macro, with
    /// the macro's name.
    pub fn on_written(&mut self, out: rekey::Outcome) -> Option<(rekey::Bind, String)> {
        self.sending = false;
        let (sent, bind) = self.job.take()?;
        let steps = steps_of(&sent);
        self.moved = out.keys;
        if out.started {
            // The key numbers now mean the list as it was sent.
            self.relabel(&sent);
        }
        match &out.error {
            None => {
                self.written = Some(steps.clone());
                self.on_keyboard = Some(steps);
                self.modes = Some(sent.iter().map(|m| (m.mode, m.count)).collect());
                self.failed = None;
                self.synced = true;
                self.each_macro(|m| m.waiting.clear());
            }
            Some(_) => {
                if out.started {
                    self.failed = Some(steps);
                    self.on_keyboard = None;
                    self.synced = true;
                }
                for (layer, slot, n) in &out.waiting {
                    let key = (*layer == Layer::Fn, *slot as u8);
                    if let Some(want) = sent.get(*n) {
                        self.each_macro(|m| {
                            if same(m, want) && !m.waiting.contains(&key) {
                                m.waiting.push(key);
                            }
                        });
                    }
                }
            }
        }
        self.status = Some(match out.error {
            None => Ok(()),
            Some(e) => Err(e),
        });
        let bind = bind?;
        Some((bind, sent.get(bind.2)?.name.clone()))
    }

    /// The list and its undo history: an undo after a write must not bring
    /// numbers back that the keyboard no longer has.
    fn each_macro(&mut self, mut f: impl FnMut(&mut Macro)) {
        let lists = std::iter::once(&mut self.list)
            .chain(std::iter::once(&mut self.settled.0))
            .chain(self.undo.iter_mut().map(|u| &mut u.0));
        for list in lists {
            list.iter_mut().for_each(&mut f);
        }
    }

    fn relabel(&mut self, sent: &[Macro]) {
        self.each_macro(|m| {
            m.slot = sent.iter().position(|s| same(m, s)).map(|i| i as u8);
        });
    }

    pub fn on_read(&mut self, result: Result<Vec<Vec<MacroStep>>, String>) {
        self.reading = false;
        match result {
            Err(e) => self.read_note = Some(Err(e)),
            Ok(steps) => {
                self.on_keyboard = Some(steps.clone());
                let same = steps.len() == self.list.len()
                    && steps.iter().zip(&self.list).all(|(s, m)| *s == m.steps);
                if self.list.is_empty() || same {
                    self.load(steps);
                } else {
                    self.pending = Some(steps);
                }
            }
        }
    }

    /// Replace the list. Names, run modes and counts stay when the number of
    /// macros is the same (the keyboard stores none of them).
    fn load(&mut self, steps: Vec<Vec<MacroStep>>) {
        self.settle();
        let list = numbered(merge_read(&self.list, steps));
        self.synced = true;
        self.failed = None;
        self.modes = Some(list.iter().map(|m| (m.mode, m.count)).collect());
        self.written = Some(list.iter().map(|m| m.steps.clone()).collect());
        self.read_note = Some(Ok(()));
        self.list = list;
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
        self.status = None;
        self.pending = None;
    }

    /// Reading and writing the whole set.
    pub fn toolbar(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        let undo = !self.undo.is_empty() || self.list != self.settled.0;
        if theme::secondary(ui, "Undo", undo && self.recording.is_none()).clicked() {
            self.undo_step();
        }
        let behind = self.behind();
        let state = if self.reading {
            Some("Reading".to_owned())
        } else if self.sending {
            Some("Writing".to_owned())
        } else if behind {
            Some("Not written".to_owned())
        } else if matches!(self.status, Some(Ok(()))) {
            Some(match self.moved {
                0 => "Saved to the keyboard.".to_owned(),
                1 => "Saved to the keyboard, 1 key updated.".to_owned(),
                n => format!("Saved to the keyboard, {n} keys updated."),
            })
        } else if matches!(self.read_note, Some(Ok(()))) {
            Some(match self.list.len() {
                0 => "No macros on the keyboard.".to_owned(),
                1 => "Read 1 macro.".to_owned(),
                n => format!("Read {n} macros."),
            })
        } else {
            None
        };
        theme::at_right(ui, |ui| {
            let can = !self.sending && self.recording.is_none();
            if theme::primary(ui, "Write to keyboard", can).clicked() {
                self.status = None;
                self.confirm = true;
            }
            if theme::secondary(ui, "Read from keyboard", can && !self.reading).clicked() {
                self.reading = true;
                self.read_note = None;
                send(Cmd::ReadMacros);
            }
            if let Some(t) = state {
                ui.label(RichText::new(t).color(MUTED));
            }
        });
    }

    /// The reset box, shown in Settings.
    pub fn reset_ui(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        self.reset.ui(ui, send);
    }

    pub fn ui(&mut self, ui: &mut Ui, legends: LegendSet, send: &dyn Fn(Cmd)) {
        self.record_input(ui.ctx());
        if let Some(above) = self.insert.take() {
            self.do_insert(above, legends);
        }
        self.poll_import();
        if self.recording.is_some() {
            ui.ctx().request_repaint();
        }

        if self.too_big_for_radio() {
            theme::note(ui, false, nd75_protocol::device::MSG_RADIO_MACROS);
        }
        if let Some(Err(e)) = &self.status {
            theme::note(ui, false, &format!("Couldn't write: {e}"));
        }
        if let Some(Err(e)) = &self.read_note {
            theme::note(ui, false, &format!("Couldn't read: {e}"));
        }
        let waiting = self.waiting();
        if waiting > 0 && !self.sending {
            let s = if waiting == 1 { "" } else { "s" };
            theme::note(
                ui,
                false,
                &format!("{waiting} key{s} cleared until the macros are written. Write again."),
            );
        }
        ui.add_space(8.0);

        let has = self.selected < self.list.len();
        if ui.available_width() >= 1140.0 {
            theme::columns(ui, &[250.0, 540.0, 370.0], theme::GAP, |ui, i| match i {
                0 => theme::panel(ui, |ui| self.list_ui(ui)),
                1 => theme::panel(ui, |ui| self.data_ui(ui, legends)),
                _ if has => theme::panel(ui, |ui| self.props_ui(ui, legends)),
                _ => {}
            });
        } else {
            theme::columns(ui, &[210.0, 480.0], theme::GAP, |ui, i| match i {
                0 => theme::panel(ui, |ui| self.list_ui(ui)),
                _ => {
                    if has {
                        theme::panel(ui, |ui| self.props_ui(ui, legends));
                        ui.add_space(theme::GAP);
                    }
                    theme::panel(ui, |ui| self.data_ui(ui, legends));
                }
            });
        }

        self.confirm_ui(ui.ctx(), send);
        self.replace_ui(ui.ctx());

        // A drag, a name being typed and a recording are one change each.
        let busy = self.recording.is_some()
            || ui.input(|i| i.pointer.any_down())
            || ui.memory(|m| m.focused().is_some());
        if !busy {
            self.settle();
        }
    }

    /// Insert above or below the selected step: the text from "Type text"
    /// if there is any, else a copy of the selected step.
    fn do_insert(&mut self, above: bool, legends: LegendSet) {
        let Some(at) = self.step_sel else {
            return;
        };
        let Some(cur) = self.list.get(self.selected).and_then(|m| m.steps.get(at)) else {
            return;
        };
        let (new, from_text) = if self.text.is_empty() {
            (vec![*cur], false)
        } else {
            let typed = text_to_steps(&self.text, legends);
            (typed.steps, true)
        };
        if new.is_empty() {
            return;
        }
        let extra: usize = new.iter().map(nd75_protocol::macros::step_events).sum();
        if let Err(e) = fits(&self.list, self.selected, extra) {
            self.io_note = Some((false, e));
            return;
        }
        let pos = if above { at } else { at + 1 };
        self.list[self.selected].steps.splice(pos..pos, new);
        self.step_sel = Some(pos);
        if from_text {
            self.text.clear();
        }
        self.io_note = None;
    }

    fn poll_import(&mut self) {
        let Some(rx) = &self.import_rx else {
            return;
        };
        let Ok(path) = rx.try_recv() else {
            return;
        };
        self.import_rx = None;
        let Some(path) = path else {
            return;
        };
        let result = std::fs::read_to_string(&path)
            .map_err(|e| format!("Couldn't read the file: {e}"))
            .and_then(|t| import_json(&t))
            .and_then(|new| {
                let mut all = self.list.clone();
                all.extend(new.iter().cloned());
                if all.len() > MAX_MACROS {
                    return Err("Too many macros.".to_string());
                }
                if all.iter().any(|m| encoded_len(&m.steps) > MAX_STEPS)
                    || packets_needed(&steps_of(&all)) > MAX_PACKETS
                {
                    return Err("They don't fit in the macro space.".to_string());
                }
                Ok((all, new.len()))
            });
        self.io_note = Some(match result {
            Ok((all, n)) => {
                self.list = all;
                self.selected = self.list.len() - 1;
                self.step_sel = None;
                (true, format!("Imported {n}."))
            }
            Err(e) => (false, format!("Couldn't import: {e}")),
        });
    }

    fn export_selected(&mut self) {
        let Some(m) = self.list.get(self.selected) else {
            return;
        };
        let dir = crate::config_file::folder().join("macros");
        let result = crate::config_file::file_stem(&m.name)
            .and_then(|stem| {
                std::fs::create_dir_all(&dir)?;
                let path = dir.join(format!("{stem}.json"));
                std::fs::write(&path, export_json(std::slice::from_ref(m)))?;
                Ok(path)
            })
            .map_err(|e| e.to_string());
        self.io_note = Some(match result {
            Ok(p) => (true, format!("Exported to {}", p.display())),
            Err(e) => (false, format!("Couldn't export: {e}")),
        });
    }

    fn start_import(&mut self, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.import_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let path = rfd::FileDialog::new()
                .set_directory(crate::config_file::folder().join("macros"))
                .add_filter("Macros", &["json"])
                .pick_file();
            let _ = tx.send(path);
            ctx.request_repaint();
        });
    }

    fn replace_ui(&mut self, ctx: &egui::Context) {
        let Some(read) = &self.pending else {
            return;
        };
        let (n_read, n_here) = (read.len(), self.list.len());
        let mut yes = false;
        let mut no = crate::keymap::escaped(ctx);
        theme::dialog(ctx, "replace-macros", "Replace the list?", 420.0, |ui| {
            ui.label(format!(
                "{n_read} on the keyboard, {n_here} here. Macros that are only here will be lost."
            ));
            theme::dialog_buttons(ui, |ui| {
                if theme::primary(ui, "Replace", true).clicked() {
                    yes = true;
                }
                if theme::secondary(ui, "Cancel", true).clicked() {
                    no = true;
                }
            });
        });
        if yes {
            if let Some(r) = self.pending.take() {
                self.load(r);
            }
        } else if no {
            self.pending = None;
        }
    }

    fn list_ui(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Macros");
        let idle = self.recording.is_none();
        if self.list.is_empty() {
            ui.label(RichText::new("None").color(MUTED));
        } else {
            let names: Vec<String> = self
                .list
                .iter()
                .enumerate()
                .map(|(i, m)| format!("{}  {}", i + 1, m.name))
                .collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let tails: Vec<String> = self
                .list
                .iter()
                .map(
                    |m| match keys_on(self.keys.as_deref().unwrap_or_default(), m)[..] {
                        [] => String::new(),
                        [one] => one.to_owned(),
                        ref many => format!("{} keys", many.len()),
                    },
                )
                .collect();
            let hit = theme::list_box_tailed(ui, "macros", &refs, &tails, Some(self.selected), 1);
            if let Some(i) = hit {
                if idle {
                    self.selected = i;
                    self.step_sel = None;
                    self.name_note = None;
                }
            }
        }
        let some = idle && !self.list.is_empty();
        ui.horizontal_wrapped(|ui| {
            if theme::secondary(ui, "Add", idle && self.list.len() < MAX_MACROS).clicked() {
                let n = self.list.len() + 1;
                self.list.push(Macro {
                    name: format!("Macro {n}"),
                    steps: Vec::new(),
                    mode: RunMode::PlayOnce,
                    count: 1,
                    slot: None,
                    waiting: Vec::new(),
                });
                self.selected = self.list.len() - 1;
                self.step_sel = None;
            }
            if theme::danger(ui, "Delete", some).clicked() {
                self.list.remove(self.selected);
                self.selected = self.selected.min(self.list.len().saturating_sub(1));
                self.step_sel = None;
            }
        });
        ui.horizontal_wrapped(|ui| {
            if theme::secondary(ui, "Import", idle && self.import_rx.is_none()).clicked() {
                self.start_import(ui.ctx());
            }
            if theme::secondary(ui, "Export", some).clicked() {
                self.export_selected();
            }
        });
        if let Some(m) = self.list.get(self.selected) {
            let hit = keys_on(self.keys.as_deref().unwrap_or_default(), m);
            if !hit.is_empty() {
                let keys = short_list(&hit, 3);
                theme::small(ui, &format!("Deleting it clears {keys}."));
            }
        }
        if let Some((ok, t)) = &self.io_note {
            theme::note(ui, *ok, t);
        }
    }

    /// Name, run mode and typed text of the selected macro.
    fn props_ui(&mut self, ui: &mut Ui, legends: LegendSet) {
        theme::heading(ui, "Properties");
        let count = self.list.len();
        let Some(m) = self.list.get_mut(self.selected) else {
            return;
        };
        theme::row(ui, "Name", |ui| {
            let r = ui.add(
                theme::field(&mut m.name)
                    .char_limit(24)
                    .desired_width((ui.available_width() - 20.0).min(240.0)),
            );
            if r.gained_focus() {
                self.name_before = Some(m.name.clone());
                self.name_note = None;
            }
            if r.lost_focus() {
                match settle_name(&m.name) {
                    Ok(n) => m.name = n,
                    Err(e) => {
                        m.name = self
                            .name_before
                            .take()
                            .unwrap_or_else(|| format!("Macro {}", self.selected + 1));
                        self.name_note = Some(e);
                    }
                }
            } else if m.name.trim().is_empty() {
                self.name_note = Some("Name cannot be empty.".into());
            } else if r.has_focus() {
                self.name_note = None;
            }
            if let Some(n) = &self.name_note {
                theme::note(ui, false, n);
            }
        });
        theme::row(ui, "Run mode", |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("run-mode")
                    .selected_text(m.mode.name())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for mode in RunMode::ALL {
                            ui.selectable_value(&mut m.mode, mode, mode.name());
                        }
                    });
                m.count = m.count.max(1);
                if m.mode == RunMode::PlayTimes {
                    ui.add(
                        egui::DragValue::new(&mut m.count)
                            .range(1..=255)
                            .suffix(" times"),
                    );
                }
            });
            if let Some(t) = disturb_warning(m.mode, self.keys.as_deref(), count) {
                theme::note(ui, false, t);
            }
        });
        theme::row(ui, "Keys", |ui| {
            let text = match &self.keys {
                None => "Keymap not read".to_owned(),
                Some(keys) => match self
                    .list
                    .get(self.selected)
                    .map_or_else(Vec::new, |m| keys_on(keys, m))
                {
                    names if names.is_empty() => "None".to_owned(),
                    names => names.join(", "),
                },
            };
            ui.horizontal_wrapped(|ui| ui.label(text));
        });
        self.text_ui(ui, legends);
    }

    /// Type text, add it as key steps for the chosen label set.
    fn text_ui(&mut self, ui: &mut Ui, legends: LegendSet) {
        let idle = self.recording.is_none() && self.list.get(self.selected).is_some();
        let add = theme::row(ui, "Type text", |ui| {
            let add = ui
                .horizontal(|ui| {
                    ui.add_enabled(
                        idle,
                        theme::field(&mut self.text)
                            .desired_width((ui.available_width() - 84.0).min(240.0)),
                    );
                    theme::secondary(ui, "Add", idle && !self.text.is_empty()).clicked()
                })
                .inner;
            if let Some((ok, t)) = self.text_note.as_ref().filter(|(_, t)| !t.is_empty()) {
                theme::note(ui, *ok, t);
            }
            add
        });
        if !add {
            return;
        }
        let typed = text_to_steps(&self.text, legends);
        if let Err(e) = fits(&self.list, self.selected, typed.steps.len()) {
            self.text_note = Some((
                false,
                format!("Too long: needs {} steps. {e}", typed.steps.len()),
            ));
            return;
        }
        self.list[self.selected].steps.extend(typed.steps);
        self.text.clear();
        self.text_note = (!typed.skipped.is_empty()).then(|| {
            let list: String = typed.skipped.iter().collect();
            (
                false,
                format!("Not on the {} layout, left out: {list}", legends.name()),
            )
        });
    }

    fn data_ui(&mut self, ui: &mut Ui, legends: LegendSet) {
        let recording = self.recording.is_some();
        let state = fill(&self.list, self.selected);
        let room2 = fits(&self.list, self.selected, 2).is_ok();
        theme::heading(ui, "Steps");
        let has = self.list.get(self.selected).is_some();
        if !has {
            ui.label(RichText::new("Add a macro first.").color(MUTED));
            return;
        }
        ui.horizontal(|ui| {
            if recording {
                if theme::primary(ui, "Stop", true).clicked() {
                    self.recording = None;
                }
                let all = self.recording.as_ref().is_some_and(|r| r.global.is_some());
                ui.label(format!(
                    "Recording{}, {} of {MAX_STEPS} steps",
                    if all { " all windows" } else { "" },
                    self.list[self.selected].steps.len()
                ));
                return;
            }
            if theme::secondary(ui, "Record", true).clicked() {
                self.list[self.selected].steps.clear();
                self.step_sel = None;
                ui.ctx().memory_mut(|mem| {
                    if let Some(id) = mem.focused() {
                        mem.surrender_focus(id);
                    }
                });
                let global = if self.outside {
                    match crate::global_keys::start() {
                        Ok(g) => Some(g),
                        Err(e) => {
                            self.io_note = Some((false, e));
                            None
                        }
                    }
                } else {
                    None
                };
                self.recording = Some(Recording {
                    last: Instant::now(),
                    mods: ui.ctx().input(|i| i.modifiers),
                    global,
                });
            }
            let m = &mut self.list[self.selected];
            theme::menu(ui, "Add mouse", true, |ui| {
                for (mask, name) in MOUSE_BUTTONS {
                    if ui
                        .add_enabled(room2, egui::Button::new(format!("{name} click")))
                        .clicked()
                    {
                        for (down, delay) in [(true, 5), (false, 10)] {
                            m.steps.push(MacroStep {
                                usage: mask,
                                down,
                                delay,
                                kind: StepKind::Mouse,
                            });
                        }
                        ui.close();
                    }
                }
                for (usage, name) in [(0xffu8, "Scroll up"), (0x01, "Scroll down")] {
                    if ui.add_enabled(room2, egui::Button::new(name)).clicked() {
                        m.steps.push(MacroStep {
                            usage,
                            down: true,
                            delay: 10,
                            kind: StepKind::Wheel,
                        });
                        ui.close();
                    }
                }
            });
            if theme::danger(ui, "Clear", !m.steps.is_empty()).clicked() {
                m.steps.clear();
                self.step_sel = None;
            }
        });
        if !recording && self.recording.is_none() {
            theme::row(ui, "Recorded waits", |ui| {
                ui.horizontal(|ui| {
                    theme::segmented(
                        ui,
                        &mut self.intervals,
                        &[Intervals::Default, Intervals::None, Intervals::Fixed]
                            .map(|i| (i, i.name())),
                    );
                    if self.intervals == Intervals::Fixed {
                        ui.add(
                            egui::DragValue::new(&mut self.fixed_ms)
                                .range(10..=MAX_DELAY_MS)
                                .speed(10)
                                .suffix(" ms"),
                        );
                    }
                });
            });
            theme::check(ui, &mut self.outside, "Record keys from other windows");
        }
        let m = &mut self.list[self.selected];
        if m.steps.is_empty() {
            return;
        }
        let mut action: Option<(usize, i8)> = None; // (row, -1 up / 1 down / 0 delete)
        let n = m.steps.len();
        let sel = self.step_sel.filter(|i| *i < n && !recording);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let room = sel.is_some() && state != Fill::Full;
            if theme::quiet(ui, "Insert above", room).clicked() {
                self.insert = Some(true);
            }
            if theme::quiet(ui, "Insert below", room).clicked() {
                self.insert = Some(false);
            }
            for (text, d, can) in [
                ("Move up", -1, sel.is_some_and(|i| i > 0)),
                ("Move down", 1, sel.is_some_and(|i| i + 1 < n)),
                ("Remove", 0, sel.is_some()),
            ] {
                if theme::quiet(ui, text, can).clicked() {
                    action = sel.map(|i| (i, d));
                }
            }
        });
        // Left edges of the columns after the number.
        const KEY: f32 = 44.0;
        const ACT: f32 = 200.0;
        const WAIT: f32 = 330.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let (head, _) = ui.allocate_exact_size(egui::vec2(w, 22.0), egui::Sense::hover());
        for (x, t) in [(8.0, "No."), (KEY, "Key"), (ACT, "Action"), (WAIT, "Wait")] {
            let at = egui::Rect::from_min_max(
                egui::pos2(head.left() + x, head.top()),
                egui::pos2(head.left() + x + 120.0, head.bottom()),
            );
            theme::text_in(ui.painter(), at, t, medium(12.5), MUTED);
        }
        ui.painter().hline(
            head.x_range(),
            head.bottom(),
            egui::Stroke::new(1.0_f32, theme::LINE_STRONG),
        );
        const ROW: f32 = 42.0;
        egui::ScrollArea::vertical()
            .id_salt("macro-steps")
            .max_height(ROW * 11.0)
            .min_scrolled_height(ROW * 11.0)
            .auto_shrink([false, true])
            .stick_to_bottom(recording)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width();
                for (i, s) in m.steps.iter_mut().enumerate() {
                    let (rect, r) =
                        ui.allocate_exact_size(egui::vec2(w, ROW), egui::Sense::click());
                    if r.clicked() {
                        self.step_sel = Some(i);
                    }
                    if sel == Some(i) {
                        ui.painter().rect_filled(rect, 0.0, theme::SELECT);
                    } else if r.hovered() {
                        ui.painter().rect_filled(rect, 0.0, theme::HOVER);
                    }
                    ui.painter().hline(
                        rect.x_range(),
                        rect.bottom() - 0.5,
                        egui::Stroke::new(1.0_f32, theme::LINE),
                    );
                    let cell = |x0: f32, x1: f32| {
                        egui::Rect::from_min_max(
                            rect.min + egui::vec2(x0, 0.0),
                            egui::pos2(rect.left() + x1, rect.bottom()),
                        )
                    };
                    let font = egui::FontId::proportional(14.0);
                    let p = ui.painter();
                    let num = format!("{}", i + 1);
                    theme::text_in(p, cell(8.0, KEY), &num, font.clone(), MUTED);
                    let name = step_label(s, legends);
                    key_cap(p, cell(KEY, ACT - 12.0), &name);
                    if s.kind == StepKind::Wheel {
                        theme::text_in(p, cell(ACT, WAIT), "Scroll", font, TEXT_2);
                    }
                    let mut c = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(i)
                            .max_rect(cell(ACT, w))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if recording {
                        c.disable();
                    }
                    if s.kind == StepKind::Wheel {
                        c.add_space(WAIT - ACT);
                    } else {
                        theme::segmented(&mut c, &mut s.down, &[(true, "Down"), (false, "Up")]);
                        c.add_space((rect.left() + WAIT - c.cursor().left()).max(0.0));
                    }
                    c.spacing_mut().interact_size.x = 80.0;
                    let mut ms = s.delay as u32 * 10;
                    let wait = egui::DragValue::new(&mut ms)
                        .range(10..=MAX_DELAY_MS)
                        .speed(10)
                        .suffix(" ms");
                    if c.add(wait).changed() {
                        s.delay = (ms / 10).clamp(1, MAX_DELAY_MS / 10) as u16;
                    }
                }
            });
        ui.spacing_mut().item_spacing.y = 8.0;
        match action {
            Some((i, 0)) => {
                m.steps.remove(i);
                self.step_sel = None;
            }
            Some((i, -1)) => {
                m.steps.swap(i, i - 1);
                self.step_sel = Some(i - 1);
            }
            Some((i, _)) => {
                m.steps.swap(i, i + 1);
                self.step_sel = Some(i + 1);
            }
            None => {}
        }
        let used = encoded_len(&m.steps);
        if used > m.steps.len() || used > MAX_STEPS {
            ui.add_space(6.0);
            theme::note(
                ui,
                used <= MAX_STEPS,
                &format!("{used} of {MAX_STEPS} events. A scroll takes two."),
            );
        }
        match state {
            Fill::Full => {
                ui.add_space(6.0);
                theme::note(ui, false, "Macro space is full. Remove steps to add more.");
            }
            Fill::Nearly => {
                ui.add_space(6.0);
                theme::note(ui, false, "Macro space is almost full.");
            }
            Fill::Roomy => {}
        }
        let held = |s: &&MacroStep| s.kind != StepKind::Wheel;
        let downs = m.steps.iter().filter(held).filter(|s| s.down).count();
        let ups = m.steps.iter().filter(held).count() - downs;
        if !recording && downs != ups {
            ui.add_space(6.0);
            theme::note(ui, false, "Some keys are pressed but never released.");
        }
    }

    fn confirm_ui(&mut self, ctx: &egui::Context, send: &dyn Fn(Cmd)) {
        if !self.confirm {
            return;
        }
        let steps: Vec<Vec<MacroStep>> = self.list.iter().map(|m| m.steps.clone()).collect();
        let packets = encode_macros(&steps);
        let mut write = false;
        let mut cancel = crate::keymap::escaped(ctx);
        theme::dialog(ctx, "confirm-macros", "Write the macros?", 420.0, |ui| {
            ui.label(format!(
                "Replaces every macro on the keyboard with the {} here. Keys that play them are updated to match.",
                self.list.len()
            ));
            match &packets {
                Ok(p) => {
                    theme::small(ui, &format!("{} of {MAX_PACKETS} packets", p.len()));
                }
                Err(e) => theme::note(ui, false, &format!("Can't write: {e}.")),
            }
            let too_big = self.wireless
                && packets
                    .as_ref()
                    .is_ok_and(|p| !nd75_protocol::dongle::macros_fit(p));
            if too_big {
                theme::note(ui, false, nd75_protocol::device::MSG_RADIO_MACROS);
            }
            theme::dialog_buttons(ui, |ui| {
                if theme::primary(ui, "Write to keyboard", packets.is_ok() && !too_big).clicked() {
                    write = true;
                }
                if theme::secondary(ui, "Cancel", true).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            self.confirm = false;
        }
        if write {
            self.write(None, send);
        }
    }

    /// While recording, turn key presses (and modifier changes) into steps.
    fn record_input(&mut self, ctx: &egui::Context) {
        let Some(rec) = self.recording.as_mut() else {
            return;
        };
        let sel = self.selected;
        if self.list.get(sel).is_none() {
            self.recording = None;
            return;
        }
        let (mode, fixed) = (self.intervals, self.fixed_ms);
        let mut stopped = false;
        let mut push = |list: &mut Vec<Macro>, rec: &mut Recording, usage: u8, down: bool| {
            if stopped || fits(list, sel, 1).is_err() {
                stopped = true;
                return;
            }
            let now = Instant::now();
            let ticks = interval_ticks(mode, fixed, (now - rec.last).as_millis());
            let m = &mut list[sel];
            if let Some(prev) = m.steps.last_mut() {
                prev.delay = ticks;
            }
            rec.last = now;
            m.steps.push(MacroStep {
                usage,
                down,
                delay: if mode == Intervals::Default {
                    1
                } else {
                    interval_ticks(mode, fixed, 0)
                },
                kind: StepKind::Key,
            });
        };
        if let Some(g) = &rec.global {
            // Keys come from the system, so this window's own events are ignored.
            for e in g.drain() {
                push(&mut self.list, rec, e.usage, e.down);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        } else {
            let (events, mods) = ctx.input(|i| (i.events.clone(), i.modifiers));
            // Modifiers have no key events of their own.
            for (was, is, usage) in [
                (rec.mods.ctrl, mods.ctrl, 0xe0),
                (rec.mods.shift, mods.shift, 0xe1),
                (rec.mods.alt, mods.alt, 0xe2),
            ] {
                if was != is {
                    push(&mut self.list, rec, usage, is);
                }
            }
            rec.mods = mods;
            for e in events {
                // egui turns Ctrl+C/X/V presses into these instead of key events.
                let shortcut = match &e {
                    egui::Event::Copy => Some(0x06),
                    egui::Event::Cut => Some(0x1b),
                    egui::Event::Paste(_) => Some(0x19),
                    _ => None,
                };
                if let Some(u) = shortcut {
                    push(&mut self.list, rec, u, true);
                    continue;
                }
                if let egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat: false,
                    ..
                } = e
                {
                    if let Some(u) = hid_usage(physical_key.unwrap_or(key)) {
                        push(&mut self.list, rec, u, pressed);
                    }
                }
            }
        }
        if stopped || fits(&self.list, sel, 1).is_err() {
            self.recording = None;
            self.io_note = Some((false, "Recording stopped: macro space is full.".into()));
        }
    }
}

/// The macros read from the keyboard, with local names, run modes and counts
/// when there are as many as before, else "Macro N" and the defaults.
fn merge_read(local: &[Macro], read: Vec<Vec<MacroStep>>) -> Vec<Macro> {
    let keep = local.len() == read.len();
    read.into_iter()
        .enumerate()
        .map(|(i, steps)| match local.get(i).filter(|_| keep) {
            Some(l) => Macro { steps, ..l.clone() },
            None => Macro {
                name: format!("Macro {}", i + 1),
                steps,
                mode: RunMode::PlayOnce,
                count: 1,
                slot: None,
                waiting: Vec::new(),
            },
        })
        .collect()
}

/// Each macro has the number of its place: the keyboard holds this list.
fn numbered(mut list: Vec<Macro>) -> Vec<Macro> {
    for (i, m) in list.iter_mut().enumerate() {
        m.slot = Some(i as u8);
        m.waiting.clear();
    }
    list
}

/// The same macro, whatever its number.
fn same(a: &Macro, b: &Macro) -> bool {
    a.name == b.name && a.steps == b.steps
}

/// The list kept with the app's settings, and whether it has been on a
/// keyboard. Versions before kept only the list, written in that order.
fn from_saved(s: &str) -> (Vec<Macro>, bool) {
    match serde_json::from_str::<serde_json::Value>(s) {
        Ok(v) if v.is_object() => (
            from_json(&v["macros"].to_string()),
            v["synced"].as_bool().unwrap_or(false),
        ),
        _ => {
            let list = numbered(from_json(s));
            let synced = !list.is_empty();
            (list, synced)
        }
    }
}

pub(crate) fn list_to_json(list: &[Macro]) -> serde_json::Value {
    serde_json::Value::Array(
        list.iter()
            .map(|m| {
                serde_json::json!({
                    "slot": m.slot,
                    "waiting": m.waiting.iter().map(|(f, s)| serde_json::json!([f, s])).collect::<Vec<_>>(),
                    "name": m.name,
                    "mode": m.mode as u8,
                    "count": m.count,
                    "steps": m.steps.iter().map(|s| serde_json::json!([s.usage, s.down, s.delay, kind_code(s.kind)])).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// The macros read from the keyboard, named from `local` where possible.
pub(crate) fn named_from_read(local: &[Macro], read: Vec<Vec<MacroStep>>) -> Vec<Macro> {
    merge_read(local, read)
}

pub(crate) fn from_json(s: &str) -> Vec<Macro> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(s) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|v| {
            let steps = v["steps"]
                .as_array()?
                .iter()
                .filter_map(|s| {
                    Some(MacroStep {
                        usage: s[0].as_u64()? as u8,
                        down: s[1].as_bool()?,
                        delay: s[2].as_u64()?.min(MAX_DELAY_MS as u64 / 10) as u16,
                        kind: match s[3].as_u64() {
                            Some(1) => StepKind::Mouse,
                            Some(2) => StepKind::Wheel,
                            _ => StepKind::Key,
                        },
                    })
                })
                .take(MAX_STEPS)
                .collect();
            Some(Macro {
                name: v["name"].as_str()?.to_owned(),
                steps,
                mode: RunMode::from_byte(v["mode"].as_u64()? as u8)?,
                count: (v["count"].as_u64().unwrap_or(1) as u8).max(1),
                slot: v["slot"].as_u64().and_then(|n| u8::try_from(n).ok()),
                waiting: v["waiting"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|w| Some((w[0].as_bool()?, u8::try_from(w[1].as_u64()?).ok()?)))
                    .collect(),
            })
        })
        .take(MAX_MACROS)
        .collect()
}

fn kind_code(k: StepKind) -> u8 {
    match k {
        StepKind::Key => 0,
        StepKind::Mouse => 1,
        StepKind::Wheel => 2,
    }
}

/// What a step presses, for the list.
fn step_label(s: &MacroStep, legends: LegendSet) -> String {
    match s.kind {
        StepKind::Key => binding_label(&KeyBinding::key(s.usage), legends),
        StepKind::Mouse => MOUSE_BUTTONS
            .iter()
            .find(|(m, _)| *m == s.usage)
            .map_or_else(
                || format!("Mouse {:#04x}", s.usage),
                |(_, n)| format!("{n} click"),
            ),
        StepKind::Wheel if s.usage == 0xff => "Scroll up".into(),
        StepKind::Wheel => "Scroll down".into(),
    }
}

/// HID usage for a key by its position on a US board (egui's physical key).
fn hid_usage(k: Key) -> Option<u8> {
    use Key::*;
    let letters = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    if let Some(i) = letters.iter().position(|l| *l == k) {
        return Some(0x04 + i as u8);
    }
    let digits = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0];
    if let Some(i) = digits.iter().position(|d| *d == k) {
        return Some(0x1e + i as u8);
    }
    let f = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    if let Some(i) = f.iter().position(|d| *d == k) {
        return Some(0x3a + i as u8);
    }
    let f13 = [F13, F14, F15, F16, F17, F18, F19, F20, F21, F22, F23, F24];
    if let Some(i) = f13.iter().position(|d| *d == k) {
        return Some(0x68 + i as u8);
    }
    Some(match k {
        Enter => 0x28,
        Escape => 0x29,
        Backspace => 0x2a,
        Tab => 0x2b,
        Space => 0x2c,
        Minus => 0x2d,
        Equals | Plus => 0x2e,
        OpenBracket => 0x2f,
        CloseBracket => 0x30,
        Backslash => 0x31,
        Semicolon => 0x33,
        Quote => 0x34,
        Backtick => 0x35,
        Comma => 0x36,
        Period => 0x37,
        Slash => 0x38,
        Insert => 0x49,
        Home => 0x4a,
        PageUp => 0x4b,
        Delete => 0x4c,
        End => 0x4d,
        PageDown => 0x4e,
        ArrowRight => 0x4f,
        ArrowLeft => 0x50,
        ArrowDown => 0x51,
        ArrowUp => 0x52,
        _ => return None,
    })
}

/// The key of a step, drawn like the caps on the board.
fn key_cap(p: &egui::Painter, room: egui::Rect, name: &str) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(name.to_owned(), medium(13.0), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.width() - 18.0);
    let g = p.layout_job(job);
    let size = egui::vec2((g.size().x + 18.0).max(30.0), 28.0);
    let cap = egui::Rect::from_min_size(
        egui::pos2(room.left(), room.center().y - size.y / 2.0),
        size,
    );
    p.rect_filled(cap, 5.0, egui::Color32::from_rgb(0xcf, 0xcb, 0xc0));
    let mut top = cap;
    top.max.y -= 3.0;
    p.rect(
        top,
        5.0,
        egui::Color32::from_rgb(0xf7, 0xf5, 0xee),
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0xd9, 0xd5, 0xca)),
        egui::StrokeKind::Inside,
    );
    p.galley(top.center() - g.size() / 2.0, g, theme::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound() -> Vec<(usize, String)> {
        [(0, "A"), (2, "B"), (0, "Fn+F3"), (7, "C")]
            .map(|(n, k)| (n, k.to_owned()))
            .to_vec()
    }

    #[test]
    fn keys_of_a_macro_follow_its_number_on_the_keyboard() {
        let keys = bound();
        assert_eq!(keys_of(&keys, 0), ["A", "Fn+F3"]);
        let mut m = macro_of(1);
        assert!(keys_on(&keys, &m).is_empty());
        m.slot = Some(2);
        assert_eq!(keys_on(&keys, &m), ["B"]);
        assert_eq!(short_list(&["A", "B", "C"], 2), "A, B +1");
        assert_eq!(short_list(&["A", "B"], 2), "A, B");
    }

    #[test]
    fn warning_needs_an_affected_mode_and_two_macro_keys() {
        let two = bound();
        let one = &two[..1];
        for mode in [
            RunMode::StopOnNextPress,
            RunMode::ReleaseToStop,
            RunMode::ClickToPlay,
        ] {
            assert!(disturb_warning(mode, Some(&two), 1).is_some());
            assert!(disturb_warning(mode, Some(one), 5).is_none());
            assert!(disturb_warning(mode, None, 2).is_some());
            assert!(disturb_warning(mode, None, 1).is_none());
        }
        for mode in [RunMode::PlayOnce, RunMode::PlayTimes] {
            assert!(disturb_warning(mode, Some(&two), 5).is_none());
            assert!(disturb_warning(mode, None, 5).is_none());
        }
    }

    #[test]
    fn json_round_trip() {
        let mut t = MacrosTab::new(None);
        t.list.push(Macro {
            name: "Hi".into(),
            steps: vec![
                MacroStep {
                    usage: 0x0b,
                    down: true,
                    delay: 3,
                    kind: StepKind::Key,
                },
                MacroStep {
                    usage: 0x0b,
                    down: false,
                    delay: 1,
                    kind: StepKind::Key,
                },
            ],
            mode: RunMode::PlayTimes,
            count: 4,
            slot: Some(0),
            waiting: vec![(true, 3)],
        });
        let back = MacrosTab::new(Some(t.to_json(false)));
        assert_eq!(back.list, t.list);
    }

    #[test]
    fn a_full_macro_set_is_flagged_for_2_4g() {
        let mut t = MacrosTab::new(None);
        t.wireless = true;
        assert!(!t.too_big_for_radio());
        // One macro grown a key press at a time (two events) until the set
        // is as large as the keyboard takes: its end marker then sits in the
        // last 20 bytes, which the radio's 109 frames can't reach.
        let mut flagged = false;
        let mut sets: Vec<Vec<MacroStep>> = vec![vec![]];
        for n in 0..400u32 {
            if sets.last().is_some_and(|m| m.len() >= 200) {
                sets.push(vec![]);
            }
            let u = 4 + (n % 20) as u8;
            if let Some(m) = sets.last_mut() {
                m.push(step(u, true));
                m.push(step(u, false));
            }
            if encode_macros(&sets).is_err() {
                break;
            }
            t.list = sets
                .iter()
                .map(|steps| Macro {
                    name: "M".into(),
                    steps: steps.clone(),
                    mode: RunMode::PlayTimes,
                    count: 1,
                    slot: None,
                    waiting: Vec::new(),
                })
                .collect();
            flagged |= t.too_big_for_radio();
            // Over the cable nothing is flagged.
            t.wireless = false;
            assert!(!t.too_big_for_radio());
            t.wireless = true;
        }
        assert!(flagged, "a full set should not fit 2.4G");
    }

    fn step(usage: u8, down: bool) -> MacroStep {
        MacroStep {
            usage,
            down,
            delay: 5,
            kind: StepKind::Key,
        }
    }

    #[test]
    fn read_keeps_names_when_the_count_matches() {
        let mut t = MacrosTab::new(None);
        t.list.push(Macro {
            name: "Mine".into(),
            steps: vec![step(4, true)],
            mode: RunMode::PlayTimes,
            count: 3,
            slot: None,
            waiting: Vec::new(),
        });
        t.reading = true;
        t.on_read(Ok(vec![vec![step(5, true), step(5, false)]]));
        assert!(t.pending.is_some(), "differs, so ask first");
        assert_eq!(t.list[0].steps.len(), 1);
        t.load(t.pending.clone().unwrap());
        assert_eq!(t.list[0].name, "Mine");
        assert_eq!(t.list[0].mode, RunMode::PlayTimes);
        assert_eq!(t.list[0].steps.len(), 2);
    }

    #[test]
    fn read_renames_when_the_count_differs_and_skips_asking_when_empty() {
        let mut t = MacrosTab::new(None);
        t.on_read(Ok(vec![vec![step(4, true)], vec![step(5, true)]]));
        assert!(t.pending.is_none());
        let names: Vec<_> = t.list.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Macro 1", "Macro 2"]);
        // Same steps as here: no question.
        let same: Vec<_> = t.list.iter().map(|m| m.steps.clone()).collect();
        t.list[0].name = "A".into();
        t.on_read(Ok(same));
        assert!(t.pending.is_none());
        assert_eq!(t.list[0].name, "A");
        // A different count asks, then renames.
        t.on_read(Ok(vec![vec![step(9, true)]]));
        assert!(t.pending.is_some());
        t.load(t.pending.clone().unwrap());
        assert_eq!(t.list[0].name, "Macro 1");
        assert_eq!(t.list.len(), 1);
    }

    fn macro_of(n: usize) -> Macro {
        Macro {
            name: "M".into(),
            // Ends with a release, so the encoder adds no events.
            steps: (0..n).map(|i| step(4, (n - i).is_multiple_of(2))).collect(),
            mode: RunMode::PlayOnce,
            count: 1,
            slot: None,
            waiting: Vec::new(),
        }
    }

    #[test]
    fn intervals_give_the_wait() {
        assert_eq!(interval_ticks(Intervals::Default, 100, 437), 43);
        assert_eq!(interval_ticks(Intervals::Default, 100, 0), 1);
        assert_eq!(interval_ticks(Intervals::Default, 100, 99_999), 255);
        assert_eq!(interval_ticks(Intervals::None, 100, 437), 1);
        assert_eq!(interval_ticks(Intervals::Fixed, 120, 437), 12);
        assert_eq!(interval_ticks(Intervals::Fixed, 5, 437), 1);
    }

    #[test]
    fn fill_warns_at_ninety_percent_and_stops_at_the_limit() {
        assert_eq!(fill(&[macro_of(10)], 0), Fill::Roomy);
        assert_eq!(fill(&[macro_of(224)], 0), Fill::Roomy);
        assert_eq!(fill(&[macro_of(225)], 0), Fill::Nearly);
        assert_eq!(fill(&[macro_of(250)], 0), Fill::Full);
        assert!(fits(&[macro_of(249)], 0, 1).is_ok());
        assert!(fits(&[macro_of(249)], 0, 2).is_err());
        // Packets: many full macros fill the 48 packets before any one is full.
        let mut list: Vec<Macro> = Vec::new();
        while list.len() < 40 {
            list.push(macro_of(60));
            if packets_needed(&steps_of(&list)) >= 44 {
                break;
            }
        }
        assert_eq!(fill(&list, 0), Fill::Nearly);
        while fits(&list, 0, 10).is_ok() {
            list[0].steps.extend((0..10).map(|_| step(4, true)));
        }
        let e = fits(&list, 0, 10).unwrap_err();
        assert!(e.contains("packets") || e.contains("full"), "{e}");
        assert!(encode_macros(&steps_of(&list)).is_ok());
    }

    #[test]
    fn insert_goes_above_or_below_and_respects_space() {
        let mut t = MacrosTab::new(None);
        let mut m = macro_of(0);
        m.steps = vec![step(4, true), step(5, true), step(6, true)];
        t.list = vec![m];
        t.step_sel = Some(1);
        t.do_insert(true, LegendSet::default());
        let u: Vec<u8> = t.list[0].steps.iter().map(|s| s.usage).collect();
        assert_eq!(u, [4, 5, 5, 6]);
        assert_eq!(t.step_sel, Some(1));
        t.do_insert(false, LegendSet::default());
        assert_eq!(t.list[0].steps.len(), 5);
        assert_eq!(t.step_sel, Some(2));
        t.text = "a".into();
        t.do_insert(false, LegendSet::default());
        assert_eq!(t.list[0].steps.len(), 7, "a typed letter is down and up");
        assert!(t.text.is_empty());
        // Full: nothing is inserted.
        t.list = vec![macro_of(250)];
        t.step_sel = Some(0);
        t.do_insert(true, LegendSet::default());
        assert_eq!(t.list[0].steps.len(), 250);
        assert!(matches!(t.io_note, Some((false, _))));
    }

    #[test]
    fn names_cannot_be_empty() {
        assert_eq!(settle_name("  Copy  ").unwrap(), "Copy");
        assert_eq!(settle_name("  ").unwrap_err(), "Name cannot be empty.");
    }

    #[test]
    fn export_and_import_round_trip() {
        let mut m = macro_of(0);
        m.name = "Mine".into();
        m.mode = RunMode::PlayTimes;
        m.count = 3;
        m.steps = vec![
            step(4, true),
            MacroStep {
                usage: 0xff,
                down: true,
                delay: 7,
                kind: StepKind::Wheel,
            },
        ];
        let back = import_json(&export_json(&[m.clone(), macro_of(1)])).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0], m);
        assert!(import_json("nope").is_err());
        assert!(import_json(r#"{"format":"other","macros":[]}"#).is_err());
        assert!(import_json(r#"{"format":"nd75-macros/1","macros":[]}"#).is_err());
        let blank =
            r#"{"format":"nd75-macros/1","macros":[{"name":" ","mode":0,"count":1,"steps":[]}]}"#;
        assert_eq!(import_json(blank).unwrap()[0].name, "Macro 1");
    }

    #[test]
    fn every_change_can_be_undone() {
        let mut t = MacrosTab::new(None);
        t.list = vec![macro_of(2), macro_of(4)];
        t.selected = 1;
        t.settle();
        // Delete.
        t.list.remove(1);
        t.selected = 0;
        t.settle();
        // Clear, then a recording on top.
        t.list[0].steps.clear();
        t.settle();
        t.list[0].steps.push(step(9, true));
        t.undo_step();
        assert!(t.list[0].steps.is_empty());
        t.undo_step();
        assert_eq!(t.list, [macro_of(2)]);
        t.undo_step();
        assert_eq!(t.list, [macro_of(2), macro_of(4)]);
        assert_eq!(t.selected, 1);
        t.undo_step();
        assert!(t.list.is_empty() && t.undo.is_empty());
        t.undo_step();
        assert!(t.list.is_empty());
    }

    #[test]
    fn a_macro_write_moves_the_numbers_and_remembers_cleared_keys() {
        let mut t = MacrosTab::new(None);
        t.list = vec![macro_of(2), macro_of(4)];
        t.settle();
        let sent = std::cell::RefCell::new(None);
        let send = |c| {
            if let Cmd::WriteMacros(job) = c {
                *sent.borrow_mut() = Some(job);
            }
        };
        assert!(t.write(None, &send));
        t.on_written(rekey::Outcome {
            started: true,
            ..Default::default()
        });
        assert_eq!((t.list[0].slot, t.list[1].slot), (Some(0), Some(1)));
        assert!(t.is_on_keyboard(1) && !t.unwritten());
        t.list.remove(0);
        t.settle();
        assert!(t.write(None, &send));
        t.on_written(rekey::Outcome {
            error: Some("unplugged".into()),
            started: false,
            waiting: vec![(Layer::Base, 65, 0)],
            keys: 0,
        });
        assert_eq!(t.list[0].waiting, [(false, 65)]);
        assert!(t.unwritten());
        // Kept across a restart of the app.
        let mut back = MacrosTab::new(Some(t.to_json(false)));
        assert_eq!(back.list, t.list);
        // But not from the emulated keyboard to the real one.
        let mut other = MacrosTab::new(Some(t.to_json(true)));
        assert!(!other.synced && other.waiting() == 0);
        other = MacrosTab::new(Some(t.to_json(false)));
        other.new_keyboard(false);
        assert_eq!(other.waiting(), 1);
        other.new_keyboard(true);
        assert!(!other.synced && other.waiting() == 0);
        assert!(back.write(None, &send));
        assert!(sent.borrow().as_ref().is_some_and(|j| j.synced));
        back.on_written(rekey::Outcome {
            started: true,
            ..Default::default()
        });
        assert_eq!((back.list[0].slot, back.waiting()), (Some(0), 0));
        // What an undo brings back has no number on the keyboard.
        t.undo_step();
        assert_eq!(t.list.len(), 2);
    }

    #[test]
    fn a_list_saved_by_an_older_version_keeps_its_order_as_numbers() {
        let old = list_to_json(&[macro_of(2), macro_of(4)]).to_string();
        let t = MacrosTab::new(Some(old));
        assert_eq!((t.list[0].slot, t.list[1].slot), (Some(0), Some(1)));
        assert!(t.synced);
        assert!(!MacrosTab::new(Some("garbage".into())).synced);
    }

    #[test]
    fn an_automatic_profile_leaves_unwritten_macros_alone() {
        let new = vec![macro_of(6)];
        let on_board = [macro_of(2).steps];
        // Never read, but the same as on the keyboard: replaced.
        let mut t = MacrosTab::new(None);
        t.list = vec![macro_of(2)];
        t.on_profile(new.clone(), Some(&on_board));
        assert_eq!(t.list, numbered(new.clone()));
        assert!(!t.unwritten());
        // Not what the keyboard had: kept.
        let mut t = MacrosTab::new(None);
        t.list = vec![macro_of(4)];
        t.on_profile(new.clone(), Some(&on_board));
        assert_eq!(t.list, [macro_of(4)]);
        assert!(t.unwritten() && t.replaced_by(&new[..0]));
        // By hand it replaces, and Undo has the old ones.
        t.on_profile(new.clone(), None);
        assert_eq!(t.list, numbered(new.clone()));
        t.undo_step();
        assert_eq!(t.list, [macro_of(4)]);
    }

    #[test]
    fn read_error_keeps_the_list() {
        let mut t = MacrosTab::new(None);
        t.on_read(Ok(vec![vec![step(4, true)]]));
        t.on_read(Err("x".into()));
        assert_eq!(t.list.len(), 1);
        assert!(t.read_note.as_ref().unwrap().is_err());
    }

    #[test]
    fn keys_map_to_hid_usages() {
        assert_eq!(hid_usage(Key::A), Some(0x04));
        assert_eq!(hid_usage(Key::Num0), Some(0x27));
        assert_eq!(hid_usage(Key::F12), Some(0x45));
        assert_eq!(hid_usage(Key::ArrowUp), Some(0x52));
    }
}
