//! The data screens: load, temperatures, network, now playing, workspace,
//! timer, next event, unread mail and price. Same look as the clock.
use super::raster::{text_width, wrap, Canvas, HAlign, VAlign, H, W};
use super::sources::Event;
use super::themes::Colors;
use chrono::{Datelike, NaiveDateTime, Timelike};

const MARGIN: f32 = 10.0;

fn frame(c: &Colors, tag: &str, right: Option<&str>) -> Canvas {
    let mut cv = Canvas::new(c.bg);
    cv.text(
        tag,
        MARGIN,
        8.0,
        11.0,
        true,
        HAlign::Left,
        VAlign::Top,
        c.fg,
        1.0,
    );
    if let Some(r) = right {
        cv.text(
            r,
            W as f32 - MARGIN,
            8.0,
            11.0,
            true,
            HAlign::Right,
            VAlign::Top,
            c.accent,
            0.55,
        );
    }
    cv
}

fn centre(cv: &mut Canvas, s: &str, y: f32, size: f32, col: [u8; 3], alpha: f32) {
    cv.text(
        s,
        W as f32 / 2.0,
        y,
        size,
        true,
        HAlign::Center,
        VAlign::Middle,
        col,
        alpha,
    );
}

/// The largest size up to `max` at which `s` fits `room` pixels.
fn fit_size(s: &str, max: f32, room: f32) -> f32 {
    let mut size = max;
    while size > 8.0 && text_width(s, size, true) > room {
        size -= 1.0;
    }
    size
}

fn trim_to(s: &str, size: f32, room: f32) -> String {
    let mut s = s.to_owned();
    while text_width(&s, size, true) > room && s.pop().is_some() {}
    s
}

/// A short note in the middle of the screen, for sources that aren't there.
pub fn message(c: &Colors, tag: &str, text: &str) -> Canvas {
    let mut cv = frame(c, tag, None);
    let lines = wrap(&text.to_uppercase(), 13.0, W as f32 - 2.0 * MARGIN);
    let mut y = H as f32 / 2.0 - 8.0 * (lines.len() as f32 - 1.0);
    for l in lines.iter().take(5) {
        centre(
            &mut cv,
            &trim_to(l, 13.0, W as f32 - 2.0 * MARGIN),
            y,
            13.0,
            c.accent,
            0.8,
        );
        y += 16.0;
    }
    cv
}

// ---- calendar, mail --------------------------------------------------

pub enum CalView<'a> {
    Event(&'a Event),
    None,
    Error(&'a str),
}

pub fn render_calendar(v: CalView, now: NaiveDateTime, c: &Colors) -> Canvas {
    let e = match v {
        CalView::Event(e) => e,
        CalView::None => return message(c, "NEXT EVENT", "No events"),
        CalView::Error(m) => return message(c, "NEXT EVENT", m),
    };
    let mut cv = frame(c, "NEXT EVENT", None);
    let days = (e.start.date() - now.date()).num_days();
    let day = match days {
        0 => "TODAY".to_owned(),
        1 => "TOMORROW".to_owned(),
        _ => format!(
            "{} {} {}",
            e.start.format("%a"),
            e.start.day(),
            e.start.format("%b")
        )
        .to_uppercase(),
    };
    centre(&mut cv, &day, 46.0, 14.0, c.accent, 0.9);
    let when = if e.all_day {
        "ALL DAY".to_owned()
    } else {
        format!("{:02}:{:02}", e.start.hour(), e.start.minute())
    };
    centre(
        &mut cv,
        &when,
        84.0,
        fit_size(&when, 44.0, W as f32 - 2.0 * MARGIN),
        c.fg,
        1.0,
    );
    cv.fill_rect(20, 114, W as i32 - 40, 1, c.fg, 0.4);
    let room = W as f32 - 2.0 * MARGIN;
    let mut y = 128.0;
    for l in wrap(&e.title.to_uppercase(), 14.0, room).iter().take(5) {
        cv.text(
            &trim_to(l, 14.0, room),
            MARGIN,
            y,
            14.0,
            true,
            HAlign::Left,
            VAlign::Top,
            c.fg,
            1.0,
        );
        y += 20.0;
    }
    cv
}

pub fn render_mail(unread: Option<u32>, c: &Colors) -> Canvas {
    let Some(n) = unread else {
        return message(c, "MAIL", "No Maildir found");
    };
    let mut cv = frame(c, "MAIL", None);
    let s = n.to_string();
    centre(
        &mut cv,
        &s,
        105.0,
        fit_size(&s, 96.0, W as f32 - 2.0 * MARGIN),
        c.fg,
        1.0,
    );
    centre(&mut cv, "UNREAD", 170.0, 14.0, c.accent, 0.8);
    cv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::themes::{colors_at, THEMES};
    use chrono::NaiveDate;

    fn c() -> Colors {
        colors_at(&THEMES[0], false, 0.0)
    }

    fn ink(cv: &Canvas, c: &Colors) -> usize {
        cv.rgba.chunks(4).filter(|p| p[..3] != c.bg).count()
    }

    fn at(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 18)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn every_screen_renders_and_has_ink() {
        let c = c();
        let ev = Event {
            start: at(14, 30),
            all_day: false,
            title: "Dentist with a very long name indeed".into(),
        };
        let screens = [
            render_calendar(CalView::Event(&ev), at(9, 0), &c),
            render_calendar(CalView::None, at(9, 0), &c),
            render_calendar(CalView::Error("Can't read the file"), at(9, 0), &c),
            render_mail(Some(12), &c),
            render_mail(None, &c),
        ];
        for s in &screens {
            assert_eq!(s.rgba.len(), W * H * 4);
            assert_eq!(s.pixel(0, 0), c.bg);
            assert!(ink(s, &c) > 200);
        }
    }
}
