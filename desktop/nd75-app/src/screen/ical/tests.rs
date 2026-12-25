//! Samples shaped like the exports of Google Calendar, Outlook and Nextcloud.
use super::*;
use chrono_tz::Europe::Stockholm;

fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
}

/// The next event's title and start, on a computer set to Stockholm.
fn next(ics: &str, now: NaiveDateTime) -> Option<(String, NaiveDateTime)> {
    let cal = parse(ics).expect("a calendar");
    cal.next(now, &Stockholm).map(|e| (e.title, e.start))
}

fn found(title: &str, t: NaiveDateTime) -> Option<(String, NaiveDateTime)> {
    Some((title.to_owned(), t))
}

fn wrap(events: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{events}END:VCALENDAR\r\n")
}

fn event(lines: &str) -> String {
    format!("BEGIN:VEVENT\r\n{lines}\r\nEND:VEVENT\r\n")
}

/// Every occurrence from `now` on, by asking again just after each.
fn list(ics: &str, mut now: NaiveDateTime, n: usize) -> Vec<NaiveDateTime> {
    let mut out = Vec::new();
    while out.len() < n {
        let Some((_, t)) = next(ics, now) else { break };
        out.push(t);
        now = t + Duration::seconds(1);
    }
    out
}

fn days(ics: &str, now: NaiveDateTime, n: usize) -> Vec<String> {
    list(ics, now, n)
        .iter()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .collect()
}

// A Google Calendar export: UTC and TZID times, folded lines, a moved and a
// cancelled occurrence, an all-day event and a reminder.
const GOOGLE: &str = "BEGIN:VCALENDAR\r
PRODID:-//Google Inc//Google Calendar 70.9054//EN\r
VERSION:2.0\r
CALSCALE:GREGORIAN\r
X-WR-TIMEZONE:Europe/Stockholm\r
BEGIN:VTIMEZONE\r
TZID:Europe/Stockholm\r
BEGIN:DAYLIGHT\r
TZOFFSETFROM:+0100\r
TZOFFSETTO:+0200\r
TZNAME:CEST\r
DTSTART:19700329T020000\r
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r
END:DAYLIGHT\r
BEGIN:STANDARD\r
TZOFFSETFROM:+0200\r
TZOFFSETTO:+0100\r
TZNAME:CET\r
DTSTART:19701025T030000\r
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r
END:STANDARD\r
END:VTIMEZONE\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Stockholm:20240108T091500\r
DTEND;TZID=Europe/Stockholm:20240108T093000\r
RRULE:FREQ=WEEKLY;WKST=MO;UNTIL=20271231T225959Z;BYDAY=MO,WE\r
EXDATE;TZID=Europe/Stockholm:20261221T091500\r
DTSTAMP:20261201T101010Z\r
UID:standup@google.com\r
STATUS:CONFIRMED\r
SUMMARY:Standup with the whole team\\, including everyone from the other \r
 floor\r
BEGIN:VALARM\r
ACTION:DISPLAY\r
DESCRIPTION:This is an event reminder\r
SUMMARY:Alarm\r
TRIGGER:-P0DT0H10M0S\r
END:VALARM\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Stockholm:20261223T110000\r
RECURRENCE-ID;TZID=Europe/Stockholm:20261223T091500\r
UID:standup@google.com\r
SUMMARY:Standup moved\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Stockholm:20261228T091500\r
RECURRENCE-ID;TZID=Europe/Stockholm:20261228T091500\r
UID:standup@google.com\r
STATUS:CANCELLED\r
SUMMARY:Standup\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART:20261222T140000Z\r
DTEND:20261222T150000Z\r
UID:call@google.com\r
SUMMARY:Call\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;VALUE=DATE:20261224\r
DTEND;VALUE=DATE:20261225\r
UID:eve@google.com\r
SUMMARY:Christmas Eve\r
END:VEVENT\r
END:VCALENDAR\r
";

#[test]
fn a_google_export() {
    // Monday the 21st is left out by EXDATE: the call on the 22nd is next,
    // its UTC time shown on the computer's clock.
    assert_eq!(
        next(GOOGLE, at(2026, 12, 19, 8, 0)),
        found("Call", at(2026, 12, 22, 15, 0))
    );
    // Wednesday's was moved from 09:15 to 11:00.
    assert_eq!(
        next(GOOGLE, at(2026, 12, 23, 0, 0)),
        found("Standup moved", at(2026, 12, 23, 11, 0))
    );
    assert_eq!(
        next(GOOGLE, at(2026, 12, 23, 12, 0)),
        found("Christmas Eve", at(2026, 12, 24, 0, 0))
    );
    // An all-day event counts for all of its day.
    assert_eq!(
        next(GOOGLE, at(2026, 12, 24, 18, 0)),
        found("Christmas Eve", at(2026, 12, 24, 0, 0))
    );
    // Monday the 28th is cancelled, so Wednesday the 30th. The reminder's
    // own SUMMARY doesn't become the title, and the folded line is whole.
    assert_eq!(
        next(GOOGLE, at(2026, 12, 25, 0, 0)),
        found(
            "Standup with the whole team, including everyone from the other floor",
            at(2026, 12, 30, 9, 15)
        )
    );
    // Over the change to summer time the meeting stays at 09:15.
    assert_eq!(
        next(GOOGLE, at(2027, 3, 29, 0, 0)).unwrap().1,
        at(2027, 3, 29, 9, 15)
    );
    // Past UNTIL the series is over.
    assert_eq!(next(GOOGLE, at(2028, 1, 1, 0, 0)), None);
}

// Outlook names zones its own way and describes them in the file.
const OUTLOOK: &str = "BEGIN:VCALENDAR\r
PRODID:-//Microsoft Corporation//Outlook 16.0 MIMEDIR//EN\r
VERSION:2.0\r
METHOD:PUBLISH\r
X-MS-OLK-FORCEINSPECTOROPEN:TRUE\r
BEGIN:VTIMEZONE\r
TZID:Eastern Standard Time\r
BEGIN:STANDARD\r
DTSTART:16011104T020000\r
RRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r
TZOFFSETFROM:-0400\r
TZOFFSETTO:-0500\r
END:STANDARD\r
BEGIN:DAYLIGHT\r
DTSTART:16010311T020000\r
RRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r
TZOFFSETFROM:-0500\r
TZOFFSETTO:-0400\r
END:DAYLIGHT\r
END:VTIMEZONE\r
BEGIN:VEVENT\r
CLASS:PUBLIC\r
DTSTART;TZID=\"Eastern Standard Time\":20260106T100000\r
DTEND;TZID=\"Eastern Standard Time\":20260106T110000\r
ORGANIZER;CN=\"Boss: the one; upstairs\":mailto:boss@example.com\r
RRULE:FREQ=MONTHLY;BYDAY=TU;BYSETPOS=1;COUNT=24\r
SUMMARY;LANGUAGE=en-us:Monthly review\r
UID:040000008200E00074C5B7101A82E008\r
X-MICROSOFT-CDO-BUSYSTATUS:BUSY\r
END:VEVENT\r
END:VCALENDAR\r
";

#[test]
fn an_outlook_export() {
    // 10:00 in New York is 16:00 in Stockholm.
    assert_eq!(
        next(OUTLOOK, at(2026, 1, 1, 0, 0)),
        found("Monthly review", at(2026, 1, 6, 16, 0))
    );
    // In the weeks where only America has gone to summer time it is 15:00.
    let ics = OUTLOOK.replace("BYDAY=TU;BYSETPOS=1", "BYDAY=TU;BYSETPOS=2");
    assert_eq!(
        next(&ics, at(2026, 3, 1, 0, 0)).unwrap().1,
        at(2026, 3, 10, 15, 0)
    );
    // First Tuesday of each month, 24 of them.
    assert_eq!(
        days(OUTLOOK, at(2027, 9, 1, 0, 0), 9),
        ["2027-09-07", "2027-10-05", "2027-11-02", "2027-12-07"]
    );
}

// Nextcloud: CANCELLED events, several EXDATEs on one line, RDATE.
#[test]
fn a_nextcloud_export() {
    let ics = wrap(&[
        event("UID:a\r\nDTSTART;TZID=Europe/Berlin:20261201T180000\r\nRRULE:FREQ=DAILY;COUNT=40\r\nEXDATE;TZID=Europe/Berlin:20261219T180000,20261220T180000\r\nEXDATE;TZID=Europe/Berlin:20261221T180000\r\nSUMMARY:Feed the cat"),
        event("UID:b\r\nDTSTART;TZID=Europe/Berlin:20261220T090000\r\nSTATUS:CANCELLED\r\nSUMMARY:Cancelled trip"),
        event("UID:c\r\nDTSTART:20260101T070000\r\nRDATE:20261221T073000,20261230T073000\r\nSUMMARY:Extra day"),
    ]
    .concat());
    assert_eq!(
        next(&ics, at(2026, 12, 19, 0, 0)),
        found("Extra day", at(2026, 12, 21, 7, 30))
    );
    assert_eq!(
        next(&ics, at(2026, 12, 21, 8, 0)),
        found("Feed the cat", at(2026, 12, 22, 18, 0))
    );
    // COUNT=40 from 1 December: the last is 9 January, exceptions included.
    assert_eq!(
        next(&ics, at(2027, 1, 9, 0, 0)).unwrap().1,
        at(2027, 1, 9, 18, 0)
    );
    assert_eq!(next(&ics, at(2027, 1, 10, 0, 0)), None);
}

#[test]
fn a_cancelled_series_takes_its_moved_days_with_it() {
    let ics = wrap(&[
        event("UID:x\r\nDTSTART:20261201T100000\r\nRRULE:FREQ=DAILY\r\nSTATUS:CANCELLED\r\nSUMMARY:Gone"),
        event("UID:x\r\nDTSTART:20261222T100000\r\nRECURRENCE-ID:20261221T100000\r\nSUMMARY:Also gone"),
    ]
    .concat());
    assert_eq!(next(&ics, at(2026, 12, 19, 0, 0)), None);
}

#[test]
fn repeat_rules() {
    let case = |start: &str, rule: &str| {
        wrap(&event(&format!(
            "DTSTART:{start}\r\nRRULE:{rule}\r\nSUMMARY:X"
        )))
    };
    let from = at(2026, 1, 1, 0, 0);
    // COUNT counts from the start, not from today.
    let c = case("20260105T100000", "FREQ=WEEKLY;COUNT=3");
    assert_eq!(
        days(&c, from, 9),
        ["2026-01-05", "2026-01-12", "2026-01-19"]
    );
    assert_eq!(next(&c, at(2026, 2, 1, 0, 0)), None);
    // Second and last weekday of a month.
    let c = case("20260113T100000", "FREQ=MONTHLY;BYDAY=2TU");
    assert_eq!(
        days(&c, from, 3),
        ["2026-01-13", "2026-02-10", "2026-03-10"]
    );
    let c = case("20260130T100000", "FREQ=MONTHLY;BYDAY=-1FR");
    assert_eq!(
        days(&c, from, 3),
        ["2026-01-30", "2026-02-27", "2026-03-27"]
    );
    // Last working day of the month.
    let c = case(
        "20260130T100000",
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
    );
    assert_eq!(
        days(&c, from, 3),
        ["2026-01-30", "2026-02-27", "2026-03-31"]
    );
    // Days of the month, from either end. A 31st skips short months.
    let c = case("20260115T100000", "FREQ=MONTHLY;BYMONTHDAY=15,-1");
    assert_eq!(
        days(&c, from, 4),
        ["2026-01-15", "2026-01-31", "2026-02-15", "2026-02-28"]
    );
    let c = case("20260131T100000", "FREQ=MONTHLY");
    assert_eq!(
        days(&c, from, 3),
        ["2026-01-31", "2026-03-31", "2026-05-31"]
    );
    // Friday the 13th.
    let c = case("20260213T100000", "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13");
    assert_eq!(
        days(&c, from, 3),
        ["2026-02-13", "2026-03-13", "2026-11-13"]
    );
    // Yearly: a date, a weekday of a month, a weekday of the year, 29 February.
    let c = case("19800521T090000", "FREQ=YEARLY");
    assert_eq!(days(&c, from, 2), ["2026-05-21", "2027-05-21"]);
    let c = case("20201126T090000", "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH");
    assert_eq!(days(&c, from, 2), ["2026-11-26", "2027-11-25"]);
    let c = case("20260105T090000", "FREQ=YEARLY;BYDAY=20MO");
    assert_eq!(
        days(&c, at(2026, 2, 1, 0, 0), 2),
        ["2026-05-18", "2027-05-17"]
    );
    let c = case("20240229T090000", "FREQ=YEARLY");
    assert_eq!(days(&c, from, 2), ["2028-02-29", "2032-02-29"]);
    // Every second week, on two days; where the week starts matters.
    let mo = case(
        "19970805T090000",
        "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO",
    );
    let su = mo.replace("WKST=MO", "WKST=SU");
    let from97 = at(1997, 1, 1, 0, 0);
    assert_eq!(
        days(&mo, from97, 9),
        ["1997-08-05", "1997-08-10", "1997-08-19", "1997-08-24"]
    );
    assert_eq!(
        days(&su, from97, 9),
        ["1997-08-05", "1997-08-17", "1997-08-19", "1997-08-31"]
    );
    // Every third day, years after the start.
    let c = case("20100101T100000", "FREQ=DAILY;INTERVAL=3");
    let d = days(&c, from, 2);
    assert_eq!(d, ["2026-01-01", "2026-01-04"]);
    // UNTIL as a date includes that day.
    let c = case("20260101T100000", "FREQ=DAILY;UNTIL=20260103");
    assert_eq!(days(&c, from, 9).len(), 3);
    // Every four hours.
    let c = case("20260101T100000", "FREQ=HOURLY;INTERVAL=4;COUNT=3");
    assert_eq!(list(&c, from, 9).len(), 3);
    // A rule that can't be followed gives the first day only.
    let c = case("20260105T100000", "FREQ=YEARLY;BYWEEKNO=20");
    assert_eq!(days(&c, from, 9), ["2026-01-05"]);
    // Rules that never come true end.
    let c = case("20260105T100000", "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30");
    assert_eq!(days(&c, from, 9), ["2026-01-05"]);
    // Steps past the end of time end too.
    let c = case("20260105T100000", "FREQ=YEARLY;INTERVAL=4000000000");
    assert_eq!(days(&c, from, 9), ["2026-01-05"]);
}

#[test]
fn times_the_clocks_jump_over_or_show_twice() {
    // 02:30 every day in Stockholm: on 28 March 2027 there is no 02:30, so
    // it is read with the winter offset (03:30); on 25 October 2026 the
    // first 02:30 counts.
    let ics = wrap(&event(
        "DTSTART;TZID=Europe/Stockholm:20261001T023000\r\nRRULE:FREQ=DAILY\r\nSUMMARY:Backup",
    ));
    assert_eq!(
        next(&ics, at(2027, 3, 28, 0, 0)).unwrap().1,
        at(2027, 3, 28, 3, 30)
    );
    assert_eq!(
        next(&ics, at(2026, 10, 25, 0, 0)).unwrap().1,
        at(2026, 10, 25, 2, 30)
    );
}

#[test]
fn a_zone_only_the_file_knows_and_one_nobody_knows() {
    let own = "BEGIN:VTIMEZONE\r\nTZID:Office\r\nBEGIN:STANDARD\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0530\r\nTZOFFSETTO:+0530\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n";
    let ics = wrap(&format!(
        "{}{own}",
        event("DTSTART;TZID=Office:20260601T120000\r\nSUMMARY:X")
    ));
    assert_eq!(
        next(&ics, at(2026, 1, 1, 0, 0)).unwrap().1,
        at(2026, 6, 1, 8, 30)
    );
    let ics = wrap(&event("DTSTART;TZID=Nowhere:20260601T120000\r\nSUMMARY:X"));
    assert_eq!(
        next(&ics, at(2026, 1, 1, 0, 0)).unwrap().1,
        at(2026, 6, 1, 12, 0)
    );
    let ics = wrap(&event(
        "DTSTART;TZID=/mozilla.org/20050126_1/America/New_York:20260601T120000\r\nSUMMARY:X",
    ));
    assert_eq!(
        next(&ics, at(2026, 1, 1, 0, 0)).unwrap().1,
        at(2026, 6, 1, 18, 0)
    );
}

#[test]
fn odd_and_broken_files() {
    assert!(parse("").is_none());
    assert!(parse("<html>not a calendar</html>").is_none());
    let empty = wrap("");
    assert_eq!(next(&empty, at(2026, 1, 1, 0, 0)), None);
    // Cut off mid-event, rubbish values, a byte order mark, bare newlines.
    let ics = "\u{feff}BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:yesterday\nSUMMARY:A\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20260601T120000\nRRULE:nonsense\nSUMMARY:B\\nC\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:2026";
    assert_eq!(
        next(ics, at(2026, 1, 1, 0, 0)),
        found("B C", at(2026, 6, 1, 12, 0))
    );
}

#[test]
fn a_large_old_calendar_is_quick() {
    let many: String = (0..3000)
        .map(|i| {
            event(&format!(
                "UID:{i}\r\nDTSTART;TZID=Europe/Stockholm:20100104T{:02}{:02}00\r\nRRULE:FREQ=DAILY\r\nSUMMARY:E{i}",
                i % 24,
                i % 60
            ))
        })
        .collect();
    let cal = parse(&wrap(&many)).unwrap();
    let t = std::time::Instant::now();
    assert!(cal.next(at(2026, 6, 1, 12, 0), &Stockholm).is_some());
    assert!(t.elapsed().as_secs() < 3, "{:?}", t.elapsed());
}
