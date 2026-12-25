//! Reading a calendar file (iCalendar, RFC 5545) and finding the next event:
//! repeating events with their exceptions, single moved or cancelled
//! occurrences, all-day events and time zones.
use chrono::{Datelike, Duration, Months, NaiveDate, NaiveDateTime, TimeZone, Weekday};
use chrono_tz::Tz;
use std::collections::HashSet;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// In this computer's time.
    pub start: NaiveDateTime,
    pub all_day: bool,
    pub title: String,
}

/// Most periods of one repeat rule that are looked through.
const MAX_PERIODS: u32 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    /// No zone given: the time on this computer's clock.
    Local,
    Utc,
    Named(Tz),
    /// A zone only the file knows, by its place in `Calendar::zones`.
    Own(usize),
}

/// A time as written in the file.
#[derive(Clone, Debug)]
struct Stamp {
    wall: NaiveDateTime,
    date: bool,
    utc: bool,
    tzid: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Freq {
    Secondly,
    Minutely,
    Hourly,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug)]
struct Rule {
    freq: Freq,
    interval: u32,
    count: Option<u32>,
    until: Option<Stamp>,
    by_day: Vec<(Option<i32>, Weekday)>,
    by_month_day: Vec<i32>,
    by_year_day: Vec<i32>,
    by_month: Vec<u32>,
    by_set_pos: Vec<i32>,
    week_start: Weekday,
}

#[derive(Debug, Default)]
struct Entry {
    uid: String,
    start: Option<Stamp>,
    title: String,
    rule: Option<Rule>,
    extra: Vec<Stamp>,
    excluded: Vec<Stamp>,
    /// Set on a changed single occurrence of a repeating event.
    replaces: Option<Stamp>,
    cancelled: bool,
}

#[derive(Debug)]
struct Observance {
    start: NaiveDateTime,
    from: i32,
    to: i32,
    rule: Option<Rule>,
    extra: Vec<NaiveDateTime>,
}

#[derive(Debug, Default)]
struct OwnZone {
    id: String,
    changes: Vec<Observance>,
}

#[derive(Debug, Default)]
pub struct Calendar {
    entries: Vec<Entry>,
    zones: Vec<OwnZone>,
}

// ---- reading the file ----------------------------------------------------

/// Lines with the continuation lines joined back on.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for l in text.trim_start_matches('\u{feff}').split('\n') {
        let l = l.strip_suffix('\r').unwrap_or(l);
        match l.strip_prefix([' ', '\t']) {
            Some(cont) if !lines.is_empty() => {
                if let Some(last) = lines.last_mut() {
                    last.push_str(cont);
                }
            }
            _ => lines.push(l.to_owned()),
        }
    }
    lines
}

/// Name, parameters and value of one line. Quoted parameter values may hold
/// ':' and ';'.
fn property(line: &str) -> Option<(String, Vec<(String, String)>, &str)> {
    let mut quoted = false;
    let mut parts = Vec::new();
    let mut from = 0;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&line[from..i]);
                from = i + 1;
            }
            ':' if !quoted => {
                parts.push(&line[from..i]);
                let name = parts[0].trim().to_ascii_uppercase();
                let params = parts[1..]
                    .iter()
                    .filter_map(|p| p.split_once('='))
                    .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"').to_owned()))
                    .collect();
                return Some((name, params, &line[i + 1..]));
            }
            _ => {}
        }
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push(' '),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn stamp(value: &str, tzid: Option<&str>) -> Option<Stamp> {
    // A period ("start/end") stands for its start.
    let v = value.trim().split('/').next()?;
    if v.len() == 8 {
        let d = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some(Stamp {
            wall: d.and_hms_opt(0, 0, 0)?,
            date: true,
            utc: false,
            tzid: None,
        });
    }
    let utc = v.ends_with(['Z', 'z']);
    let wall =
        NaiveDateTime::parse_from_str(v.trim_end_matches(['Z', 'z']), "%Y%m%dT%H%M%S").ok()?;
    Some(Stamp {
        wall,
        date: false,
        utc,
        tzid: tzid.filter(|_| !utc).map(str::to_owned),
    })
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// None for a rule this can't follow; the event then stands only once,
/// rather than on days it may not happen.
fn rule(value: &str) -> Option<Rule> {
    let mut freq = None;
    let mut r = Rule {
        freq: Freq::Daily,
        interval: 1,
        count: None,
        until: None,
        by_day: Vec::new(),
        by_month_day: Vec::new(),
        by_year_day: Vec::new(),
        by_month: Vec::new(),
        by_set_pos: Vec::new(),
        week_start: Weekday::Mon,
    };
    fn numbers<T: FromStr>(v: &str) -> Option<Vec<T>> {
        v.split(',').map(|n| n.trim().parse().ok()).collect()
    }
    for part in value.trim().split(';').filter(|p| !p.is_empty()) {
        let (key, v) = part.split_once('=')?;
        let v = v.to_ascii_uppercase();
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = Some(match v.as_str() {
                    "SECONDLY" => Freq::Secondly,
                    "MINUTELY" => Freq::Minutely,
                    "HOURLY" => Freq::Hourly,
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                })
            }
            "INTERVAL" => r.interval = v.parse::<u32>().ok()?.max(1),
            "COUNT" => r.count = Some(v.parse().ok()?),
            "UNTIL" => r.until = Some(stamp(&v, None)?),
            "WKST" => r.week_start = weekday(&v)?,
            "BYDAY" => {
                for d in v.split(',') {
                    let d = d.trim();
                    let at = d.len().checked_sub(2)?;
                    let nth = match d.get(..at)? {
                        "" => None,
                        n => Some(n.parse::<i32>().ok()?),
                    };
                    r.by_day.push((nth, weekday(d.get(at..)?)?));
                }
            }
            "BYMONTHDAY" => r.by_month_day = numbers(&v)?,
            "BYYEARDAY" => r.by_year_day = numbers(&v)?,
            "BYMONTH" => r.by_month = numbers(&v)?,
            "BYSETPOS" => r.by_set_pos = numbers(&v)?,
            // The time of day stays that of the first one.
            "BYHOUR" | "BYMINUTE" | "BYSECOND" => {}
            _ => return None,
        }
    }
    r.freq = freq?;
    Some(r)
}

/// "+0130" or "-050000" in seconds.
fn utc_offset(v: &str) -> Option<i32> {
    let v = v.trim();
    let sign = if v.starts_with('-') { -1 } else { 1 };
    let d = v.trim_start_matches(['+', '-']);
    let n = |a: usize| d.get(a..a + 2)?.parse::<i32>().ok();
    Some(sign * (n(0)? * 3600 + n(2)? * 60 + n(4).unwrap_or(0)))
}

/// The time zone database's zone for a TZID, also written with a prefix
/// such as "/mozilla.org/20050126_1/Europe/Berlin".
fn named_zone(id: &str) -> Option<Tz> {
    if let Ok(z) = Tz::from_str(id) {
        return Some(z);
    }
    let parts: Vec<&str> = id.split('/').collect();
    (2..=3)
        .filter_map(|n| parts.len().checked_sub(n))
        .find_map(|at| Tz::from_str(&parts[at..].join("/")).ok())
}

/// None when the text isn't a calendar at all.
pub fn parse(text: &str) -> Option<Calendar> {
    let mut cal = Calendar::default();
    let mut inside: Vec<String> = Vec::new();
    let mut entry = Entry::default();
    let mut zone = OwnZone::default();
    let mut change: Option<Observance> = None;
    let mut found = false;
    for line in unfold(text) {
        let Some((name, params, value)) = property(&line) else {
            continue;
        };
        let part = value.trim().to_ascii_uppercase();
        if name == "BEGIN" {
            found |= part == "VCALENDAR" || part == "VEVENT";
            match part.as_str() {
                "VEVENT" => entry = Entry::default(),
                "VTIMEZONE" => zone = OwnZone::default(),
                "STANDARD" | "DAYLIGHT" => {
                    change = Some(Observance {
                        start: NaiveDateTime::MIN,
                        from: 0,
                        to: 0,
                        rule: None,
                        extra: Vec::new(),
                    })
                }
                _ => {}
            }
            inside.push(part);
            continue;
        }
        if name == "END" {
            if let Some(at) = inside.iter().rposition(|c| *c == part) {
                inside.truncate(at);
            }
            match part.as_str() {
                "VEVENT" => cal.entries.push(std::mem::take(&mut entry)),
                "VTIMEZONE" => cal.zones.push(std::mem::take(&mut zone)),
                "STANDARD" | "DAYLIGHT" => zone.changes.extend(change.take()),
                _ => {}
            }
            continue;
        }
        let tzid = params
            .iter()
            .find(|(k, _)| k == "TZID")
            .map(|(_, v)| v.as_str());
        match inside.last().map(String::as_str) {
            // Reminders inside an event have their own SUMMARY and so on:
            // only the event's own lines count.
            Some("VEVENT") => match name.as_str() {
                "UID" => entry.uid = value.trim().to_owned(),
                "SUMMARY" => entry.title = unescape(value),
                "DTSTART" => entry.start = stamp(value, tzid),
                "RRULE" => entry.rule = rule(value),
                "RECURRENCE-ID" => entry.replaces = stamp(value, tzid),
                "STATUS" => entry.cancelled = part == "CANCELLED",
                "EXDATE" => entry
                    .excluded
                    .extend(value.split(',').filter_map(|v| stamp(v, tzid))),
                "RDATE" => entry
                    .extra
                    .extend(value.split(',').filter_map(|v| stamp(v, tzid))),
                _ => {}
            },
            Some("VTIMEZONE") if name == "TZID" => zone.id = value.trim().to_owned(),
            Some("STANDARD" | "DAYLIGHT") => {
                let Some(c) = change.as_mut() else { continue };
                match name.as_str() {
                    "DTSTART" => c.start = stamp(value, None).map_or(c.start, |s| s.wall),
                    "TZOFFSETFROM" => c.from = utc_offset(value).unwrap_or(c.from),
                    "TZOFFSETTO" => c.to = utc_offset(value).unwrap_or(c.to),
                    "RRULE" => c.rule = rule(value),
                    "RDATE" => c.extra.extend(
                        value
                            .split(',')
                            .filter_map(|v| stamp(v, None).map(|s| s.wall)),
                    ),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    found.then_some(cal)
}

// ---- repeating -----------------------------------------------------------

fn month_length(y: i32, m: u32) -> u32 {
    let next = if m == 12 {
        NaiveDate::from_ymd_opt(y + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(y, m + 1, 1)
    };
    next.and_then(|d| d.pred_opt()).map_or(31, |d| d.day())
}

impl Rule {
    /// Whether day `at` (from 1) of `len` is named by a BYMONTHDAY-like list.
    fn listed(list: &[i32], at: u32, len: u32) -> bool {
        list.is_empty()
            || list
                .iter()
                .any(|&n| n == at as i32 || n == at as i32 - len as i32 - 1)
    }

    /// Whether the weekday rules allow day `at` of a span of `len` days (a
    /// month or a year), for "second Monday" and "last Friday".
    fn weekday_at(&self, d: NaiveDate, at: u32, len: u32) -> bool {
        self.by_day.is_empty()
            || self.by_day.iter().any(|&(nth, w)| {
                w == d.weekday()
                    && match nth {
                        None => true,
                        Some(n) if n > 0 => (at - 1) / 7 + 1 == n as u32,
                        Some(n) => (len - at) / 7 + 1 == n.unsigned_abs(),
                    }
            })
    }

    fn month_dates(&self, y: i32, m: u32, fallback: u32, out: &mut Vec<NaiveDate>) {
        if !self.by_month.is_empty() && !self.by_month.contains(&m) {
            return;
        }
        if self.by_day.is_empty() && self.by_month_day.is_empty() {
            out.extend(NaiveDate::from_ymd_opt(y, m, fallback));
            return;
        }
        let len = month_length(y, m);
        out.extend((1..=len).filter_map(|day| {
            let d = NaiveDate::from_ymd_opt(y, m, day)?;
            (Self::listed(&self.by_month_day, day, len) && self.weekday_at(d, day, len))
                .then_some(d)
        }));
    }

    /// Whether a day passes the rules that only narrow short periods.
    fn allows(&self, d: NaiveDate) -> bool {
        (self.by_month.is_empty() || self.by_month.contains(&d.month()))
            && Self::listed(
                &self.by_month_day,
                d.day(),
                month_length(d.year(), d.month()),
            )
            && (self.by_day.is_empty() || self.by_day.iter().any(|&(_, w)| w == d.weekday()))
    }

    /// The times in period `k` counted from `start`, in order. None past the
    /// last date there is.
    fn period(&self, start: NaiveDateTime, k: u32) -> Option<Vec<NaiveDateTime>> {
        let step = i64::from(self.interval) * i64::from(k);
        let first = start.date();
        let mut days = Vec::new();
        match self.freq {
            Freq::Secondly | Freq::Minutely | Freq::Hourly => {
                let unit = match self.freq {
                    Freq::Secondly => 1,
                    Freq::Minutely => 60,
                    _ => 3600,
                };
                let t =
                    start.checked_add_signed(Duration::try_seconds(step.checked_mul(unit)?)?)?;
                return Some(if self.allows(t.date()) {
                    vec![t]
                } else {
                    Vec::new()
                });
            }
            Freq::Daily => {
                let d = first.checked_add_signed(Duration::try_days(step)?)?;
                if self.allows(d) {
                    days.push(d);
                }
            }
            Freq::Weekly => {
                let back = (first.weekday().num_days_from_monday() + 7
                    - self.week_start.num_days_from_monday())
                    % 7;
                let week = first
                    .checked_sub_signed(Duration::days(i64::from(back)))?
                    .checked_add_signed(Duration::try_days(step.checked_mul(7)?)?)?;
                for i in 0..7 {
                    let d = week.checked_add_signed(Duration::days(i))?;
                    let named = if self.by_day.is_empty() {
                        d.weekday() == first.weekday()
                    } else {
                        self.by_day.iter().any(|&(_, w)| w == d.weekday())
                    };
                    if named && (self.by_month.is_empty() || self.by_month.contains(&d.month())) {
                        days.push(d);
                    }
                }
            }
            Freq::Monthly => {
                let m = first
                    .with_day(1)?
                    .checked_add_months(Months::new(u32::try_from(step).ok()?))?;
                self.month_dates(m.year(), m.month(), first.day(), &mut days);
            }
            Freq::Yearly => {
                let y = first.year().checked_add(i32::try_from(step).ok()?)?;
                NaiveDate::from_ymd_opt(y, 1, 1)?;
                let len = if NaiveDate::from_ymd_opt(y, 2, 29).is_some() {
                    366
                } else {
                    365
                };
                if !self.by_year_day.is_empty()
                    || (self.by_month.is_empty() && !self.by_day.is_empty())
                {
                    // Counted through the whole year.
                    days.extend((1..=len).filter_map(|n| {
                        let d = NaiveDate::from_yo_opt(y, n)?;
                        (Self::listed(&self.by_year_day, n, len)
                            && self.weekday_at(d, n, len)
                            && self.allows_month(d))
                        .then_some(d)
                    }));
                } else if !self.by_month.is_empty() {
                    for m in 1..=12 {
                        self.month_dates(y, m, first.day(), &mut days);
                    }
                } else if !self.by_month_day.is_empty() {
                    for m in 1..=12 {
                        self.month_dates(y, m, first.day(), &mut days);
                    }
                } else {
                    days.extend(NaiveDate::from_ymd_opt(y, first.month(), first.day()));
                }
            }
        }
        Some(days.into_iter().map(|d| d.and_time(start.time())).collect())
    }

    fn allows_month(&self, d: NaiveDate) -> bool {
        (self.by_month.is_empty() || self.by_month.contains(&d.month()))
            && Self::listed(
                &self.by_month_day,
                d.day(),
                month_length(d.year(), d.month()),
            )
    }

    /// How many whole periods lie between `start` and `from`, less one.
    fn periods_before(&self, start: NaiveDateTime, from: NaiveDateTime) -> u32 {
        if from <= start {
            return 0;
        }
        let secs = (from - start).num_seconds();
        let months = i64::from(from.year() - start.year()) * 12 + i64::from(from.month())
            - i64::from(start.month());
        let n = match self.freq {
            Freq::Secondly => secs,
            Freq::Minutely => secs / 60,
            Freq::Hourly => secs / 3600,
            Freq::Daily => secs / 86_400,
            Freq::Weekly => secs / (7 * 86_400),
            Freq::Monthly => months,
            Freq::Yearly => months / 12,
        };
        u32::try_from(n / i64::from(self.interval) - 1).unwrap_or(0)
    }

    /// Every time the rule gives from `from` on, in order, with `start`
    /// (the first one) counted. `until` is in the same clock as `start`.
    fn occurrences<'a>(
        &'a self,
        start: NaiveDateTime,
        until: Option<NaiveDateTime>,
        from: NaiveDateTime,
    ) -> impl Iterator<Item = NaiveDateTime> + 'a {
        // With a COUNT they have to be counted from the beginning.
        let mut k = match self.count {
            Some(_) => 0,
            None => self.periods_before(start, from),
        };
        let mut left = self.count.unwrap_or(u32::MAX);
        let mut looked = 0;
        let mut pending: Vec<NaiveDateTime> = Vec::new();
        let mut first = Some(start);
        let mut over = false;
        std::iter::from_fn(move || loop {
            if left == 0 {
                return None;
            }
            if let Some(t) = first.take() {
                left -= 1;
                return Some(t);
            }
            if let Some(t) = pending.pop() {
                if until.is_some_and(|u| t > u) {
                    return None;
                }
                left -= 1;
                return Some(t);
            }
            if over || looked >= MAX_PERIODS {
                return None;
            }
            looked += 1;
            let Some(mut set) = self.period(start, k) else {
                over = true;
                continue;
            };
            k = k.saturating_add(1);
            if !self.by_set_pos.is_empty() {
                let n = set.len() as i32;
                let mut picked: Vec<NaiveDateTime> = self
                    .by_set_pos
                    .iter()
                    .filter_map(|&p| {
                        let i = if p > 0 { p - 1 } else { n + p };
                        set.get(usize::try_from(i).ok()?).copied()
                    })
                    .collect();
                picked.sort_unstable();
                picked.dedup();
                set = picked;
            }
            set.retain(|t| *t > start);
            set.reverse();
            pending = set;
        })
        .skip_while(move |t| *t < from)
    }
}

// ---- time zones ----------------------------------------------------------

impl OwnZone {
    /// Seconds east of UTC at this time on the zone's clock.
    fn offset(&self, wall: NaiveDateTime) -> i32 {
        let near = wall.checked_sub_signed(Duration::days(800)).unwrap_or(wall);
        let mut last: Option<(NaiveDateTime, i32)> = None;
        for c in &self.changes {
            let mut onsets: Vec<NaiveDateTime> = vec![c.start];
            onsets.extend(&c.extra);
            if let Some(r) = &c.rule {
                let until = r.until.as_ref().map(|u| u.wall);
                onsets.extend(
                    r.occurrences(c.start, until, near)
                        .take_while(|t| *t <= wall),
                );
                // A rule that ended long ago still says what holds since.
                if let Some(u) = until.filter(|u| *u < near) {
                    let from = u.checked_sub_signed(Duration::days(800)).unwrap_or(u);
                    onsets.extend(r.occurrences(c.start, until, from));
                }
            }
            for t in onsets.into_iter().filter(|t| *t <= wall) {
                if last.is_none_or(|(at, _)| t > at) {
                    last = Some((t, c.to));
                }
            }
        }
        match last {
            Some((_, to)) => to,
            None => self
                .changes
                .iter()
                .min_by_key(|c| c.start)
                .map_or(0, |c| c.from),
        }
    }
}

impl Calendar {
    fn zone(&self, s: &Stamp) -> Zone {
        if s.utc {
            return Zone::Utc;
        }
        let Some(id) = s.tzid.as_deref() else {
            return Zone::Local;
        };
        if let Some(z) = named_zone(id) {
            return Zone::Named(z);
        }
        self.zones
            .iter()
            .position(|z| z.id == id)
            .map_or(Zone::Local, Zone::Own)
    }

    fn to_utc<L: TimeZone>(&self, wall: NaiveDateTime, zone: Zone, local: &L) -> NaiveDateTime {
        fn resolve<Z: TimeZone>(z: &Z, wall: NaiveDateTime) -> NaiveDateTime {
            // A time that happens twice is the earlier one; one that the
            // clocks jump over is read with the offset from before.
            match z.from_local_datetime(&wall).earliest() {
                Some(t) => t.naive_utc(),
                None => {
                    let before = wall - Duration::days(1);
                    let shift = z
                        .from_local_datetime(&before)
                        .earliest()
                        .map_or(Duration::zero(), |t| before - t.naive_utc());
                    wall - shift
                }
            }
        }
        match zone {
            Zone::Utc => wall,
            Zone::Local => resolve(local, wall),
            Zone::Named(z) => resolve(&z, wall),
            Zone::Own(i) => wall - Duration::seconds(i64::from(self.zones[i].offset(wall))),
        }
    }

    /// The time this computer's clock shows then.
    fn here<L: TimeZone>(&self, wall: NaiveDateTime, zone: Zone, local: &L) -> NaiveDateTime {
        if zone == Zone::Local {
            return wall;
        }
        let utc = self.to_utc(wall, zone, local);
        local.from_utc_datetime(&utc).naive_local()
    }

    fn when<L: TimeZone>(&self, s: &Stamp, local: &L) -> NaiveDateTime {
        if s.date {
            s.wall
        } else {
            self.here(s.wall, self.zone(s), local)
        }
    }

    /// The UNTIL of a rule, on the clock of the event's start.
    fn until<L: TimeZone>(&self, u: &Stamp, zone: Zone, local: &L) -> NaiveDateTime {
        if u.date {
            return u.wall + Duration::days(1) - Duration::seconds(1);
        }
        if !u.utc {
            return u.wall;
        }
        match zone {
            Zone::Utc => u.wall,
            Zone::Local => local.from_utc_datetime(&u.wall).naive_local(),
            Zone::Named(z) => z.from_utc_datetime(&u.wall).naive_local(),
            Zone::Own(i) => u.wall + Duration::seconds(i64::from(self.zones[i].offset(u.wall))),
        }
    }

    /// The first event starting at or after `now` on this computer's clock
    /// (`local`). An all-day event counts for all of its day.
    pub fn next<L: TimeZone>(&self, now: NaiveDateTime, local: &L) -> Option<Event> {
        let today = now.date().and_time(chrono::NaiveTime::MIN);
        // Single occurrences that were moved or cancelled on their own.
        let replaced: HashSet<(&str, NaiveDateTime)> = self
            .entries
            .iter()
            .filter_map(|e| Some((e.uid.as_str(), self.when(e.replaces.as_ref()?, local))))
            .collect();
        let cancelled: HashSet<&str> = self
            .entries
            .iter()
            .filter(|e| e.cancelled && e.replaces.is_none() && !e.uid.is_empty())
            .map(|e| e.uid.as_str())
            .collect();
        let mut best: Option<Event> = None;
        for e in &self.entries {
            let Some(start) = &e.start else { continue };
            if e.cancelled || cancelled.contains(e.uid.as_str()) {
                continue;
            }
            let cutoff = if start.date { today } else { now };
            let zone = if start.date {
                Zone::Local
            } else {
                self.zone(start)
            };
            let excluded: Vec<(NaiveDateTime, bool)> = e
                .excluded
                .iter()
                .map(|x| (self.when(x, local), x.date))
                .collect();
            let stands = |wall: NaiveDateTime, at: NaiveDateTime| {
                !excluded.iter().any(|&(x, day)| {
                    if day {
                        x.date() == wall.date()
                    } else {
                        x == at
                    }
                }) && (e.replaces.is_some() || !replaced.contains(&(e.uid.as_str(), at)))
            };
            let at = |wall: NaiveDateTime| {
                if start.date {
                    wall
                } else {
                    self.here(wall, zone, local)
                }
            };
            // The clocks of two zones are never this far apart.
            let from = cutoff
                .checked_sub_signed(Duration::days(3))
                .unwrap_or(cutoff);
            let first = match &e.rule {
                Some(r) => {
                    let until = r.until.as_ref().map(|u| self.until(u, zone, local));
                    r.occurrences(start.wall, until, from)
                        .map(|w| (w, at(w)))
                        .find(|&(w, t)| t >= cutoff && stands(w, t))
                        .map(|(_, t)| t)
                }
                None => Some((start.wall, at(start.wall)))
                    .filter(|&(w, t)| t >= cutoff && stands(w, t))
                    .map(|(_, t)| t),
            };
            let added = e
                .extra
                .iter()
                .map(|x| (x.wall, self.when(x, local)))
                .filter(|&(w, t)| t >= cutoff && stands(w, t))
                .map(|(_, t)| t)
                .min();
            let Some(when) = first.into_iter().chain(added).min() else {
                continue;
            };
            if best.as_ref().is_none_or(|b| when < b.start) {
                best = Some(Event {
                    start: when,
                    all_day: start.date,
                    title: e.title.clone(),
                });
            }
        }
        best
    }
}

#[cfg(test)]
mod tests;
