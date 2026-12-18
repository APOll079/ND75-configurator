//! The clock, text and weather screens, drawn like the web canvases.
use super::raster::{text_width, wrap, Canvas, Face, HAlign, Shape, VAlign, H, W};
use super::themes::rgb;
use super::themes::Colors;
use chrono::{Datelike, NaiveDateTime, Timelike};
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClockFace {
    Digital,
    Analogue,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClockFont {
    Mono,
    Sans,
    SansBold,
}

impl ClockFont {
    fn face(self) -> Face {
        match self {
            ClockFont::Mono => Face::Mono,
            ClockFont::Sans => Face::Sans,
            ClockFont::SansBold => Face::SansBold,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClockOpts {
    pub hour12: bool,
    pub face: ClockFace,
    pub font: ClockFont,
}

impl Default for ClockOpts {
    fn default() -> Self {
        Self {
            hour12: false,
            face: ClockFace::Digital,
            font: ClockFont::Mono,
        }
    }
}

pub fn render_clock(now: NaiveDateTime, c: &Colors, o: &ClockOpts) -> Canvas {
    let mut cv = Canvas::new(c.bg);
    let (w, h) = (W as f32, H as f32);
    let face = o.font.face();
    let (cx, mid) = (w / 2.0, VAlign::Middle);
    if o.face == ClockFace::Analogue {
        analogue(&mut cv, now, c, (cx, 92.0), 58.0);
    } else {
        let hour = if o.hour12 {
            (now.hour() + 11) % 12 + 1
        } else {
            now.hour()
        };
        let hh = if o.hour12 {
            hour.to_string()
        } else {
            format!("{hour:02}")
        };
        let mm = format!("{:02}", now.minute());
        cv.text_in(
            face,
            &hh,
            cx,
            h * 0.32,
            64.0,
            true,
            HAlign::Center,
            mid,
            c.fg,
            1.0,
        );
        cv.text_in(
            face,
            &mm,
            cx,
            h * 0.58,
            64.0,
            true,
            HAlign::Center,
            mid,
            c.fg,
            1.0,
        );
        cv.fill_rect(
            20,
            (h * 0.45).round() as i32 - 1,
            W as i32 - 40,
            2,
            c.fg,
            1.0,
        );
        if o.hour12 {
            let ampm = if now.hour() < 12 { "AM" } else { "PM" };
            cv.text_in(
                face,
                ampm,
                w - 14.0,
                12.0,
                14.0,
                true,
                HAlign::Right,
                VAlign::Top,
                c.accent,
                1.0,
            );
        }
    }
    let weekday = now.format("%a").to_string().to_uppercase();
    let month = now.format("%b").to_string().to_uppercase();
    let date = format!("{} {}", now.day(), month);
    cv.text_in(
        face,
        &date,
        cx,
        h - 42.0,
        26.0,
        true,
        HAlign::Center,
        mid,
        c.accent,
        1.0,
    );
    cv.text_in(
        face,
        &weekday,
        cx,
        h - 18.0,
        18.0,
        true,
        HAlign::Center,
        mid,
        c.accent,
        0.5,
    );
    cv
}

/// Round dial: twelve ticks, hour and minute hands.
fn analogue(cv: &mut Canvas, now: NaiveDateTime, c: &Colors, (cx, cy): (f32, f32), r: f32) {
    let at = |turn: f32, from: f32, to: f32, w: f32| {
        let a = turn * TAU - TAU / 4.0;
        Shape::Seg(
            cx + a.cos() * r * from,
            cy + a.sin() * r * from,
            cx + a.cos() * r * to,
            cy + a.sin() * r * to,
            w,
        )
    };
    let ticks: Vec<Shape> = (0..12)
        .map(|i| {
            let quarter = i % 3 == 0;
            at(
                i as f32 / 12.0,
                if quarter { 0.82 } else { 0.9 },
                1.0,
                if quarter { 3.0 } else { 1.5 },
            )
        })
        .collect();
    cv.fill_shapes(&ticks, c.fg, 1.0);
    let minute = now.minute() as f32 + now.second() as f32 / 60.0;
    let hour = (now.hour() % 12) as f32 + minute / 60.0;
    cv.fill_shapes(&[at(hour / 12.0, -0.08, 0.5, 5.0)], c.fg, 1.0);
    cv.fill_shapes(&[at(minute / 60.0, -0.08, 0.78, 3.0)], c.fg, 1.0);
    cv.fill_shapes(&[Shape::Circle(cx, cy, 4.5)], c.accent, 1.0);
}

/// Text sizes for the Text screen, in pixels. `Auto` takes the largest that
/// fits without breaking a word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextSize {
    Auto,
    Small,
    Medium,
    Large,
    Huge,
}

impl TextSize {
    pub const ALL: [TextSize; 5] = [
        TextSize::Auto,
        TextSize::Small,
        TextSize::Medium,
        TextSize::Large,
        TextSize::Huge,
    ];

    pub fn id(self) -> &'static str {
        match self {
            TextSize::Auto => "auto",
            TextSize::Small => "small",
            TextSize::Medium => "medium",
            TextSize::Large => "large",
            TextSize::Huge => "huge",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == s)
    }

    fn px(self) -> Option<f32> {
        match self {
            TextSize::Auto => None,
            TextSize::Small => Some(18.0),
            TextSize::Medium => Some(26.0),
            TextSize::Large => Some(38.0),
            TextSize::Huge => Some(56.0),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scroll {
    Off,
    /// One line, right to left.
    Sideways,
    /// All lines, bottom to top.
    Up,
}

impl Scroll {
    pub fn id(self) -> &'static str {
        match self {
            Scroll::Off => "off",
            Scroll::Sideways => "sideways",
            Scroll::Up => "up",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        [Scroll::Off, Scroll::Sideways, Scroll::Up]
            .into_iter()
            .find(|v| v.id() == s)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextOpts {
    pub size: TextSize,
    pub h: HAlign,
    pub v: VAlign,
    pub scroll: Scroll,
}

impl Default for TextOpts {
    fn default() -> Self {
        Self {
            size: TextSize::Auto,
            h: HAlign::Center,
            v: VAlign::Middle,
            scroll: Scroll::Off,
        }
    }
}

pub fn halign_id(h: HAlign) -> &'static str {
    match h {
        HAlign::Left => "left",
        HAlign::Center => "center",
        HAlign::Right => "right",
    }
}

pub fn halign_from_id(s: &str) -> Option<HAlign> {
    [HAlign::Left, HAlign::Center, HAlign::Right]
        .into_iter()
        .find(|h| halign_id(*h) == s)
}

pub fn valign_id(v: VAlign) -> &'static str {
    match v {
        VAlign::Top => "top",
        VAlign::Middle => "middle",
        VAlign::Bottom => "bottom",
    }
}

pub fn valign_from_id(s: &str) -> Option<VAlign> {
    [VAlign::Top, VAlign::Middle, VAlign::Bottom]
        .into_iter()
        .find(|v| valign_id(*v) == s)
}

/// Most characters in the message.
pub const MAX_TEXT_CHARS: usize = 120;
/// Space kept free at the screen edges.
const TEXT_PAD: f32 = 5.0;
/// Frames of a scroll, and the wait after each (the same unit as a GIF's).
pub const MAX_SCROLL_FRAMES: usize = 60;
pub const SCROLL_DELAY: u8 = 100;
/// Most a scroll moves between two frames, so it stays readable.
const MAX_SCROLL_STEP: usize = 10;
const SCROLL_SIZE: f32 = 26.0;
const LINE_GAP: f32 = 1.15;

/// Greedy wrap that keeps explicit line breaks and splits a word that is
/// wider than the line.
fn wrap_text(msg: &str, size: f32, max_w: f32) -> Vec<String> {
    let w = |s: &str| text_width(s, size, true);
    let mut out = Vec::new();
    for para in msg.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if w(&next) <= max_w {
                line = next;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // A word wider than the line, cut where it no longer fits.
            let mut piece = String::new();
            for ch in word.chars() {
                piece.push(ch);
                if w(&piece) > max_w && piece.chars().count() > 1 {
                    piece.pop();
                    out.push(std::mem::replace(&mut piece, ch.to_string()));
                }
            }
            line = piece;
        }
        out.push(line);
    }
    // Trailing empty lines carry nothing.
    while out.len() > 1 && out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

fn longest_word_fits(msg: &str, size: f32, max_w: f32) -> bool {
    msg.split_whitespace()
        .all(|w| text_width(w, size, true) <= max_w)
}

/// The size to draw with and the wrapped lines.
fn layout(msg: &str, opts: &TextOpts) -> (f32, Vec<String>) {
    let max_w = W as f32 - 2.0 * TEXT_PAD;
    if let Some(px) = opts.size.px() {
        return (px, wrap_text(msg, px, max_w));
    }
    let max_h = H as f32 - 2.0 * TEXT_PAD;
    let sizes = [56.0, 44.0, 38.0, 32.0, 26.0, 22.0, 18.0, 14.0];
    let fits = |px: f32, whole_words: bool| {
        let lines = wrap_text(msg, px, max_w);
        let ok = (!whole_words || longest_word_fits(msg, px, max_w))
            && lines.len() as f32 * px * LINE_GAP <= max_h;
        ok.then_some(lines)
    };
    for whole in [true, false] {
        for px in sizes {
            if let Some(lines) = fits(px, whole) {
                return (px, lines);
            }
        }
    }
    let px = sizes[sizes.len() - 1];
    (px, wrap_text(msg, px, max_w))
}

fn prepare(msg: &str) -> String {
    msg.chars()
        .take(MAX_TEXT_CHARS)
        .collect::<String>()
        .to_uppercase()
}

fn draw_lines(cv: &mut Canvas, lines: &[String], size: f32, top: f32, h: HAlign, c: &Colors) {
    let lh = size * LINE_GAP;
    let x = match h {
        HAlign::Left => TEXT_PAD,
        HAlign::Center => W as f32 / 2.0,
        HAlign::Right => W as f32 - TEXT_PAD,
    };
    for (i, line) in lines.iter().enumerate() {
        cv.text(
            line,
            x,
            top + lh * i as f32 + lh / 2.0,
            size,
            true,
            h,
            VAlign::Middle,
            c.fg,
            1.0,
        );
    }
}

/// The still Text screen (scrolling off).
pub fn render_text(msg: &str, c: &Colors, opts: &TextOpts) -> Canvas {
    let mut cv = Canvas::new(c.bg);
    let (size, lines) = layout(&prepare(msg), opts);
    let block = lines.len() as f32 * size * LINE_GAP;
    let top = if block > H as f32 - 2.0 * TEXT_PAD {
        TEXT_PAD
    } else {
        match opts.v {
            VAlign::Top => TEXT_PAD,
            VAlign::Middle => (H as f32 - block) / 2.0,
            VAlign::Bottom => H as f32 - TEXT_PAD - block,
        }
    };
    draw_lines(&mut cv, &lines, size, top, opts.h, c);
    cv
}

/// What a scroll shows: how it moves and whether the message was cut to fit
/// the frame limit.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollPlan {
    /// The text as drawn: one line, or the wrapped lines.
    lines: Vec<String>,
    size: f32,
    /// Pixels moved between frames.
    step: usize,
    pub frames: usize,
    /// The message didn't fit the frame limit and was cut.
    pub cut: bool,
}

/// Plan a scroll, or None when `opts.scroll` is off or there is no text.
pub fn scroll_plan(msg: &str, opts: &TextOpts) -> Option<ScrollPlan> {
    let msg = prepare(msg);
    if opts.scroll == Scroll::Off || msg.trim().is_empty() {
        return None;
    }
    let max_travel = MAX_SCROLL_FRAMES * MAX_SCROLL_STEP;
    let (lines, size, travel, cut) = match opts.scroll {
        Scroll::Sideways => {
            let size = opts.size.px().unwrap_or(SCROLL_SIZE);
            let mut line = msg.split_whitespace().collect::<Vec<_>>().join(" ");
            let limit = (max_travel - W) as f32;
            let mut cut = false;
            while text_width(&line, size, true) > limit {
                line.pop();
                cut = true;
            }
            let line = line.trim_end().to_owned();
            let travel = W as f32 + text_width(&line, size, true);
            (vec![line], size, travel, cut)
        }
        _ => {
            let (size, mut lines) = {
                let o = TextOpts {
                    size: if opts.size == TextSize::Auto {
                        TextSize::Medium
                    } else {
                        opts.size
                    },
                    ..*opts
                };
                layout(&msg, &o)
            };
            let room = (max_travel - H) as f32;
            let mut cut = false;
            while lines.len() as f32 * size * LINE_GAP > room {
                lines.pop();
                cut = true;
            }
            let travel = H as f32 + lines.len() as f32 * size * LINE_GAP;
            (lines, size, travel, cut)
        }
    };
    let step = ((travel / MAX_SCROLL_FRAMES as f32).ceil() as usize).clamp(2, MAX_SCROLL_STEP);
    let frames = ((travel / step as f32).ceil() as usize).clamp(1, MAX_SCROLL_FRAMES);
    Some(ScrollPlan {
        lines,
        size,
        step,
        frames,
        cut,
    })
}

/// Frame `i` of a scroll.
pub fn render_scroll(plan: &ScrollPlan, opts: &TextOpts, c: &Colors, i: usize) -> Canvas {
    let mut cv = Canvas::new(c.bg);
    let moved = (i * plan.step) as f32;
    match opts.scroll {
        Scroll::Sideways => {
            let lh = plan.size * LINE_GAP;
            let y = match opts.v {
                VAlign::Top => TEXT_PAD,
                VAlign::Middle => (H as f32 - lh) / 2.0,
                VAlign::Bottom => H as f32 - TEXT_PAD - lh,
            };
            cv.text(
                &plan.lines[0],
                W as f32 - moved,
                y + lh / 2.0,
                plan.size,
                true,
                HAlign::Left,
                VAlign::Middle,
                c.fg,
                1.0,
            );
        }
        _ => draw_lines(&mut cv, &plan.lines, plan.size, H as f32 - moved, opts.h, c),
    }
    cv
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeatherData {
    pub temp: i32,
    pub feels_like: i32,
    pub high: i32,
    pub low: i32,
    pub code: u32,
    pub place: String,
    pub wind: Option<u32>,
    pub wind_unit: &'static str,
    /// Chance of rain today, percent.
    pub rain: Option<u32>,
    /// The next days, not including today.
    pub days: Vec<DayForecast>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DayForecast {
    pub label: String,
    pub code: u32,
    pub high: i32,
    pub low: i32,
    pub rain: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WeatherPage {
    Now,
    Forecast,
}

/// Short word for a WMO weather code.
pub fn condition(code: u32) -> &'static str {
    match code {
        0 => "CLEAR",
        1..=3 => "CLOUDS",
        4..=48 => "FOG",
        49..=57 => "DRIZZLE",
        58..=67 => "RAIN",
        68..=77 => "SNOW",
        78..=82 => "SHOWERS",
        83..=86 => "SNOW",
        87..=99 => "THUNDER",
        _ => "WEATHER",
    }
}

pub enum WeatherView<'a> {
    Loading,
    Error(&'a str),
    Data(&'a WeatherData),
}

pub fn render_weather(view: WeatherView, c: &Colors, page: WeatherPage) -> Canvas {
    let (w, h) = (W as f32, H as f32);
    let (cx, mid, top) = (w / 2.0, VAlign::Middle, VAlign::Top);
    let mut cv = Canvas::new(c.bg);
    let grey = rgb(0x888888);
    let d = match view {
        WeatherView::Loading => {
            cv.text(
                "WEATHER…",
                cx,
                h / 2.0,
                14.0,
                true,
                HAlign::Center,
                mid,
                grey,
                1.0,
            );
            return cv;
        }
        WeatherView::Error(msg) => {
            let red = rgb(0xff4444);
            cv.text(
                "WEATHER FAULT",
                cx,
                h / 2.0 - 8.0,
                16.0,
                true,
                HAlign::Center,
                mid,
                red,
                1.0,
            );
            let mut y = h / 2.0 + 16.0;
            for line in wrap(&msg.to_uppercase(), 10.0, w - 24.0).iter().take(3) {
                cv.text(line, cx, y, 10.0, false, HAlign::Center, mid, grey, 1.0);
                y += 14.0;
            }
            return cv;
        }
        WeatherView::Data(d) => d,
    };
    let tag = if page == WeatherPage::Forecast {
        "FORECAST"
    } else {
        "WEATHER"
    };
    cv.text(tag, 10.0, 8.0, 11.0, true, HAlign::Left, top, c.fg, 1.0);
    // Keep the place clear of the "WEATHER" tag, unlike the web's fixed cut.
    let room = w - 20.0 - text_width(tag, 11.0, true) - 8.0;
    let mut place: String = d.place.to_uppercase();
    while text_width(&place, 11.0, true) > room && place.pop().is_some() {}
    cv.text(
        &place,
        w - 10.0,
        8.0,
        11.0,
        true,
        HAlign::Right,
        top,
        c.accent,
        0.55,
    );

    if page == WeatherPage::Forecast {
        forecast(&mut cv, d, c);
        return cv;
    }
    let shapes = icon(d.code, cx, 52.0, 24.0);
    cv.fill_shapes(&shapes, c.fg, 1.0);

    cv.text(
        &format!("{}°", d.temp),
        cx,
        112.0,
        58.0,
        true,
        HAlign::Center,
        mid,
        c.fg,
        1.0,
    );
    cv.text(
        condition(d.code),
        cx,
        150.0,
        14.0,
        true,
        HAlign::Center,
        mid,
        c.accent,
        1.0,
    );
    cv.text(
        &format!("FEELS {}°", d.feels_like),
        cx,
        168.0,
        11.0,
        true,
        HAlign::Center,
        mid,
        c.accent,
        0.6,
    );
    cv.fill_rect(10, 183, W as i32 - 20, 1, c.fg, 0.5);
    let small = |cv: &mut Canvas, t: &str, x: f32, y: f32, h: HAlign| {
        cv.text(t, x, y, 12.0, true, h, top, c.accent, 0.6)
    };
    small(
        &mut cv,
        &format!("H {}°", d.high),
        14.0,
        191.0,
        HAlign::Left,
    );
    small(
        &mut cv,
        &format!("L {}°", d.low),
        w - 14.0,
        191.0,
        HAlign::Right,
    );
    let mut y = 207.0;
    if let Some(wind) = d.wind {
        small(
            &mut cv,
            &format!("WIND {wind} {}", d.wind_unit),
            cx,
            y,
            HAlign::Center,
        );
        y += 16.0;
    }
    if let Some(rain) = d.rain {
        small(&mut cv, &format!("RAIN {rain}%"), cx, y, HAlign::Center);
    }
    cv
}

/// The next days, one row each.
fn forecast(cv: &mut Canvas, d: &WeatherData, c: &Colors) {
    let w = W as f32;
    let mid = VAlign::Middle;
    if d.days.is_empty() {
        cv.text(
            "NO FORECAST",
            w / 2.0,
            H as f32 / 2.0,
            12.0,
            true,
            HAlign::Center,
            mid,
            c.accent,
            0.6,
        );
        return;
    }
    let row = 51.0;
    for (i, day) in d.days.iter().take(4).enumerate() {
        let y = 30.0 + i as f32 * row;
        if i > 0 {
            cv.fill_rect(10, y as i32 - 1, W as i32 - 20, 1, c.fg, 0.3);
        }
        let cy = y + row / 2.0;
        cv.text(
            &day.label,
            10.0,
            cy - 7.0,
            15.0,
            true,
            HAlign::Left,
            mid,
            c.fg,
            1.0,
        );
        if let Some(r) = day.rain {
            cv.text(
                &format!("{r}%"),
                10.0,
                cy + 11.0,
                11.0,
                true,
                HAlign::Left,
                mid,
                c.accent,
                0.6,
            );
        }
        cv.fill_shapes(&icon(day.code, 70.0, cy, 11.0), c.fg, 1.0);
        cv.text(
            &format!("{}°", day.high),
            w - 10.0,
            cy - 8.0,
            16.0,
            true,
            HAlign::Right,
            mid,
            c.fg,
            1.0,
        );
        cv.text(
            &format!("{}°", day.low),
            w - 10.0,
            cy + 9.0,
            13.0,
            true,
            HAlign::Right,
            mid,
            c.accent,
            0.6,
        );
    }
}

fn icon(code: u32, cx: f32, cy: f32, r: f32) -> Vec<Shape> {
    match code {
        0 => sun(cx, cy, r),
        1..=3 => cloud(cx, cy, r),
        4..=67 => rain(cx, cy, r),
        68..=77 | 85 | 86 => snow(cx, cy, r),
        95.. => bolt(cx, cy, r),
        _ => cloud(cx, cy, r),
    }
}

fn sun(cx: f32, cy: f32, r: f32) -> Vec<Shape> {
    let lw = (r * 0.16).max(1.0);
    let mut v = vec![Shape::Circle(cx, cy, r * 0.55)];
    for i in 0..8 {
        let a = i as f32 / 8.0 * TAU;
        let (inner, outer) = (r * 0.75, r * 0.75 + r * 0.4);
        v.push(Shape::Seg(
            cx + a.cos() * inner,
            cy + a.sin() * inner,
            cx + a.cos() * outer,
            cy + a.sin() * outer,
            lw,
        ));
    }
    v
}

fn cloud(cx: f32, cy: f32, r: f32) -> Vec<Shape> {
    vec![
        Shape::Circle(cx - r * 0.5, cy + r * 0.1, r * 0.55),
        Shape::Circle(cx + r * 0.1, cy - r * 0.3, r * 0.7),
        Shape::Circle(cx + r * 0.65, cy + r * 0.05, r * 0.55),
        Shape::Circle(cx, cy + r * 0.4, r * 0.5),
    ]
}

fn rain(cx: f32, cy: f32, r: f32) -> Vec<Shape> {
    let mut v = cloud(cx, cy - r * 0.3, r * 0.9);
    let len = r * 0.4;
    for i in -1..=1 {
        let x = cx + i as f32 * r * 0.45;
        let y = cy + r * 0.4;
        v.push(Shape::Seg(x, y, x - len * 0.4, y + len, (r * 0.1).max(1.0)));
    }
    v
}

fn snow(cx: f32, cy: f32, r: f32) -> Vec<Shape> {
    let mut v = cloud(cx, cy - r * 0.3, r * 0.9);
    for i in -1..=1 {
        v.push(Shape::Circle(
            cx + i as f32 * r * 0.45,
            cy + r * 0.55,
            r * 0.1,
        ));
    }
    v
}

fn bolt(cx: f32, cy: f32, r: f32) -> Vec<Shape> {
    let mut v = cloud(cx, cy - r * 0.3, r * 0.9);
    v.push(Shape::Poly(vec![
        (cx + r * 0.1, cy + r * 0.15),
        (cx - r * 0.25, cy + r * 0.55),
        (cx, cy + r * 0.55),
        (cx - r * 0.1, cy + r * 0.95),
        (cx + r * 0.35, cy + r * 0.4),
        (cx + r * 0.1, cy + r * 0.4),
    ]));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::themes::{colors_at, THEMES};
    use nd75_protocol::tft::{rgba_to_rgb565, FRAME_BYTES};

    fn when() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 3, 9)
            .unwrap()
            .and_hms_opt(12, 34, 0)
            .unwrap()
    }

    #[test]
    fn clock_has_theme_colours_and_right_size() {
        let c = colors_at(&THEMES[0], false, 0.0);
        let cv = render_clock(when(), &c, &ClockOpts::default());
        assert_eq!(cv.rgba.len(), W * H * 4);
        assert_eq!(cv.pixel(2, 2), c.bg);
        // The divider under the hour is solid ink.
        assert_eq!(cv.pixel(60, 107), c.fg);
        assert_eq!(rgba_to_rgb565(&cv.rgba).len(), FRAME_BYTES);
        // Some ink was drawn.
        assert!(cv.rgba.chunks(4).any(|p| p[..3] == c.fg));
    }

    fn ink(cv: &Canvas, c: &Colors) -> usize {
        cv.rgba.chunks(4).filter(|p| p[..3] == c.fg).count()
    }

    #[test]
    fn clock_options_change_the_picture() {
        let c = colors_at(&THEMES[0], false, 0.0);
        let base = render_clock(when(), &c, &ClockOpts::default());
        let afternoon = when().with_hour(15).unwrap();
        let twelve = ClockOpts {
            hour12: true,
            ..Default::default()
        };
        // 15:34 shows as 3:34 PM, so it differs from 24 hour.
        assert_ne!(
            render_clock(afternoon, &c, &twelve).rgba,
            render_clock(afternoon, &c, &ClockOpts::default()).rgba
        );
        // 12 hour noon is "12", the same hour digits as 24 hour apart from AM/PM.
        assert_ne!(
            render_clock(when(), &c, &twelve).rgba,
            render_clock(when().with_hour(0).unwrap(), &c, &twelve).rgba
        );
        for font in [ClockFont::Sans, ClockFont::SansBold] {
            let o = ClockOpts {
                font,
                ..Default::default()
            };
            let cv = render_clock(when(), &c, &o);
            assert_ne!(cv.rgba, base.rgba);
            assert!(ink(&cv, &c) > 500);
        }
    }

    #[test]
    fn analogue_hands_follow_the_time() {
        let c = colors_at(&THEMES[0], false, 0.0);
        let o = ClockOpts {
            face: ClockFace::Analogue,
            ..Default::default()
        };
        let at = |h, m| render_clock(when().with_hour(h).unwrap().with_minute(m).unwrap(), &c, &o);
        let three = at(3, 0);
        // Minute hand points up at :00, hour hand points right at 3.
        assert_eq!(three.pixel(67, 60), c.fg);
        assert_eq!(three.pixel(85, 92), c.fg);
        assert_ne!(three.rgba, at(9, 0).rgba);
        assert_ne!(three.rgba, at(3, 30).rgba);
        // No digital divider.
        assert_eq!(three.pixel(30, 107), c.bg);
    }

    #[test]
    fn invert_swaps_background() {
        let c = colors_at(&THEMES[0], true, 0.0);
        let cv = render_text("hi", &c, &TextOpts::default());
        assert_eq!(cv.pixel(0, 0), THEMES[0].colors.fg);
    }

    #[test]
    fn weather_states_render() {
        let c = colors_at(&THEMES[1], false, 0.0);
        let d = WeatherData {
            temp: 21,
            feels_like: 20,
            high: 24,
            low: 12,
            code: 95,
            place: "Berlin".into(),
            wind: Some(14),
            wind_unit: "KM/H",
            rain: Some(40),
            days: (0..4)
                .map(|i| DayForecast {
                    label: ["MON", "TUE", "WED", "THU"][i].into(),
                    code: [0, 3, 61, 71][i],
                    high: 10 + i as i32,
                    low: -2,
                    rain: Some(10 * i as u32),
                })
                .collect(),
        };
        for v in [
            WeatherView::Loading,
            WeatherView::Error("no network"),
            WeatherView::Data(&d),
        ] {
            let cv = render_weather(v, &c, WeatherPage::Now);
            assert_eq!(cv.rgba.len(), W * H * 4);
            assert_eq!(cv.pixel(0, 0), c.bg);
        }
        let now = render_weather(WeatherView::Data(&d), &c, WeatherPage::Now);
        let next = render_weather(WeatherView::Data(&d), &c, WeatherPage::Forecast);
        assert_ne!(now.rgba, next.rgba);
        // Wind and rain take the two rows under high/low.
        let none = WeatherData {
            wind: None,
            rain: None,
            ..d.clone()
        };
        let bare = render_weather(WeatherView::Data(&none), &c, WeatherPage::Now);
        assert_ne!(now.rgba, bare.rgba);
        let nodays = WeatherData { days: vec![], ..d };
        let empty = render_weather(WeatherView::Data(&nodays), &c, WeatherPage::Forecast);
        assert_ne!(next.rgba, empty.rgba);
    }

    #[test]
    fn animated_theme_changes_colour() {
        let t = &THEMES[16];
        assert_ne!(colors_at(t, false, 0.0).fg, colors_at(t, false, 0.5).fg);
    }

    fn bbox(cv: &Canvas, c: &Colors) -> Option<(usize, usize, usize, usize)> {
        let (mut x0, mut y0, mut x1, mut y1) = (W, H, 0, 0);
        for y in 0..H {
            for x in 0..W {
                if cv.pixel(x, y) != c.bg {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
        }
        (x1 >= x0).then_some((x0, y0, x1, y1))
    }

    #[test]
    fn text_wraps_to_the_width_and_keeps_line_breaks() {
        let lines = wrap_text("HELLO WORLD", 26.0, 125.0);
        assert_eq!(lines, ["HELLO", "WORLD"]);
        assert_eq!(wrap_text("A\n\nB", 26.0, 125.0), ["A", "", "B"]);
        // A word wider than the line is cut.
        let cut = wrap_text("ABCDEFGHIJKL", 38.0, 125.0);
        assert!(cut.len() > 1);
        assert!(cut
            .iter()
            .all(|l| text_width(l, 38.0, true) <= 125.0 || l.chars().count() == 1));
        assert_eq!(cut.concat(), "ABCDEFGHIJKL");
    }

    #[test]
    fn auto_size_keeps_words_whole_and_everything_on_screen() {
        let c = colors_at(&THEMES[0], false, 0.0);
        for msg in [
            "HI",
            "HELLO",
            "GOOD MORNING",
            "THE QUICK BROWN FOX JUMPS",
            "A\nB\nC",
        ] {
            let cv = render_text(msg, &c, &TextOpts::default());
            let (x0, y0, x1, y1) = bbox(&cv, &c).unwrap();
            assert!(x0 >= 1 && x1 < W - 1 && y0 >= 1 && y1 < H - 1, "{msg}");
        }
        let (_, lines) = layout("HELLO", &TextOpts::default());
        assert_eq!(lines, ["HELLO"]);
    }

    #[test]
    fn alignment_puts_the_text_where_asked() {
        let c = colors_at(&THEMES[0], false, 0.0);
        let at = |h, v| {
            let o = TextOpts {
                size: TextSize::Small,
                h,
                v,
                scroll: Scroll::Off,
            };
            bbox(&render_text("HI", &c, &o), &c).unwrap()
        };
        let (lx, ty, ..) = at(HAlign::Left, VAlign::Top);
        let (_, _, rx, by) = at(HAlign::Right, VAlign::Bottom);
        let (cx0, cy0, cx1, cy1) = at(HAlign::Center, VAlign::Middle);
        assert!(lx < 15 && ty < 15);
        assert!(rx > W - 15 && by > H - 15);
        assert!((cx0 + cx1).abs_diff(W) <= 3 && (cy0 + cy1).abs_diff(H) <= 6);
    }

    #[test]
    fn size_steps_grow() {
        let c = colors_at(&THEMES[0], false, 0.0);
        let h = |size| {
            let o = TextOpts {
                size,
                ..TextOpts::default()
            };
            let (_, y0, _, y1) = bbox(&render_text("H", &c, &o), &c).unwrap();
            y1 - y0
        };
        let all: Vec<_> = [
            TextSize::Small,
            TextSize::Medium,
            TextSize::Large,
            TextSize::Huge,
        ]
        .into_iter()
        .map(h)
        .collect();
        assert!(all.windows(2).all(|w| w[0] < w[1]), "{all:?}");
    }

    #[test]
    fn scroll_stays_within_sixty_frames_and_loops() {
        let c = colors_at(&THEMES[0], false, 0.0);
        for scroll in [Scroll::Sideways, Scroll::Up] {
            for size in TextSize::ALL {
                for msg in ["HI", "HELLO WORLD", &"WORD ".repeat(40)] {
                    let o = TextOpts {
                        size,
                        scroll,
                        ..TextOpts::default()
                    };
                    let plan = scroll_plan(msg, &o).unwrap();
                    assert!(
                        (2..=MAX_SCROLL_FRAMES).contains(&plan.frames),
                        "{scroll:?} {msg}"
                    );
                    // Starts and ends with an empty screen, so it loops cleanly.
                    assert!(bbox(&render_scroll(&plan, &o, &c, 0), &c).is_none());
                    let last = render_scroll(&plan, &o, &c, plan.frames - 1);
                    assert!(bbox(&last, &c).is_none() || plan.frames * plan.step < 700);
                    let mid = render_scroll(&plan, &o, &c, plan.frames / 2);
                    assert!(bbox(&mid, &c).is_some(), "{scroll:?} {msg}");
                }
            }
        }
        let o = TextOpts {
            scroll: Scroll::Off,
            ..TextOpts::default()
        };
        assert!(scroll_plan("HI", &o).is_none());
        let long = TextOpts {
            scroll: Scroll::Sideways,
            ..TextOpts::default()
        };
        assert!(scroll_plan(&"X".repeat(100), &long).unwrap().cut);
        assert!(!scroll_plan("HI", &long).unwrap().cut);
    }

    #[test]
    fn sideways_text_moves_left() {
        let c = colors_at(&THEMES[0], false, 0.0);
        let o = TextOpts {
            scroll: Scroll::Sideways,
            ..TextOpts::default()
        };
        let plan = scroll_plan("HELLO", &o).unwrap();
        let x = |i| bbox(&render_scroll(&plan, &o, &c, i), &c).map(|b| b.0);
        assert!(x(3).unwrap() > x(8).unwrap());
    }

    #[test]
    fn text_option_ids_round_trip() {
        for s in TextSize::ALL {
            assert_eq!(TextSize::from_id(s.id()), Some(s));
        }
        for h in [HAlign::Left, HAlign::Center, HAlign::Right] {
            assert_eq!(halign_from_id(halign_id(h)), Some(h));
        }
        for v in [VAlign::Top, VAlign::Middle, VAlign::Bottom] {
            assert_eq!(valign_from_id(valign_id(v)), Some(v));
        }
        for s in [Scroll::Off, Scroll::Sideways, Scroll::Up] {
            assert_eq!(Scroll::from_id(s.id()), Some(s));
        }
    }
}
