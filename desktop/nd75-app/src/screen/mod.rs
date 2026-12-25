//! Screen tab. Port of `ScreenView.tsx`: pick what the keyboard's small
//! screen shows (text, weather, a picture or a widget), preview it, and send it
//! only when asked.
mod editor;
#[cfg(test)]
pub(crate) mod emu_tests;
mod ical;
mod info;
mod live;
mod picture;
mod raster;
mod sources;
mod store;
mod themes;
mod weather;
mod widgets;

use crate::colour_picker::{self, colour_button, hex, PickerState};
use crate::profiles_ui::{item_row, rest_of_row};
use crate::theme::{self, LINE_STRONG, MUTED, TEXT, TEXT_2};
use crate::worker::Cmd;
use chrono::{DateTime, Local};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, Context, FontId, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui,
};
pub use live::{fetch_remote, is_remote, job_frames, Frames, Live, Remote};
use live::{ANIM_DELAY, ANIM_FRAMES};
use nd75_protocol::tft::{rgba_to_rgb565, SCREEN_HEIGHT, SCREEN_WIDTH, TICK_MS};
use picture::Picture;
use raster::{Canvas, HAlign, VAlign};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use store::{History, PictureRef, Presets, Saved};
use themes::{colors_at, Group, Theme, DEFAULT_THEME, THEMES};
pub use weather::Place;
use weather::Unit;
pub use widgets::WeatherData;
use widgets::{Scroll, TextOpts, TextSize, WeatherPage, WeatherView};

/// About how much bigger than the screen's own pixels the preview is drawn.
const PREVIEW_SCALE: f32 = 1.6;
const PREVIEW_SUPERSAMPLE: u32 = 4;
const BEZEL: Color32 = Color32::from_rgb(0x1c, 0x1b, 0x19);
const BEZEL_PAD: f32 = 8.0;

/// Whole physical pixels per screen pixel, so each one covers a whole
/// number of display pixels and stays sharp.
/// Grey note under a long picture: what the upload costs.
fn upload_cost(frames: usize) -> String {
    let mb = (frames * nd75_protocol::tft::FRAME_BYTES) as f32 / 1_000_000.0;
    format!("{frames} frames, about {mb:.1} MB. Slow to send, and wears the flash.")
}

fn preview_zoom(ppp: f32) -> f32 {
    (PREVIEW_SCALE * ppp).round().max(1.0)
}

/// The preview's size in points: an integer multiple of the screen's
/// pixels, in physical pixels.
fn preview_size(ppp: f32) -> egui::Vec2 {
    vec2(SCREEN_WIDTH as f32, SCREEN_HEIGHT as f32) * preview_zoom(ppp) / ppp
}

/// Width taken by the preview column, bezel and gap included.
fn left_col(ppp: f32) -> f32 {
    preview_size(ppp).x + 2.0 * BEZEL_PAD + 28.0
}
const W_BYTES: usize = SCREEN_WIDTH * SCREEN_HEIGHT * 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Text,
    Weather,
    Picture,
    Draw,
    Calendar,
    Mail,
}

/// Everything that can be shown, in the order of "What to show".
const MODES: [Mode; 6] = [
    Mode::Text,
    Mode::Weather,
    Mode::Picture,
    Mode::Draw,
    Mode::Calendar,
    Mode::Mail,
];

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Text => "Text",
            Mode::Weather => "Weather",
            Mode::Picture => "Image or GIF",
            Mode::Draw => "Draw",
            Mode::Calendar => "Next event",
            Mode::Mail => "Unread mail",
        }
    }

    /// The job that keeps this mode up to date, if there is one.
    fn job_mode(self) -> Option<JobMode> {
        Some(match self {
            Mode::Weather => JobMode::Weather,
            Mode::Calendar => JobMode::Calendar,
            Mode::Mail => JobMode::Mail,
            Mode::Text | Mode::Picture | Mode::Draw => return None,
        })
    }

    /// Modes drawn from local data that changes by itself.
    fn is_live(self) -> bool {
        !matches!(
            self,
            Mode::Text | Mode::Weather | Mode::Picture | Mode::Draw
        )
    }

    fn id(self) -> &'static str {
        match self.job_mode() {
            Some(j) => j.id(),
            None if self == Mode::Text => "text",
            None if self == Mode::Draw => "draw",
            None => "picture",
        }
    }

    fn from_id(id: &str) -> Option<Mode> {
        MODES.into_iter().find(|m| m.id() == id)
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
    Weather,
    Calendar,
    Mail,
}

impl JobMode {
    const ALL: [JobMode; 3] = [JobMode::Weather, JobMode::Calendar, JobMode::Mail];

    fn id(self) -> &'static str {
        match self {
            JobMode::Weather => "weather",
            JobMode::Calendar => "calendar",
            JobMode::Mail => "mail",
        }
    }

    fn mode(self) -> Mode {
        match self {
            JobMode::Weather => Mode::Weather,
            JobMode::Calendar => Mode::Calendar,
            JobMode::Mail => Mode::Mail,
        }
    }

    /// Time between refreshes while the screen is kept up to date.
    pub fn interval(self) -> Duration {
        Duration::from_secs(match self {
            JobMode::Calendar | JobMode::Mail => 60,
            JobMode::Weather => 15 * 60,
        })
    }

    /// How long fetched data stays good.
    pub fn ttl(self) -> Duration {
        match self {
            JobMode::Weather => Duration::from_secs(14 * 60),
            _ => Duration::from_secs(4 * 60),
        }
    }

    fn label(self) -> &'static str {
        match self {
            JobMode::Weather => "Updating the weather on the keyboard",
            JobMode::Calendar => "Updating the next event on the keyboard",
            JobMode::Mail => "Updating the unread mail on the keyboard",
        }
    }
}

/// Settings of the newer widgets, kept in the job so the background helper
/// can draw them too.
#[derive(Clone, Debug, Default, PartialEq)]
struct Extra {
    calendar: String,
    mail: String,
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
    page: WeatherPage,
    x: Extra,
    /// Send an animated theme as frames (weather only).
    animate: bool,
}

impl Job {
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "mode": self.mode.id(),
            "theme": self.theme,
            "custom": self.custom.map(themes::to_hex),
            "inverted": self.inverted,
            "location": self.location,
            "unit": match self.unit { Unit::C => "C", Unit::F => "F" },
            "page": match self.page { WeatherPage::Now => "now", WeatherPage::Forecast => "forecast" },
            "calendar": self.x.calendar,
            "mail": self.x.mail,
            "animate": self.animate,
        })
        .to_string()
    }

    pub fn from_json(s: &str) -> Option<Job> {
        Self::parse(s, true)
    }

    /// Like [`Job::from_json`], but an unknown or removed mode (the clock)
    /// still gives the colours and options; the mode is then only a carrier.
    fn from_saved_settings(s: &str) -> Option<Job> {
        Self::parse(s, false)
    }

    fn parse(s: &str, strict: bool) -> Option<Job> {
        let v: serde_json::Value = serde_json::from_str(s).ok()?;
        let theme = THEMES
            .iter()
            .find(|t| Some(t.id) == v["theme"].as_str())?
            .id;
        Some(Job {
            mode: {
                let found = JobMode::ALL
                    .iter()
                    .find(|m| Some(m.id()) == v["mode"].as_str())
                    .copied();
                match (found, strict) {
                    (Some(m), _) => m,
                    (None, false) => JobMode::Weather,
                    (None, true) => return None,
                }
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
            x: {
                let d = Extra::default();
                let text = |k: &str, dflt: String| v[k].as_str().map_or(dflt, str::to_owned);
                Extra {
                    calendar: text("calendar", d.calendar),
                    mail: text("mail", d.mail),
                }
            },
            animate: v["animate"].as_bool().unwrap_or(false),
        })
    }

    /// How long to wait before the next refresh; sooner after a failure.
    pub fn next_wait(&self, sent: bool) -> Duration {
        if !sent {
            return Duration::from_secs(20);
        }
        self.mode.interval()
    }

    /// The remote data stays good this long.
    pub fn ttl(&self) -> Duration {
        self.mode.ttl()
    }

    /// Same remote source, so data already fetched still applies.
    pub fn same_source(&self, other: &Job) -> bool {
        self.mode == other.mode
            && match self.mode {
                JobMode::Weather => self.location == other.location && self.unit == other.unit,
                _ => true,
            }
    }

    /// Whether the job goes out as the frames of an animated theme.
    pub fn animating(&self) -> bool {
        self.animate && self.custom.is_none() && self.theme_def().animate.is_some()
    }

    fn theme_def(&self) -> &'static Theme {
        THEMES
            .iter()
            .find(|t| t.id == self.theme)
            .unwrap_or(&THEMES[DEFAULT_THEME])
    }

    /// The colours at a point (0..1) of the theme's animation.
    pub fn colors_at(&self, phase: f32) -> themes::Colors {
        match self.custom {
            Some(_) => self.colors(),
            None => colors_at(self.theme_def(), self.inverted, phase),
        }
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

#[cfg(test)]
pub fn default_theme() -> &'static str {
    THEMES[DEFAULT_THEME].id
}

/// Shown on the Screen tab over 2.4G.
pub const WIRELESS_NOTE: &str = "Nothing here can be sent over 2.4G. Use the cable.";

pub struct ScreenTab {
    /// Linked over 2.4G: pictures can't be sent, the clock can still be set.
    pub wireless: bool,
    mode: Mode,
    text: String,
    text_opts: TextOpts,
    /// Send an animated theme as frames.
    animate_send: bool,
    /// Preview position of a scrolling text.
    scroll_frame: usize,
    scroll_at: Instant,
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

    page: WeatherPage,
    location: String,
    unit: Unit,
    weather: WeatherState,
    weather_busy: bool,
    weather_rx: Option<Receiver<WeatherResult>>,
    place: Option<Place>,
    push_after_weather: bool,
    refetch_weather: bool,

    x: Extra,
    live: Live,
    live_at: Instant,

    history: History,
    presets: Presets,
    thumbs: HashMap<u64, TextureHandle>,
    /// What the last "Show on keyboard" or "Keep updated" sent, to be filed
    /// in the history once the keyboard has it.
    pending_history: Option<(String, Saved, Vec<u8>)>,
    /// A history entry to send again, handled where the sender is at hand.
    resend: Option<u64>,
    preset_name: String,

    picture: Option<Picture>,
    draw: editor::Editor,
    /// An edit to put on the picture being loaded.
    pending_edit: Option<picture::Edit>,
    pending_name: Option<String>,
    push_after_picture: bool,
    picture_rx: Option<Receiver<Result<Picture, String>>>,
    file_rx: Option<Receiver<Option<PathBuf>>>,
    path_input: String,
    frame: usize,
    frame_at: Instant,

    /// What "Keep updated" is sending, fixed when it was started.
    keeping: Option<Job>,
    /// The job last handed to the USB thread for "Keep it up to date";
    /// None when it has to be handed over again.
    kept: Option<Option<Job>>,
    /// The emulated keyboard's own screen, shown under the preview.
    pub emulated_now: Option<egui::TextureId>,
    /// The emulated keyboard is in use, and `parked` is the real one's job.
    emulated: bool,
    parked: Option<Job>,
    /// (sent, total) while an upload is running.
    sending: Option<(usize, usize)>,
    status: Status,

    tex: Option<TextureHandle>,
    dirty: bool,
    right_height: f32,
    /// Height of the send block under the preview, from the last frame.
    send_height: f32,
}

impl ScreenTab {
    pub fn new() -> Self {
        Self::with_dir(store::data_dir())
    }

    /// With history and presets kept in `dir`.
    fn with_dir(dir: PathBuf) -> Self {
        Self {
            wireless: false,
            history: History::load(dir.join("history")),
            presets: Presets::load(dir.join("presets.json")),
            thumbs: HashMap::new(),
            pending_history: None,
            resend: None,
            preset_name: String::new(),
            mode: Mode::Text,
            text: "HELLO".into(),
            text_opts: TextOpts::default(),
            animate_send: false,
            scroll_frame: 0,
            scroll_at: Instant::now(),
            theme: DEFAULT_THEME,
            custom: THEMES[DEFAULT_THEME].colors,
            use_custom: false,
            picking: None,
            hex: String::new(),
            hsv: egui::ecolor::Hsva::default(),
            inverted: false,
            phase: 0.0,
            last_phase: Instant::now(),
            page: WeatherPage::Now,
            location: String::new(),
            unit: Unit::C,
            weather: WeatherState::Idle,
            weather_busy: false,
            weather_rx: None,
            place: None,
            push_after_weather: false,
            refetch_weather: false,
            x: Extra::default(),
            live: Live::new(),
            live_at: Instant::now(),
            picture: None,
            draw: editor::Editor::new(&dir),
            pending_edit: None,
            pending_name: None,
            push_after_picture: false,
            picture_rx: None,
            file_rx: None,
            path_input: String::new(),
            frame: 0,
            frame_at: Instant::now(),
            keeping: None,
            kept: None,
            emulated_now: None,
            emulated: false,
            parked: None,
            sending: None,
            status: Status::None,
            tex: None,
            dirty: true,
            right_height: 0.0,
            send_height: 0.0,
        }
    }

    /// What is being kept up to date, for the USB thread and for the
    /// background helper when the window closes.
    pub fn background_job(&self) -> Option<Job> {
        self.keeping.clone()
    }

    /// Each keyboard has its own "Keep updated": the emulated one starts with
    /// none, and the real one's comes back afterwards.
    pub fn use_emulated(&mut self, on: bool) {
        if on == self.emulated {
            return;
        }
        self.emulated = on;
        if on {
            self.parked = self.keeping.take();
        } else {
            self.keeping = self.parked.take();
        }
        // Nothing asked for on one keyboard is sent to the other.
        self.push_after_weather = false;
        self.push_after_picture = false;
        self.kept = None;
    }

    /// The real keyboard's job, also while the emulated one is in use.
    pub fn real_job(&self) -> Option<Job> {
        if self.emulated {
            self.parked.clone()
        } else {
            self.keeping.clone()
        }
    }

    /// What was said about the keyboard that was here before.
    pub fn new_keyboard(&mut self) {
        self.sending = None;
        self.pending_history = None;
        self.status = Status::None;
    }

    /// One line for the top bar while updates run.
    pub fn keeping_label(&self) -> Option<&'static str> {
        Some(self.keeping.as_ref()?.mode.label())
    }

    pub fn stop_keeping(&mut self) {
        self.keeping = None;
    }

    /// The settings for a mode as a job, whether or not it can run yet.
    fn job_for(&self, mode: JobMode) -> Job {
        Job {
            mode,
            theme: self.theme().id,
            custom: self.use_custom.then_some(self.custom),
            inverted: self.inverted,
            // Weather follows the place last looked up, not each key typed.
            location: match (mode, &self.place) {
                (JobMode::Weather, Some(p)) => p.query.clone(),
                _ => String::new(),
            },
            unit: self.unit,
            page: if mode == JobMode::Weather {
                self.page
            } else {
                WeatherPage::Now
            },
            x: self.x.clone(),
            animate: self.animate_send && mode == JobMode::Weather,
        }
    }

    /// The current settings as a job, when there is enough to run one.
    fn current_job(&self) -> Option<Job> {
        let mode = self.mode.job_mode()?;
        let filled = |s: &str| !s.trim().is_empty();
        let ready = match mode {
            // The place looked up has to be the one that is typed.
            JobMode::Weather => self
                .place
                .as_ref()
                .is_some_and(|p| p.query == self.location.trim()),
            JobMode::Calendar => filled(&self.x.calendar),
            JobMode::Mail => filled(&self.x.mail),
        };
        ready.then(|| self.job_for(mode))
    }

    /// Take over the settings a job carries (not what is being kept).
    fn apply(&mut self, job: &Job) {
        self.theme = THEMES
            .iter()
            .position(|t| t.id == job.theme)
            .unwrap_or(DEFAULT_THEME);
        self.inverted = job.inverted;
        self.use_custom = job.custom.is_some();
        if let Some(c) = job.custom {
            self.custom = c;
        }
        self.picking = None;
        // Saved before a place or path was filled in: keep what is there.
        let keep = |to: &mut String, from: &str| {
            if !from.is_empty() {
                from.clone_into(to);
            }
        };
        keep(&mut self.location, &job.location);
        keep(&mut self.x.calendar, &job.x.calendar);
        keep(&mut self.x.mail, &job.x.mail);
        self.unit = job.unit;
        self.page = job.page;
        self.animate_send = job.animate;
        self.dirty = true;
    }

    /// Fetch what the chosen mode needs from the network.
    fn start_fetch(&mut self, ctx: &Context) {
        if self.mode == Mode::Weather {
            self.start_weather(ctx, false);
        }
    }

    /// Carry on where the background helper was, with "Keep it up to date" on.
    pub fn resume(&mut self, ctx: &Context, job: &Job) {
        // Only a weather job knows about the page and the animation.
        let mine = (self.page, self.animate_send);
        self.apply(job);
        if job.mode != JobMode::Weather {
            (self.page, self.animate_send) = mine;
        }
        self.mode = job.mode.mode();
        self.keeping = Some(job.clone());
        self.start_fetch(ctx);
    }

    /// Everything chosen on this tab, as text for the app's storage.
    pub fn settings_json(&self) -> String {
        self.draw.save_draft();
        let job = Job {
            location: self.location.clone(),
            page: self.page,
            ..self.job_for(JobMode::Weather)
        };
        let mut v: serde_json::Value = serde_json::from_str(&job.to_json()).unwrap_or_default();
        v["ui_mode"] = self.mode.id().into();
        v["text"] = self.text.clone().into();
        v["text_size"] = self.text_opts.size.id().into();
        v["text_h"] = widgets::halign_id(self.text_opts.h).into();
        v["text_v"] = widgets::valign_id(self.text_opts.v).into();
        v["text_scroll"] = self.text_opts.scroll.id().into();
        v["animate"] = self.animate_send.into();
        v.to_string()
    }

    /// Put back what [`ScreenTab::settings_json`] saved.
    pub fn restore(&mut self, ctx: &Context, json: &str) {
        let Some(job) = Job::from_saved_settings(json) else {
            return;
        };
        let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        self.apply(&job);
        if let Some(t) = v["text"].as_str() {
            self.text = t.chars().take(widgets::MAX_TEXT_CHARS).collect();
        }
        let o = &mut self.text_opts;
        let d = TextOpts::default();
        o.size = v["text_size"]
            .as_str()
            .and_then(TextSize::from_id)
            .unwrap_or(d.size);
        o.h = v["text_h"]
            .as_str()
            .and_then(widgets::halign_from_id)
            .unwrap_or(d.h);
        o.v = v["text_v"]
            .as_str()
            .and_then(widgets::valign_from_id)
            .unwrap_or(d.v);
        o.scroll = v["text_scroll"]
            .as_str()
            .and_then(Scroll::from_id)
            .unwrap_or(d.scroll);
        self.animate_send = v["animate"].as_bool().unwrap_or(false);
        self.scroll_frame = 0;
        if let Some(m) = v["ui_mode"].as_str().and_then(Mode::from_id) {
            self.mode = m;
        }
        self.live = Live::new();
        self.start_fetch(ctx);
    }

    fn theme(&self) -> &'static Theme {
        &THEMES[self.theme]
    }

    fn animated(&self) -> bool {
        !self.use_custom
            && self.theme().animate.is_some()
            && !matches!(self.mode, Mode::Picture | Mode::Draw)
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
            // Sent as one picture, it is the theme's first colours.
            let phase = if self.animating() { self.phase } else { 0.0 };
            colors_at(self.theme(), self.inverted, phase)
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
    fn render(&mut self) -> Option<Canvas> {
        let c = self.colors();
        self.render_with(&c)
    }

    /// The scroll of the Text screen, when it is on.
    fn scroll_plan(&self) -> Option<widgets::ScrollPlan> {
        if self.mode != Mode::Text {
            return None;
        }
        widgets::scroll_plan(&self.text, &self.text_opts)
    }

    /// Whether the animated theme goes to the keyboard as frames.
    fn animating(&self) -> bool {
        self.animate_send && self.animated() && matches!(self.mode, Mode::Text | Mode::Weather)
    }

    /// What "Show on keyboard" sends: frames for a scroll or an animated
    /// theme, else the one picture. Also the index of the frame to file in
    /// the history.
    fn frames(&mut self) -> Option<(Frames, usize)> {
        if let Some(plan) = self.scroll_plan() {
            let n = plan.frames;
            let list: Vec<Canvas> = (0..n)
                .map(|i| {
                    let c = self.colors_for_frame(i, n);
                    widgets::render_scroll(&plan, &self.text_opts, &c, i)
                })
                .collect();
            return Some((Frames::from_canvases(list, widgets::SCROLL_DELAY), n / 2));
        }
        if self.animating() {
            let mut list = Vec::with_capacity(ANIM_FRAMES);
            for i in 0..ANIM_FRAMES {
                let c = self.colors_for_frame(i, ANIM_FRAMES);
                list.push(self.render_with(&c)?);
            }
            return Some((Frames::from_canvases(list, ANIM_DELAY), 0));
        }
        self.render().map(|c| (Frames::one(c), 0))
    }

    /// Colours for frame `i` of `n`: going round once when animating.
    fn colors_for_frame(&self, i: usize, n: usize) -> themes::Colors {
        if self.animating() {
            colors_at(self.theme(), self.inverted, i as f32 / n as f32)
        } else {
            self.colors()
        }
    }

    fn render_with(&mut self, c: &themes::Colors) -> Option<Canvas> {
        Some(match self.mode {
            Mode::Text => match self.scroll_plan() {
                Some(plan) => widgets::render_scroll(
                    &plan,
                    &self.text_opts,
                    c,
                    self.scroll_frame % plan.frames,
                ),
                None => widgets::render_text(&self.text, c, &self.text_opts),
            },
            Mode::Weather => {
                let view = match &self.weather {
                    WeatherState::Ok(d) => WeatherView::Data(d),
                    WeatherState::Err(e) => WeatherView::Error(e),
                    _ => WeatherView::Loading,
                };
                widgets::render_weather(view, c, self.page)
            }
            Mode::Picture | Mode::Draw => return None,
            m => {
                let job = self.job_for(m.job_mode()?);
                self.live.render(&job, c)?
            }
        })
    }

    fn choose_mode(&mut self, ctx: &Context, mode: Mode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.status = Status::None;
        self.dirty = true;
        // What was still waiting to be sent belongs to the screen just left.
        self.push_after_picture = false;
        self.push_after_weather = false;
        self.live = Live::new();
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

    fn on_weather(&mut self, ctx: &Context, res: WeatherResult, send: &dyn Fn(Cmd)) {
        self.weather_rx = None;
        self.weather_busy = false;
        self.dirty = true;
        // The place or unit changed while this was on its way.
        if std::mem::take(&mut self.refetch_weather) {
            self.start_weather(ctx, false);
            return;
        }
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
                // Another place than the one now typed is not it.
                let typed = self.location.trim();
                if self.place.as_ref().is_some_and(|p| p.query != typed) {
                    self.place = None;
                }
                self.weather = WeatherState::Err(e.clone());
                if push {
                    self.status = Status::Error(e);
                }
            }
        }
    }

    fn poll(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        if let Some(res) = self.weather_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.on_weather(ctx, res, send);
        }
        if let Some(rx) = &self.picture_rx {
            if let Ok(res) = rx.try_recv() {
                self.picture_rx = None;
                self.frame = 0;
                self.frame_at = Instant::now();
                self.dirty = true;
                match res {
                    Ok(mut p) => {
                        if let Some(e) = self.pending_edit.take() {
                            p.set_edit(e);
                        }
                        if let Some(n) = self.pending_name.take() {
                            p.name = n;
                        }
                        self.picture = Some(p);
                        self.status = Status::None;
                        if std::mem::take(&mut self.push_after_picture)
                            && self.mode == Mode::Picture
                        {
                            self.push_picture(send);
                        }
                    }
                    Err(e) => {
                        self.forget_pending_picture();
                        self.status = Status::Error(e);
                    }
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

    /// Drop the edit, name and sending that wait for a file being read.
    fn forget_pending_picture(&mut self) {
        self.pending_edit = None;
        self.pending_name = None;
        self.push_after_picture = false;
    }

    /// Open a file the user chose.
    fn load_picture(&mut self, ctx: &Context, path: PathBuf) {
        self.forget_pending_picture();
        self.read_picture(ctx, path);
    }

    fn read_picture(&mut self, ctx: &Context, path: PathBuf) {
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

    // ---- history and presets -------------------------------------------

    /// A short name for what is shown, for the history.
    fn title(&self) -> String {
        let detail = match self.mode {
            Mode::Text => self.text.lines().next().unwrap_or("").to_owned(),
            Mode::Weather => self.location.trim().to_owned(),
            Mode::Picture => self
                .picture
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        if detail.is_empty() {
            self.mode.name().to_owned()
        } else {
            detail
        }
    }

    /// What it takes to show or select this again.
    fn saved(&self) -> Saved {
        let v: serde_json::Value = serde_json::from_str(&self.settings_json()).unwrap_or_default();
        Saved {
            settings: v.to_string(),
            picture: self
                .picture
                .as_ref()
                .filter(|_| self.mode == Mode::Picture)
                .map(|p| PictureRef {
                    path: p.path.to_string_lossy().into_owned(),
                    name: p.name.clone(),
                    edit: p.edit,
                    data: p.original.clone(),
                }),
        }
    }

    /// Put saved settings back in the controls; a picture loads in the background.
    fn apply_saved(&mut self, ctx: &Context, saved: &Saved, push: bool) {
        self.restore(ctx, &saved.settings);
        self.live = Live::new();
        self.status = Status::None;
        self.forget_pending_picture();
        if let Some(p) = &saved.picture {
            self.mode = Mode::Picture;
            self.pending_edit = Some(p.edit);
            self.pending_name = Some(p.name.clone());
            self.push_after_picture = push;
            let path = self.history.resolve(p);
            self.read_picture(ctx, path);
        }
    }

    fn resend_item(&mut self, ctx: &Context, id: u64, send: &dyn Fn(Cmd)) {
        let Some(item) = self.history.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        // Like Show on keyboard, this replaces what was being kept up to date.
        self.stop_before_sending(send);
        self.apply_saved(ctx, &item.saved, true);
        if item.saved.picture.is_none() {
            self.show_on_keyboard(ctx, send);
        }
    }

    fn presets_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::heading(ui, "Presets");
        ui.horizontal(|ui| {
            ui.add(
                theme::field(&mut self.preset_name)
                    .hint_text("Name")
                    .char_limit(24)
                    .desired_width(160.0),
            );
            let ok = !self.preset_name.trim().is_empty();
            if theme::secondary(ui, "Save", ok).clicked() {
                let saved = self.saved();
                self.presets.put(&self.preset_name, saved);
                self.preset_name.clear();
            }
        });
        let mut apply = None;
        let mut delete = None;
        for p in &self.presets.items {
            item_row(ui, |ui| {
                theme::at_right(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if theme::quiet(ui, "Delete", true).clicked() {
                        delete = Some(p.name.clone());
                    }
                    if theme::quiet(ui, "Apply", true).clicked() {
                        apply = Some(p.name.clone());
                    }
                    rest_of_row(ui, &p.name);
                });
            });
        }
        if let Some(name) = delete {
            self.presets.remove(&name);
        }
        if let Some(saved) = apply.and_then(|name| self.presets.saved(&name)) {
            self.apply_saved(ctx, &saved, false);
        }
    }

    fn history_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::heading(ui, "History");
        let mut remove = None;
        let can_send = !self.busy() && !self.wireless;
        for item in &self.history.items {
            if !self.thumbs.contains_key(&item.id) {
                if let Ok(img) = image::open(self.history.thumb_file(item.id)) {
                    let img = img.to_rgba8();
                    let size = [img.width() as usize, img.height() as usize];
                    let ci = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                    let t = ctx.load_texture(
                        format!("history-{}", item.id),
                        ci,
                        TextureOptions::LINEAR,
                    );
                    self.thumbs.insert(item.id, t);
                }
            }
            item_row(ui, |ui| {
                let (img, _) = ui.allocate_exact_size(vec2(27.0, 48.0), Sense::hover());
                ui.painter().rect_filled(img, 0.0, Color32::BLACK);
                if let Some(t) = self.thumbs.get(&item.id) {
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(t.id(), img, uv, Color32::WHITE);
                }
                theme::at_right(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if theme::quiet(ui, "Remove", true).clicked() {
                        remove = Some(item.id);
                    }
                    if theme::quiet(ui, "Send again", can_send).clicked() {
                        self.resend = Some(item.id);
                    }
                    let at = DateTime::from_timestamp(item.at, 0)
                        .map(|t| t.with_timezone(&Local).format("%d %b %H:%M").to_string())
                        .unwrap_or_default();
                    let size = vec2(ui.available_width(), 40.0);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let (a, b) = rect.split_top_bottom_at_fraction(0.5);
                    let p = ui.painter();
                    theme::text_in(p, a, &item.title, FontId::proportional(14.0), TEXT);
                    theme::text_in(p, b, &at, FontId::proportional(12.5), MUTED);
                });
            });
        }
        if let Some(id) = remove {
            self.history.remove(id);
            self.thumbs.remove(&id);
        }
    }

    // ---- sending -------------------------------------------------------

    fn push_widget(&mut self, send: &dyn Fn(Cmd)) {
        let Some((f, thumb)) = self.frames() else {
            return;
        };
        let thumb = f.rgba[thumb * W_BYTES..(thumb + 1) * W_BYTES].to_vec();
        self.pending_history = Some((self.title(), self.saved(), thumb));
        self.sending = Some((0, 0));
        self.status = Status::None;
        send(Cmd::Upload {
            rgb565: rgba_to_rgb565(&f.rgba),
            frame_delays: f.delays,
        });
    }

    fn push_picture(&mut self, send: &dyn Fn(Cmd)) {
        let Some(p) = &mut self.picture else { return };
        let rgba = p.all_frames();
        let delays = p.delays.clone();
        let first = rgba[..W_BYTES].to_vec();
        self.pending_history = Some((self.title(), self.saved(), first));
        self.sending = Some((0, 0));
        self.status = Status::None;
        send(Cmd::Upload {
            rgb565: rgba_to_rgb565(&rgba),
            frame_delays: delays,
        });
    }

    /// Send every frame of the drawing. Not filed in the history: it would
    /// only ever send the current draft again.
    fn push_draw(&mut self, send: &dyn Fn(Cmd)) {
        let (rgb565, frame_delays) = self.draw.doc.upload_data();
        self.pending_history = None;
        self.sending = Some((0, 0));
        self.status = Status::None;
        send(Cmd::Upload {
            rgb565,
            frame_delays,
        });
    }

    /// End "Keep updated" before an upload, so it can't come after it.
    fn stop_before_sending(&mut self, send: &dyn Fn(Cmd)) {
        self.keeping = None;
        if self.kept != Some(None) {
            send(Cmd::Keep(None));
            self.kept = Some(None);
        }
    }

    /// "Show on keyboard" for the current mode.
    fn show_on_keyboard(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        // Showing something once replaces what was being kept up to date.
        self.stop_before_sending(send);
        match self.mode {
            Mode::Picture => self.push_picture(send),
            Mode::Draw => self.push_draw(send),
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
        self.sending.is_some() || self.push_after_weather || self.push_after_picture
    }

    /// Called every frame, on every tab. The updates themselves run on the
    /// USB thread, so they carry on when the window isn't being drawn.
    pub fn tick(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        self.draw.tick();
        self.poll(ctx, send);
        let want = self.background_job();
        if self.kept.as_ref() != Some(&want) {
            send(Cmd::Keep(want.clone()));
            self.kept = Some(want);
        }
    }

    /// After connecting or disconnecting, hand the job over again.
    pub fn forget_kept(&mut self) {
        self.kept = None;
    }

    pub fn on_progress(&mut self, sent: usize, total: usize) {
        self.sending = Some((sent, total));
    }

    /// An update gave way to something else before it was through.
    pub fn on_stopped(&mut self) {
        self.sending = None;
    }

    pub fn on_done(&mut self, result: Result<(), String>) {
        self.sending = None;
        if let Some((title, saved, thumb)) = self.pending_history.take() {
            if result.is_ok() {
                let now = Local::now();
                self.history.add(
                    title,
                    saved,
                    &thumb,
                    now.timestamp(),
                    now.timestamp_millis() as u64,
                );
            }
        }
        self.status = match result {
            Ok(()) => Status::Sent(Local::now()),
            Err(e) => Status::Error(e),
        };
    }

    // ---- UI ------------------------------------------------------------

    /// The button under the preview.
    fn show_button(&mut self, ui: &mut Ui, ctx: &Context, send: &dyn Fn(Cmd)) {
        let can = match self.mode {
            Mode::Picture => self.picture.is_some(),
            Mode::Draw | Mode::Text => true,
            Mode::Weather => !self.location.trim().is_empty(),
            Mode::Calendar => !self.x.calendar.trim().is_empty(),
            Mode::Mail => !self.x.mail.trim().is_empty(),
        };
        let can = can && !self.busy() && !self.wireless;
        if theme::primary(ui, "Show on keyboard", can).clicked() {
            self.show_on_keyboard(ctx, send);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        let ctx = ui.ctx().clone();
        self.handle_drops(&ctx);
        self.advance_animation(&ctx);
        self.update_preview(&ctx);

        if self.wireless {
            theme::small(ui, WIRELESS_NOTE);
        }
        ui.add_space(12.0);

        let top = ui.cursor().min.y;
        let left_x = ui.cursor().min.x;
        let right = ui
            .horizontal_top(|ui| {
                ui.add_space(left_col(ctx.pixels_per_point()));
                ui.vertical(|ui| self.controls(ui, &ctx)).response
            })
            .inner;
        self.right_height = right.rect.height();
        if let Some(id) = self.resend.take() {
            self.resend_item(&ctx, id, send);
        }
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
        if !matches!(self.mode, Mode::Picture | Mode::Draw) {
            // Also drives the animated swatches in the colour picker.
            if now.duration_since(self.last_phase) >= Duration::from_millis(50) {
                self.phase = (self.phase + 0.012) % 1.0;
                self.last_phase = now;
                self.dirty |= self.animating();
            }
            if self.animating() {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if self.mode == Mode::Picture {
            if let Some(p) = &self.picture {
                if p.len() > 1 {
                    let delay = Duration::from_millis(p.delays[self.frame] as u64 * TICK_MS as u64)
                        .max(Duration::from_millis(40));
                    if now.duration_since(self.frame_at) >= delay {
                        self.frame = (self.frame + 1) % p.len();
                        self.frame_at = now;
                        self.dirty = true;
                    }
                    ctx.request_repaint_after(Duration::from_millis(40));
                }
            }
        }
        if let Some(plan) = self.scroll_plan() {
            let every = Duration::from_millis(widgets::SCROLL_DELAY as u64 * TICK_MS as u64);
            if now.duration_since(self.scroll_at) >= every {
                self.scroll_frame = (self.scroll_frame + 1) % plan.frames;
                self.scroll_at = now;
                self.dirty = true;
            }
            ctx.request_repaint_after(every);
        }
        if let Some(jm) = self.mode.job_mode().filter(|_| self.mode.is_live()) {
            // The preview of local data follows it while the window is drawn.
            let every = jm.interval().min(Duration::from_secs(2));
            if now.duration_since(self.live_at) >= every {
                self.live_at = now;
                self.dirty = true;
            }
            ctx.request_repaint_after(every);
        }
    }

    fn update_preview(&mut self, ctx: &Context) {
        if !self.dirty && self.tex.is_some() {
            return;
        }
        self.dirty = false;
        let rgba = match self.mode {
            Mode::Picture => {
                let i = self.frame;
                self.picture.as_mut().map(|p| p.frame(i).to_vec())
            }
            Mode::Draw => Some(self.draw.current().to_vec()),
            _ => self.render().map(|c| c.rgba),
        };
        let rgba = rgba.unwrap_or_else(|| [0u8, 0, 0, 255].repeat(SCREEN_WIDTH * SCREEN_HEIGHT));
        // The screen is only 135x240, so smooth it up for the preview.
        let img = match image::RgbaImage::from_raw(SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32, rgba)
        {
            Some(small) => {
                let big = image::imageops::resize(
                    &small,
                    SCREEN_WIDTH as u32 * PREVIEW_SUPERSAMPLE,
                    SCREEN_HEIGHT as u32 * PREVIEW_SUPERSAMPLE,
                    image::imageops::FilterType::Lanczos3,
                );
                let size = [big.width() as usize, big.height() as usize];
                ColorImage::from_rgba_unmultiplied(size, big.as_raw())
            }
            None => return,
        };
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
        let ppp = ctx.pixels_per_point();
        let screen = preview_size(ppp);
        let bezel = screen + Vec2Ext::pad(BEZEL_PAD);
        let total_h = bezel.y + 14.0 + self.send_height;
        let room = (self.right_height - total_h).max(0.0);
        let view_top = ui.clip_rect().min.y + 6.0;
        let y = (view_top - col_top).clamp(0.0, room) + col_top;
        let outer = Rect::from_min_size(pos2(x, y), bezel);
        // Start on a whole physical pixel so no source pixel is smeared.
        let snap = |v: f32| (v * ppp).round() / ppp;
        let at = outer.min + vec2(BEZEL_PAD, BEZEL_PAD);
        let inner = Rect::from_min_size(pos2(snap(at.x), snap(at.y)), screen);
        let p = ui.painter();
        p.rect_filled(outer, theme::RADIUS, BEZEL);
        p.rect_filled(inner, 0.0, Color32::BLACK);
        if let Some(t) = &self.tex {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t.id(), inner, uv, Color32::WHITE);
        }
        if self.mode == Mode::Picture && self.picture.is_none() {
            let msg = if self.picture_rx.is_some() {
                "Reading"
            } else {
                "No image"
            };
            p.text(
                inner.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(14.0),
                Color32::from_white_alpha(130),
            );
        }
        let area = Rect::from_min_size(pos2(x, outer.bottom() + 14.0), vec2(bezel.x, 10_000.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
        child.set_width(bezel.x);
        self.show_button(&mut child, ctx, send);
        self.send_section(&mut child);
        if let Some(t) = self.emulated_now {
            child.add_space(8.0);
            theme::small(&mut child, "On the emulated keyboard now");
            let size = vec2(SCREEN_WIDTH as f32, SCREEN_HEIGHT as f32) / ppp;
            child.add(egui::Image::new((t, size)));
            // It changes by itself.
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        let used = child.min_rect();
        self.send_height = used.height();
        ui.expand_to_include_rect(used);
    }

    fn controls(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "What to show");
            let names = MODES.map(Mode::name);
            let at = MODES.iter().position(|m| *m == self.mode);
            let cols = if ui.available_width() > 640.0 { 6 } else { 3 };
            if let Some(i) = theme::list_box(ui, "modes", &names, at, cols) {
                self.choose_mode(ctx, MODES[i]);
            }
        });
        ui.add_space(theme::GAP);
        if self.mode == Mode::Draw {
            if self.draw.section(ui, ctx) {
                self.dirty = true;
            }
            ui.add_space(theme::GAP);
            self.saved_sections(ui, ctx);
            return;
        }
        theme::columns(ui, &[540.0, 290.0], theme::GAP, |ui, i| match i {
            0 => {
                theme::panel(ui, |ui| match self.mode {
                    Mode::Text => self.text_section(ui),
                    Mode::Weather => self.weather_section(ui, ctx),
                    Mode::Picture => self.picture_section(ui, ctx),
                    Mode::Calendar => self.path_section(ui, "Next event", ".ics file", true),
                    Mode::Mail => self.path_section(ui, "Unread mail", "Maildir folder", false),
                    Mode::Draw => {}
                });
                if self.mode != Mode::Picture {
                    ui.add_space(theme::GAP);
                    theme::panel(ui, |ui| self.colours_section(ui));
                }
            }
            _ => self.saved_sections(ui, ctx),
        });
    }

    fn saved_sections(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| self.presets_section(ui, ctx));
        if !self.history.items.is_empty() {
            ui.add_space(theme::GAP);
            theme::panel(ui, |ui| self.history_section(ui, ctx));
        }
    }

    fn path_section(&mut self, ui: &mut Ui, title: &str, hint: &str, calendar: bool) {
        theme::heading(ui, title);
        let field = if calendar {
            &mut self.x.calendar
        } else {
            &mut self.x.mail
        };
        let r = theme::row(ui, "Path", |ui| {
            ui.add(
                theme::field(field)
                    .hint_text(hint)
                    .desired_width(ui.available_width().min(320.0)),
            )
        });
        if r.changed() {
            self.dirty = true;
        }
    }

    fn text_section(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Text");
        let r = theme::row(ui, "Message", |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .margin(egui::Margin::symmetric(7, 5))
                    .desired_rows(3)
                    .desired_width(ui.available_width().min(300.0)),
            )
        });
        if r.changed() {
            self.text = self.text.chars().take(widgets::MAX_TEXT_CHARS).collect();
            self.scroll_frame = 0;
            self.dirty = true;
        }
        let before = self.text_opts;
        let o = &mut self.text_opts;
        theme::row(ui, "Size", |ui| {
            theme::segmented(
                ui,
                &mut o.size,
                &[
                    (TextSize::Auto, "Auto"),
                    (TextSize::Small, "S"),
                    (TextSize::Medium, "M"),
                    (TextSize::Large, "L"),
                    (TextSize::Huge, "XL"),
                ],
            )
        });
        theme::row(ui, "Scroll", |ui| {
            theme::segmented(
                ui,
                &mut o.scroll,
                &[
                    (Scroll::Off, "Off"),
                    (Scroll::Sideways, "Sideways"),
                    (Scroll::Up, "Up"),
                ],
            )
        });
        if o.scroll != Scroll::Sideways {
            theme::row(ui, "Align", |ui| {
                theme::segmented(
                    ui,
                    &mut o.h,
                    &[
                        (HAlign::Left, "Left"),
                        (HAlign::Center, "Center"),
                        (HAlign::Right, "Right"),
                    ],
                )
            });
        }
        if o.scroll != Scroll::Up {
            theme::row(ui, "Position", |ui| {
                theme::segmented(
                    ui,
                    &mut o.v,
                    &[
                        (VAlign::Top, "Top"),
                        (VAlign::Middle, "Middle"),
                        (VAlign::Bottom, "Bottom"),
                    ],
                )
            });
        }
        if self.text_opts != before {
            self.scroll_frame = 0;
            self.dirty = true;
        }
        if self.scroll_plan().is_some_and(|p| p.cut) {
            theme::note(ui, false, "Too long to scroll, the end is left out.");
        }
    }

    fn weather_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::heading(ui, "Weather");
        theme::row(ui, "Place", |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(
                    theme::field(&mut self.location)
                        .hint_text("Town or city")
                        .desired_width((ui.available_width() - 88.0).min(200.0)),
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
            match &self.weather {
                WeatherState::Loading => theme::note(ui, true, "Looking up"),
                WeatherState::Err(e) => theme::note(ui, false, e),
                WeatherState::Ok(d) => theme::note(ui, true, &d.place),
                WeatherState::Idle => {}
            }
        });
        let before = self.unit;
        theme::row(ui, "Unit", |ui| {
            theme::segmented(ui, &mut self.unit, &[(Unit::C, "°C"), (Unit::F, "°F")])
        });
        if self.unit != before {
            self.start_weather(ctx, false);
        }
        let paged = theme::row(ui, "Page", |ui| {
            theme::segmented(
                ui,
                &mut self.page,
                &[
                    (WeatherPage::Now, "Now"),
                    (WeatherPage::Forecast, "Forecast"),
                ],
            )
        });
        if paged {
            self.dirty = true;
        }
        theme::small(ui, "Data from Open-Meteo");
    }

    fn picture_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::heading(ui, "Image or GIF");
        let loading = self.picture_rx.is_some();
        theme::row(ui, "File", |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(
                    theme::field(&mut self.path_input)
                        .hint_text("Path, or drop a file here")
                        .desired_width((ui.available_width() - 88.0).min(240.0)),
                );
                if r.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !self.path_input.trim().is_empty()
                {
                    let path = sources::expand(&self.path_input);
                    self.load_picture(ctx, path);
                }
                if theme::secondary(ui, "Browse", !loading && self.file_rx.is_none()).clicked() {
                    self.pick_file(ctx);
                }
            });
            match &self.picture {
                Some(p) => {
                    let frames = if p.len() > 1 {
                        format!(", {} frames", p.len())
                    } else {
                        String::new()
                    };
                    ui.label(RichText::new(format!("{}{frames}", p.name)).color(TEXT_2));
                    if p.len() > 60 {
                        theme::small(ui, &upload_cost(p.len()));
                    }
                }
                None => {
                    theme::small(ui, &format!("GIFs up to {} frames", picture::MAX_FRAMES));
                }
            }
        });
        self.edit_controls(ui);
    }

    /// Zoom, position, turn and tone for the loaded picture.
    fn edit_controls(&mut self, ui: &mut Ui) {
        let Some(p) = &mut self.picture else { return };
        let mut e = p.edit;
        let pct = |v: f32| format!("{v:+.0}");
        theme::slider(ui, "Zoom", &mut e.zoom, 1.0..=4.0, &|v| format!("{v:.1}x"));
        theme::slider(ui, "Horizontal", &mut e.pan_x, -1.0..=1.0, &|_| {
            String::new()
        });
        theme::slider(ui, "Vertical", &mut e.pan_y, -1.0..=1.0, &|_| String::new());
        let (mut b, mut c) = (e.brightness as f32, e.contrast as f32);
        theme::slider(ui, "Brightness", &mut b, -100.0..=100.0, &pct);
        theme::slider(ui, "Contrast", &mut c, -100.0..=100.0, &pct);
        (e.brightness, e.contrast) = (b.round() as i32, c.round() as i32);
        ui.horizontal(|ui| {
            theme::label_cell(ui, "Rotate");
            if theme::secondary(ui, "Left", true).clicked() {
                e.turns = (e.turns + 3) % 4;
            }
            if theme::secondary(ui, "Right", true).clicked() {
                e.turns = (e.turns + 1) % 4;
            }
            if theme::secondary(ui, "Reset", e != picture::Edit::default()).clicked() {
                e = picture::Edit::default();
            }
        });
        if e != p.edit {
            p.set_edit(e);
            self.dirty = true;
        }
    }

    /// Modes whose animated theme can go to the keyboard as frames.
    fn mode_can_animate(&self) -> bool {
        matches!(self.mode, Mode::Text | Mode::Weather)
    }

    fn colours_section(&mut self, ui: &mut Ui) {
        theme::heading(ui, "Colours");
        for group in Group::ALL {
            theme::row(ui, group.name(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (i, t) in THEMES.iter().enumerate().filter(|(_, t)| t.group == group) {
                        if self.swatch(ui, t, !self.use_custom && i == self.theme) {
                            self.theme = i;
                            self.use_custom = false;
                            self.picking = None;
                            self.dirty = true;
                        }
                    }
                });
            });
        }
        let own = Theme {
            id: "custom",
            name: "Custom",
            group: Group::Classic,
            colors: self.custom,
            animate: None,
        };
        theme::row(ui, "Custom", |ui| {
            if self.swatch(ui, &own, self.use_custom) && !self.use_custom {
                // Start from the colours picked so far.
                let phase = if self.animating() { self.phase } else { 0.0 };
                self.custom = colors_at(self.theme(), false, phase);
                self.use_custom = true;
                self.dirty = true;
            }
            if !self.use_custom {
                return;
            }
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
                if self.picking == Some(i) {
                    self.picker(ui, i);
                }
            }
        });
        theme::row(ui, "Options", |ui| {
            if theme::check(ui, &mut self.inverted, "Swap background and text").changed() {
                self.dirty = true;
            }
            if self.mode_can_animate()
                && self.animated()
                && theme::check(ui, &mut self.animate_send, "Send as animation").changed()
            {
                self.dirty = true;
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
        let mut c = *self.custom_slot(i);
        let mut st = PickerState {
            hex: std::mem::take(&mut self.hex),
            hsv: self.hsv,
        };
        let (changed, done) = colour_picker::picker(ui, &mut st, &mut c);
        self.hex = st.hex;
        self.hsv = st.hsv;
        if changed {
            *self.custom_slot(i) = c;
            self.dirty = true;
        }
        if done {
            self.picking = None;
        }
    }

    /// One colour choice: "12:34" in the theme's colours, with its name.
    fn swatch(&self, ui: &mut Ui, t: &Theme, selected: bool) -> bool {
        let (rect, r) = ui.allocate_exact_size(vec2(64.0, 56.0), Sense::click());
        let col = t.animate.map_or(t.colors, |f| f(self.phase));
        let col = if self.inverted {
            themes::invert(col)
        } else {
            col
        };
        let c32 = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
        let tile = Rect::from_min_size(rect.min, vec2(rect.width(), 36.0));
        let p = ui.painter();
        p.rect_filled(tile, 5.0, c32(col.bg));
        p.text(
            tile.center() - vec2(0.0, 3.0),
            Align2::CENTER_CENTER,
            "12:34",
            FontId::monospace(14.0),
            c32(col.fg),
        );
        p.rect_filled(
            Rect::from_center_size(tile.center() + vec2(0.0, 10.0), vec2(24.0, 2.0)),
            0.0,
            c32(col.accent),
        );
        let (w, c) = if selected {
            (2.0_f32, TEXT)
        } else if r.hovered() {
            (1.0_f32, TEXT)
        } else {
            (1.0_f32, LINE_STRONG)
        };
        p.rect_stroke(tile, 5.0, Stroke::new(w, c), StrokeKind::Outside);
        let name = Rect::from_min_max(pos2(rect.left(), tile.bottom() + 2.0), rect.max);
        theme::text_in(
            p,
            name,
            t.name,
            FontId::proportional(12.0),
            if selected { TEXT } else { TEXT_2 },
        );
        if self.animated() || t.animate.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        r.clicked()
    }

    /// Under the preview: updating by itself, and how sending went.
    fn send_section(&mut self, ui: &mut Ui) {
        if let Some(every) = self.mode.job_mode().map(JobMode::interval) {
            let job = self.current_job();
            let running = job.is_some() && job == self.keeping;
            if !running
                && theme::secondary(
                    ui,
                    "Keep updated",
                    job.is_some() && !self.busy() && !self.wireless,
                )
                .clicked()
            {
                self.keeping = job;
                self.status = Status::None;
                if let Some(c) = self.render() {
                    self.pending_history = Some((self.title(), self.saved(), c.rgba));
                }
            }
            if running {
                let every = match every.as_secs() {
                    1 => "second".to_owned(),
                    60 => "minute".to_owned(),
                    s if s < 60 => format!("{s} seconds"),
                    s => format!("{} minutes", s / 60),
                };
                theme::small(ui, &format!("Updates every {every}, also when closed."));
            }
        }
        if self.keeping.is_some() && theme::secondary(ui, "Stop updating", true).clicked() {
            self.keeping = None;
        }
        if let Some((sent, total)) = self.sending {
            let pct = (sent * 100)
                .checked_div(total)
                .map_or(String::new(), |p| format!(" {p}%"));
            theme::note(ui, true, &format!("Sending{pct}"));
        } else if self.push_after_weather {
            theme::note(ui, true, "Getting the weather");
        } else if self.picture_rx.is_some() {
            theme::note(ui, true, "Reading the picture");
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

struct Vec2Ext;
impl Vec2Ext {
    fn pad(p: f32) -> egui::Vec2 {
        vec2(2.0 * p, 2.0 * p)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn upload_cost_line_names_frames_and_size() {
        assert!(upload_cost(141).starts_with("141 frames, about 9.1 MB."));
    }

    use super::*;

    fn job() -> Job {
        Job {
            mode: JobMode::Weather,
            theme: THEMES[1].id,
            custom: None,
            inverted: true,
            location: String::new(),
            unit: Unit::C,
            page: WeatherPage::Forecast,
            x: Extra::default(),
            animate: true,
        }
    }

    #[test]
    fn each_keyboard_has_its_own_keep_updated() {
        let mut t = ScreenTab::new();
        t.keeping = Some(job());
        t.use_emulated(true);
        assert_eq!(t.keeping, None, "the emulated one starts with none");
        assert_eq!(t.real_job(), Some(job()));
        t.use_emulated(true);
        let mut other = job();
        other.inverted = false;
        t.keeping = Some(other);
        t.use_emulated(false);
        assert_eq!(t.keeping, Some(job()));
        assert_eq!(t.real_job(), Some(job()));
    }

    #[test]
    fn job_round_trips() {
        let j = job();
        assert_eq!(Job::from_json(&j.to_json()), Some(j));
    }

    #[test]
    fn widget_jobs_round_trip() {
        for mode in JobMode::ALL {
            let j = Job {
                mode,
                x: Extra {
                    calendar: "~/cal.ics".into(),
                    mail: "~/Mail".into(),
                },
                ..job()
            };
            assert_eq!(Job::from_json(&j.to_json()), Some(j));
        }
        // A removed or unknown mode is not a job.
        for id in ["nope", "clock", "workspace", "timer", "price"] {
            let old = format!(r#"{{"mode":"{id}","theme":"{}"}}"#, THEMES[0].id);
            assert_eq!(Job::from_json(&old), None);
        }
    }

    #[test]
    fn saved_clock_settings_still_restore_their_colours() {
        let old = format!(
            r##"{{"mode":"clock","theme":"{}","custom":"#000000,#ffffff,#ff0000","inverted":true,"location":"","unit":"C","hour12":true,"face":"analogue","font":"sans"}}"##,
            THEMES[0].id
        );
        let j = Job::from_saved_settings(&old).unwrap();
        assert_eq!(j.x, Extra::default());
        assert!(j.inverted);
    }

    #[test]
    fn modes_have_unique_ids_and_intervals() {
        let mut ids: Vec<_> = JobMode::ALL.iter().map(|m| m.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), JobMode::ALL.len());
        for m in JobMode::ALL {
            assert_eq!(m.mode().job_mode(), Some(m));
            assert!(m.interval() >= Duration::from_secs(1));
            assert_eq!(Mode::from_id(m.id()).map(|x| x.id()), Some(m.id()));
        }
    }

    #[test]
    fn live_modes_render_without_their_sources() {
        // Whatever this machine has, every local screen draws something.
        let mut live = Live::new();
        for mode in JobMode::ALL {
            let j = Job { mode, ..job() };
            if is_remote(&j) {
                assert!(job_frames(&mut live, &j, None).is_none());
            } else {
                let f = job_frames(&mut live, &j, None).unwrap();
                assert_eq!(f.rgba.len(), raster::W * raster::H * 4);
                assert_eq!(f.delays, [0]);
            }
        }
    }

    #[test]
    fn settings_survive_a_restart() {
        let ctx = Context::default();
        let dir = std::env::temp_dir().join(format!("nd75-tab-{}", std::process::id()));
        let mut a = ScreenTab::with_dir(dir.clone());
        a.mode = Mode::Calendar;
        a.theme = 5;
        a.inverted = true;
        a.use_custom = true;
        a.custom = themes::Colors {
            bg: [1, 2, 3],
            fg: [4, 5, 6],
            accent: [7, 8, 9],
        };
        a.text = "HI THERE".into();
        a.page = WeatherPage::Forecast;
        a.unit = Unit::F;
        a.x.calendar = "~/c.ics".into();
        let json = a.settings_json();
        let mut b = ScreenTab::with_dir(dir.clone());
        b.restore(&ctx, &json);
        assert!(b.mode == Mode::Calendar);
        assert_eq!((b.theme, b.inverted, b.use_custom), (5, true, true));
        assert_eq!(b.custom, a.custom);
        assert_eq!(b.text, "HI THERE");
        assert_eq!((b.page, b.unit), (WeatherPage::Forecast, Unit::F));
        assert_eq!(b.x, a.x);
        assert_eq!(b.settings_json(), json);
        // Text and picture modes come back too; junk changes nothing.
        for m in [Mode::Text, Mode::Picture, Mode::Weather, Mode::Mail] {
            a.mode = m;
            b.restore(&ctx, &a.settings_json());
            assert!(b.mode == m);
        }
        b.restore(&ctx, "not json");
        assert!(b.mode == Mode::Mail);
    }

    #[test]
    fn sends_are_filed_and_can_be_sent_again() {
        let ctx = Context::default();
        let dir = std::env::temp_dir().join(format!("nd75-tab-hist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut a = ScreenTab::with_dir(dir.clone());
        let sent = std::cell::RefCell::new(0);
        let send = |c: Cmd| {
            if matches!(c, Cmd::Upload { .. }) {
                *sent.borrow_mut() += 1;
            }
        };
        a.mode = Mode::Text;
        a.text = "HELLO".into();
        a.push_widget(&send);
        // Nothing is filed until the keyboard has it.
        assert!(a.history.items.is_empty());
        a.on_done(Err("busy".into()));
        assert!(a.history.items.is_empty());
        a.push_widget(&send);
        a.on_done(Ok(()));
        a.mode = Mode::Text;
        a.text = "OTHER".into();
        a.push_widget(&send);
        a.on_done(Ok(()));
        assert_eq!(a.history.items.len(), 2);
        assert_eq!(a.history.items[1].title, "HELLO");
        assert_eq!(*sent.borrow(), 3);
        // Sending the first again restores its settings and uploads.
        let id = a.history.items[1].id;
        a.resend_item(&ctx, id, &send);
        assert!(a.mode == Mode::Text);
        assert_eq!(a.text, "HELLO");
        assert_eq!(*sent.borrow(), 4);
        // A fresh start sees the same history.
        let b = ScreenTab::with_dir(dir.clone());
        assert_eq!(b.history.items.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_fill_the_controls() {
        let ctx = Context::default();
        let dir = std::env::temp_dir().join(format!("nd75-tab-pre-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut a = ScreenTab::with_dir(dir.clone());
        a.mode = Mode::Calendar;
        a.theme = 4;
        a.x.calendar = "~/c.ics".into();
        let saved = a.saved();
        a.presets.put("Focus", saved);
        a.mode = Mode::Text;
        a.theme = 0;
        a.x.calendar.clear();
        let preset = a.presets.saved("Focus").unwrap();
        a.apply_saved(&ctx, &preset, false);
        assert!(a.mode == Mode::Calendar);
        assert_eq!((a.theme, a.x.calendar.as_str()), (4, "~/c.ics"));
        let b = ScreenTab::with_dir(dir.clone());
        assert_eq!(b.presets.items[0].name, "Focus");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tab(tag: &str) -> (ScreenTab, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nd75-tab-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (ScreenTab::with_dir(dir.clone()), dir)
    }

    /// Read files in the background until nothing is being read.
    fn read_files(t: &mut ScreenTab, ctx: &Context, send: &dyn Fn(Cmd)) {
        while t.picture_rx.is_some() {
            std::thread::sleep(Duration::from_millis(5));
            t.poll(ctx, send);
        }
    }

    fn png(path: &std::path::Path) {
        image::RgbaImage::from_pixel(20, 20, image::Rgba([9, 99, 199, 255]))
            .save(path)
            .unwrap();
    }

    #[test]
    fn a_missing_picture_does_not_send_the_next_one() {
        let ctx = Context::default();
        let (mut t, dir) = tab("gone");
        let sent = std::cell::Cell::new(0);
        let send = |c: Cmd| {
            if matches!(c, Cmd::Upload { .. }) {
                sent.set(sent.get() + 1);
            }
        };
        let mut s = t.saved();
        s.picture = Some(PictureRef {
            path: dir.join("gone.png").to_string_lossy().into_owned(),
            name: "old name".into(),
            edit: picture::Edit {
                turns: 1,
                ..Default::default()
            },
            data: None,
        });
        t.apply_saved(&ctx, &s, true);
        read_files(&mut t, &ctx, &send);
        assert!(matches!(t.status, Status::Error(_)));
        png(&dir.join("other.png"));
        t.load_picture(&ctx, dir.join("other.png"));
        read_files(&mut t, &ctx, &send);
        let p = t.picture.as_ref().unwrap();
        assert_eq!(
            (p.name.as_str(), p.edit.turns, sent.get()),
            ("other.png", 0, 0)
        );
        // Leaving for another screen while a picture is read sends nothing.
        let again = t.saved();
        t.apply_saved(&ctx, &again, true);
        t.choose_mode(&ctx, Mode::Text);
        read_files(&mut t, &ctx, &send);
        assert_eq!(sent.get(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sending_a_picture_again_ends_keep_updated() {
        let ctx = Context::default();
        let (mut t, dir) = tab("keep-pic");
        let cmds = std::cell::RefCell::new(Vec::new());
        let send = |c: Cmd| {
            cmds.borrow_mut().push(match c {
                Cmd::Keep(None) => "stop",
                Cmd::Keep(Some(_)) => "keep",
                Cmd::Upload { .. } => "upload",
                _ => "other",
            })
        };
        png(&dir.join("p.png"));
        t.mode = Mode::Picture;
        t.load_picture(&ctx, dir.join("p.png"));
        read_files(&mut t, &ctx, &send);
        t.push_picture(&send);
        t.on_done(Ok(()));
        t.mode = Mode::Mail;
        t.x.mail = dir.to_string_lossy().into_owned();
        t.keeping = t.current_job();
        t.tick(&ctx, &send);
        cmds.borrow_mut().clear();
        t.resend_item(&ctx, t.history.items[0].id, &send);
        read_files(&mut t, &ctx, &send);
        t.tick(&ctx, &send);
        assert!(t.keeping.is_none());
        assert_eq!(*cmds.borrow(), ["stop", "upload"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn weather(temp: i32) -> WeatherData {
        WeatherData {
            temp,
            feels_like: temp,
            high: temp,
            low: temp,
            code: 0,
            place: "Somewhere".into(),
            wind: None,
            wind_unit: "KM/H",
            rain: None,
            days: Vec::new(),
        }
    }

    fn place(query: &str) -> Place {
        Place {
            query: query.into(),
            lat: 0.0,
            lng: 0.0,
            label: query.into(),
        }
    }

    #[test]
    fn only_the_place_that_is_typed_is_sent() {
        let ctx = Context::default();
        let (mut t, dir) = tab("city");
        let sent = std::cell::Cell::new(0);
        let send = |c: Cmd| {
            if matches!(c, Cmd::Upload { .. }) {
                sent.set(sent.get() + 1);
            }
        };
        t.mode = Mode::Weather;
        t.location = "Berlin".into();
        t.on_weather(&ctx, Ok((weather(3), place("Berlin"))), &send);
        assert_eq!(t.current_job().unwrap().location, "Berlin");
        // Typed but not looked up yet.
        t.location = "Berln".into();
        assert!(t.current_job().is_none());
        t.on_weather(&ctx, Err("Couldn't find it".into()), &send);
        assert!(t.current_job().is_none());
        assert_eq!(t.job_for(JobMode::Weather).location, "");
        // The same place failing for a while is still that place.
        t.location = "Berlin".into();
        t.place = Some(place("Berlin"));
        t.on_weather(&ctx, Err("Couldn't reach it".into()), &send);
        assert!(t.current_job().is_some());
        // Show pressed for a new place while the old one is still coming.
        t.location = "Oslo".into();
        (t.weather_busy, t.refetch_weather, t.push_after_weather) = (true, true, true);
        t.on_weather(&ctx, Ok((weather(3), place("Berlin"))), &send);
        assert_eq!(sent.get(), 0);
        assert!(t.push_after_weather && t.weather_busy);
        t.on_weather(&ctx, Ok((weather(-2), place("Oslo"))), &send);
        assert_eq!(sent.get(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preset_brings_its_own_colours() {
        let ctx = Context::default();
        let (mut t, dir) = tab("own-colours");
        t.theme = 2;
        t.presets.put("Theme", t.saved());
        t.use_custom = true;
        t.custom.bg = [1, 2, 3];
        t.presets.put("Mine", t.saved());
        let theme = t.presets.saved("Theme").unwrap();
        t.x.calendar = "kept.ics".into();
        t.apply_saved(&ctx, &theme, false);
        assert!(!t.use_custom);
        assert_eq!((t.theme, t.x.calendar.as_str()), (2, "kept.ics"));
        t.custom.bg = [0; 3];
        t.apply_saved(&ctx, &t.presets.saved("Mine").unwrap(), false);
        assert!(t.use_custom);
        assert_eq!(t.custom.bg, [1, 2, 3]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_preview_of_a_still_theme_is_what_is_sent() {
        let (mut t, dir) = tab("still");
        t.theme = animated_theme();
        t.phase = 0.4;
        let shown = t.render().unwrap().rgba;
        assert_eq!(shown, t.frames().unwrap().0.rgba);
        t.phase = 0.7;
        assert_eq!(t.render().unwrap().rgba, shown);
        // The weather that "Keep updated" draws has the same colours.
        assert_eq!(t.colors(), t.job_for(JobMode::Weather).colors());
        t.animate_send = true;
        assert_ne!(t.render().unwrap().rgba, shown);
        let _ = std::fs::remove_dir_all(&dir);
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
            r##"{{"mode":"weather","theme":"{}","custom":null,"inverted":false,"location":"","unit":"C"}}"##,
            THEMES[0].id
        );
        let j = Job::from_json(&old).expect("old format");
        assert_eq!(j.page, WeatherPage::Now);
        assert_eq!(j.mode, JobMode::Weather);
    }

    const _: () = assert!(ANIM_FRAMES <= 60);

    fn animated_theme() -> usize {
        THEMES.iter().position(|t| t.animate.is_some()).unwrap()
    }

    #[test]
    fn text_options_survive_a_restart_and_reach_presets() {
        let ctx = Context::default();
        let dir = std::env::temp_dir().join(format!("nd75-tab-text-{}", std::process::id()));
        let mut a = ScreenTab::with_dir(dir.clone());
        a.mode = Mode::Text;
        a.text = "ONE\nTWO".into();
        a.text_opts = TextOpts {
            size: TextSize::Large,
            h: HAlign::Right,
            v: VAlign::Bottom,
            scroll: Scroll::Up,
        };
        a.animate_send = true;
        let saved = a.saved();
        let mut b = ScreenTab::with_dir(dir);
        b.restore(&ctx, &saved.settings);
        assert_eq!(b.text, "ONE\nTWO");
        assert_eq!(b.text_opts, a.text_opts);
        assert!(b.animate_send);
        // Old saved settings without the new keys give the defaults.
        b.restore(
            &ctx,
            &format!(r#"{{"mode":"clock","theme":"{}"}}"#, THEMES[0].id),
        );
        assert_eq!(b.text_opts, TextOpts::default());
        assert!(!b.animate_send);
    }

    #[test]
    fn scrolling_text_goes_out_as_frames() {
        let mut a = ScreenTab::with_dir(std::env::temp_dir().join("nd75-tab-scroll"));
        a.mode = Mode::Text;
        a.text = "HELLO WORLD".into();
        a.text_opts.scroll = Scroll::Sideways;
        let (f, thumb) = a.frames().unwrap();
        let n = f.delays.len();
        assert!((2..=60).contains(&n));
        assert_eq!(f.rgba.len(), n * W_BYTES);
        assert!(f.delays.iter().all(|d| *d == widgets::SCROLL_DELAY));
        assert!(thumb < n);
        a.text_opts.scroll = Scroll::Off;
        let (f, _) = a.frames().unwrap();
        assert_eq!(f.delays, [0]);
    }

    #[test]
    fn animated_theme_is_sent_only_when_asked() {
        let mut a = ScreenTab::with_dir(std::env::temp_dir().join("nd75-tab-anim"));
        a.theme = animated_theme();
        {
            a.mode = Mode::Text;
            a.animate_send = false;
            assert_eq!(a.frames().unwrap().0.delays, [0]);
            a.animate_send = true;
            let (f, _) = a.frames().unwrap();
            assert_eq!(f.delays.len(), ANIM_FRAMES);
            assert_eq!(f.rgba.len(), ANIM_FRAMES * W_BYTES);
            // The colours change over the frames.
            assert_ne!(f.rgba[..W_BYTES], f.rgba[W_BYTES * 20..W_BYTES * 21]);
        }
        // Your own colours don't animate; a flat theme neither.
        a.use_custom = true;
        assert_eq!(a.frames().unwrap().0.delays, [0]);
        a.use_custom = false;
        a.theme = 0;
        assert_eq!(a.frames().unwrap().0.delays, [0]);
        // Modes with local data stay single pictures.
        a.theme = animated_theme();
        a.mode = Mode::Mail;
        assert_eq!(a.frames().unwrap().0.delays, [0]);
    }
}
