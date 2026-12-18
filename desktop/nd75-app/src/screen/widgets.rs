//! The clock, text and weather screens, drawn like the web canvases.
use super::raster::{text_width, wrap, Canvas, HAlign, Shape, VAlign, H, W};
use super::themes::rgb;
use super::themes::Colors;
use chrono::{Datelike, NaiveDateTime, Timelike};
use std::f32::consts::TAU;

pub fn render_clock(now: NaiveDateTime, c: &Colors) -> Canvas {
    let mut cv = Canvas::new(c.bg);
    let (w, h) = (W as f32, H as f32);
    let hh = format!("{:02}", now.hour());
    let mm = format!("{:02}", now.minute());
    let weekday = now.format("%a").to_string().to_uppercase();
    let month = now.format("%b").to_string().to_uppercase();
    let (cx, mid) = (w / 2.0, VAlign::Middle);
    cv.text(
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
    cv.text(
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
    let date = format!("{} {}", now.day(), month);
    cv.text(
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
    cv.text(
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

pub fn render_weather(view: WeatherView, c: &Colors) -> Canvas {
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
    cv.text(
        "WEATHER",
        10.0,
        8.0,
        11.0,
        true,
        HAlign::Left,
        top,
        c.fg,
        1.0,
    );
    // Keep the place clear of the "WEATHER" tag, unlike the web's fixed cut.
    let room = w - 20.0 - text_width("WEATHER", 11.0, true) - 8.0;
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

    let shapes = icon(d.code, cx, 64.0, 26.0);
    cv.fill_shapes(&shapes, c.fg, 1.0);

    cv.text(
        &format!("{}°", d.temp),
        cx,
        140.0,
        60.0,
        true,
        HAlign::Center,
        mid,
        c.fg,
        1.0,
    );
    cv.text(
        condition(d.code),
        cx,
        178.0,
        14.0,
        true,
        HAlign::Center,
        mid,
        c.accent,
        1.0,
    );
    cv.fill_rect(10, 196, W as i32 - 20, 1, c.fg, 0.5);
    cv.text(
        &format!("H {}°", d.high),
        14.0,
        206.0,
        12.0,
        true,
        HAlign::Left,
        top,
        c.accent,
        0.6,
    );
    cv.text(
        &format!("L {}°", d.low),
        w - 14.0,
        206.0,
        12.0,
        true,
        HAlign::Right,
        top,
        c.accent,
        0.6,
    );
    cv.text(
        &format!("FEELS {}°", d.feels_like),
        cx,
        222.0,
        12.0,
        true,
        HAlign::Center,
        top,
        c.accent,
        0.6,
    );
    cv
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
        let cv = render_clock(when(), &c);
        assert_eq!(cv.rgba.len(), W * H * 4);
        assert_eq!(cv.pixel(2, 2), c.bg);
        // The divider under the hour is solid ink.
        assert_eq!(cv.pixel(60, 107), c.fg);
        assert_eq!(rgba_to_rgb565(&cv.rgba).len(), FRAME_BYTES);
        // Some ink was drawn.
        assert!(cv.rgba.chunks(4).any(|p| p[..3] == c.fg));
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
        };
        for v in [
            WeatherView::Loading,
            WeatherView::Error("no network"),
            WeatherView::Data(&d),
        ] {
            let cv = render_weather(v, &c);
            assert_eq!(cv.rgba.len(), W * H * 4);
            assert_eq!(cv.pixel(0, 0), c.bg);
        }
    }

    #[test]
    fn animated_theme_changes_colour() {
        let t = &THEMES[16];
        assert_ne!(colors_at(t, false, 0.0).fg, colors_at(t, false, 0.5).fg);
    }
}
