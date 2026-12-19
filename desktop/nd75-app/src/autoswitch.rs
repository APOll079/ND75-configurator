//! Per-program profiles. The active window's class comes from Hyprland's
//! `.socket2` event socket, `swaymsg` events on Sway, `kdotool` on KDE or
//! `xprop` on X11 (the last two are polled). A profile is applied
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

/// Where the active window comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Hyprland,
    Sway,
    Kde,
    X11,
}

/// What the choice of backend depends on.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub hyprland: bool,
    pub swaysock: bool,
    pub swaymsg: bool,
    pub desktop: String,
    pub session_type: String,
    pub display: bool,
    pub xprop: bool,
    pub kdotool: bool,
}

impl Env {
    pub fn current() -> Self {
        let var = |k: &str| std::env::var(k).unwrap_or_default();
        Self {
            hyprland: !var("HYPRLAND_INSTANCE_SIGNATURE").is_empty(),
            swaysock: !var("SWAYSOCK").is_empty(),
            swaymsg: on_path("swaymsg"),
            desktop: var("XDG_CURRENT_DESKTOP"),
            session_type: var("XDG_SESSION_TYPE"),
            display: !var("DISPLAY").is_empty(),
            xprop: on_path("xprop"),
            kdotool: on_path("kdotool"),
        }
    }
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .any(|d| d.join(name).is_file())
}

impl Backend {
    /// The first backend that fits. Plain X11 is skipped on a Wayland
    /// session, where it would only see XWayland windows.
    pub fn detect(e: &Env) -> Option<Self> {
        if e.hyprland {
            Some(Self::Hyprland)
        } else if e.swaysock && e.swaymsg {
            Some(Self::Sway)
        } else if e.kdotool && e.desktop.to_ascii_uppercase().contains("KDE") {
            Some(Self::Kde)
        } else if e.display && e.xprop && !e.session_type.eq_ignore_ascii_case("wayland") {
            Some(Self::X11)
        } else {
            None
        }
    }
}

/// The window id in `_NET_ACTIVE_WINDOW(WINDOW): window id # 0x3a00007`.
pub fn x11_active_id(out: &str) -> Option<&str> {
    let id = out.split('#').nth(1)?.trim().split(',').next()?.trim();
    (id.starts_with("0x") && id.trim_start_matches("0x").chars().any(|c| c != '0')).then_some(id)
}

/// The class in `WM_CLASS(STRING) = "navigator", "firefox"` (the second one).
pub fn x11_class(out: &str) -> Option<String> {
    let rest = out.split('=').nth(1)?;
    let last = rest.split(',').next_back()?.trim();
    let c = last.strip_prefix('"')?.strip_suffix('"')?;
    Some(c.to_owned())
}

/// The class from one `swaymsg -t subscribe '["window"]'` event, for focus
/// changes only: `app_id` on Wayland windows, else the X11 class.
pub fn sway_class(line: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v.get("change")?.as_str()? != "focus" {
        return None;
    }
    let c = v.get("container")?;
    let id = c.get("app_id").and_then(|a| a.as_str()).unwrap_or("");
    if !id.is_empty() {
        return Some(id.to_owned());
    }
    Some(
        c.get("window_properties")
            .and_then(|w| w.get("class"))
            .and_then(|a| a.as_str())
            .unwrap_or("")
            .to_owned(),
    )
}

#[cfg(unix)]
mod watch {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::mpsc::Sender;

    fn run(prog: &str, args: &[&str]) -> Option<String> {
        let out = Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Asks once a second; sends the class when it changes.
    fn poll(tx: &Sender<String>, mut now: impl FnMut() -> Option<String>) {
        let mut last: Option<String> = None;
        loop {
            if let Some(c) = now() {
                if last.as_deref() != Some(&c) {
                    if tx.send(c.clone()).is_err() {
                        return;
                    }
                    last = Some(c);
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn hyprland(tx: &Sender<String>) {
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
        let Ok(stream) = UnixStream::connect(sock) else {
            return;
        };
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            if let Some(c) = class_of(&line) {
                if tx.send(c.to_owned()).is_err() {
                    return;
                }
            }
        }
    }

    fn sway(tx: &Sender<String>) {
        let Ok(mut child) = Command::new("swaymsg")
            .args(["-t", "subscribe", "-m", "[\"window\"]"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if let Some(c) = sway_class(&line) {
                    if tx.send(c).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    fn x11(tx: &Sender<String>) {
        poll(tx, || {
            let root = run("xprop", &["-root", "_NET_ACTIVE_WINDOW"])?;
            let Some(id) = x11_active_id(&root) else {
                return Some(String::new());
            };
            x11_class(&run("xprop", &["-id", id, "WM_CLASS"])?)
        });
    }

    fn kde(tx: &Sender<String>) {
        poll(tx, || {
            let id = run("kdotool", &["getactivewindow"])?;
            let class = run("kdotool", &["getwindowclassname", id.trim()])?;
            Some(class.trim().to_owned())
        });
    }

    /// Returns when the source ends or fails.
    pub fn read(b: Backend, tx: &Sender<String>) {
        match b {
            Backend::Hyprland => hyprland(tx),
            Backend::Sway => sway(tx),
            Backend::X11 => x11(tx),
            Backend::Kde => kde(tx),
        }
    }
}

#[cfg(unix)]
pub fn spawn(send: crate::worker::Handle) {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    let Some(backend) = Backend::detect(&Env::current()) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("nd75-windows".into())
        .spawn(move || loop {
            let (tx, rx) = channel();
            let _ = std::thread::Builder::new()
                .name("nd75-windows-src".into())
                .spawn(move || watch::read(backend, &tx));
            let mut db = Debounce::default();
            let mut applied: Option<String> = None;
            loop {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(c) => db.changed(&c, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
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
            std::thread::sleep(Duration::from_secs(5));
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

    fn env() -> Env {
        Env::default()
    }

    #[test]
    fn picks_the_backend_from_the_environment() {
        assert_eq!(Backend::detect(&env()), None);
        let hypr = Env {
            hyprland: true,
            swaysock: true,
            swaymsg: true,
            ..env()
        };
        assert_eq!(Backend::detect(&hypr), Some(Backend::Hyprland));
        let sway = Env {
            swaysock: true,
            swaymsg: true,
            display: true,
            xprop: true,
            ..env()
        };
        assert_eq!(Backend::detect(&sway), Some(Backend::Sway));
        let no_msg = Env {
            swaysock: true,
            ..env()
        };
        assert_eq!(Backend::detect(&no_msg), None);
        let kde = Env {
            kdotool: true,
            desktop: "KDE".into(),
            session_type: "wayland".into(),
            ..env()
        };
        assert_eq!(Backend::detect(&kde), Some(Backend::Kde));
        let x11 = Env {
            display: true,
            xprop: true,
            session_type: "x11".into(),
            ..env()
        };
        assert_eq!(Backend::detect(&x11), Some(Backend::X11));
        // KDE on X11 without kdotool still works through xprop.
        let kde_x = Env {
            desktop: "KDE".into(),
            ..x11.clone()
        };
        assert_eq!(Backend::detect(&kde_x), Some(Backend::X11));
        // XWayland alone isn't enough.
        let xwl = Env {
            session_type: "wayland".into(),
            ..x11
        };
        assert_eq!(Backend::detect(&xwl), None);
    }

    #[test]
    fn parses_x11_output() {
        assert_eq!(
            x11_active_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x3a00007\n"),
            Some("0x3a00007")
        );
        assert_eq!(
            x11_active_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0\n"),
            None
        );
        assert_eq!(x11_active_id("_NET_ACTIVE_WINDOW:  not found.\n"), None);
        assert_eq!(
            x11_class("WM_CLASS(STRING) = \"navigator\", \"firefox\"\n"),
            Some("firefox".into())
        );
        assert_eq!(x11_class("WM_CLASS:  not found.\n"), None);
    }

    #[test]
    fn parses_sway_events() {
        let ev = |change: &str, c: &str| format!(r#"{{"change":"{change}","container":{c}}}"#);
        let wl = ev("focus", r#"{"app_id":"foot","window_properties":null}"#);
        assert_eq!(sway_class(&wl), Some("foot".into()));
        let x = ev(
            "focus",
            r#"{"app_id":null,"window_properties":{"class":"Gimp"}}"#,
        );
        assert_eq!(sway_class(&x), Some("Gimp".into()));
        assert_eq!(sway_class(&ev("title", r#"{"app_id":"foot"}"#)), None);
        assert_eq!(sway_class("not json"), None);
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
