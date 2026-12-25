//! Where the calendar and mail screens get their data: a calendar file and
//! a Maildir.
use super::ical;
pub use super::ical::Event;
use chrono::{Local, NaiveDateTime};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub fn expand(path: &str) -> PathBuf {
    let p = path.trim();
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => PathBuf::from(h).join(rest),
        _ => PathBuf::from(p),
    }
}

// ---- calendar -----------------------------------------------------------

/// Calendar files bigger than this aren't read.
const MAX_CALENDAR: u64 = 50 * 1024 * 1024;

/// The last file read, kept until it changes: the preview asks every other
/// second and a calendar can be large.
static LAST: Mutex<Option<Read>> = Mutex::new(None);

/// The file, when it changed, its size and what was in it.
type Read = (PathBuf, SystemTime, u64, Arc<ical::Calendar>);

fn read(path: &Path) -> Result<Arc<ical::Calendar>, String> {
    let cant = |_| "Can't read the file".to_owned();
    let meta = std::fs::metadata(path).map_err(cant)?;
    if !meta.is_file() {
        return Err("Can't read the file".into());
    }
    if meta.len() > MAX_CALENDAR {
        return Err("The file is too big".into());
    }
    let changed = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, t, len, cal)) = last.as_ref() {
        if p == path && *t == changed && *len == meta.len() {
            return Ok(cal.clone());
        }
    }
    let bytes = std::fs::read(path).map_err(cant)?;
    let cal = ical::parse(&String::from_utf8_lossy(&bytes)).ok_or("Not a calendar file")?;
    let cal = Arc::new(cal);
    *last = Some((path.to_owned(), changed, meta.len(), cal.clone()));
    Ok(cal)
}

/// The next event in a calendar file at or after `now`.
pub fn calendar(path: &str, now: NaiveDateTime) -> Result<Option<Event>, String> {
    Ok(read(&expand(path))?.next(now, &Local))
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
    use chrono::NaiveDate;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, 0)
            .unwrap()
    }

    #[test]
    fn calendar_file_errors_and_changes() {
        let now = at(2026, 1, 1, 0, 0);
        assert!(calendar("/nonexistent/file.ics", now).is_err());
        assert!(calendar("/dev/null", now).is_err());
        let dir = std::env::temp_dir().join(format!("nd75-ics-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.ics");
        let p = path.to_str().unwrap();
        std::fs::write(&path, "hello").unwrap();
        assert_eq!(calendar(p, now), Err("Not a calendar file".into()));
        let one = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20260601T120000\nSUMMARY:A\nEND:VEVENT\nEND:VCALENDAR\n";
        std::fs::write(&path, one).unwrap();
        assert_eq!(calendar(p, now).unwrap().unwrap().title, "A");
        // A changed file is read again.
        std::fs::write(&path, one.replace("SUMMARY:A", "SUMMARY:Later one")).unwrap();
        assert_eq!(calendar(p, now).unwrap().unwrap().title, "Later one");
        let _ = std::fs::remove_dir_all(&dir);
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
