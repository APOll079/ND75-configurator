//! Per-program profiles. On Hyprland the active window's class arrives on the
//! `.socket2` event socket (`activewindow>>class,title`). A profile is applied
//! only after the same class has been active for 2 s, and never more often
//! than every 10 s, because applying writes to the keyboard's flash. Off by
//! default. The watcher is its own thread, so it works while the window is
//! hidden.

use crate::paths;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A class must stay active this long before it counts.
pub const SETTLE: Duration = Duration::from_secs(2);
/// The least time between two applies.
pub const MIN_GAP: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub enabled: bool,
    /// (window class, profile name)
    pub rules: Vec<(String, String)>,
}

impl Config {
    pub fn profile_for(&self, class: &str) -> Option<&str> {
        self.rules
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(class))
            .map(|(_, p)| p.as_str())
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "enabled": self.enabled,
            "rules": self.rules.iter()
                .map(|(c, p)| serde_json::json!({"class": c, "profile": p}))
                .collect::<Vec<_>>(),
        })
    }

    fn from_json(text: &str) -> Self {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
            return Self::default();
        };
        let rules = v
            .get("rules")
            .and_then(|r| r.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|r| {
                        Some((
                            r.get("class")?.as_str()?.to_owned(),
                            r.get("profile")?.as_str()?.to_owned(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            enabled: v.get("enabled").and_then(|e| e.as_bool()).unwrap_or(false),
            rules,
        }
    }
}

fn file() -> PathBuf {
    paths::data_dir().join("autoswitch.json")
}

pub fn load() -> Config {
    load_from(&file())
}

pub fn save(c: &Config) -> std::io::Result<()> {
    save_to(&file(), c)
}

pub fn load_from(path: &Path) -> Config {
    std::fs::read_to_string(path)
        .map(|t| Config::from_json(&t))
        .unwrap_or_default()
}

pub fn save_to(path: &Path, c: &Config) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, c.to_json().to_string())
}

/// The class in an `activewindow>>class,title` line.
pub fn class_of(line: &str) -> Option<&str> {
    let rest = line.trim_end().strip_prefix("activewindow>>")?;
    Some(rest.split(',').next().unwrap_or(""))
}

/// Decides when a class change counts.
#[derive(Default)]
pub struct Debounce {
    pending: Option<(String, Instant)>,
    last_apply: Option<Instant>,
}

impl Debounce {
    /// The active window's class changed.
    pub fn changed(&mut self, class: &str, now: Instant) {
        if self.pending.as_ref().is_some_and(|(c, _)| c == class) {
            return;
        }
        self.pending = Some((class.to_owned(), now));
    }

    /// The class to act on, once it has settled and the gap has passed.
    pub fn due(&mut self, now: Instant) -> Option<String> {
        let (_, since) = self.pending.as_ref()?;
        if now.duration_since(*since) < SETTLE {
            return None;
        }
        if self
            .last_apply
            .is_some_and(|t| now.duration_since(t) < MIN_GAP)
        {
            return None;
        }
        self.pending.take().map(|(c, _)| c)
    }

    /// An apply was sent.
    pub fn applied(&mut self, now: Instant) {
        self.last_apply = Some(now);
    }
}

#[cfg(unix)]
pub fn spawn(send: crate::worker::Handle) {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;
    let (Some(run), Some(sig)) = (
        std::env::var_os("XDG_RUNTIME_DIR"),
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE"),
    ) else {
        return;
    };
    let sock = PathBuf::from(run)
        .join("hypr")
        .join(sig)
        .join(".socket2.sock");
    let _ = std::thread::Builder::new()
        .name("nd75-windows".into())
        .spawn(move || loop {
            let Ok(stream) = UnixStream::connect(&sock) else {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut reader = BufReader::new(stream);
            let mut db = Debounce::default();
            let mut applied: Option<String> = None;
            let mut line = String::new();
            loop {
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if line.ends_with('\n') {
                            if let Some(c) = class_of(&line) {
                                db.changed(c, Instant::now());
                            }
                            line.clear();
                        }
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => break,
                }
                let now = Instant::now();
                let Some(class) = db.due(now) else { continue };
                let cfg = load();
                if !cfg.enabled {
                    continue;
                }
                let Some(name) = cfg.profile_for(&class) else {
                    continue;
                };
                if applied.as_deref() == Some(name) {
                    continue;
                }
                if let Some(p) = crate::profiles::load(name) {
                    applied = Some(name.to_owned());
                    db.applied(now);
                    send.send(crate::worker::Cmd::ApplyProfile(Box::new(p)));
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        });
}

#[cfg(not(unix))]
pub fn spawn(_send: crate::worker::Handle) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_class() {
        assert_eq!(
            class_of("activewindow>>firefox,Some, title\n"),
            Some("firefox")
        );
        assert_eq!(class_of("activewindow>>,\n"), Some(""));
        assert_eq!(class_of("workspace>>2\n"), None);
        assert_eq!(class_of("activewindowv2>>abc\n"), None);
    }

    #[test]
    fn waits_two_seconds_and_ten_between_applies() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut d = Debounce::default();
        d.changed("a", s(0));
        assert_eq!(d.due(s(1)), None);
        // A new class restarts the wait; the same class does not.
        d.changed("b", s(1));
        d.changed("b", s(2));
        assert_eq!(d.due(s(2)), None);
        assert_eq!(d.due(s(3)), Some("b".into()));
        d.applied(s(3));
        d.changed("c", s(4));
        assert_eq!(d.due(s(7)), None); // settled, but under 10 s since the apply
        assert_eq!(d.due(s(13)), Some("c".into()));
        assert_eq!(d.due(s(30)), None);
    }

    #[test]
    fn config_round_trip_and_default_off() {
        assert!(!Config::default().enabled);
        let c = Config {
            enabled: true,
            rules: vec![("Firefox".into(), "Web".into())],
        };
        let p = std::env::temp_dir().join(format!("nd75-as-{}.json", std::process::id()));
        save_to(&p, &c).unwrap();
        assert_eq!(load_from(&p), c);
        assert_eq!(c.profile_for("firefox"), Some("Web"));
        let _ = std::fs::remove_file(p);
        assert_eq!(load_from(&p_missing()), Config::default());
    }

    fn p_missing() -> PathBuf {
        std::env::temp_dir().join("nd75-as-missing.json")
    }
}
