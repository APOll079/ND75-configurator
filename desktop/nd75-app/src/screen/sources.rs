//! Where the widget screens get their numbers: /proc, /sys, a few local
//! programs, a calendar file, a Maildir and one keyless price API. Every
//! reader returns None (or an empty list) when its source isn't there.
use chrono::{Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
#[cfg(not(target_os = "linux"))]
use std::sync::Mutex;
use std::time::Duration as Wait;
#[cfg(not(target_os = "linux"))]
use sysinfo::{Components, Networks, System};

/// Run a program and return its stdout, giving up after two seconds.
pub fn run(program: &str, args: &[&str]) -> Option<String> {
    let (program, args) = (
        program.to_owned(),
        args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
    );
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let _ = tx.send(out);
    });
    rx.recv_timeout(Wait::from_secs(2)).ok().flatten()
}

pub fn expand(path: &str) -> PathBuf {
    let p = path.trim();
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) => PathBuf::from(h).join(rest),
        _ => PathBuf::from(p),
    }
}

// ---- load ---------------------------------------------------------------

/// (busy, total) jiffies from the first line of /proc/stat.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_cpu(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().next()?.strip_prefix("cpu")?;
    let v: Vec<u64> = line
        .split_whitespace()
        .filter_map(|n| n.parse().ok())
        .collect();
    if v.len() < 4 {
        return None;
    }
    let total: u64 = v.iter().take(8).sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

#[cfg(target_os = "linux")]
pub fn cpu_times() -> Option<(u64, u64)> {
    parse_cpu(&std::fs::read_to_string("/proc/stat").ok()?)
}

#[cfg(not(target_os = "linux"))]
pub fn cpu_times() -> Option<(u64, u64)> {
    // sysinfo gives a percentage; accumulate it into counters so the caller's
    // delta maths stays the same.
    static STATE: Mutex<Option<(System, u64, u64)>> = Mutex::new(None);
    let mut g = STATE.lock().ok()?;
    if g.is_none() {
        *g = Some((System::new().ok()?, 0, 0));
    }
    let (sys, busy, total) = g.as_mut()?;
    sys.refresh_cpu_usage();
    let pct = sys.global_cpu_usage().clamp(0.0, 100.0);
    *busy += (pct * 10.0) as u64;
    *total += 1000;
    Some((*busy, *total))
}

/// Percent of memory in use, from /proc/meminfo text.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_mem(info: &str) -> Option<f32> {
    let kb = |key: &str| -> Option<f64> {
        info.lines()
            .find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok())
    };
    let (total, avail) = (kb("MemTotal:")?, kb("MemAvailable:")?);
    (total > 0.0).then(|| (100.0 * (total - avail) / total) as f32)
}

#[cfg(target_os = "linux")]
pub fn mem_percent() -> Option<f32> {
    parse_mem(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(not(target_os = "linux"))]
pub fn mem_percent() -> Option<f32> {
    let mut sys = System::new().ok()?;
    sys.refresh_memory();
    mem_ratio(sys.used_memory(), sys.total_memory())
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn mem_ratio(used: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (100.0 * used as f64 / total as f64) as f32)
}

/// GPU busy percent: AMD through sysfs, NVIDIA through nvidia-smi if present.
pub fn gpu_percent() -> Option<f32> {
    if let Ok(dir) = std::fs::read_dir("/sys/class/drm") {
        let mut cards: Vec<_> = dir.flatten().collect();
        cards.sort_by_key(|e| e.file_name());
        for e in cards {
            let p = e.path().join("device/gpu_busy_percent");
            if let Some(v) = std::fs::read_to_string(p)
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
            {
                return Some(v);
            }
        }
    }
    let out = run(
        "nvidia-smi",
        &[
            "--query-gpu=utilization.gpu",
            "--format=csv,noheader,nounits",
        ],
    )?;
    out.lines().next()?.trim().parse().ok()
}

// ---- temperatures -------------------------------------------------------

pub struct Chip {
    pub name: String,
    pub temps: Vec<(String, f32)>,
}

/// Read every hwmon chip under `root` (normally /sys/class/hwmon).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn read_hwmon(root: &Path) -> Vec<Chip> {
    let mut dirs: Vec<_> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    dirs.sort_by_key(|e| e.file_name());
    let read = |p: PathBuf| std::fs::read_to_string(p).ok().map(|s| s.trim().to_owned());
    dirs.into_iter()
        .filter_map(|d| {
            let dir = d.path();
            let name = read(dir.join("name"))?;
            let temps = (1..=16)
                .filter_map(|i| {
                    let raw: f32 = read(dir.join(format!("temp{i}_input")))?.parse().ok()?;
                    let label = read(dir.join(format!("temp{i}_label"))).unwrap_or_default();
                    Some((label, raw / 1000.0))
                })
                .collect::<Vec<_>>();
            (!temps.is_empty()).then_some(Chip { name, temps })
        })
        .collect()
}

/// One reading per chip with a short name, at most `max` of them.
pub fn pick_temps(chips: &[Chip], max: usize) -> Vec<(String, f32)> {
    let mut out: Vec<(String, f32)> = Vec::new();
    for chip in chips {
        let short = match chip.name.as_str() {
            "k10temp" | "coretemp" | "zenpower" => "CPU".to_owned(),
            "amdgpu" | "nouveau" | "radeon" | "nvidia" => "GPU".to_owned(),
            "nvme" => "SSD".to_owned(),
            "acpitz" => "BOARD".to_owned(),
            n => n.to_uppercase().chars().take(6).collect(),
        };
        let preferred = ["Tctl", "Tdie", "Package id 0", "edge", "Composite"];
        let pick = preferred
            .iter()
            .find_map(|p| chip.temps.iter().find(|(l, _)| l == p))
            .unwrap_or(&chip.temps[0]);
        if ["BAT", "ADP", "AC"].iter().any(|n| short.starts_with(n)) {
            continue;
        }
        let n = out
            .iter()
            .filter(|(l, _)| l.trim_end_matches(char::is_numeric) == short)
            .count();
        let label = if n == 0 {
            short
        } else {
            format!("{short}{}", n + 1)
        };
        out.push((label, pick.1));
    }
    out.truncate(max);
    out
}

#[cfg(target_os = "linux")]
pub fn temperatures() -> Vec<(String, f32)> {
    pick_temps(&read_hwmon(Path::new("/sys/class/hwmon")), 5)
}

#[cfg(not(target_os = "linux"))]
pub fn temperatures() -> Vec<(String, f32)> {
    let Ok(components) = Components::new_with_refreshed_list() else {
        return Vec::new();
    };
    let chips: Vec<Chip> = components
        .iter()
        .filter_map(|c| {
            let t = c.temperature().filter(|t| t.is_finite() && *t > 0.0)?;
            Some(Chip {
                name: chip_name(c.label()),
                temps: vec![(String::new(), t)],
            })
        })
        .collect();
    pick_temps(&chips, 5)
}

/// Map a sensor label from the OS to the hwmon-style name `pick_temps` knows.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn chip_name(label: &str) -> String {
    let l = label.to_lowercase();
    if ["cpu", "core", "package", "tctl", "tdie"]
        .iter()
        .any(|k| l.contains(k))
    {
        "coretemp".to_owned()
    } else if ["gpu", "graphics"].iter().any(|k| l.contains(k)) {
        "nvidia".to_owned()
    } else if ["nvme", "ssd", "disk"].iter().any(|k| l.contains(k)) {
        "nvme".to_owned()
    } else {
        l
    }
}

// ---- network ------------------------------------------------------------

/// Loopback and virtual interfaces, on any OS.
pub fn is_virtual_iface(name: &str) -> bool {
    name == "lo"
        || name.contains("Loopback")
        || [
            "lo0", "veth", "docker", "br-", "virbr", "tun", "tap", "utun",
        ]
        .iter()
        .any(|p| name.starts_with(p))
}

/// Total (received, sent) bytes over real interfaces, from /proc/net/dev text.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_net(dev: &str) -> Option<(u64, u64)> {
    let mut any = false;
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in dev.lines().skip(2) {
        let (name, rest) = line.split_once(':')?;
        let name = name.trim();
        if is_virtual_iface(name) {
            continue;
        }
        let f: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if f.len() >= 9 {
            rx += f[0];
            tx += f[8];
            any = true;
        }
    }
    any.then_some((rx, tx))
}

#[cfg(target_os = "linux")]
pub fn net_bytes() -> Option<(u64, u64)> {
    parse_net(&std::fs::read_to_string("/proc/net/dev").ok()?)
}

#[cfg(not(target_os = "linux"))]
pub fn net_bytes() -> Option<(u64, u64)> {
    let nets = Networks::new_with_refreshed_list().ok()?;
    let mut any = false;
    let (mut rx, mut tx) = (0u64, 0u64);
    for (_, d) in nets
        .into_iter()
        .filter(|(n, _)| !is_virtual_iface(&n.to_string_lossy()))
    {
        rx += d.total_received();
        tx += d.total_transmitted();
        any = true;
    }
    any.then_some((rx, tx))
}

// ---- now playing --------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub playing: bool,
    pub artist: String,
    pub title: String,
}

/// Parse "Status\tArtist\tTitle" as printed by playerctl.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_playing(s: &str) -> Option<Playing> {
    let line = s.lines().next()?;
    let mut f = line.splitn(3, '\t');
    let status = f.next()?;
    let (artist, title) = (f.next()?.trim(), f.next()?.trim());
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    Some(Playing {
        playing: status == "Playing",
        artist: artist.to_owned(),
        title: title.to_owned(),
    })
}

#[cfg(target_os = "linux")]
pub fn now_playing() -> Option<Playing> {
    let out = run(
        "playerctl",
        &["metadata", "--format", "{{status}}\t{{artist}}\t{{title}}"],
    )?;
    parse_playing(&out)
}

#[cfg(not(target_os = "linux"))]
pub fn now_playing() -> Option<Playing> {
    None
}

// ---- Hyprland -----------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub name: String,
    pub windows: u32,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_workspace(json: &str) -> Option<Workspace> {
    let v: Value = serde_json::from_str(json).ok()?;
    let name = match &v["name"] {
        Value::String(s) if !s.is_empty() => s.clone(),
        _ => v["id"].as_i64()?.to_string(),
    };
    Some(Workspace {
        name,
        windows: v["windows"].as_u64().unwrap_or(0) as u32,
    })
}

#[cfg(target_os = "linux")]
pub fn workspace() -> Option<Workspace> {
    parse_workspace(&run("hyprctl", &["-j", "activeworkspace"])?)
}

#[cfg(not(target_os = "linux"))]
pub fn workspace() -> Option<Workspace> {
    None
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

// ---- price --------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Price {
    pub coin: String,
    pub currency: String,
    pub price: f64,
    /// Change over 24 hours, percent.
    pub change: Option<f64>,
}

pub fn parse_price(v: &Value, coin: &str, currency: &str) -> Option<Price> {
    let cur = currency.to_lowercase();
    let c = &v[coin];
    Some(Price {
        coin: coin.to_owned(),
        currency: currency.to_uppercase(),
        price: c[&cur].as_f64()?,
        change: c[format!("{cur}_24h_change")].as_f64(),
    })
}

/// CoinGecko's public simple-price endpoint, which needs no key.
pub fn fetch_price(coin: &str, currency: &str) -> Result<Price, String> {
    let coin = coin.trim().to_lowercase();
    let agent = ureq::AgentBuilder::new()
        .timeout(Wait::from_secs(10))
        .try_proxy_from_env(true)
        .build();
    let v: Value = agent
        .get("https://api.coingecko.com/api/v3/simple/price")
        .query("ids", &coin)
        .query("vs_currencies", &currency.to_lowercase())
        .query("include_24hr_change", "true")
        .call()
        .map_err(|_| "Couldn't reach the price service.".to_owned())?
        .into_json()
        .map_err(|_| "The price service sent something unexpected.".to_owned())?;
    parse_price(&v, &coin, currency).ok_or_else(|| format!("No price for \u{201c}{coin}\u{201d}."))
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

    #[test]
    fn cpu_and_memory() {
        let (busy, total) = parse_cpu("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        assert_eq!((busy, total), (150, 1000));
        assert!(parse_cpu("nonsense").is_none());
        let m = parse_mem("MemTotal:  1000 kB\nMemFree: 10 kB\nMemAvailable:  250 kB\n").unwrap();
        assert!((m - 75.0).abs() < 0.01);
        assert!(parse_mem("MemTotal: 1 kB").is_none());
    }

    #[test]
    fn network_skips_loopback_and_virtual() {
        let dev = "Inter-|   Receive |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n  eth0: 1000 1 0 0 0 0 0 0 200 1 0 0 0 0 0 0\n wlan0: 500 1 0 0 0 0 0 0 50 1 0 0 0 0 0 0\ndocker0: 7 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\n";
        assert_eq!(parse_net(dev), Some((1500, 250)));
        assert_eq!(parse_net("a\nb\n"), None);
        assert!(is_virtual_iface("lo0") && is_virtual_iface("Loopback Pseudo-Interface 1"));
        assert!(!is_virtual_iface("en0") && !is_virtual_iface("Ethernet"));
    }

    #[test]
    fn mem_ratio_and_chip_names() {
        assert_eq!(mem_ratio(1, 4), Some(25.0));
        assert_eq!(mem_ratio(1, 0), None);
        assert_eq!(chip_name("Core 0"), "coretemp");
        assert_eq!(chip_name("NVMe Drive"), "nvme");
        assert_eq!(chip_name("Battery"), "battery");
    }

    #[test]
    fn hwmon_picks_one_reading_per_chip() {
        let root = std::env::temp_dir().join(format!("nd75-hwmon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mk = |dir: &str, name: &str, files: &[(&str, &str)]| {
            let d = root.join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("name"), name).unwrap();
            for (f, v) in files {
                std::fs::write(d.join(f), v).unwrap();
            }
        };
        mk(
            "hwmon0",
            "k10temp",
            &[
                ("temp1_input", "40000"),
                ("temp1_label", "Tctl"),
                ("temp2_input", "55000"),
                ("temp2_label", "Tccd1"),
            ],
        );
        mk(
            "hwmon1",
            "nvme",
            &[("temp1_input", "38500"), ("temp1_label", "Composite")],
        );
        mk(
            "hwmon2",
            "nvme",
            &[("temp1_input", "41000"), ("temp1_label", "Composite")],
        );
        mk(
            "hwmon3",
            "amdgpu",
            &[("temp1_input", "61000"), ("temp1_label", "edge")],
        );
        mk("hwmon4", "fan_only", &[]);
        let temps = pick_temps(&read_hwmon(&root), 5);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            temps,
            vec![
                ("CPU".to_owned(), 40.0),
                ("SSD".to_owned(), 38.5),
                ("SSD2".to_owned(), 41.0),
                ("GPU".to_owned(), 61.0)
            ]
        );
        assert!(read_hwmon(Path::new("/nonexistent")).is_empty());
    }

    #[test]
    fn playerctl_and_hyprctl_output() {
        let p = parse_playing("Playing\tArtist\tA Song\n").unwrap();
        assert_eq!(
            (p.playing, p.artist.as_str(), p.title.as_str()),
            (true, "Artist", "A Song")
        );
        assert!(!parse_playing("Paused\t\tTitle only").unwrap().playing);
        assert!(parse_playing("Stopped\t\t").is_none());
        assert!(parse_playing("").is_none());
        let w = parse_workspace(r#"{"id": 3, "name": "3", "windows": 2}"#).unwrap();
        assert_eq!((w.name.as_str(), w.windows), ("3", 2));
        let w = parse_workspace(r#"{"id": -99, "name": "special:magic", "windows": 1}"#).unwrap();
        assert_eq!(w.name, "special:magic");
        assert!(parse_workspace("not json").is_none());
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

    #[test]
    fn price_reply() {
        let v = serde_json::json!({"bitcoin": {"usd": 43210.5, "usd_24h_change": -1.5}});
        let p = parse_price(&v, "bitcoin", "USD").unwrap();
        assert_eq!(
            (p.price, p.change, p.currency.as_str()),
            (43210.5, Some(-1.5), "USD")
        );
        assert!(parse_price(&v, "dogecoin", "USD").is_none());
        assert!(parse_price(&v, "bitcoin", "SEK").is_none());
    }
}
