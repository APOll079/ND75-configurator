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

pub fn render_text(msg: &str, c: &Colors) -> Canvas {
    let mut cv = Canvas::new(c.bg);
    let msg: String = msg.chars().take(12).collect::<String>().to_uppercase();
    let n = msg.chars().count();
    let size = if n <= 4 {
        56.0
    } else if n <= 8 {
        38.0
    } else {
        26.0
    };
    cv.text(
        &msg,
        W as f32 / 2.0,
        H as f32 / 2.0,
        size,
        true,
        HAlign::Center,
        VAlign::Middle,
        c.fg,
        1.0,
    );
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
        let cv = render_text("hi", &c);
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
}
