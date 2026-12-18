//! Where the calendar and mail screens get their data: a calendar file and
//! a Maildir.
use chrono::{Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use std::path::{Path, PathBuf};

pub fn expand(path: &str) -> PathBuf {
    let p = path.trim();
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => PathBuf::from(h).join(rest),
        _ => PathBuf::from(p),
    }
}

// ---- calendar -----------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub start: NaiveDateTime,
    pub all_day: bool,
    pub title: String,
}

fn ics_time(value: &str, _params: &str) -> Option<(NaiveDateTime, bool)> {
    let v = value.trim();
    if v.len() == 8 {
        let d = NaiveDate::parse_from_str(&v[..8], "%Y%m%d").ok()?;
        return Some((d.and_hms_opt(0, 0, 0)?, true));
    }
    let utc = v.ends_with('Z');
    let t = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let t = if utc {
        Utc.from_utc_datetime(&t)
            .with_timezone(&Local)
            .naive_local()
    } else {
        t
    };
    Some((t, false))
}

fn add_months(t: NaiveDateTime, n: u32) -> Option<NaiveDateTime> {
    t.checked_add_months(chrono::Months::new(n))
}

type Pending = (Option<(NaiveDateTime, bool)>, String, Option<String>);

/// The first event starting at or after `now` (all-day events count for
/// all of their day). Repeats of DAILY, WEEKLY, MONTHLY and YEARLY rules are
/// followed with INTERVAL and UNTIL; other rule parts are ignored.
pub fn next_event(ics: &str, now: NaiveDateTime) -> Option<Event> {
    let mut lines: Vec<String> = Vec::new();
    for l in ics.lines() {
        match l.strip_prefix([' ', '\t']) {
            Some(cont) if !lines.is_empty() => lines.last_mut()?.push_str(cont),
            _ => lines.push(l.trim_end().to_owned()),
        }
    }
    let mut best: Option<Event> = None;
    let mut cur: Option<Pending> = None;
    for l in &lines {
        if l == "BEGIN:VEVENT" {
            cur = Some((None, String::new(), None));
        } else if l == "END:VEVENT" {
            if let Some((Some((start, all_day)), title, rrule)) = cur.take() {
                let ev = occurrence(start, all_day, rrule.as_deref(), now).map(|start| Event {
                    start,
                    all_day,
                    title: unescape(&title),
                });
                if let Some(ev) = ev {
                    if best.as_ref().is_none_or(|b| ev.start < b.start) {
                        best = Some(ev);
                    }
                }
            }
        } else if let Some(c) = cur.as_mut() {
            let (key, value) = match l.split_once(':') {
                Some(kv) => kv,
                None => continue,
            };
            let (name, params) = key.split_once(';').unwrap_or((key, ""));
            match name {
                "DTSTART" => c.0 = ics_time(value, params),
                "SUMMARY" => c.1 = value.to_owned(),
                "RRULE" => c.2 = Some(value.to_owned()),
                _ => {}
            }
        }
    }
    best
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

fn occurrence(
    start: NaiveDateTime,
    all_day: bool,
    rrule: Option<&str>,
    now: NaiveDateTime,
) -> Option<NaiveDateTime> {
    let cutoff = if all_day {
        now.date().and_hms_opt(0, 0, 0)?
    } else {
        now
    };
    if start >= cutoff {
        return Some(start);
    }
    let rule = rrule?;
    let part = |k: &str| {
        rule.split(';')
            .find_map(|p| p.strip_prefix(k)?.strip_prefix('='))
    };
    let interval: u32 = part("INTERVAL")
        .and_then(|i| i.parse().ok())
        .unwrap_or(1)
        .max(1);
    let until = part("UNTIL").and_then(|u| ics_time(u, "").map(|t| t.0));
    let step = |t: NaiveDateTime| match part("FREQ")? {
        "DAILY" => t.checked_add_signed(Duration::days(interval as i64)),
        "WEEKLY" => t.checked_add_signed(Duration::weeks(interval as i64)),
        "MONTHLY" => add_months(t, interval),
        "YEARLY" => add_months(t, 12 * interval),
        _ => None,
    };
    let mut t = start;
    for _ in 0..5000 {
        t = step(t)?;
        if until.is_some_and(|u| t > u) {
            return None;
        }
        if t >= cutoff {
            return Some(t);
        }
    }
    None
}

pub fn calendar(path: &str, now: NaiveDateTime) -> Result<Option<Event>, String> {
    let text =
        std::fs::read_to_string(expand(path)).map_err(|_| "Can't read the file".to_owned())?;
    Ok(next_event(&text, now))
}

// ---- mail ---------------------------------------------------------------

/// Unread messages in a Maildir, or in every Maildir below `root`: the files
/// in each `new` folder. Trash, junk, spam, drafts and sent are skipped.
pub fn unread_mail(root: &Path) -> Option<u32> {
    fn walk(dir: &Path, depth: u32, n: &mut u32, found: &mut bool) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !e.path().is_dir()
                || ["trash", "junk", "spam", "drafts", "sent"]
                    .iter()
                    .any(|s| name.contains(s))
            {
                continue;
            }
            if name == "new" {
                *found = true;
                *n += std::fs::read_dir(e.path()).map_or(0, |r| {
                    r.flatten().filter(|f| f.path().is_file()).count() as u32
                });
            } else if depth > 0 && name != "cur" && name != "tmp" {
                walk(&e.path(), depth - 1, n, found);
            }
        }
    }
    let (mut n, mut found) = (0, false);
    walk(root, 4, &mut n, &mut found);
    found.then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, 0)
            .unwrap()
    }

    const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20261218T080000\r\nSUMMARY:Past\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261219T093000\r\nSUMMARY:Long\r\n  title\\, folded\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART;VALUE=DATE:20261220\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nDTSTART:20261201T100000\r\nRRULE:FREQ=WEEKLY;INTERVAL=2\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn next_event_skips_the_past_and_follows_repeats() {
        let e = next_event(ICS, at(2026, 12, 18, 12, 0)).unwrap();
        // Standup: Dec 1, then every second week: Dec 15, Dec 29. Dec 19 comes first.
        assert_eq!(e.title, "Long title, folded");
        assert_eq!(e.start, at(2026, 12, 19, 9, 30));
        let e = next_event(ICS, at(2026, 12, 19, 10, 0)).unwrap();
        assert!(e.all_day);
        assert_eq!(e.title, "Holiday");
        let e = next_event(ICS, at(2026, 12, 21, 0, 0)).unwrap();
        assert_eq!(
            (e.title.as_str(), e.start),
            ("Standup", at(2026, 12, 29, 10, 0))
        );
        assert!(next_event("garbage", at(2026, 1, 1, 0, 0)).is_none());
        // An all-day event still counts on its own day.
        let e = next_event(ICS, at(2026, 12, 20, 15, 0)).unwrap();
        assert_eq!(e.title, "Holiday");
    }

    #[test]
    fn repeat_ends_at_until() {
        let ics = "BEGIN:VEVENT\nDTSTART:20260101T100000\nRRULE:FREQ=DAILY;UNTIL=20260105T000000\nSUMMARY:X\nEND:VEVENT\n";
        assert!(next_event(ics, at(2026, 1, 3, 12, 0)).is_some());
        assert!(next_event(ics, at(2026, 1, 6, 12, 0)).is_none());
    }

    #[test]
    fn calendar_file_errors() {
        assert!(calendar("/nonexistent/file.ics", at(2026, 1, 1, 0, 0)).is_err());
    }

    #[test]
    fn maildir_counts_new_messages() {
        let root = std::env::temp_dir().join(format!("nd75-mail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (dir, n) in [
            ("a/INBOX/new", 3),
            ("a/INBOX/cur", 5),
            ("b/INBOX/new", 2),
            ("b/Trash/new", 9),
        ] {
            let d = root.join(dir);
            std::fs::create_dir_all(&d).unwrap();
            for i in 0..n {
                std::fs::write(d.join(format!("m{i}")), "x").unwrap();
            }
        }
        assert_eq!(unread_mail(&root), Some(5));
        assert_eq!(unread_mail(&root.join("a/INBOX")), Some(3));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(unread_mail(&root), None);
    }
}
