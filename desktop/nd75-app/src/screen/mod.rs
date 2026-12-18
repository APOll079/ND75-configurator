//! Screen tab. Port of `ScreenView.tsx`: pick what the keyboard's small
//! screen shows (clock, text, weather or a picture), preview it, and send it
//! only when asked.
mod picture;
mod raster;
mod themes;
mod weather;
mod widgets;

use crate::theme::{self, LINE_STRONG, MUTED, TEXT, TEXT_2};
use crate::worker::Cmd;
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, Context, CornerRadius, FontId, Layout,
    Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
};
use nd75_protocol::tft::{rgba_to_rgb565, SCREEN_HEIGHT, SCREEN_WIDTH};
use picture::Picture;
use raster::Canvas;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use themes::{colors_at, Group, Theme, DEFAULT_THEME, THEMES};
pub use weather::Place;
use weather::Unit;
pub use widgets::WeatherData;
use widgets::{ClockFace, ClockFont, ClockOpts, WeatherPage, WeatherView};

const PREVIEW_SCALE: f32 = 1.6;
const BEZEL: Color32 = Color32::from_rgb(0x1c, 0x1b, 0x19);
const BEZEL_PAD: f32 = 12.0;
const LEFT_COL: f32 = 216.0 + 2.0 * BEZEL_PAD + 28.0;
const MAX_TEXT: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Clock,
    Text,
    Weather,
    Picture,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Clock => "Clock",
            Mode::Text => "Text",
            Mode::Weather => "Weather",
            Mode::Picture => "Image or GIF",
        }
    }
    /// Seconds between refreshes while "Keep it up to date" is on.
    fn interval(self) -> Option<Duration> {
        match self {
            Mode::Clock => Some(Duration::from_secs(60)),
            Mode::Weather => Some(Duration::from_secs(15 * 60)),
            _ => None,
        }
    }
}

enum WeatherState {
    Idle,
    Loading,
    Ok(WeatherData),
    Err(String),
}

type WeatherResult = Result<(WeatherData, Place), String>;

enum Status {
    None,
    Sent(DateTime<Local>),
    Error(String),
}

/// What the background helper keeps on the screen after the window closes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JobMode {
    Clock,
    Weather,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub mode: JobMode,
    theme: &'static str,
    /// Your own colours, used instead of the theme when set.
    custom: Option<themes::Colors>,
    inverted: bool,
    location: String,
    unit: Unit,
    clock: ClockOpts,
    page: WeatherPage,
}

impl Job {
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "mode": match self.mode { JobMode::Clock => "clock", JobMode::Weather => "weather" },
            "theme": self.theme,
            "custom": self.custom.map(themes::to_hex),
            "inverted": self.inverted,
            "location": self.location,
            "unit": match self.unit { Unit::C => "C", Unit::F => "F" },
            "page": match self.page { WeatherPage::Now => "now", WeatherPage::Forecast => "forecast" },
            "hour12": self.clock.hour12,
            "face": match self.clock.face { ClockFace::Digital => "digital", ClockFace::Analogue => "analogue" },
            "font": match self.clock.font {
                ClockFont::Mono => "mono",
                ClockFont::Sans => "sans",
                ClockFont::SansBold => "sansbold",
            },
        })
        .to_string()
    }

    pub fn from_json(s: &str) -> Option<Job> {
        let v: serde_json::Value = serde_json::from_str(s).ok()?;
        let theme = THEMES
            .iter()
            .find(|t| Some(t.id) == v["theme"].as_str())?
            .id;
        Some(Job {
            mode: match v["mode"].as_str()? {
                "clock" => JobMode::Clock,
                "weather" => JobMode::Weather,
                _ => return None,
            },
            theme,
            custom: v["custom"].as_str().and_then(themes::from_hex),
            inverted: v["inverted"].as_bool().unwrap_or(false),
            location: v["location"].as_str().unwrap_or("").to_owned(),
            unit: if v["unit"].as_str() == Some("F") {
                Unit::F
            } else {
                Unit::C
            },
            page: if v["page"].as_str() == Some("forecast") {
                WeatherPage::Forecast
            } else {
                WeatherPage::Now
            },
            clock: ClockOpts {
                hour12: v["hour12"].as_bool().unwrap_or(false),
                face: match v["face"].as_str() {
                    Some("analogue") => ClockFace::Analogue,
                    _ => ClockFace::Digital,
                },
                font: match v["font"].as_str() {
                    Some("sans") => ClockFont::Sans,
                    Some("sansbold") => ClockFont::SansBold,
                    _ => ClockFont::Mono,
                },
            },
        })
    }

    /// Same place and unit, so weather already fetched still applies.
    pub fn same_weather(&self, other: &Job) -> bool {
        self.location == other.location && self.unit == other.unit
    }

    fn colors(&self) -> themes::Colors {
        let t = THEMES
            .iter()
            .find(|t| t.id == self.theme)
            .unwrap_or(&THEMES[DEFAULT_THEME]);
        match self.custom {
            Some(c) if self.inverted => themes::invert(c),
            Some(c) => c,
            None => colors_at(t, self.inverted, 0.0),
        }
    }
}

pub fn render_job_clock(job: &Job) -> Canvas {
    widgets::render_clock(Local::now().naive_local(), &job.colors(), &job.clock)
}

pub fn render_job_weather(job: &Job, data: &WeatherData) -> Canvas {
    widgets::render_weather(WeatherView::Data(data), &job.colors(), job.page)
}

pub fn fetch_weather(job: &Job, known: Option<Place>) -> Result<(WeatherData, Place), String> {
    weather::fetch(job.location.trim(), job.unit, known)
}

pub struct ScreenTab {
    mode: Mode,
    text: String,
    theme: usize,
    /// Your own colours; `use_custom` picks them over the theme.
    custom: themes::Colors,
    use_custom: bool,
    /// Which of your own colours is open for editing (0 bg, 1 text, 2 accent).
    picking: Option<usize>,
    /// The hex field while editing.
    hex: String,
    /// The open colour as hue/saturation/value, so the hue survives black.
    hsv: egui::ecolor::Hsva,
    inverted: bool,
    phase: f32,
    last_phase: Instant,

    clock: ClockOpts,
    page: WeatherPage,
    location: String,
    unit: Unit,
    weather: WeatherState,
    weather_busy: bool,
    weather_rx: Option<Receiver<WeatherResult>>,
    place: Option<Place>,
    push_after_weather: bool,
    refetch_weather: bool,

    picture: Option<Picture>,
    picture_rx: Option<Receiver<Result<Picture, String>>>,
    file_rx: Option<Receiver<Option<PathBuf>>>,
    path_input: String,
    frame: usize,
    frame_at: Instant,

    /// What "Keep updated" is sending, fixed when it was started.
    keeping: Option<Job>,
    /// The job last handed to the USB thread for "Keep it up to date".
    kept: Option<Job>,
    /// (sent, total) while an upload is running.
    sending: Option<(usize, usize)>,
    status: Status,

    tex: Option<TextureHandle>,
    dirty: bool,
    shown_minute: u32,
    right_height: f32,
    /// Height of the send block under the preview, from the last frame.
    send_height: f32,
}

impl ScreenTab {
    pub fn new() -> Self {
        Self {
            mode: Mode::Clock,
            text: "HELLO".into(),
            theme: DEFAULT_THEME,
            custom: THEMES[DEFAULT_THEME].colors,
            use_custom: false,
            picking: None,
            hex: String::new(),
            hsv: egui::ecolor::Hsva::default(),
            inverted: false,
            phase: 0.0,
            last_phase: Instant::now(),
            clock: ClockOpts::default(),
            page: WeatherPage::Now,
            location: String::new(),
            unit: Unit::C,
            weather: WeatherState::Idle,
            weather_busy: false,
            weather_rx: None,
            place: None,
            push_after_weather: false,
            refetch_weather: false,
            picture: None,
            picture_rx: None,
            file_rx: None,
            path_input: String::new(),
            frame: 0,
            frame_at: Instant::now(),
            keeping: None,
            kept: None,
            sending: None,
            status: Status::None,
            tex: None,
            dirty: true,
            shown_minute: u32::MAX,
            right_height: 0.0,
            send_height: 0.0,
        }
    }

    /// What is being kept up to date, for the USB thread and for the
    /// background helper when the window closes.
    pub fn background_job(&self) -> Option<Job> {
        self.keeping.clone()
    }

    /// One line for the top bar while updates run, e.g. "Clock on the
    /// keyboard, updated every minute".
    pub fn keeping_label(&self) -> Option<&'static str> {
        Some(match self.keeping.as_ref()?.mode {
            JobMode::Clock => "Updating the clock on the keyboard",
            JobMode::Weather => "Updating the weather on the keyboard",
        })
    }

    pub fn stop_keeping(&mut self) {
        self.keeping = None;
    }

    /// The current clock or weather settings as a job.
    fn current_job(&self) -> Option<Job> {
        let mode = match self.mode {
            Mode::Clock => JobMode::Clock,
            Mode::Weather => JobMode::Weather,
            _ => return None,
        };
        // Weather follows the place last looked up, not each key typed.
        let location = match mode {
            JobMode::Weather => self.place.as_ref()?.query.clone(),
            JobMode::Clock => String::new(),
        };
        Some(Job {
            mode,
            theme: self.theme().id,
            custom: self.use_custom.then_some(self.custom),
            inverted: self.inverted,
            location,
            unit: self.unit,
            clock: if mode == JobMode::Clock {
                self.clock
            } else {
                ClockOpts::default()
            },
            page: if mode == JobMode::Weather {
                self.page
            } else {
                WeatherPage::Now
            },
        })
    }

    /// Carry on where the background helper was, with "Keep it up to date" on.
    pub fn resume(&mut self, ctx: &Context, job: &Job) {
        self.theme = THEMES
            .iter()
            .position(|t| t.id == job.theme)
            .unwrap_or(DEFAULT_THEME);
        self.inverted = job.inverted;
        if let Some(c) = job.custom {
            self.custom = c;
            self.use_custom = true;
        }
        self.location = job.location.clone();
        self.unit = job.unit;
        self.clock = job.clock;
        self.page = job.page;
        self.mode = match job.mode {
            JobMode::Clock => Mode::Clock,
            JobMode::Weather => Mode::Weather,
        };
        self.keeping = Some(job.clone());
        self.dirty = true;
        if self.mode == Mode::Weather {
            self.start_weather(ctx, false);
        }
    }

    fn theme(&self) -> &'static Theme {
        &THEMES[self.theme]
    }

    fn animated(&self) -> bool {
        !self.use_custom && self.theme().animate.is_some() && self.mode != Mode::Picture
    }

    /// The colours to draw with now.
    fn colors(&self) -> themes::Colors {
        if self.use_custom {
            if self.inverted {
                themes::invert(self.custom)
            } else {
                self.custom
            }
        } else {
            colors_at(self.theme(), self.inverted, self.phase)
        }
    }

    /// Your own colours as "#rrggbb,#rrggbb,#rrggbb", for saving.
    pub fn custom_colours(&self) -> String {
        themes::to_hex(self.custom)
    }

    pub fn set_custom_colours(&mut self, s: &str) {
        if let Some(c) = themes::from_hex(s) {
            self.custom = c;
        }
    }

    /// Draw the current widget screen (not for pictures).
    fn render(&self) -> Option<Canvas> {
        let c = self.colors();
        Some(match self.mode {
            Mode::Clock => widgets::render_clock(Local::now().naive_local(), &c, &self.clock),
            Mode::Text => widgets::render_text(&self.text, &c),
            Mode::Weather => {
                let view = match &self.weather {
                    WeatherState::Ok(d) => WeatherView::Data(d),
                    WeatherState::Err(e) => WeatherView::Error(e),
                    _ => WeatherView::Loading,
                };
                widgets::render_weather(view, &c, self.page)
            }
            Mode::Picture => return None,
        })
    }

    fn choose_mode(&mut self, ctx: &Context, mode: Mode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.status = Status::None;
        self.dirty = true;
        if mode == Mode::Weather {
            self.start_weather(ctx, false);
        }
    }

    // ---- weather -------------------------------------------------------

    fn start_weather(&mut self, ctx: &Context, push_after: bool) {
        self.push_after_weather |= push_after;
        let query = self.location.trim().to_owned();
        if query.is_empty() {
            self.push_after_weather = false;
            return;
        }
        if self.weather_busy {
            self.refetch_weather = true;
            return;
        }
        self.weather_busy = true;
        if !matches!(self.weather, WeatherState::Ok(_)) {
            self.weather = WeatherState::Loading;
        }
        let (tx, rx) = channel();
        self.weather_rx = Some(rx);
        let (unit, known, ctx) = (self.unit, self.place.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(weather::fetch(&query, unit, known));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        if let Some(rx) = &self.weather_rx {
            if let Ok(res) = rx.try_recv() {
                self.weather_rx = None;
                self.weather_busy = false;
                self.dirty = true;
                let push = std::mem::take(&mut self.push_after_weather);
                match res {
                    Ok((data, place)) => {
                        self.weather = WeatherState::Ok(data);
                        self.place = Some(place);
                        if push && self.mode == Mode::Weather {
                            self.push_widget(send);
                        }
                    }
                    Err(e) => {
                        self.weather = WeatherState::Err(e.clone());
                        if push {
                            self.status = Status::Error(e);
                        }
                    }
                }
                if std::mem::take(&mut self.refetch_weather) {
                    self.start_weather(ctx, false);
                }
            }
        }
        if let Some(rx) = &self.picture_rx {
            if let Ok(res) = rx.try_recv() {
                self.picture_rx = None;
                self.frame = 0;
                self.frame_at = Instant::now();
                self.dirty = true;
                match res {
                    Ok(p) => {
                        self.picture = Some(p);
                        self.status = Status::None;
                    }
                    Err(e) => self.status = Status::Error(e),
                }
            }
        }
        if let Some(rx) = &self.file_rx {
            if let Ok(res) = rx.try_recv() {
                self.file_rx = None;
                if let Some(path) = res {
                    self.load_picture(ctx, path);
                }
            }
        }
    }

    // ---- picture -------------------------------------------------------

    fn load_picture(&mut self, ctx: &Context, path: PathBuf) {
        self.status = Status::None;
        let (tx, rx) = channel();
        self.picture_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(picture::load(&path));
            ctx.request_repaint();
        });
    }

    fn pick_file(&mut self, ctx: &Context) {
        let (tx, rx) = channel();
        self.file_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let path = rfd::FileDialog::new()
                .add_filter("Pictures", &["png", "jpg", "jpeg", "gif", "webp"])
                .pick_file();
            let _ = tx.send(path);
            ctx.request_repaint();
        });
    }

    // ---- sending -------------------------------------------------------

    fn push_widget(&mut self, send: &dyn Fn(Cmd)) {
        let Some(canvas) = self.render() else { return };
        self.sending = Some((0, 0));
        self.status = Status::None;
        send(Cmd::Upload {
            rgb565: rgba_to_rgb565(&canvas.rgba),
            frame_delays: vec![0],
        });
    }

    fn push_picture(&mut self, send: &dyn Fn(Cmd)) {
        let Some(p) = &self.picture else { return };
        let rgba: Vec<u8> = p.frames.iter().flatten().copied().collect();
        self.sending = Some((0, 0));
        self.status = Status::None;
        send(Cmd::Upload {
            rgb565: rgba_to_rgb565(&rgba),
            frame_delays: p.delays.clone(),
        });
    }

    /// "Show on keyboard" for the current mode.
    fn show_on_keyboard(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        // Showing something once replaces what was being kept up to date.
        self.keeping = None;
        match self.mode {
            Mode::Picture => self.push_picture(send),
            Mode::Weather => {
                self.start_weather(ctx, true);
                if self.weather_busy {
                    self.status = Status::None;
                }
            }
            _ => self.push_widget(send),
        }
    }

    fn busy(&self) -> bool {
        self.sending.is_some() || self.push_after_weather
    }

    /// Called every frame, on every tab. The updates themselves run on the
    /// USB thread, so they carry on when the window isn't being drawn.
    pub fn tick(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        self.poll(ctx, send);
        let want = self.background_job();
        if want != self.kept {
            send(Cmd::Keep(want.clone()));
            self.kept = want;
        }
    }

    /// After connecting or disconnecting, hand the job over again.
    pub fn forget_kept(&mut self) {
        self.kept = None;
    }

    pub fn on_progress(&mut self, sent: usize, total: usize) {
        self.sending = Some((sent, total));
    }

    pub fn on_done(&mut self, result: Result<(), String>) {
        self.sending = None;
        self.status = match result {
            Ok(()) => Status::Sent(Local::now()),
            Err(e) => Status::Error(e),
        };
    }

    // ---- UI ------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        let ctx = ui.ctx().clone();
        self.handle_drops(&ctx);
        self.advance_animation(&ctx);
        self.update_preview(&ctx);

        theme::page_header(
            ui,
            "Screen",
            "Choose what the small screen on the keyboard shows.",
            |_| {},
        );
        ui.add_space(14.0);

        let top = ui.cursor().min.y;
        let left_x = ui.cursor().min.x;
        let right = ui
            .horizontal_top(|ui| {
                ui.add_space(LEFT_COL);
                ui.vertical(|ui| self.controls(ui, &ctx)).response
            })
            .inner;
        self.right_height = right.rect.height();
        self.paint_preview(ui, left_x, top, &ctx, send);
    }

    fn handle_drops(&mut self, ctx: &Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(path) = dropped.into_iter().find_map(|f| f.path) {
            self.mode = Mode::Picture;
            self.load_picture(ctx, path);
        }
    }

    fn advance_animation(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.mode != Mode::Picture {
            // Also drives the animated swatches in the colour picker.
            if now.duration_since(self.last_phase) >= Duration::from_millis(50) {
                self.phase = (self.phase + 0.012) % 1.0;
                self.last_phase = now;
                self.dirty |= self.animated();
            }
            if self.animated() {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if self.mode == Mode::Picture {
            if let Some(p) = &self.picture {
                if p.frames.len() > 1 {
                    let delay = Duration::from_millis((p.delays[self.frame] as u64).max(40));
                    if now.duration_since(self.frame_at) >= delay {
                        self.frame = (self.frame + 1) % p.frames.len();
                        self.frame_at = now;
                        self.dirty = true;
                    }
                    ctx.request_repaint_after(Duration::from_millis(40));
                }
            }
        }
        if self.mode == Mode::Clock {
            let minute = Local::now().minute();
            if minute != self.shown_minute {
                self.shown_minute = minute;
                self.dirty = true;
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn update_preview(&mut self, ctx: &Context) {
        if !self.dirty && self.tex.is_some() {
            return;
        }
        self.dirty = false;
        let rgba = match self.mode {
            Mode::Picture => self.picture.as_ref().map(|p| p.frames[self.frame].clone()),
            _ => self.render().map(|c| c.rgba),
        };
        let rgba = rgba.unwrap_or_else(|| [0u8, 0, 0, 255].repeat(SCREEN_WIDTH * SCREEN_HEIGHT));
        let img = ColorImage::from_rgba_unmultiplied([SCREEN_WIDTH, SCREEN_HEIGHT], &rgba);
        match &mut self.tex {
            Some(t) => t.set(img, TextureOptions::LINEAR),
            None => {
                self.tex = Some(ctx.load_texture("screen-preview", img, TextureOptions::LINEAR))
            }
        }
    }

    /// The keyboard's screen in a dark bezel with the Show on keyboard button
    /// under it. Both follow the page while the controls beside them scroll.
    fn paint_preview(
        &mut self,
        ui: &mut Ui,
        x: f32,
        col_top: f32,
        ctx: &Context,
        send: &dyn Fn(Cmd),
    ) {
        let screen = vec2(SCREEN_WIDTH as f32, SCREEN_HEIGHT as f32) * PREVIEW_SCALE;
        let bezel = screen + Vec2Ext::pad(BEZEL_PAD);
        let caption_w = bezel.x;
        let caption = ui.painter().layout(
            "Preview. The keyboard only changes when you press the button below.".into(),
            FontId::proportional(13.0),
            MUTED,
            caption_w,
        );
        let total_h = bezel.y + 8.0 + caption.size().y + 18.0 + self.send_height;
        let room = (self.right_height - total_h).max(0.0);
        let view_top = ui.clip_rect().min.y + 6.0;
        let y = (view_top - col_top).clamp(0.0, room) + col_top;
        let outer = Rect::from_min_size(pos2(x, y), bezel);
        let inner = Rect::from_min_size(outer.min + vec2(BEZEL_PAD, BEZEL_PAD), screen);
        let p = ui.painter();
        p.rect_filled(outer, CornerRadius::same(8), BEZEL);
        p.rect_filled(inner, 0.0, Color32::BLACK);
        if let Some(t) = &self.tex {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t.id(), inner, uv, Color32::WHITE);
        }
        if self.mode == Mode::Picture && self.picture.is_none() {
            let msg = if self.picture_rx.is_some() {
                "Reading the picture…"
            } else {
                "Choose an image or GIF"
            };
            p.text(
                inner.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(14.0),
                Color32::from_white_alpha(130),
            );
        }
        let caption_h = caption.size().y;
        p.galley(pos2(x, outer.bottom() + 8.0), caption, MUTED);

        let send_top = outer.bottom() + 8.0 + caption_h + 18.0;
        let area = Rect::from_min_size(pos2(x, send_top), vec2(caption_w, 10_000.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        child.set_width(caption_w);
        self.send_section(&mut child, ctx, send);
        let used = child.min_rect();
        self.send_height = used.height();
        ui.expand_to_include_rect(used);
    }

    fn controls(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "What to show");
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for m in [Mode::Clock, Mode::Text, Mode::Weather, Mode::Picture] {
                    if theme::tile(ui, m.name(), self.mode == m, 130.0).clicked() {
                        self.choose_mode(ctx, m);
                    }
                }
            });
        });
        ui.add_space(14.0);

        match self.mode {
            Mode::Text => self.text_section(ui),
            Mode::Weather => self.weather_section(ui, ctx),
            Mode::Picture => self.picture_section(ui, ctx),
            Mode::Clock => self.clock_section(ui),
        }
        if self.mode != Mode::Picture {
            self.colours_section(ui);
        }
        ui.add_space(20.0);
    }

    fn text_section(&mut self, ui: &mut Ui) {
        theme::panel(ui, |ui| {
            ui.horizontal(|ui| {
                theme::heading(ui, "Message");
                ui.label(RichText::new("up to 12 characters").color(MUTED));
            });
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .char_limit(MAX_TEXT)
                    .desired_width(260.0),
            );
            if r.changed() {
                self.dirty = true;
            }
        });
        ui.add_space(14.0);
    }

    fn clock_section(&mut self, ui: &mut Ui) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Clock");
            ui.add_space(4.0);
            let before = self.clock;
            theme::segmented(
                ui,
                "Face",
                &mut self.clock.face,
                &[
                    (ClockFace::Digital, "Digital"),
                    (ClockFace::Analogue, "Analogue"),
                ],
            );
            if self.clock.face == ClockFace::Digital {
                ui.add_space(6.0);
                theme::segmented(
                    ui,
                    "Hours",
                    &mut self.clock.hour12,
                    &[(false, "24"), (true, "12")],
                );
            }
            ui.add_space(6.0);
            theme::segmented(
                ui,
                "Font",
                &mut self.clock.font,
                &[
                    (ClockFont::Mono, "Mono"),
                    (ClockFont::Sans, "Sans"),
                    (ClockFont::SansBold, "Sans bold"),
                ],
            );
            if self.clock != before {
                self.dirty = true;
            }
        });
        ui.add_space(14.0);
    }

    fn weather_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Weather");
            ui.label(RichText::new("From Open-Meteo. Type the nearest town or city.").color(MUTED));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Place:").color(MUTED));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.location)
                        .hint_text("e.g. Berlin")
                        .desired_width(240.0),
                );
                if r.lost_focus() && !self.location.trim().is_empty() {
                    let changed = self
                        .place
                        .as_ref()
                        .is_none_or(|p| p.query != self.location.trim());
                    if changed {
                        self.start_weather(ctx, false);
                    }
                }
                if theme::secondary(ui, "Look up", !self.location.trim().is_empty()).clicked() {
                    self.start_weather(ctx, false);
                }
            });
            let before = self.unit;
            theme::segmented(
                ui,
                "Unit",
                &mut self.unit,
                &[(Unit::C, "°C"), (Unit::F, "°F")],
            );
            if self.unit != before {
                self.start_weather(ctx, false);
            }
            ui.add_space(6.0);
            if theme::segmented(
                ui,
                "Page",
                &mut self.page,
                &[
                    (WeatherPage::Now, "Now"),
                    (WeatherPage::Forecast, "Forecast"),
                ],
            ) {
                self.dirty = true;
            }
            match &self.weather {
                WeatherState::Loading => {
                    theme::note(ui, true, "Looking up the weather…");
                }
                WeatherState::Err(e) => theme::note(ui, false, e),
                WeatherState::Ok(d) => {
                    theme::note(ui, true, &format!("Showing {}.", d.place));
                }
                WeatherState::Idle => {}
            }
        });
        ui.add_space(14.0);
    }

    fn picture_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Image or GIF");
            ui.label(
                RichText::new(format!(
                    "Cropped to fill the screen. GIFs play up to {} frames.",
                    picture::MAX_FRAMES
                ))
                .color(MUTED),
            );
            ui.add_space(4.0);
            let loading = self.picture_rx.is_some();
            ui.horizontal(|ui| {
                let label = if self.picture.is_some() {
                    "Choose another file…"
                } else {
                    "Choose a file…"
                };
                if theme::secondary(ui, label, !loading && self.file_rx.is_none()).clicked() {
                    self.pick_file(ctx);
                }
                if let Some(p) = &self.picture {
                    let frames = if p.frames.len() > 1 {
                        format!(", {} frames", p.frames.len())
                    } else {
                        String::new()
                    };
                    ui.label(RichText::new(format!("{}{frames}", p.name)).color(TEXT_2));
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Or paste a path:").color(MUTED));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.path_input)
                        .hint_text("then press Enter, or drop a file on the window")
                        .desired_width(320.0),
                );
                if r.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !self.path_input.trim().is_empty()
                {
                    let path = PathBuf::from(self.path_input.trim());
                    self.load_picture(ctx, path);
                }
            });
        });
    }

    fn colours_section(&mut self, ui: &mut Ui) {
        theme::panel(ui, |ui| {
            ui.horizontal(|ui| {
                theme::heading(ui, "Colours");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .checkbox(&mut self.inverted, "Invert (swap background and text)")
                        .changed()
                    {
                        self.dirty = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Your own").color(MUTED));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                let own = Theme {
                    id: "custom",
                    name: "Custom",
                    group: Group::Classic,
                    colors: self.custom,
                    animate: None,
                };
                if self.swatch(ui, &own, self.use_custom) && !self.use_custom {
                    // Start from the colours picked so far.
                    self.custom = colors_at(self.theme(), false, self.phase);
                    self.use_custom = true;
                    self.dirty = true;
                }
                if self.use_custom {
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for (i, label) in ["Background", "Text", "Accent"].into_iter().enumerate() {
                            let c = *self.custom_slot(i);
                            let open = self.picking == Some(i);
                            if colour_button(ui, label, c, open).clicked() {
                                self.picking = if open { None } else { Some(i) };
                                if let Some(i) = self.picking {
                                    let c = *self.custom_slot(i);
                                    self.hex = hex(c);
                                    self.hsv = egui::ecolor::Hsva::from_srgb(c);
                                }
                            }
                        }
                    });
                }
            });
            if let (true, Some(i)) = (self.use_custom, self.picking) {
                ui.add_space(10.0);
                self.picker(ui, i);
            }
            for group in Group::ALL {
                ui.add_space(6.0);
                ui.label(RichText::new(group.name()).color(MUTED));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                    for (i, t) in THEMES.iter().enumerate().filter(|(_, t)| t.group == group) {
                        if self.swatch(ui, t, !self.use_custom && i == self.theme) {
                            self.theme = i;
                            self.use_custom = false;
                            self.picking = None;
                            self.dirty = true;
                        }
                    }
                });
            }
        });
    }

    fn custom_slot(&mut self, i: usize) -> &mut [u8; 3] {
        match i {
            0 => &mut self.custom.bg,
            1 => &mut self.custom.fg,
            _ => &mut self.custom.accent,
        }
    }

    /// The open colour: picker on the left, hex and Done on the right.
    fn picker(&mut self, ui: &mut Ui, i: usize) {
        ui.horizontal_top(|ui| {
            let changed = ui
                .vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let a = sv_square(ui, &mut self.hsv);
                    let b = hue_bar(ui, &mut self.hsv);
                    a || b
                })
                .inner;
            if changed {
                let c = self.hsv.to_srgb();
                *self.custom_slot(i) = c;
                self.hex = hex(c);
                self.dirty = true;
            }
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("Hex").color(MUTED));
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.hex)
                        .font(egui::TextStyle::Monospace)
                        .char_limit(7)
                        .desired_width(90.0),
                );
                if r.changed() {
                    let t = self.hex.trim().trim_start_matches('#');
                    if t.len() == 6 {
                        if let Ok(v) = u32::from_str_radix(t, 16) {
                            let c = themes::rgb(v);
                            *self.custom_slot(i) = c;
                            self.hsv = egui::ecolor::Hsva::from_srgb(c);
                            self.dirty = true;
                        }
                    }
                }
                ui.add_space(10.0);
                if theme::secondary(ui, "Done", true).clicked() {
                    self.picking = None;
                }
            });
        });
    }

    /// One colour choice: "12:34" in the theme's colours, with its name.
    fn swatch(&self, ui: &mut Ui, t: &Theme, selected: bool) -> bool {
        let (rect, r) = ui.allocate_exact_size(vec2(112.0, 78.0), Sense::click());
        let col = t.animate.map_or(t.colors, |f| f(self.phase));
        let col = if self.inverted {
            themes::invert(col)
        } else {
            col
        };
        let c32 = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
        let tile = Rect::from_min_size(rect.min, vec2(rect.width(), 54.0));
        let p = ui.painter();
        p.rect_filled(tile, CornerRadius::same(4), c32(col.bg));
        p.text(
            tile.center() - vec2(0.0, 6.0),
            Align2::CENTER_CENTER,
            "12:34",
            FontId::monospace(18.0),
            c32(col.fg),
        );
        p.rect_filled(
            Rect::from_center_size(tile.center() + vec2(0.0, 14.0), vec2(30.0, 3.0)),
            0.0,
            c32(col.accent),
        );
        let (w, c) = if selected {
            (2.5_f32, TEXT)
        } else if r.hovered() {
            (1.0_f32, MUTED)
        } else {
            (1.0_f32, LINE_STRONG)
        };
        p.rect_stroke(
            tile,
            CornerRadius::same(4),
            Stroke::new(w, c),
            StrokeKind::Inside,
        );
        p.text(
            pos2(rect.left() + 1.0, tile.bottom() + 6.0),
            Align2::LEFT_TOP,
            t.name,
            if selected {
                theme::medium(13.0)
            } else {
                FontId::proportional(13.0)
            },
            if selected { TEXT } else { TEXT_2 },
        );
        if self.animated() || t.animate.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn send_section(&mut self, ui: &mut Ui, ctx: &Context, send: &dyn Fn(Cmd)) {
        let can = match self.mode {
            Mode::Picture => self.picture.is_some(),
            Mode::Weather => !self.location.trim().is_empty(),
            _ => true,
        };
        if theme::primary(ui, "Show on keyboard", can && !self.busy()).clicked() {
            self.show_on_keyboard(ctx, send);
        }
        if let Some(every) = self.mode.interval() {
            ui.add_space(6.0);
            let job = self.current_job();
            let running = job.is_some() && job == self.keeping;
            if !running
                && theme::secondary(ui, "Keep updated", job.is_some() && !self.busy()).clicked()
            {
                self.keeping = job;
                self.status = Status::None;
            }
            if running {
                let every = match every.as_secs() / 60 {
                    1 => "minute".to_owned(),
                    n => format!("{n} minutes"),
                };
                ui.label(
                    RichText::new(format!(
                        "Updates every {every}, also with the window closed."
                    ))
                    .color(MUTED),
                );
            }
        }
        if self.keeping.is_some() {
            ui.add_space(6.0);
            if theme::secondary(ui, "Stop updating", true).clicked() {
                self.keeping = None;
            }
        }
        ui.add_space(8.0);
        if let Some((sent, total)) = self.sending {
            let pct = (sent * 100)
                .checked_div(total)
                .map_or(String::new(), |p| format!(" {p}%"));
            theme::note(ui, true, &format!("Sending…{pct}"));
        } else if self.push_after_weather {
            theme::note(ui, true, "Getting the weather…");
        } else if self.picture_rx.is_some() {
            theme::note(ui, true, "Reading the picture…");
        } else {
            match &self.status {
                Status::Error(e) => theme::note(ui, false, e),
                Status::Sent(at) => {
                    theme::note(ui, true, &format!("Sent at {}.", at.format("%H:%M")))
                }
                Status::None => {}
            }
        }
    }
}

const PICK_W: f32 = 240.0;

/// Saturation left to right, brightness top to bottom.
fn sv_square(ui: &mut Ui, hsv: &mut egui::ecolor::Hsva) -> bool {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};
    let (rect, r) = ui.allocate_exact_size(vec2(PICK_W, 150.0), Sense::click_and_drag());
    let mut changed = false;
    if let Some(p) = r.interact_pointer_pos() {
        hsv.s = ((p.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        hsv.v = 1.0 - ((p.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        hsv.a = 1.0;
        changed = true;
    }
    const N: u32 = 24;
    let mut mesh = Mesh::default();
    for y in 0..=N {
        for x in 0..=N {
            let (fx, fy) = (x as f32 / N as f32, y as f32 / N as f32);
            let c: Color32 = egui::ecolor::Hsva::new(hsv.h, fx, 1.0 - fy, 1.0).into();
            mesh.vertices.push(Vertex {
                pos: pos2(
                    rect.left() + fx * rect.width(),
                    rect.top() + fy * rect.height(),
                ),
                uv: WHITE_UV,
                color: c,
            });
            if x < N && y < N {
                let i = y * (N + 1) + x;
                mesh.add_triangle(i, i + 1, i + N + 1);
                mesh.add_triangle(i + 1, i + N + 2, i + N + 1);
            }
        }
    }
    let p = ui.painter();
    p.add(mesh);
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, LINE_STRONG),
        StrokeKind::Outside,
    );
    let at = pos2(
        rect.left() + hsv.s * rect.width(),
        rect.top() + (1.0 - hsv.v) * rect.height(),
    );
    p.circle_stroke(at, 6.0, Stroke::new(2.0_f32, Color32::WHITE));
    p.circle_stroke(
        at,
        7.5,
        Stroke::new(1.0_f32, Color32::from_black_alpha(120)),
    );
    changed
}

/// The hue, left to right.
fn hue_bar(ui: &mut Ui, hsv: &mut egui::ecolor::Hsva) -> bool {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};
    let (rect, r) = ui.allocate_exact_size(vec2(PICK_W, 14.0), Sense::click_and_drag());
    let mut changed = false;
    if let Some(p) = r.interact_pointer_pos() {
        hsv.h = ((p.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
        changed = true;
    }
    const N: u32 = 36;
    let mut mesh = Mesh::default();
    for x in 0..=N {
        let f = x as f32 / N as f32;
        let c: Color32 = egui::ecolor::Hsva::new(f, 1.0, 1.0, 1.0).into();
        let px = rect.left() + f * rect.width();
        for y in [rect.top(), rect.bottom()] {
            mesh.vertices.push(Vertex {
                pos: pos2(px, y),
                uv: WHITE_UV,
                color: c,
            });
        }
        if x < N {
            let i = x * 2;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
    }
    let p = ui.painter();
    p.add(mesh);
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, LINE_STRONG),
        StrokeKind::Outside,
    );
    let x = rect.left() + hsv.h * rect.width();
    let mark = Rect::from_center_size(pos2(x, rect.center().y), vec2(5.0, rect.height() + 6.0));
    p.rect_filled(mark, CornerRadius::same(2), Color32::WHITE);
    p.rect_stroke(
        mark,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, TEXT),
        StrokeKind::Outside,
    );
    changed
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// A bordered button: colour chip, name, hex code.
fn colour_button(ui: &mut Ui, label: &str, c: [u8; 3], open: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(220.0, 34.0), Sense::click());
    let p = ui.painter();
    let stroke = if open {
        Stroke::new(1.5_f32, TEXT)
    } else if r.hovered() {
        Stroke::new(1.0_f32, MUTED)
    } else {
        Stroke::new(1.0_f32, LINE_STRONG)
    };
    p.rect_filled(rect, CornerRadius::same(4), theme::SURFACE);
    p.rect_stroke(rect, CornerRadius::same(4), stroke, StrokeKind::Inside);
    let chip = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(18.0, 18.0));
    p.rect_filled(
        chip,
        CornerRadius::same(3),
        Color32::from_rgb(c[0], c[1], c[2]),
    );
    p.rect_stroke(
        chip,
        CornerRadius::same(3),
        Stroke::new(1.0_f32, Color32::from_black_alpha(40)),
        StrokeKind::Inside,
    );
    p.text(
        pos2(chip.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        TEXT,
    );
    p.text(
        pos2(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        hex(c),
        FontId::monospace(13.0),
        TEXT_2,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

struct Vec2Ext;
impl Vec2Ext {
    fn pad(p: f32) -> egui::Vec2 {
        vec2(2.0 * p, 2.0 * p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job {
            mode: JobMode::Clock,
            theme: THEMES[1].id,
            custom: None,
            inverted: true,
            location: String::new(),
            unit: Unit::C,
            clock: ClockOpts {
                hour12: true,
                face: ClockFace::Analogue,
                font: ClockFont::SansBold,
            },
            page: WeatherPage::Forecast,
        }
    }

    #[test]
    fn job_round_trips() {
        let j = job();
        assert_eq!(Job::from_json(&j.to_json()), Some(j));
    }

    #[test]
    fn old_weather_job_still_reads() {
        let old = format!(
            r##"{{"mode":"weather","theme":"{}","custom":null,"inverted":false,"location":"Berlin","unit":"F"}}"##,
            THEMES[0].id
        );
        let j = Job::from_json(&old).expect("old format");
        assert_eq!(
            (j.mode, j.unit, j.page),
            (JobMode::Weather, Unit::F, WeatherPage::Now)
        );
        assert_eq!(j.location, "Berlin");
    }

    #[test]
    fn old_job_file_still_reads() {
        let old = format!(
            r##"{{"mode":"clock","theme":"{}","custom":null,"inverted":false,"location":"","unit":"C"}}"##,
            THEMES[0].id
        );
        let j = Job::from_json(&old).expect("old format");
        assert_eq!(j.clock, ClockOpts::default());
        assert_eq!(j.page, WeatherPage::Now);
        assert_eq!(j.mode, JobMode::Clock);
    }
}
