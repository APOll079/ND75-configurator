//! Screen tab. Port of `ScreenView.tsx`: pick what the keyboard's small
//! screen shows (clock, text, weather or a picture), preview it, and send it
//! only when asked.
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
use crate::theme::{self, LINE_STRONG, MUTED, TEXT, TEXT_2};
use crate::worker::Cmd;
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, Context, CornerRadius, FontId, Layout,
    Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
};
pub use live::{fetch_remote, is_remote, job_frames, Frames, Live, Remote};
use live::{ANIM_DELAY, ANIM_FRAMES};
use nd75_protocol::tft::{rgba_to_rgb565, SCREEN_HEIGHT, SCREEN_WIDTH};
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
use widgets::{
    ClockFace, ClockFont, ClockOpts, Scroll, TextOpts, TextSize, WeatherPage, WeatherView,
};

const PREVIEW_SCALE: f32 = 1.6;
const BEZEL: Color32 = Color32::from_rgb(0x1c, 0x1b, 0x19);
const BEZEL_PAD: f32 = 12.0;
const LEFT_COL: f32 = 216.0 + 2.0 * BEZEL_PAD + 28.0;
const W_BYTES: usize = SCREEN_WIDTH * SCREEN_HEIGHT * 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Clock,
    Text,
    Weather,
    Picture,
    Load,
    Temps,
    Network,
    Workspace,
    Playing,
    Timer,
    Calendar,
    Mail,
    Price,
}

/// The mode groups, as laid out in "What to show".
const MODE_GROUPS: [(&str, &[Mode]); 3] = [
    (
        "Basic",
        &[Mode::Clock, Mode::Text, Mode::Weather, Mode::Picture],
    ),
    (
        "System",
        &[Mode::Load, Mode::Temps, Mode::Network, Mode::Workspace],
    ),
    (
        "Other",
        &[
            Mode::Playing,
            Mode::Timer,
            Mode::Calendar,
            Mode::Mail,
            Mode::Price,
        ],
    ),
];

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Clock => "Clock",
            Mode::Text => "Text",
            Mode::Weather => "Weather",
            Mode::Picture => "Image or GIF",
            Mode::Load => "CPU, RAM, GPU",
            Mode::Temps => "Temperatures",
            Mode::Network => "Network",
            Mode::Workspace => "Workspace",
            Mode::Playing => "Now playing",
            Mode::Timer => "Timer",
            Mode::Calendar => "Next event",
            Mode::Mail => "Unread mail",
            Mode::Price => "Crypto price",
        }
    }

    /// The job that keeps this mode up to date, if there is one.
    fn job_mode(self) -> Option<JobMode> {
        Some(match self {
            Mode::Clock => JobMode::Clock,
            Mode::Weather => JobMode::Weather,
            Mode::Load => JobMode::Load,
            Mode::Temps => JobMode::Temps,
            Mode::Network => JobMode::Network,
            Mode::Workspace => JobMode::Workspace,
            Mode::Playing => JobMode::Playing,
            Mode::Timer => JobMode::Timer,
            Mode::Calendar => JobMode::Calendar,
            Mode::Mail => JobMode::Mail,
            Mode::Price => JobMode::Price,
            Mode::Text | Mode::Picture => return None,
        })
    }

    /// Modes drawn from local data that changes by itself.
    fn is_live(self) -> bool {
        !matches!(
            self,
            Mode::Clock | Mode::Text | Mode::Weather | Mode::Picture | Mode::Price
        )
    }

    fn id(self) -> &'static str {
        match self.job_mode() {
            Some(j) => j.id(),
            None if self == Mode::Text => "text",
            None => "picture",
        }
    }

    fn from_id(id: &str) -> Option<Mode> {
        MODE_GROUPS
            .iter()
            .flat_map(|(_, m)| m.iter())
            .copied()
            .find(|m| m.id() == id)
    }
}

enum WeatherState {
    Idle,
    Loading,
    Ok(WeatherData),
    Err(String),
}

enum PriceState {
    Idle,
    Loading,
    Ok(sources::Price),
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
    Load,
    Temps,
    Network,
    Workspace,
    Playing,
    Timer,
    Calendar,
    Mail,
    Price,
}

impl JobMode {
    const ALL: [JobMode; 11] = [
        JobMode::Clock,
        JobMode::Weather,
        JobMode::Load,
        JobMode::Temps,
        JobMode::Network,
        JobMode::Workspace,
        JobMode::Playing,
        JobMode::Timer,
        JobMode::Calendar,
        JobMode::Mail,
        JobMode::Price,
    ];

    fn id(self) -> &'static str {
        match self {
            JobMode::Clock => "clock",
            JobMode::Weather => "weather",
            JobMode::Load => "load",
            JobMode::Temps => "temps",
            JobMode::Network => "network",
            JobMode::Workspace => "workspace",
            JobMode::Playing => "playing",
            JobMode::Timer => "timer",
            JobMode::Calendar => "calendar",
            JobMode::Mail => "mail",
            JobMode::Price => "price",
        }
    }

    fn mode(self) -> Mode {
        match self {
            JobMode::Clock => Mode::Clock,
            JobMode::Weather => Mode::Weather,
            JobMode::Load => Mode::Load,
            JobMode::Temps => Mode::Temps,
            JobMode::Network => Mode::Network,
            JobMode::Workspace => Mode::Workspace,
            JobMode::Playing => Mode::Playing,
            JobMode::Timer => Mode::Timer,
            JobMode::Calendar => Mode::Calendar,
            JobMode::Mail => Mode::Mail,
            JobMode::Price => Mode::Price,
        }
    }

    /// Time between refreshes while the screen is kept up to date.
    pub fn interval(self) -> Duration {
        Duration::from_secs(match self {
            JobMode::Clock | JobMode::Calendar | JobMode::Mail => 60,
            JobMode::Weather => 15 * 60,
            JobMode::Price => 5 * 60,
            JobMode::Load | JobMode::Network | JobMode::Playing => 5,
            JobMode::Temps => 10,
            JobMode::Workspace => 3,
            JobMode::Timer => 1,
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
            JobMode::Clock => "Updating the clock on the keyboard",
            JobMode::Weather => "Updating the weather on the keyboard",
            JobMode::Load => "Updating the system load on the keyboard",
            JobMode::Temps => "Updating the temperatures on the keyboard",
            JobMode::Network => "Updating the network speed on the keyboard",
            JobMode::Workspace => "Updating the workspace on the keyboard",
            JobMode::Playing => "Updating what's playing on the keyboard",
            JobMode::Timer => "Updating the timer on the keyboard",
            JobMode::Calendar => "Updating the next event on the keyboard",
            JobMode::Mail => "Updating the unread mail on the keyboard",
            JobMode::Price => "Updating the price on the keyboard",
        }
    }
}

/// Settings of the newer widgets, kept in the job so the background helper
/// can draw them too.
#[derive(Clone, Debug, PartialEq)]
struct Extra {
    calendar: String,
    mail: String,
    coin: String,
    currency: String,
    timer_kind: info::TimerKind,
    timer_minutes: u32,
    /// When the timer was started, unix seconds.
    timer_started: Option<i64>,
}

impl Default for Extra {
    fn default() -> Self {
        Self {
            calendar: String::new(),
            mail: String::new(),
            coin: "bitcoin".into(),
            currency: "USD".into(),
            timer_kind: info::TimerKind::Countdown,
            timer_minutes: 25,
            timer_started: None,
        }
    }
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
    x: Extra,
    /// Send an animated theme as frames (clock, weather and price only).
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
            "hour12": self.clock.hour12,
            "face": match self.clock.face { ClockFace::Digital => "digital", ClockFace::Analogue => "analogue" },
            "font": match self.clock.font {
                ClockFont::Mono => "mono",
                ClockFont::Sans => "sans",
                ClockFont::SansBold => "sansbold",
            },
            "calendar": self.x.calendar,
            "mail": self.x.mail,
            "coin": self.x.coin,
            "currency": self.x.currency,
            "timer_kind": match self.x.timer_kind { info::TimerKind::Countdown => "timer", info::TimerKind::Pomodoro => "pomodoro" },
            "timer_minutes": self.x.timer_minutes,
            "timer_started": self.x.timer_started,
            "animate": self.animate,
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
            mode: *JobMode::ALL
                .iter()
                .find(|m| Some(m.id()) == v["mode"].as_str())?,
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
            x: {
                let d = Extra::default();
                let text = |k: &str, dflt: String| v[k].as_str().map_or(dflt, str::to_owned);
                Extra {
                    calendar: text("calendar", d.calendar),
                    mail: text("mail", d.mail),
                    coin: text("coin", d.coin),
                    currency: text("currency", d.currency),
                    timer_kind: if v["timer_kind"].as_str() == Some("pomodoro") {
                        info::TimerKind::Pomodoro
                    } else {
                        info::TimerKind::Countdown
                    },
                    timer_minutes: v["timer_minutes"]
                        .as_u64()
                        .map_or(d.timer_minutes, |m| m.clamp(1, 600) as u32),
                    timer_started: v["timer_started"].as_i64(),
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
        match self.mode {
            // Just after the next minute starts.
            JobMode::Clock => Duration::from_secs(61 - Local::now().second().min(59) as u64),
            m => m.interval(),
        }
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
                JobMode::Price => {
                    self.x.coin == other.x.coin && self.x.currency == other.x.currency
                }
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

pub struct ScreenTab {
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

    x: Extra,
    price: PriceState,
    price_rx: Option<Receiver<Result<sources::Price, String>>>,
    push_after_price: bool,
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
        Self::with_dir(store::data_dir())
    }

    /// With history and presets kept in `dir`.
    fn with_dir(dir: PathBuf) -> Self {
        Self {
            history: History::load(dir.join("history")),
            presets: Presets::load(dir.join("presets.json")),
            thumbs: HashMap::new(),
            pending_history: None,
            resend: None,
            preset_name: String::new(),
            mode: Mode::Clock,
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
            x: Extra::default(),
            price: PriceState::Idle,
            price_rx: None,
            push_after_price: false,
            live: Live::new(),
            live_at: Instant::now(),
            picture: None,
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
            x: self.x.clone(),
            animate: self.animate_send
                && matches!(mode, JobMode::Clock | JobMode::Weather | JobMode::Price),
        }
    }

    /// The current settings as a job, when there is enough to run one.
    fn current_job(&self) -> Option<Job> {
        let mode = self.mode.job_mode()?;
        let filled = |s: &str| !s.trim().is_empty();
        let ready = match mode {
            JobMode::Weather => self.place.is_some(),
            JobMode::Timer => self.x.timer_started.is_some(),
            JobMode::Calendar => filled(&self.x.calendar),
            JobMode::Mail => filled(&self.x.mail),
            JobMode::Price => filled(&self.x.coin),
            _ => true,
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
        if let Some(c) = job.custom {
            self.custom = c;
            self.use_custom = true;
        }
        self.location = job.location.clone();
        self.unit = job.unit;
        self.clock = job.clock;
        self.page = job.page;
        self.x = job.x.clone();
        self.animate_send = job.animate;
        self.dirty = true;
    }

    /// Fetch what the chosen mode needs from the network.
    fn start_fetch(&mut self, ctx: &Context) {
        match self.mode {
            Mode::Weather => self.start_weather(ctx, false),
            Mode::Price => self.start_price(ctx, false),
            _ => {}
        }
    }

    /// Carry on where the background helper was, with "Keep it up to date" on.
    pub fn resume(&mut self, ctx: &Context, job: &Job) {
        self.apply(job);
        self.mode = job.mode.mode();
        self.keeping = Some(job.clone());
        self.start_fetch(ctx);
    }

    /// Everything chosen on this tab, as text for the app's storage.
    pub fn settings_json(&self) -> String {
        let job = Job {
            location: self.location.clone(),
            clock: self.clock,
            page: self.page,
            ..self.job_for(JobMode::Clock)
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
        let Some(job) = Job::from_json(json) else {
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
        self.animate_send
            && self.animated()
            && matches!(
                self.mode,
                Mode::Clock | Mode::Text | Mode::Weather | Mode::Price
            )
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
            Mode::Price => match &self.price {
                PriceState::Ok(p) => info::render_price(p, c),
                PriceState::Err(e) => info::message(c, "PRICE", e),
                _ => info::message(c, "PRICE", "Loading"),
            },
            Mode::Picture => return None,
            m => {
                let job = self.job_for(m.job_mode()?);
                self.live.render(&job, c, false)?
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
        self.live = Live::new();
        match mode {
            Mode::Weather => self.start_weather(ctx, false),
            Mode::Price => self.start_price(ctx, false),
            _ => {}
        }
    }

    // ---- price ---------------------------------------------------------

    fn start_price(&mut self, ctx: &Context, push_after: bool) {
        self.push_after_price |= push_after;
        let coin = self.x.coin.trim().to_owned();
        if coin.is_empty() {
            self.push_after_price = false;
            return;
        }
        if !matches!(self.price, PriceState::Ok(_)) {
            self.price = PriceState::Loading;
        }
        let (tx, rx) = channel();
        self.price_rx = Some(rx);
        let (currency, ctx) = (self.x.currency.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(sources::fetch_price(&coin, &currency));
            ctx.request_repaint();
        });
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
        if let Some(rx) = &self.price_rx {
            if let Ok(res) = rx.try_recv() {
                self.price_rx = None;
                self.dirty = true;
                let push = std::mem::take(&mut self.push_after_price);
                match res {
                    Ok(p) => {
                        self.price = PriceState::Ok(p);
                        if push && self.mode == Mode::Price {
                            self.push_widget(send);
                        }
                    }
                    Err(e) => {
                        self.price = PriceState::Err(e.clone());
                        if push {
                            self.status = Status::Error(e);
                        }
                    }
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
                    Ok(mut p) => {
                        if let Some(e) = self.pending_edit.take() {
                            p.set_edit(e);
                        }
                        if let Some(n) = self.pending_name.take() {
                            p.name = n;
                        }
                        self.picture = Some(p);
                        self.status = Status::None;
                        if std::mem::take(&mut self.push_after_picture) {
                            self.push_picture(send);
                        }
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

    // ---- history and presets -------------------------------------------

    /// A short name for what is shown, for the history.
    fn title(&self) -> String {
        let detail = match self.mode {
            Mode::Text => self.text.lines().next().unwrap_or("").to_owned(),
            Mode::Weather => self.location.trim().to_owned(),
            Mode::Price => self.x.coin.trim().to_owned(),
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
    fn saved(&self, preset: bool) -> Saved {
        let mut v: serde_json::Value =
            serde_json::from_str(&self.settings_json()).unwrap_or_default();
        if preset {
            v["timer_started"] = serde_json::Value::Null;
        }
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
                }),
        }
    }

    /// Put saved settings back in the controls; a picture loads in the background.
    fn apply_saved(&mut self, ctx: &Context, saved: &Saved, push: bool) {
        self.restore(ctx, &saved.settings);
        self.live = Live::new();
        self.status = Status::None;
        if let Some(p) = &saved.picture {
            self.mode = Mode::Picture;
            self.pending_edit = Some(p.edit);
            self.pending_name = Some(p.name.clone());
            self.push_after_picture = push;
            let path = self.history.resolve(p);
            self.load_picture(ctx, path);
        }
    }

    fn resend_item(&mut self, ctx: &Context, id: u64, send: &dyn Fn(Cmd)) {
        let Some(item) = self.history.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        self.apply_saved(ctx, &item.saved, true);
        // A timer counts from now, not from when it was first sent.
        if self.x.timer_started.is_some() {
            self.x.timer_started = Some(live::now_unix());
        }
        if item.saved.picture.is_none() {
            self.show_on_keyboard(ctx, send);
        }
    }

    fn presets_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Presets");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.preset_name)
                        .hint_text("Name")
                        .char_limit(24)
                        .desired_width(180.0),
                );
                let ok = !self.preset_name.trim().is_empty();
                if theme::secondary(ui, "Save", ok).clicked() {
                    let saved = self.saved(true);
                    self.presets.put(&self.preset_name, saved);
                    self.preset_name.clear();
                }
            });
            let mut apply = None;
            let mut delete = None;
            for p in &self.presets.items {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.name).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::link(ui, "Delete").clicked() {
                            delete = Some(p.name.clone());
                        }
                        if theme::link(ui, "Apply").clicked() {
                            apply = Some(p.saved.clone());
                        }
                    });
                });
            }
            if let Some(name) = delete {
                self.presets.remove(&name);
            }
            if let Some(saved) = apply {
                self.apply_saved(ctx, &saved, false);
            }
        });
        ui.add_space(14.0);
    }

    fn history_section(&mut self, ui: &mut Ui, ctx: &Context) {
        if self.history.items.is_empty() {
            return;
        }
        ui.add_space(14.0);
        theme::panel(ui, |ui| {
            theme::heading(ui, "History");
            ui.add_space(4.0);
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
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
                    ui.vertical(|ui| {
                        ui.set_width(96.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(96.0, 170.0), Sense::hover());
                        let img = Rect::from_min_size(rect.min, vec2(96.0, 170.0));
                        ui.painter()
                            .rect_filled(img, CornerRadius::same(3), Color32::BLACK);
                        if let Some(t) = self.thumbs.get(&item.id) {
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            ui.painter().image(t.id(), img, uv, Color32::WHITE);
                        }
                        ui.painter().rect_stroke(
                            img,
                            CornerRadius::same(3),
                            Stroke::new(1.0_f32, LINE_STRONG),
                            StrokeKind::Inside,
                        );
                        let at = DateTime::from_timestamp(item.at, 0)
                            .map(|t| t.with_timezone(&Local).format("%d %b %H:%M").to_string())
                            .unwrap_or_default();
                        let title: String = item.title.chars().take(14).collect();
                        ui.label(RichText::new(title).color(TEXT).size(12.5));
                        ui.label(RichText::new(at).color(MUTED).size(12.0));
                        let text = |t: &str| {
                            egui::Label::new(RichText::new(t).color(TEXT_2)).sense(Sense::click())
                        };
                        ui.add_space(4.0);
                        let again = ui.add(text("Send again"));
                        let gone = ui.add(text("Remove"));
                        if again
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.resend = Some(item.id);
                        }
                        if gone
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            remove = Some(item.id);
                        }
                    });
                }
            });
            if let Some(id) = remove {
                self.history.remove(id);
                self.thumbs.remove(&id);
            }
        });
    }

    // ---- sending -------------------------------------------------------

    fn push_widget(&mut self, send: &dyn Fn(Cmd)) {
        let Some((f, thumb)) = self.frames() else {
            return;
        };
        let thumb = f.rgba[thumb * W_BYTES..(thumb + 1) * W_BYTES].to_vec();
        self.pending_history = Some((self.title(), self.saved(false), thumb));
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
        self.pending_history = Some((self.title(), self.saved(false), first));
        self.sending = Some((0, 0));
        self.status = Status::None;
        send(Cmd::Upload {
            rgb565: rgba_to_rgb565(&rgba),
            frame_delays: delays,
        });
    }

    /// "Show on keyboard" for the current mode.
    fn show_on_keyboard(&mut self, ctx: &Context, send: &dyn Fn(Cmd)) {
        // Showing something once replaces what was being kept up to date.
        self.keeping = None;
        match self.mode {
            Mode::Picture => self.push_picture(send),
            Mode::Price => self.start_price(ctx, true),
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
        self.sending.is_some() || self.push_after_weather || self.push_after_price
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
                if p.len() > 1 {
                    let delay = Duration::from_millis((p.delays[self.frame] as u64).max(40));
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
            let every = Duration::from_millis(widgets::SCROLL_DELAY as u64);
            if now.duration_since(self.scroll_at) >= every {
                self.scroll_frame = (self.scroll_frame + 1) % plan.frames;
                self.scroll_at = now;
                self.dirty = true;
            }
            ctx.request_repaint_after(every);
        }
        if self.mode == Mode::Clock {
            let minute = Local::now().minute();
            if minute != self.shown_minute {
                self.shown_minute = minute;
                self.dirty = true;
            }
            ctx.request_repaint_after(Duration::from_secs(1));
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
            for (i, (group, modes)) in MODE_GROUPS.iter().enumerate() {
                if i > 0 {
                    ui.add_space(6.0);
                }
                ui.label(RichText::new(*group).color(MUTED));
                ui.horizontal_wrapped(|ui| {
                    for m in modes.iter().copied() {
                        if theme::tile(ui, m.name(), self.mode == m, 130.0).clicked() {
                            self.choose_mode(ctx, m);
                        }
                    }
                });
            }
        });
        ui.add_space(14.0);
        self.presets_section(ui, ctx);

        match self.mode {
            Mode::Text => self.text_section(ui),
            Mode::Weather => self.weather_section(ui, ctx),
            Mode::Picture => self.picture_section(ui, ctx),
            Mode::Clock => self.clock_section(ui),
            Mode::Timer => self.timer_section(ui),
            Mode::Calendar => self.path_section(ui, "Calendar", "Path to an .ics file", true),
            Mode::Mail => self.path_section(ui, "Mail", "Path to a Maildir, e.g. ~/Mail", false),
            Mode::Price => self.price_section(ui, ctx),
            Mode::Load | Mode::Temps | Mode::Network | Mode::Workspace | Mode::Playing => {}
        }
        if self.mode != Mode::Picture {
            self.colours_section(ui);
        }
        self.history_section(ui, ctx);
        ui.add_space(20.0);
    }

    fn path_section(&mut self, ui: &mut Ui, title: &str, hint: &str, calendar: bool) {
        theme::panel(ui, |ui| {
            theme::heading(ui, title);
            ui.add_space(4.0);
            let field = if calendar {
                &mut self.x.calendar
            } else {
                &mut self.x.mail
            };
            let r = ui.add(
                egui::TextEdit::singleline(field)
                    .hint_text(hint)
                    .desired_width(360.0),
            );
            if r.changed() {
                self.dirty = true;
            }
        });
        ui.add_space(14.0);
    }

    fn timer_section(&mut self, ui: &mut Ui) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Timer");
            ui.add_space(4.0);
            let before = (self.x.timer_kind, self.x.timer_minutes);
            theme::segmented(
                ui,
                "",
                &mut self.x.timer_kind,
                &[
                    (info::TimerKind::Countdown, "Countdown"),
                    (info::TimerKind::Pomodoro, "Pomodoro"),
                ],
            );
            if self.x.timer_kind == info::TimerKind::Countdown {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Minutes").color(MUTED));
                    ui.add(egui::DragValue::new(&mut self.x.timer_minutes).range(1..=600));
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::secondary(ui, "Start", true).clicked() {
                    self.x.timer_started = Some(live::now_unix());
                    self.dirty = true;
                }
                if theme::secondary(ui, "Reset", self.x.timer_started.is_some()).clicked() {
                    self.x.timer_started = None;
                    self.dirty = true;
                }
            });
            if before != (self.x.timer_kind, self.x.timer_minutes) {
                self.dirty = true;
            }
        });
        ui.add_space(14.0);
    }

    fn price_section(&mut self, ui: &mut Ui, ctx: &Context) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Crypto price");
            ui.label(RichText::new("From CoinGecko. Use the coin id, e.g. bitcoin.").color(MUTED));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.x.coin)
                        .hint_text("bitcoin")
                        .desired_width(200.0),
                );
                if r.lost_focus() {
                    self.start_price(ctx, false);
                }
            });
            ui.add_space(6.0);
            let before = self.x.currency.clone();
            let mut cur = ["USD", "EUR", "SEK"]
                .iter()
                .position(|c| *c == before)
                .unwrap_or(0);
            theme::segmented(
                ui,
                "Currency",
                &mut cur,
                &[(0, "USD"), (1, "EUR"), (2, "SEK")],
            );
            self.x.currency = ["USD", "EUR", "SEK"][cur].to_owned();
            if self.x.currency != before {
                self.start_price(ctx, false);
            }
            if let PriceState::Err(e) = &self.price {
                theme::note(ui, false, e);
            }
        });
        ui.add_space(14.0);
    }

    fn text_section(&mut self, ui: &mut Ui) {
        theme::panel(ui, |ui| {
            theme::heading(ui, "Message");
            ui.add_space(4.0);
            let r = ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .desired_rows(3)
                    .desired_width(300.0),
            );
            if r.changed() {
                self.text = self.text.chars().take(widgets::MAX_TEXT_CHARS).collect();
                self.scroll_frame = 0;
                self.dirty = true;
            }
            ui.add_space(6.0);
            let before = self.text_opts;
            let o = &mut self.text_opts;
            theme::segmented(
                ui,
                "Size",
                &mut o.size,
                &[
                    (TextSize::Auto, "Auto"),
                    (TextSize::Small, "S"),
                    (TextSize::Medium, "M"),
                    (TextSize::Large, "L"),
                    (TextSize::Huge, "XL"),
                ],
            );
            ui.add_space(6.0);
            theme::segmented(
                ui,
                "Scroll",
                &mut o.scroll,
                &[
                    (Scroll::Off, "Off"),
                    (Scroll::Sideways, "Sideways"),
                    (Scroll::Up, "Up"),
                ],
            );
            if o.scroll != Scroll::Sideways {
                ui.add_space(6.0);
                theme::segmented(
                    ui,
                    "Align",
                    &mut o.h,
                    &[
                        (HAlign::Left, "Left"),
                        (HAlign::Center, "Center"),
                        (HAlign::Right, "Right"),
                    ],
                );
            }
            if o.scroll != Scroll::Up {
                ui.add_space(6.0);
                theme::segmented(
                    ui,
                    "Place",
                    &mut o.v,
                    &[
                        (VAlign::Top, "Top"),
                        (VAlign::Middle, "Middle"),
                        (VAlign::Bottom, "Bottom"),
                    ],
                );
            }
            if self.text_opts != before {
                self.scroll_frame = 0;
                self.dirty = true;
            }
            if self.scroll_plan().is_some_and(|p| p.cut) {
                ui.add_space(6.0);
                theme::note(ui, false, "Too long to scroll, the end is left out.");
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
                    let frames = if p.len() > 1 {
                        format!(", {} frames", p.len())
                    } else {
                        String::new()
                    };
                    ui.label(RichText::new(format!("{}{frames}", p.name)).color(TEXT_2));
                }
            });
            self.edit_controls(ui);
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

    /// Zoom, position, turn and tone for the loaded picture.
    fn edit_controls(&mut self, ui: &mut Ui) {
        let Some(p) = &mut self.picture else { return };
        let mut e = p.edit;
        ui.add_space(8.0);
        let pct = |v: f32| format!("{v:+.0}");
        theme::slider(ui, "Zoom", &mut e.zoom, 1.0..=4.0, &|v| format!("{v:.1}×"));
        theme::slider(ui, "Left, right", &mut e.pan_x, -1.0..=1.0, &|_| {
            String::new()
        });
        theme::slider(ui, "Up, down", &mut e.pan_y, -1.0..=1.0, &|_| String::new());
        let (mut b, mut c) = (e.brightness as f32, e.contrast as f32);
        theme::slider(ui, "Brightness", &mut b, -100.0..=100.0, &pct);
        theme::slider(ui, "Contrast", &mut c, -100.0..=100.0, &pct);
        (e.brightness, e.contrast) = (b.round() as i32, c.round() as i32);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(92.0, 22.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_size(vec2(92.0, 22.0));
                    ui.label(RichText::new("Rotate").color(MUTED))
                },
            );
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
        ui.add_space(6.0);
    }

    /// Modes whose animated theme can go to the keyboard as frames.
    fn mode_can_animate(&self) -> bool {
        matches!(
            self.mode,
            Mode::Clock | Mode::Text | Mode::Weather | Mode::Price
        )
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
            if self.mode_can_animate() && self.animated() {
                ui.add_space(6.0);
                ui.checkbox(&mut self.animate_send, "Send the animation to the keyboard");
            }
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
            Mode::Calendar => !self.x.calendar.trim().is_empty(),
            Mode::Mail => !self.x.mail.trim().is_empty(),
            Mode::Price => !self.x.coin.trim().is_empty(),
            _ => true,
        };
        if theme::primary(ui, "Show on keyboard", can && !self.busy()).clicked() {
            self.show_on_keyboard(ctx, send);
        }
        if let Some(every) = self.mode.job_mode().map(JobMode::interval) {
            ui.add_space(6.0);
            let job = self.current_job();
            let running = job.is_some() && job == self.keeping;
            if !running
                && theme::secondary(ui, "Keep updated", job.is_some() && !self.busy()).clicked()
            {
                self.keeping = job;
                self.status = Status::None;
                if let Some(c) = self.render() {
                    self.pending_history = Some((self.title(), self.saved(false), c.rgba));
                }
            }
            if running {
                let secs = every.as_secs();
                let every = match secs {
                    60 => "minute".to_owned(),
                    s if s < 60 => format!("{s} seconds"),
                    s => format!("{} minutes", s / 60),
                };
                let every = if secs == 1 {
                    "second".to_owned()
                } else {
                    every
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
        } else if self.push_after_price {
            theme::note(ui, true, "Getting the price…");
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
            x: Extra::default(),
            animate: true,
        }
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
                    coin: "ethereum".into(),
                    currency: "SEK".into(),
                    timer_kind: info::TimerKind::Pomodoro,
                    timer_minutes: 50,
                    timer_started: Some(1_800_000_000),
                },
                ..job()
            };
            assert_eq!(Job::from_json(&j.to_json()), Some(j));
        }
        assert_eq!(
            Job::from_json(&format!(r#"{{"mode":"nope","theme":"{}"}}"#, THEMES[0].id)),
            None
        );
    }

    #[test]
    fn clock_job_from_before_the_widgets_has_default_extras() {
        let old = format!(
            r##"{{"mode":"clock","theme":"{}","custom":"#000000,#ffffff,#ff0000","inverted":true,"location":"","unit":"C","hour12":true,"face":"analogue","font":"sans"}}"##,
            THEMES[0].id
        );
        let j = Job::from_json(&old).unwrap();
        assert_eq!(j.x, Extra::default());
        assert!(j.clock.hour12 && j.inverted);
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
        a.mode = Mode::Timer;
        a.theme = 5;
        a.inverted = true;
        a.use_custom = true;
        a.custom = themes::Colors {
            bg: [1, 2, 3],
            fg: [4, 5, 6],
            accent: [7, 8, 9],
        };
        a.text = "HI THERE".into();
        a.clock.hour12 = true;
        a.clock.face = ClockFace::Analogue;
        a.page = WeatherPage::Forecast;
        a.unit = Unit::F;
        a.x.calendar = "~/c.ics".into();
        a.x.coin = "solana".into();
        a.x.timer_kind = info::TimerKind::Pomodoro;
        let json = a.settings_json();
        let mut b = ScreenTab::with_dir(dir.clone());
        b.restore(&ctx, &json);
        assert!(b.mode == Mode::Timer);
        assert_eq!((b.theme, b.inverted, b.use_custom), (5, true, true));
        assert_eq!(b.custom, a.custom);
        assert_eq!(b.text, "HI THERE");
        assert_eq!(b.clock, a.clock);
        assert_eq!((b.page, b.unit), (WeatherPage::Forecast, Unit::F));
        assert_eq!(b.x, a.x);
        assert_eq!(b.settings_json(), json);
        // Text and picture modes come back too; junk changes nothing.
        for m in [Mode::Text, Mode::Picture, Mode::Clock, Mode::Load] {
            a.mode = m;
            b.restore(&ctx, &a.settings_json());
            assert!(b.mode == m);
        }
        b.restore(&ctx, "not json");
        assert!(b.mode == Mode::Load);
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
        a.mode = Mode::Clock;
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
        a.mode = Mode::Timer;
        a.theme = 4;
        a.x.timer_minutes = 50;
        a.x.timer_started = Some(5);
        let saved = a.saved(true);
        a.presets.put("Focus", saved);
        a.mode = Mode::Clock;
        a.theme = 0;
        a.x.timer_minutes = 25;
        let preset = a.presets.items[0].saved.clone();
        a.apply_saved(&ctx, &preset, false);
        assert!(a.mode == Mode::Timer);
        assert_eq!((a.theme, a.x.timer_minutes), (4, 50));
        // A preset never carries a running timer.
        assert_eq!(a.x.timer_started, None);
        let b = ScreenTab::with_dir(dir.clone());
        assert_eq!(b.presets.items[0].name, "Focus");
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
            r##"{{"mode":"clock","theme":"{}","custom":null,"inverted":false,"location":"","unit":"C"}}"##,
            THEMES[0].id
        );
        let j = Job::from_json(&old).expect("old format");
        assert_eq!(j.clock, ClockOpts::default());
        assert_eq!(j.page, WeatherPage::Now);
        assert_eq!(j.mode, JobMode::Clock);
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
        let saved = a.saved(true);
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
        for mode in [Mode::Clock, Mode::Text] {
            a.mode = mode;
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
        // Modes with live data stay single pictures.
        a.theme = animated_theme();
        a.mode = Mode::Load;
        assert_eq!(a.frames().unwrap().0.delays, [0]);
    }

    #[test]
    fn kept_clock_job_animates_when_asked() {
        let mut live = Live::new();
        let mut j = Job {
            mode: JobMode::Clock,
            theme: THEMES[animated_theme()].id,
            animate: true,
            ..job()
        };
        let f = job_frames(&mut live, &j, None).unwrap();
        assert_eq!(f.delays.len(), ANIM_FRAMES);
        assert!(j.animating());
        assert_eq!(Job::from_json(&j.to_json()), Some(j.clone()));
        j.animate = false;
        assert_eq!(job_frames(&mut live, &j, None).unwrap().delays, [0]);
    }
}
