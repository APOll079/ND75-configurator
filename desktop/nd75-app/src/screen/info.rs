//! The data screens: load, temperatures, network, now playing, workspace,
//! timer, next event, unread mail and price. Same look as the clock.
use super::raster::{text_width, wrap, Canvas, HAlign, VAlign, H, W};
use super::sources::{Event, Playing, Price, Workspace};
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

/// Percentages for CPU, memory and GPU; None when the source is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub cpu: Option<f32>,
    pub ram: Option<f32>,
    pub gpu: Option<f32>,
}

pub fn render_load(l: &Load, c: &Colors) -> Canvas {
    let mut cv = frame(c, "LOAD", None);
    for (i, (name, v)) in [("CPU", l.cpu), ("RAM", l.ram), ("GPU", l.gpu)]
        .into_iter()
        .enumerate()
    {
        let y = 34.0 + i as f32 * 66.0;
        cv.text(
            name,
            MARGIN,
            y + 12.0,
            14.0,
            true,
            HAlign::Left,
            VAlign::Middle,
            c.accent,
            0.8,
        );
        let value = v.map_or("--".to_owned(), |p| format!("{:.0}%", p.clamp(0.0, 100.0)));
        cv.text(
            &value,
            W as f32 - MARGIN,
            y + 12.0,
            24.0,
            true,
            HAlign::Right,
            VAlign::Middle,
            c.fg,
            1.0,
        );
        let (x, w) = (MARGIN as i32, W as i32 - 20);
        cv.fill_rect(x, y as i32 + 34, w, 8, c.fg, 0.2);
        if let Some(p) = v {
            let fill = (w as f32 * p.clamp(0.0, 100.0) / 100.0).round() as i32;
            cv.fill_rect(x, y as i32 + 34, fill, 8, c.fg, 1.0);
        }
    }
    cv
}

pub fn render_temps(temps: &[(String, f32)], c: &Colors) -> Canvas {
    if temps.is_empty() {
        return message(c, "TEMPERATURES", "No sensors found");
    }
    let mut cv = frame(c, "TEMPERATURES", None);
    for (i, (name, t)) in temps.iter().take(5).enumerate() {
        let cy = 54.0 + i as f32 * 40.0;
        cv.text(
            name,
            MARGIN,
            cy,
            14.0,
            true,
            HAlign::Left,
            VAlign::Middle,
            c.accent,
            0.8,
        );
        cv.text(
            &format!("{:.0}°", t),
            W as f32 - MARGIN,
            cy,
            28.0,
            true,
            HAlign::Right,
            VAlign::Middle,
            c.fg,
            1.0,
        );
        if i > 0 {
            cv.fill_rect(MARGIN as i32, cy as i32 - 20, W as i32 - 20, 1, c.fg, 0.25);
        }
    }
    cv
}

/// "1.2" and "MB/S" for a speed in bytes per second.
pub fn speed(bps: f64) -> (String, &'static str) {
    let (v, unit) = if bps < 1e3 {
        (bps, "B/S")
    } else if bps < 1e6 {
        (bps / 1e3, "KB/S")
    } else if bps < 1e9 {
        (bps / 1e6, "MB/S")
    } else {
        (bps / 1e9, "GB/S")
    };
    let s = if unit == "B/S" || v >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    (s, unit)
}

/// Download and upload in bytes per second; None until two samples exist.
pub fn render_net(rates: Option<(f64, f64)>, c: &Colors) -> Canvas {
    let mut cv = frame(c, "NETWORK", None);
    for (i, (name, v)) in [("DOWN", rates.map(|r| r.0)), ("UP", rates.map(|r| r.1))]
        .into_iter()
        .enumerate()
    {
        let y = 34.0 + i as f32 * 100.0;
        cv.text(
            name,
            MARGIN,
            y + 6.0,
            12.0,
            true,
            HAlign::Left,
            VAlign::Middle,
            c.accent,
            0.8,
        );
        let (num, unit) = v.map_or(("--".to_owned(), ""), speed);
        centre(
            &mut cv,
            &num,
            y + 44.0,
            fit_size(&num, 44.0, W as f32 - 2.0 * MARGIN),
            c.fg,
            1.0,
        );
        centre(&mut cv, unit, y + 76.0, 14.0, c.accent, 0.8);
    }
    cv.fill_rect(MARGIN as i32, 129, W as i32 - 20, 1, c.fg, 0.3);
    cv
}

pub fn render_playing(p: Option<&Playing>, c: &Colors) -> Canvas {
    let Some(p) = p else {
        return message(
            c,
            "NOW PLAYING",
            if cfg!(target_os = "linux") {
                "Nothing playing"
            } else {
                "Linux only"
            },
        );
    };
    let mut cv = frame(c, "PLAYING", (!p.playing).then_some("PAUSED"));
    let room = W as f32 - 2.0 * MARGIN;
    let lines: Vec<String> = wrap(&p.title.to_uppercase(), 18.0, room)
        .iter()
        .take(5)
        .map(|l| trim_to(l, 18.0, room))
        .collect();
    let mut y = 40.0;
    for l in &lines {
        cv.text(
            l,
            MARGIN,
            y,
            18.0,
            true,
            HAlign::Left,
            VAlign::Top,
            c.fg,
            1.0,
        );
        y += 24.0;
    }
    let artist = wrap(&p.artist.to_uppercase(), 13.0, room);
    let mut y = y + 8.0;
    for l in artist.iter().take(3) {
        cv.text(
            &trim_to(l, 13.0, room),
            MARGIN,
            y,
            13.0,
            true,
            HAlign::Left,
            VAlign::Top,
            c.accent,
            0.8,
        );
        y += 17.0;
    }
    cv
}

pub fn render_workspace(w: Option<&Workspace>, c: &Colors) -> Canvas {
    let Some(w) = w else {
        return message(
            c,
            "WORKSPACE",
            if cfg!(target_os = "linux") {
                "Hyprland not found"
            } else {
                "Linux (Hyprland) only"
            },
        );
    };
    let mut cv = frame(c, "WORKSPACE", None);
    let name = w.name.to_uppercase();
    centre(
        &mut cv,
        &name,
        112.0,
        fit_size(&name, 110.0, W as f32 - 2.0 * MARGIN),
        c.fg,
        1.0,
    );
    let n = format!(
        "{} {}",
        w.windows,
        if w.windows == 1 { "WINDOW" } else { "WINDOWS" }
    );
    centre(&mut cv, &n, 190.0, 14.0, c.accent, 0.8);
    cv
}

// ---- timer ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimerKind {
    Countdown,
    Pomodoro,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimerView {
    pub title: &'static str,
    pub phase: &'static str,
    pub remaining: u32,
    /// Fraction of the current phase that has passed.
    pub progress: f32,
}

/// Work and break lengths in minutes, repeated: four rounds, the last break long.
const POMODORO: [(&str, u32); 8] = [
    ("WORK", 25),
    ("BREAK", 5),
    ("WORK", 25),
    ("BREAK", 5),
    ("WORK", 25),
    ("BREAK", 5),
    ("WORK", 25),
    ("LONG BREAK", 15),
];

/// What the timer shows `now` (unix seconds) when started at `started`.
pub fn timer_view(kind: TimerKind, minutes: u32, started: Option<i64>, now: i64) -> TimerView {
    let minutes = minutes.max(1);
    let elapsed = started.map(|s| (now - s).max(0) as u32);
    match kind {
        TimerKind::Countdown => {
            let total = minutes * 60;
            let (phase, remaining) = match elapsed {
                None => ("READY", total),
                Some(e) if e >= total => ("DONE", 0),
                Some(e) => ("RUNNING", total - e),
            };
            TimerView {
                title: "TIMER",
                phase,
                remaining,
                progress: 1.0 - remaining as f32 / total as f32,
            }
        }
        TimerKind::Pomodoro => {
            let Some(mut e) = elapsed else {
                return TimerView {
                    title: "POMODORO",
                    phase: "READY",
                    remaining: 25 * 60,
                    progress: 0.0,
                };
            };
            let cycle: u32 = POMODORO.iter().map(|p| p.1 * 60).sum();
            e %= cycle;
            for (phase, len) in POMODORO {
                let len = len * 60;
                if e < len {
                    return TimerView {
                        title: "POMODORO",
                        phase,
                        remaining: len - e,
                        progress: e as f32 / len as f32,
                    };
                }
                e -= len;
            }
            unreachable!("e is below the cycle length")
        }
    }
}

pub fn render_timer(t: &TimerView, c: &Colors) -> Canvas {
    let mut cv = frame(c, t.title, Some(t.phase));
    let (m, s) = (t.remaining / 60, t.remaining % 60);
    let mm = format!("{m:02}");
    let mm_size = fit_size(&mm, 64.0, W as f32 - 2.0 * MARGIN);
    centre(&mut cv, &mm, 76.0, mm_size, c.fg, 1.0);
    cv.fill_rect(20, 107, W as i32 - 40, 2, c.fg, 1.0);
    centre(&mut cv, &format!("{s:02}"), 140.0, 64.0, c.fg, 1.0);
    let (x, w) = (MARGIN as i32, W as i32 - 20);
    cv.fill_rect(x, 200, w, 8, c.fg, 0.2);
    cv.fill_rect(
        x,
        200,
        (w as f32 * t.progress.clamp(0.0, 1.0)).round() as i32,
        8,
        c.fg,
        1.0,
    );
    cv
}

// ---- calendar, mail, price --------------------------------------------------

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

fn money(p: f64) -> String {
    let s = if p >= 1000.0 {
        format!("{p:.0}")
    } else if p >= 1.0 {
        format!("{p:.2}")
    } else {
        format!("{p:.4}")
    };
    let (int, frac) = s.split_once('.').map_or((s.as_str(), ""), |(a, b)| (a, b));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if !frac.is_empty() {
        out.push('.');
        out.push_str(frac);
    }
    out
}

pub fn render_price(p: &Price, c: &Colors) -> Canvas {
    let room = W as f32 - 2.0 * MARGIN;
    let name = p.coin.to_uppercase();
    let mut cv = frame(c, &trim_to(&name, 11.0, room), None);
    let s = money(p.price);
    centre(&mut cv, &s, 100.0, fit_size(&s, 44.0, room), c.fg, 1.0);
    centre(&mut cv, &p.currency, 136.0, 14.0, c.accent, 0.8);
    if let Some(ch) = p.change {
        cv.fill_rect(20, 160, W as i32 - 40, 1, c.fg, 0.4);
        centre(&mut cv, &format!("{ch:+.1}%"), 188.0, 28.0, c.fg, 1.0);
        centre(&mut cv, "24 H", 214.0, 12.0, c.accent, 0.6);
    }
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
        let pl = Playing {
            playing: true,
            artist: "Some Artist".into(),
            title: "A rather long track title here".into(),
        };
        let ws = Workspace {
            name: "3".into(),
            windows: 4,
        };
        let price = Price {
            coin: "bitcoin".into(),
            currency: "USD".into(),
            price: 43210.5,
            change: Some(-1.234),
        };
        let t = timer_view(TimerKind::Countdown, 25, Some(0), 300);
        let temps = vec![
            ("CPU".to_owned(), 54.2),
            ("GPU".to_owned(), 61.0),
            ("SSD".to_owned(), 38.0),
        ];
        let screens = [
            render_load(
                &Load {
                    cpu: Some(34.0),
                    ram: Some(61.0),
                    gpu: None,
                },
                &c,
            ),
            render_temps(&temps, &c),
            render_temps(&[], &c),
            render_net(Some((1.5e6, 20e3)), &c),
            render_net(None, &c),
            render_playing(Some(&pl), &c),
            render_playing(None, &c),
            render_workspace(Some(&ws), &c),
            render_workspace(None, &c),
            render_timer(&t, &c),
            render_calendar(CalView::Event(&ev), at(9, 0), &c),
            render_calendar(CalView::None, at(9, 0), &c),
            render_calendar(CalView::Error("Can't read the file"), at(9, 0), &c),
            render_mail(Some(12), &c),
            render_mail(None, &c),
            render_price(&price, &c),
        ];
        for s in &screens {
            assert_eq!(s.rgba.len(), W * H * 4);
            assert_eq!(s.pixel(0, 0), c.bg);
            assert!(ink(s, &c) > 200);
        }
    }

    #[test]
    fn load_bar_follows_the_value() {
        let c = c();
        let low = render_load(
            &Load {
                cpu: Some(10.0),
                ..Default::default()
            },
            &c,
        );
        let high = render_load(
            &Load {
                cpu: Some(90.0),
                ..Default::default()
            },
            &c,
        );
        assert_eq!(high.pixel(100, 72), c.fg);
        assert_ne!(low.pixel(100, 72), c.fg);
    }

    #[test]
    fn speeds_pick_units() {
        assert_eq!(speed(0.0), ("0".into(), "B/S"));
        assert_eq!(speed(1500.0), ("1.5".into(), "KB/S"));
        assert_eq!(speed(2.5e6), ("2.5".into(), "MB/S"));
        assert_eq!(speed(250e6), ("250".into(), "MB/S"));
    }

    #[test]
    fn money_formats() {
        assert_eq!(money(43210.4), "43,210");
        assert_eq!(money(2.5), "2.50");
        assert_eq!(money(0.123456), "0.1235");
    }

    #[test]
    fn countdown_and_pomodoro_phases() {
        let t = |k, s: Option<i64>, now| timer_view(k, 10, s, now);
        let v = t(TimerKind::Countdown, None, 0);
        assert_eq!((v.phase, v.remaining), ("READY", 600));
        let v = t(TimerKind::Countdown, Some(100), 220);
        assert_eq!((v.phase, v.remaining), ("RUNNING", 480));
        assert_eq!(t(TimerKind::Countdown, Some(0), 5000).phase, "DONE");
        let v = t(TimerKind::Pomodoro, Some(0), 60);
        assert_eq!((v.phase, v.remaining), ("WORK", 24 * 60));
        let v = t(TimerKind::Pomodoro, Some(0), 26 * 60);
        assert_eq!((v.phase, v.remaining), ("BREAK", 4 * 60));
        // After the long break the cycle starts again.
        let v = t(TimerKind::Pomodoro, Some(0), 130 * 60 + 10);
        assert_eq!(v.phase, "WORK");
        let v = t(TimerKind::Pomodoro, Some(0), 115 * 60);
        assert_eq!(v.phase, "LONG BREAK");
    }
}
