//! Draw: a frame editor for the 135x240 screen. Brush, eraser and text on
//! up to 141 frames, with undo, GIF import and export. The draft is kept
//! between launches in a file next to the screen history.
use super::picture;
use super::raster::{self, Canvas, HAlign, VAlign, H, W};
use crate::colour_picker::{self, colour_button, PickerState};
use crate::theme::{self, ACCENT, LINE_STRONG, MUTED, TEXT};
use eframe::egui::{
    self, pos2, vec2, Color32, ColorImage, Context, CornerRadius, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui,
};
use nd75_protocol::tft::{rgba_to_rgb565, ticks_from_ms, MAX_FRAMES, MIN_TICKS, TICK_MS};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

#[cfg(test)]
const FRAME_LEN: usize = W * H * 4;
/// What the driver offers for a frame's delay.
pub const MIN_MS: u16 = 30;
pub const MAX_MS: u16 = 500;
const DEFAULT_MS: u16 = 100;
const UNDO_LIMIT: usize = 60;
/// Screen pixels are drawn this many points wide.
const ZOOM: f32 = 2.0;
const DRAFT_MAGIC: &[u8; 8] = b"ND75DRF1";
const SAVE_AFTER: Duration = Duration::from_millis(1500);

fn blank() -> Vec<u8> {
    [0u8, 0, 0, 255].repeat(W * H)
}

// ---- drawing primitives ------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Brush,
    Eraser,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Fine,
    Medium,
    Thick,
}

impl Size {
    /// Radius in screen pixels, measured from the middle of a pixel.
    pub fn radius(self) -> f32 {
        match self {
            Size::Fine => 0.5,
            Size::Medium => 1.5,
            Size::Thick => 3.5,
        }
    }
}

/// Paint a round dot centred on pixel (cx, cy).
pub fn stamp(frame: &mut [u8], cx: i32, cy: i32, radius: f32, c: [u8; 3]) {
    let r = radius.ceil() as i32;
    for y in (cy - r).max(0)..=(cy + r).min(H as i32 - 1) {
        for x in (cx - r).max(0)..=(cx + r).min(W as i32 - 1) {
            let (dx, dy) = ((x - cx) as f32, (y - cy) as f32);
            if (dx * dx + dy * dy).sqrt() <= radius {
                let i = (y as usize * W + x as usize) * 4;
                frame[i..i + 3].copy_from_slice(&c);
                frame[i + 3] = 255;
            }
        }
    }
}

/// Dots along the line between two pixels, so a quick stroke has no gaps.
pub fn line(frame: &mut [u8], a: (i32, i32), b: (i32, i32), radius: f32, c: [u8; 3]) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let x = a.0 as f32 + (b.0 - a.0) as f32 * t;
        let y = a.1 as f32 + (b.1 - a.1) as f32 * t;
        stamp(frame, x.round() as i32, y.round() as i32, radius, c);
    }
}

/// Write text with its top left corner at (x, y), wrapped to the screen.
pub fn put_text(frame: &mut Vec<u8>, s: &str, x: i32, y: i32, size: f32, c: [u8; 3]) {
    let mut canvas = Canvas {
        rgba: std::mem::take(frame),
    };
    let room = (W as i32 - x).max(1) as f32;
    let mut top = y as f32;
    for para in s.lines() {
        for l in raster::wrap(para, size, room) {
            canvas.text(
                &l,
                x as f32,
                top,
                size,
                false,
                HAlign::Left,
                VAlign::Top,
                c,
                1.0,
            );
            top += size * 1.2;
        }
    }
    *frame = canvas.rgba;
}

// ---- the document and its undo ----------------------------------------

#[derive(Clone, PartialEq, Debug)]
pub struct Doc {
    pub frames: Vec<Vec<u8>>,
    pub delays: Vec<u16>,
}

impl Doc {
    pub fn new() -> Self {
        Self {
            frames: vec![blank()],
            delays: vec![DEFAULT_MS],
        }
    }

    /// RGB565 pixels and per-frame ticks, as `Cmd::Upload` takes them.
    pub fn upload_data(&self) -> (Vec<u8>, Vec<u8>) {
        let rgba: Vec<u8> = self.frames.iter().flatten().copied().collect();
        let delays = self
            .delays
            .iter()
            .map(|&ms| ticks_from_ms(ms as u32))
            .collect();
        (rgba_to_rgb565(&rgba), delays)
    }
}

/// A change that can be taken back. Applying one gives the one that undoes it.
enum Action {
    Pixels(usize, Vec<u8>),
    Insert(usize, Vec<u8>, u16),
    Remove(usize),
    Swap(usize, usize),
    Delays(Vec<u16>),
    Doc(Doc),
}

impl Action {
    /// The inverse, and the frame to show afterwards if it moves.
    fn apply(self, doc: &mut Doc) -> (Action, Option<usize>) {
        match self {
            Action::Pixels(i, data) => {
                let old = std::mem::replace(&mut doc.frames[i], data);
                (Action::Pixels(i, old), Some(i))
            }
            Action::Insert(i, data, ms) => {
                doc.frames.insert(i, data);
                doc.delays.insert(i, ms);
                (Action::Remove(i), Some(i))
            }
            Action::Remove(i) => {
                let data = doc.frames.remove(i);
                let ms = doc.delays.remove(i);
                (
                    Action::Insert(i, data, ms),
                    Some(i.min(doc.frames.len() - 1)),
                )
            }
            Action::Swap(from, to) => {
                doc.frames.swap(from, to);
                doc.delays.swap(from, to);
                (Action::Swap(to, from), Some(to))
            }
            Action::Delays(d) => {
                let old = std::mem::replace(&mut doc.delays, d);
                (Action::Delays(old), None)
            }
            Action::Doc(d) => {
                let old = std::mem::replace(doc, d);
                (Action::Doc(old), Some(0))
            }
        }
    }
}

struct Stroke_ {
    before: Vec<u8>,
    last: (i32, i32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirm {
    DeleteFrame,
    ClearFrame,
}

impl Confirm {
    fn question(self) -> &'static str {
        match self {
            Confirm::DeleteFrame => "Delete this frame?",
            Confirm::ClearFrame => "Clear this frame?",
        }
    }
}

pub struct Editor {
    pub doc: Doc,
    pub cur: usize,
    undo: Vec<Action>,
    redo: Vec<Action>,
    stroke: Option<Stroke_>,
    tool: Tool,
    size: Size,
    colour: [u8; 3],
    picking: Option<PickerState>,
    grid: bool,
    text: String,
    text_size: f32,
    delay_ms: f32,
    confirm: Option<Confirm>,
    status: Option<(bool, String)>,
    tex: Option<TextureHandle>,
    thumbs: Vec<Option<TextureHandle>>,
    tex_dirty: bool,
    preview_dirty: bool,
    path: PathBuf,
    changed_at: Cell<Option<Instant>>,
    import_pick: Option<Receiver<Option<PathBuf>>>,
    import_rx: Option<Receiver<Result<Doc, String>>>,
    export_pick: Option<Receiver<Option<PathBuf>>>,
    export_rx: Option<Receiver<Result<String, String>>>,
}

impl Editor {
    /// With the draft kept in `dir`.
    pub fn new(dir: &Path) -> Self {
        let path = dir.join("draw-draft.bin");
        let doc = load_draft(&path).unwrap_or_else(Doc::new);
        let delay_ms = doc.delays[0] as f32;
        Self {
            doc,
            cur: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
            tool: Tool::Brush,
            size: Size::Medium,
            colour: [0x00, 0xd0, 0xb0],
            picking: None,
            grid: false,
            text: String::new(),
            text_size: 20.0,
            delay_ms,
            confirm: None,
            status: None,
            tex: None,
            thumbs: Vec::new(),
            tex_dirty: true,
            preview_dirty: true,
            path,
            changed_at: Cell::new(None),
            import_pick: None,
            import_rx: None,
            export_pick: None,
            export_rx: None,
        }
    }

    pub fn len(&self) -> usize {
        self.doc.frames.len()
    }

    /// The frame being edited, 135x240 RGBA.
    pub fn current(&self) -> &[u8] {
        &self.doc.frames[self.cur]
    }

    fn mark(&mut self) {
        self.tex_dirty = true;
        self.preview_dirty = true;
    }

    fn touched(&mut self) {
        self.mark();
        self.thumbs.clear();
        self.changed_at.set(Some(Instant::now()));
    }

    fn select(&mut self, i: usize) {
        self.cur = i.min(self.len() - 1);
        self.delay_ms = self.doc.delays[self.cur] as f32;
        self.confirm = None;
        self.mark();
    }

    fn run(&mut self, a: Action) {
        let (inv, show) = a.apply(&mut self.doc);
        self.undo.push(inv);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.after(show);
    }

    fn after(&mut self, show: Option<usize>) {
        self.cur = show.unwrap_or(self.cur).min(self.len() - 1);
        self.delay_ms = self.doc.delays[self.cur] as f32;
        self.touched();
    }

    pub fn undo(&mut self) {
        if let Some(a) = self.undo.pop() {
            let (inv, show) = a.apply(&mut self.doc);
            self.redo.push(inv);
            self.after(show);
        }
    }

    pub fn redo(&mut self) {
        if let Some(a) = self.redo.pop() {
            let (inv, show) = a.apply(&mut self.doc);
            self.undo.push(inv);
            self.after(show);
        }
    }

    pub fn new_frame(&mut self) -> bool {
        if self.len() >= MAX_FRAMES {
            return false;
        }
        let ms = self.delay_ms.round() as u16;
        self.run(Action::Insert(self.cur + 1, blank(), ms));
        true
    }

    pub fn copy_frame(&mut self) -> bool {
        if self.len() >= MAX_FRAMES {
            return false;
        }
        let (data, ms) = (self.current().to_vec(), self.doc.delays[self.cur]);
        self.run(Action::Insert(self.cur + 1, data, ms));
        true
    }

    /// The only frame is cleared instead of removed.
    pub fn delete_frame(&mut self) {
        if self.len() == 1 {
            self.clear_frame();
        } else {
            self.run(Action::Remove(self.cur));
        }
    }

    pub fn clear_frame(&mut self) {
        if self.current() != &blank()[..] {
            self.run(Action::Pixels(self.cur, blank()));
        }
    }

    /// Move the current frame one place; false at either end.
    pub fn move_frame(&mut self, later: bool) -> bool {
        let to = if later {
            self.cur + 1
        } else {
            match self.cur.checked_sub(1) {
                Some(t) => t,
                None => return false,
            }
        };
        if to >= self.len() {
            return false;
        }
        self.run(Action::Swap(self.cur, to));
        true
    }

    /// Set the wait for one frame or every frame, in the driver's range.
    pub fn set_delay(&mut self, ms: u16, all: bool) {
        let ms = ms.clamp(MIN_MS, MAX_MS);
        let mut d = self.doc.delays.clone();
        if all {
            d.iter_mut().for_each(|v| *v = ms);
        } else {
            d[self.cur] = ms;
        }
        if d != self.doc.delays {
            self.run(Action::Delays(d));
        }
    }

    pub fn replace(&mut self, doc: Doc) {
        self.run(Action::Doc(doc));
    }

    fn pixel_at(pos: egui::Pos2, rect: Rect) -> (i32, i32) {
        let p = (pos - rect.min) / ZOOM;
        (
            (p.x.floor() as i32).clamp(0, W as i32 - 1),
            (p.y.floor() as i32).clamp(0, H as i32 - 1),
        )
    }

    fn begin_stroke(&mut self, at: (i32, i32)) {
        self.stroke = Some(Stroke_ {
            before: self.current().to_vec(),
            last: at,
        });
        self.stroke_to(at);
    }

    fn stroke_to(&mut self, at: (i32, i32)) {
        let colour = if self.tool == Tool::Eraser {
            [0, 0, 0]
        } else {
            self.colour
        };
        let r = self.size.radius();
        let cur = self.cur;
        if let Some(s) = &mut self.stroke {
            line(&mut self.doc.frames[cur], s.last, at, r, colour);
            s.last = at;
            self.mark();
        }
    }

    fn end_stroke(&mut self) {
        if let Some(s) = self.stroke.take() {
            if s.before != self.doc.frames[self.cur] {
                self.undo.push(Action::Pixels(self.cur, s.before));
                if self.undo.len() > UNDO_LIMIT {
                    self.undo.remove(0);
                }
                self.redo.clear();
                self.touched();
            }
        }
    }

    fn place_text(&mut self, at: (i32, i32)) {
        if self.text.trim().is_empty() {
            return;
        }
        let mut f = self.current().to_vec();
        put_text(&mut f, &self.text, at.0, at.1, self.text_size, self.colour);
        if f != self.current() {
            self.run(Action::Pixels(self.cur, f));
        }
    }

    // ---- draft ----------------------------------------------------------

    /// Write the draft if it changed and has been left alone a moment.
    pub fn tick(&mut self) {
        if let Some(t) = self.changed_at.get() {
            if self.stroke.is_none() && t.elapsed() >= SAVE_AFTER {
                self.save_draft();
            }
        }
    }

    /// Write the draft now if there is something unsaved.
    pub fn save_draft(&self) {
        if self.changed_at.get().is_some() {
            if let Some(dir) = self.path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if save_draft(&self.path, &self.doc).is_ok() {
                self.changed_at.set(None);
            }
        }
    }

    // ---- files ----------------------------------------------------------

    fn poll(&mut self, ctx: &Context) {
        if let Some(rx) = &self.import_pick {
            if let Ok(path) = rx.try_recv() {
                self.import_pick = None;
                if let Some(path) = path {
                    let (tx, rx) = channel();
                    self.import_rx = Some(rx);
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(import_gif(&path));
                        ctx.request_repaint();
                    });
                }
            }
        }
        if let Some(rx) = &self.import_rx {
            if let Ok(r) = rx.try_recv() {
                self.import_rx = None;
                match r {
                    Ok(doc) => {
                        self.status =
                            Some((true, format!("Imported {} frames.", doc.frames.len())));
                        self.replace(doc);
                    }
                    Err(e) => self.status = Some((false, e)),
                }
            }
        }
        if let Some(rx) = &self.export_pick {
            if let Ok(path) = rx.try_recv() {
                self.export_pick = None;
                if let Some(path) = path {
                    let (tx, rx) = channel();
                    self.export_rx = Some(rx);
                    let (doc, ctx) = (self.doc.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(export_gif(&doc, &path).map(|()| "Saved.".to_owned()));
                        ctx.request_repaint();
                    });
                }
            }
        }
        if let Some(rx) = &self.export_rx {
            if let Ok(r) = rx.try_recv() {
                self.export_rx = None;
                self.status = Some(match r {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                });
            }
        }
    }

    fn busy_files(&self) -> bool {
        self.import_pick.is_some()
            || self.import_rx.is_some()
            || self.export_pick.is_some()
            || self.export_rx.is_some()
    }

    // ---- UI -------------------------------------------------------------

    pub fn section(&mut self, ui: &mut Ui, ctx: &Context) -> bool {
        self.poll(ctx);
        let w = W as f32 * ZOOM;
        if ui.available_width() >= w + 40.0 + theme::GAP + 400.0 {
            theme::columns(ui, &[w + 40.0, 400.0], theme::GAP, |ui, i| match i {
                0 => theme::panel(ui, |ui| {
                    self.canvas(ui, ctx);
                    self.history_row(ui);
                }),
                _ => {
                    theme::panel(ui, |ui| {
                        theme::heading(ui, "Draw");
                        self.tools(ui);
                    });
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.frames_ui(ui, ctx));
                }
            });
        } else {
            theme::panel(ui, |ui| {
                theme::heading(ui, "Draw");
                self.tools(ui);
                self.canvas(ui, ctx);
                self.history_row(ui);
            });
            ui.add_space(theme::GAP);
            theme::panel(ui, |ui| self.frames_ui(ui, ctx));
        }
        std::mem::take(&mut self.preview_dirty)
    }

    fn frames_ui(&mut self, ui: &mut Ui, ctx: &Context) {
        let at = format!("{} of {}, up to {MAX_FRAMES}", self.cur + 1, self.len());
        theme::heading_with(ui, "Frames", &at);
        self.strip(ui, ctx);
        self.frame_buttons(ui);
        ui.add_space(4.0);
        self.delay_row(ui);
        theme::divider(ui);
        self.file_row(ui);
    }

    fn tools(&mut self, ui: &mut Ui) {
        theme::row(ui, "Tool", |ui| {
            theme::segmented(
                ui,
                &mut self.tool,
                &[
                    (Tool::Brush, "Brush"),
                    (Tool::Eraser, "Eraser"),
                    (Tool::Text, "Text"),
                ],
            )
        });
        if self.tool == Tool::Text {
            theme::row(ui, "Text", |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.text)
                        .margin(egui::Margin::symmetric(7, 5))
                        .hint_text("Then click the canvas")
                        .desired_rows(1)
                        .desired_width(ui.available_width().min(200.0)),
                );
            });
            theme::slider(ui, "Font size", &mut self.text_size, 8.0..=64.0, &|v| {
                format!("{} px", v.round())
            });
            self.text_size = self.text_size.round();
        } else {
            theme::row(ui, "Size", |ui| {
                theme::segmented(
                    ui,
                    &mut self.size,
                    &[
                        (Size::Fine, "Fine"),
                        (Size::Medium, "Medium"),
                        (Size::Thick, "Thick"),
                    ],
                )
            });
        }
        if self.tool != Tool::Eraser {
            theme::row(ui, "Colour", |ui| {
                let open = self.picking.is_some();
                if colour_button(ui, "Custom", self.colour, open).clicked() {
                    self.picking = if open {
                        None
                    } else {
                        Some(PickerState::new(self.colour))
                    };
                }
                if let Some(st) = &mut self.picking {
                    let (_, done) = colour_picker::picker(ui, st, &mut self.colour);
                    if done {
                        self.picking = None;
                    }
                }
            });
        }
        theme::row(ui, "View", |ui| theme::check(ui, &mut self.grid, "Grid"));
    }

    fn canvas(&mut self, ui: &mut Ui, ctx: &Context) {
        let size = vec2(W as f32, H as f32) * ZOOM;
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if self.tex.is_none() || self.tex_dirty {
            let img = ColorImage::from_rgba_unmultiplied([W, H], self.current());
            match &mut self.tex {
                Some(t) => t.set(img, TextureOptions::NEAREST),
                None => {
                    self.tex = Some(ctx.load_texture("draw-canvas", img, TextureOptions::NEAREST))
                }
            }
        }
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, Color32::BLACK);
        if let Some(t) = &self.tex {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t.id(), rect, uv, Color32::WHITE);
        }
        if self.grid {
            let s = Stroke::new(1.0_f32, Color32::from_white_alpha(36));
            for x in (10..W).step_by(10) {
                let x = rect.left() + x as f32 * ZOOM;
                p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], s);
            }
            for y in (10..H).step_by(10) {
                let y = rect.top() + y as f32 * ZOOM;
                p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], s);
            }
        }
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0_f32, LINE_STRONG),
            StrokeKind::Inside,
        );
        let at = resp.interact_pointer_pos().map(|q| Self::pixel_at(q, rect));
        match (self.tool, at) {
            (Tool::Text, Some(a)) if resp.clicked() => self.place_text(a),
            (Tool::Text, _) => {}
            (_, Some(a)) => {
                if resp.drag_started() || (resp.clicked() && self.stroke.is_none()) {
                    // A drag is only seen once the pointer has moved a bit:
                    // the line begins where the button went down.
                    let down = ui.input(|i| i.pointer.press_origin());
                    self.begin_stroke(down.map_or(a, |q| Self::pixel_at(q, rect)));
                    self.stroke_to(a);
                } else if resp.dragged() {
                    self.stroke_to(a);
                }
                if resp.drag_stopped() || resp.clicked() {
                    self.end_stroke();
                }
            }
            _ => {
                if resp.drag_stopped() {
                    self.end_stroke();
                }
            }
        }
        if resp.hovered() || resp.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
    }

    fn history_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if theme::secondary(ui, "Undo", !self.undo.is_empty()).clicked() {
                self.undo();
            }
            if theme::secondary(ui, "Redo", !self.redo.is_empty()).clicked() {
                self.redo();
            }
            if theme::danger(ui, "Clear frame", true).clicked() {
                self.confirm = Some(Confirm::ClearFrame);
            }
        });
        self.confirm_row(ui, Confirm::ClearFrame);
    }

    fn confirm_row(&mut self, ui: &mut Ui, which: Confirm) {
        if self.confirm != Some(which) {
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(which.question()).color(TEXT));
            if theme::danger(ui, "Yes", true).clicked() {
                self.confirm = None;
                match which {
                    Confirm::DeleteFrame => self.delete_frame(),
                    Confirm::ClearFrame => self.clear_frame(),
                }
            }
            if theme::secondary(ui, "No", true).clicked() {
                self.confirm = None;
            }
        });
    }

    fn strip(&mut self, ui: &mut Ui, ctx: &Context) {
        const TW: f32 = 45.0;
        const TH: f32 = 80.0;
        if self.thumbs.len() != self.len() {
            self.thumbs = (0..self.len()).map(|_| None).collect();
        }
        let mut pick = None;
        egui::ScrollArea::horizontal()
            .id_salt("draw-strip")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for i in 0..self.doc.frames.len() {
                        let (rect, r) = ui.allocate_exact_size(vec2(TW, TH + 16.0), Sense::click());
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        if self.thumbs[i].is_none() {
                            let img =
                                ColorImage::from_rgba_unmultiplied([W, H], &self.doc.frames[i]);
                            self.thumbs[i] = Some(ctx.load_texture(
                                format!("draw-thumb-{i}"),
                                img,
                                TextureOptions::LINEAR,
                            ));
                        }
                        let img = Rect::from_min_size(rect.min, vec2(TW, TH));
                        let p = ui.painter();
                        p.rect_filled(img, 0.0, Color32::BLACK);
                        if let Some(t) = &self.thumbs[i] {
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            p.image(t.id(), img, uv, Color32::WHITE);
                        }
                        let on = i == self.cur;
                        p.rect_stroke(
                            img,
                            CornerRadius::ZERO,
                            Stroke::new(
                                if on { 2.0_f32 } else { 1.0 },
                                if on { ACCENT } else { LINE_STRONG },
                            ),
                            StrokeKind::Inside,
                        );
                        p.text(
                            pos2(rect.center().x, rect.bottom() - 7.0),
                            egui::Align2::CENTER_CENTER,
                            (i + 1).to_string(),
                            egui::FontId::proportional(12.0),
                            if on { TEXT } else { MUTED },
                        );
                        if r.clicked() {
                            pick = Some(i);
                        }
                    }
                });
            });
        if let Some(i) = pick {
            self.select(i);
        }
    }

    fn frame_buttons(&mut self, ui: &mut Ui) {
        let n = self.len();
        ui.horizontal_wrapped(|ui| {
            if theme::secondary(ui, "New frame", n < MAX_FRAMES).clicked() {
                self.new_frame();
            }
            if theme::secondary(ui, "Copy previous", n < MAX_FRAMES).clicked() {
                self.copy_frame();
            }
            if theme::danger(ui, "Delete frame", true).clicked() {
                self.confirm = Some(Confirm::DeleteFrame);
            }
            if theme::secondary(ui, "Move left", self.cur > 0).clicked() {
                self.move_frame(false);
            }
            if theme::secondary(ui, "Move right", self.cur + 1 < n).clicked() {
                self.move_frame(true);
            }
        });
        self.confirm_row(ui, Confirm::DeleteFrame);
        if n > 60 {
            theme::small(ui, &super::upload_cost(n));
        }
    }

    fn delay_row(&mut self, ui: &mut Ui) {
        theme::slider(
            ui,
            "Delay",
            &mut self.delay_ms,
            MIN_MS as f32..=MAX_MS as f32,
            &|v| format!("{} ms", v.round()),
        );
        // The firmware stores 2 ms ticks and plays nothing faster than MIN_TICKS.
        let floor = MIN_TICKS as u32 * TICK_MS;
        if (MIN_MS as u32) < floor {
            theme::small(ui, &format!("Under {floor} ms plays as {floor} ms."));
        }
        let ms = self.delay_ms.round() as u16;
        ui.horizontal(|ui| {
            if theme::secondary(ui, "Set this frame", true).clicked() {
                self.set_delay(ms, false);
            }
            if theme::secondary(ui, "Set all frames", true).clicked() {
                self.set_delay(ms, true);
            }
        });
    }

    fn file_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let ok = !self.busy_files();
            if theme::secondary(ui, "Import GIF", ok).clicked() {
                let (tx, rx) = channel();
                self.import_pick = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let p = rfd::FileDialog::new()
                        .add_filter("Pictures", &["gif", "png", "jpg", "jpeg", "webp"])
                        .pick_file();
                    let _ = tx.send(p);
                    ctx.request_repaint();
                });
            }
            if theme::secondary(ui, "Export GIF", ok).clicked() {
                let (tx, rx) = channel();
                self.export_pick = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let p = rfd::FileDialog::new()
                        .add_filter("GIF", &["gif"])
                        .set_file_name("draw.gif")
                        .save_file();
                    let _ = tx.send(p);
                    ctx.request_repaint();
                });
            }
        });
        if let Some((ok, m)) = &self.status {
            theme::note(ui, *ok, m);
        }
    }
}

// ---- files -------------------------------------------------------------

/// Read a picture or GIF as editor frames, delays in the driver's range.
pub fn import_gif(path: &Path) -> Result<Doc, String> {
    let mut p = picture::load(path)?;
    let n = p.len().min(MAX_FRAMES);
    let frames = (0..n).map(|i| p.frame(i).to_vec()).collect();
    let delays = (0..n)
        .map(|i| {
            let ms = p.delays[i] as u32 * TICK_MS;
            ms.clamp(MIN_MS as u32, MAX_MS as u32) as u16
        })
        .collect();
    Ok(Doc { frames, delays })
}

pub fn export_gif(doc: &Doc, path: &Path) -> Result<(), String> {
    use image::codecs::gif::{GifEncoder, Repeat};
    let err = |e: &dyn std::fmt::Display| format!("Couldn\u{2019}t save the GIF: {e}.");
    let file = std::fs::File::create(path).map_err(|e| err(&e))?;
    let mut enc = GifEncoder::new_with_speed(std::io::BufWriter::new(file), 10);
    enc.set_repeat(Repeat::Infinite).map_err(|e| err(&e))?;
    for (f, &ms) in doc.frames.iter().zip(&doc.delays) {
        let img = image::RgbaImage::from_raw(W as u32, H as u32, f.clone())
            .ok_or_else(|| "Bad frame.".to_owned())?;
        let delay = image::Delay::from_numer_denom_ms(ms as u32, 1);
        enc.encode_frame(image::Frame::from_parts(img, 0, 0, delay))
            .map_err(|e| err(&e))?;
    }
    Ok(())
}

fn save_draft(path: &Path, doc: &Doc) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(10 + doc.frames.len() * (2 + W * H * 3));
    out.extend_from_slice(DRAFT_MAGIC);
    out.extend_from_slice(&(doc.frames.len() as u16).to_le_bytes());
    for (f, ms) in doc.frames.iter().zip(&doc.delays) {
        out.extend_from_slice(&ms.to_le_bytes());
        out.extend(f.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]));
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(tmp, path)
}

fn load_draft(path: &Path) -> Option<Doc> {
    let b = std::fs::read(path).ok()?;
    if b.get(..8)? != DRAFT_MAGIC {
        return None;
    }
    let n = u16::from_le_bytes([*b.get(8)?, *b.get(9)?]) as usize;
    let each = 2 + W * H * 3;
    if n == 0 || n > MAX_FRAMES || b.len() != 10 + n * each {
        return None;
    }
    let mut doc = Doc {
        frames: Vec::new(),
        delays: Vec::new(),
    };
    for rec in b[10..].chunks_exact(each) {
        let ms = u16::from_le_bytes([rec[0], rec[1]]).clamp(MIN_MS, MAX_MS);
        doc.delays.push(ms);
        doc.frames.push(
            rec[2..]
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
        );
    }
    Some(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd75_protocol::tft::chunk_image;

    fn at(f: &[u8], x: usize, y: usize) -> [u8; 3] {
        let i = (y * W + x) * 4;
        [f[i], f[i + 1], f[i + 2]]
    }

    fn lit(f: &[u8]) -> usize {
        f.chunks(4).filter(|p| p[..3] != [0, 0, 0]).count()
    }

    fn editor() -> Editor {
        Editor::new(&std::env::temp_dir().join("nd75-draw-none"))
    }

    const RED: [u8; 3] = [255, 0, 0];

    #[test]
    fn a_line_begins_where_the_button_went_down() {
        use egui::{Event, PointerButton, Pos2, RawInput};
        let ctx = egui::Context::default();
        let mut e = editor();
        e.colour = RED;
        let mut rect = None;
        let mut frame = |e: &mut Editor, events: Vec<Event>| {
            let input = RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    rect = Some(ui.cursor().min);
                    e.canvas(ui, ctx);
                });
            });
            rect.unwrap()
        };
        let corner = frame(&mut e, vec![]);
        let screen = |x: f32, y: f32| corner + vec2(x, y) * ZOOM;
        let button = |pos: Pos2, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let (from, to) = (screen(10.5, 10.5), screen(60.5, 10.5));
        frame(&mut e, vec![Event::PointerMoved(from), button(from, true)]);
        frame(&mut e, vec![Event::PointerMoved(to)]);
        frame(&mut e, vec![button(to, false)]);
        for x in [10, 30, 60] {
            assert_eq!(at(e.current(), x, 10), RED, "at {x}");
        }
    }

    #[test]
    fn brush_sizes_stamp_round_dots() {
        let mut f = blank();
        stamp(&mut f, 50, 50, Size::Fine.radius(), RED);
        assert_eq!(lit(&f), 1);
        let mut f = blank();
        stamp(&mut f, 50, 50, Size::Medium.radius(), RED);
        assert_eq!(lit(&f), 9);
        let mut f = blank();
        stamp(&mut f, 50, 50, Size::Thick.radius(), RED);
        assert!(lit(&f) > 30 && at(&f, 50, 50) == RED && at(&f, 54, 50) == [0, 0, 0]);
    }

    #[test]
    fn stamp_stays_on_the_canvas() {
        let mut f = blank();
        stamp(&mut f, 0, 0, Size::Thick.radius(), RED);
        stamp(
            &mut f,
            W as i32 + 5,
            H as i32 - 1,
            Size::Thick.radius(),
            RED,
        );
        assert_eq!(f.len(), FRAME_LEN);
        assert_eq!(at(&f, 0, 0), RED);
    }

    #[test]
    fn line_has_no_gaps() {
        let mut f = blank();
        line(&mut f, (5, 5), (60, 90), Size::Fine.radius(), RED);
        assert_eq!(at(&f, 5, 5), RED);
        assert_eq!(at(&f, 60, 90), RED);
        // One fine pixel per step along the longer axis.
        assert!(lit(&f) >= 86);
    }

    #[test]
    fn eraser_paints_black() {
        let mut e = editor();
        e.colour = RED;
        e.size = Size::Thick;
        e.begin_stroke((40, 40));
        e.end_stroke();
        assert_eq!(at(e.current(), 40, 40), RED);
        e.tool = Tool::Eraser;
        e.begin_stroke((40, 40));
        e.end_stroke();
        assert_eq!(lit(e.current()), 0);
    }

    #[test]
    fn text_lands_where_it_was_put() {
        let mut f = blank();
        put_text(&mut f, "Hi", 10, 20, 20.0, RED);
        let n = lit(&f);
        assert!(n > 20);
        // Nothing left of the start, above it or far below.
        for y in 0..H {
            for x in 0..W {
                if at(&f, x, y) != [0, 0, 0] {
                    assert!(x >= 10 && (18..50).contains(&y), "{x},{y}");
                }
            }
        }
        // A bigger size covers more.
        let mut g = blank();
        put_text(&mut g, "Hi", 10, 20, 40.0, RED);
        assert!(lit(&g) > n * 2);
    }

    #[test]
    fn long_text_wraps_inside_the_screen() {
        let mut f = blank();
        put_text(&mut f, "one two three four", 0, 0, 24.0, RED);
        assert!(lit(&f) > 0 && f.len() == FRAME_LEN);
        let low = (0..H)
            .rev()
            .find(|&y| (0..W).any(|x| at(&f, x, y) != [0, 0, 0]));
        assert!(low.unwrap() > 30);
    }

    #[test]
    fn frame_operations() {
        let mut e = editor();
        assert_eq!(e.len(), 1);
        e.colour = RED;
        e.begin_stroke((3, 3));
        e.end_stroke();
        assert!(e.copy_frame());
        assert_eq!((e.len(), e.cur), (2, 1));
        assert_eq!(e.current(), &e.doc.frames[0][..]);
        assert!(e.new_frame());
        assert_eq!((e.len(), e.cur), (3, 2));
        assert_eq!(lit(e.current()), 0);
        // Reorder: the drawn frame goes last.
        e.select(0);
        assert!(e.move_frame(true) && e.move_frame(true));
        assert_eq!((e.cur, e.len()), (2, 3));
        assert_eq!(at(e.current(), 3, 3), RED);
        assert!(!e.move_frame(true));
        e.delete_frame();
        assert_eq!(e.len(), 2);
        e.select(0);
        e.clear_frame();
        assert_eq!(lit(e.current()), 0);
        // The only frame is cleared, not removed.
        e.delete_frame();
        e.delete_frame();
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn frame_cap() {
        let mut e = editor();
        while e.len() < MAX_FRAMES {
            assert!(e.new_frame());
        }
        assert!(!e.new_frame());
        assert!(!e.copy_frame());
        assert_eq!(e.len(), 141);
    }

    #[test]
    fn delays_clamp_and_apply() {
        let mut e = editor();
        e.new_frame();
        e.set_delay(5, false);
        assert_eq!(e.doc.delays, vec![100, MIN_MS]);
        e.set_delay(9999, true);
        assert_eq!(e.doc.delays, vec![MAX_MS, MAX_MS]);
        e.undo();
        assert_eq!(e.doc.delays, vec![100, MIN_MS]);
    }

    #[test]
    fn undo_and_redo_walk_every_kind_of_change() {
        let mut e = editor();
        let start = e.doc.clone();
        e.colour = RED;
        e.begin_stroke((10, 10));
        e.stroke_to((30, 30));
        e.end_stroke();
        e.copy_frame();
        e.new_frame();
        e.move_frame(false);
        e.set_delay(250, true);
        e.clear_frame();
        e.place_text((0, 0));
        e.text = "A".into();
        e.place_text((0, 0));
        let end = e.doc.clone();
        for _ in 0..20 {
            e.undo();
        }
        assert_eq!(e.doc, start);
        for _ in 0..20 {
            e.redo();
        }
        assert_eq!(e.doc, end);
        // A new change drops what could be redone.
        e.undo();
        assert!(!e.redo.is_empty());
        e.new_frame();
        assert!(e.redo.is_empty());
    }

    #[test]
    fn a_stroke_is_one_undo_step() {
        let mut e = editor();
        e.colour = RED;
        e.begin_stroke((1, 1));
        for x in 2..40 {
            e.stroke_to((x, 1));
        }
        e.end_stroke();
        assert_eq!(e.undo.len(), 1);
        e.undo();
        assert_eq!(lit(e.current()), 0);
    }

    #[test]
    fn upload_conversion() {
        let mut d = Doc::new();
        d.frames.push(vec![255u8; FRAME_LEN]);
        d.delays = vec![30, 500];
        let (px, ticks) = d.upload_data();
        assert_eq!(px.len(), 2 * nd75_protocol::tft::FRAME_BYTES);
        // 30 ms is under the firmware floor, 500 ms is 250 ticks.
        assert_eq!(ticks, vec![MIN_TICKS, 250]);
        // Black first, white second.
        assert_eq!(&px[..2], &[0, 0]);
        assert_eq!(&px[nd75_protocol::tft::FRAME_BYTES..][..2], &[0xff, 0xff]);
        let chunks = chunk_image(&px, &ticks);
        assert_eq!(chunks[0][0], 2);
    }

    #[test]
    fn full_length_upload_fits_the_header() {
        let mut d = Doc::new();
        while d.frames.len() < MAX_FRAMES {
            d.frames.push(blank());
            d.delays.push(100);
        }
        let (px, ticks) = d.upload_data();
        let chunks = chunk_image(&px, &ticks);
        assert_eq!(chunks[0][0] as usize, MAX_FRAMES);
        assert_eq!(ticks.len(), MAX_FRAMES);
    }

    #[test]
    fn gif_export_round_trips() {
        let dir = std::env::temp_dir().join(format!("nd75-draw-gif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("d.gif");
        let mut d = Doc::new();
        d.frames = vec![blank(), blank(), blank()];
        stamp(&mut d.frames[0], 60, 100, 8.0, [255, 0, 0]);
        stamp(&mut d.frames[1], 60, 100, 8.0, [0, 255, 0]);
        stamp(&mut d.frames[2], 60, 100, 8.0, [0, 0, 255]);
        d.delays = vec![100, 200, 300];
        export_gif(&d, &path).unwrap();
        let back = import_gif(&path).unwrap();
        assert_eq!(back.frames.len(), 3);
        assert_eq!(back.delays, d.delays);
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) < 24);
        assert!(near(at(&back.frames[0], 60, 100), [255, 0, 0]));
        assert!(near(at(&back.frames[1], 60, 100), [0, 255, 0]));
        assert!(near(at(&back.frames[2], 60, 100), [0, 0, 255]));
        assert!(near(at(&back.frames[0], 5, 5), [0, 0, 0]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn draft_round_trips_and_rejects_junk() {
        let dir = std::env::temp_dir().join(format!("nd75-draw-draft-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut e = Editor::new(&dir);
        e.colour = RED;
        e.begin_stroke((7, 9));
        e.end_stroke();
        e.new_frame();
        e.set_delay(333, false);
        e.save_draft();
        let back = Editor::new(&dir);
        assert_eq!(back.doc, e.doc);
        std::fs::write(dir.join("draw-draft.bin"), b"junk").unwrap();
        assert_eq!(Editor::new(&dir).doc, Doc::new());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
