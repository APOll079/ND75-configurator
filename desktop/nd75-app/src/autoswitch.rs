//! Per-program profiles. The active window's class comes from Hyprland's
//! `.socket2` event socket, niri's `$NIRI_SOCKET`, `swaymsg` events on Sway, `kdotool` on KDE or
//! `xprop` on X11 (the last two are polled). A profile is applied
//! only after the same class has been active for 2 s, and never more often
//! than every 10 s, because applying writes to the keyboard's flash. Off by
//! default. The watcher is its own thread, so it works while the window is
//! hidden.

use crate::paths;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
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

/// What the USB thread knows and the switching needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    /// A keyboard connected: it may not hold what was put on it before.
    Reconnected,
    /// Something was put on it from the app.
    ByHand,
    /// How the last profile sent by itself went.
    Applied,
    Failed,
    /// It couldn't be sent now; try again.
    Later,
}

static FEED: Mutex<Vec<Feed>> = Mutex::new(Vec::new());

pub fn feed(f: Feed) {
    FEED.lock().unwrap_or_else(|e| e.into_inner()).push(f);
}

/// Profiles were saved, renamed or deleted, or the rules changed: what is on
/// the keyboard may no longer be what a name means.
pub fn forget() {
    feed(Feed::ByHand);
}

fn fed() -> Vec<Feed> {
    std::mem::take(&mut *FEED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// How often a profile that failed is sent again, while its program stays in
/// front.
const RETRIES: u8 = 2;

/// Which profile goes on the keyboard next.
#[derive(Default)]
pub struct Switcher {
    db: Debounce,
    /// The program in front.
    class: Option<String>,
    /// What the keyboard holds, as far as known.
    applied: Option<String>,
    /// Sent, and not answered yet.
    sent: Option<String>,
    /// Waits until nothing is held back.
    next: Option<String>,
    retries: u8,
}

impl Switcher {
    pub fn changed(&mut self, class: &str, now: Instant) {
        self.db.changed(class, now);
    }

    /// The profile of the program in front, unless the keyboard has it.
    fn wanted(&self, cfg: &Config) -> Option<String> {
        let on = self.sent.as_deref().or(self.applied.as_deref());
        cfg.profile_for(self.class.as_deref()?)
            .filter(|n| cfg.enabled && on != Some(n))
            .map(str::to_owned)
    }

    /// The profile to apply now. `held` keeps it for later.
    pub fn step(&mut self, now: Instant, cfg: &dyn Fn() -> Config, held: bool) -> Option<String> {
        if let Some(class) = self.db.due(now) {
            // The same program telling its new title is not a switch.
            if self.class.as_ref() != Some(&class) {
                self.class = Some(class);
                self.retries = 0;
                self.next = self.wanted(&cfg());
            }
        }
        if held || self.next.is_none() || !cfg().enabled {
            return None;
        }
        self.sent = self.next.take();
        self.db.applied(now);
        self.sent.clone()
    }

    pub fn hear(&mut self, f: Feed, cfg: &dyn Fn() -> Config) {
        match f {
            Feed::Reconnected => {
                self.applied = None;
                self.sent = None;
                self.retries = 0;
                self.next = self.wanted(&cfg());
            }
            // What the user just put there stays until the program changes.
            Feed::ByHand => {
                self.applied = None;
                self.next = None;
            }
            Feed::Applied => {
                if let Some(s) = self.sent.take() {
                    self.applied = Some(s);
                }
            }
            Feed::Failed => {
                self.applied = None;
                if let Some(s) = self.sent.take() {
                    if self.retries < RETRIES && self.next.is_none() {
                        self.retries += 1;
                        self.next = self.wanted(&cfg()).filter(|w| *w == s);
                    }
                }
            }
            Feed::Later => {
                self.sent = None;
                if self.next.is_none() {
                    self.next = self.wanted(&cfg());
                }
            }
        }
    }

    /// The profile couldn't be loaded.
    pub fn failed(&mut self) {
        self.applied = None;
        self.sent = None;
    }

    pub fn waiting(&self) -> Option<&str> {
        self.next.as_deref()
    }
}

/// Whether something in the app would be lost or mixed up by a profile, and
/// the profile that was held back because of it.
static HELD: Mutex<(bool, Option<String>)> = Mutex::new((false, None));

fn held() -> std::sync::MutexGuard<'static, (bool, Option<String>)> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called every frame: true while something is unwritten or recording.
pub fn hold(on: bool) {
    let mut h = held();
    h.0 = on;
    if !on {
        h.1 = None;
    }
}

/// The profile that isn't applied because of [`hold`].
pub fn held_back() -> Option<String> {
    held().1.clone()
}

/// Where the active window comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Hyprland,
    Niri,
    Sway,
    Kde,
    X11,
}

/// What the choice of backend depends on.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub hyprland: bool,
    pub niri: bool,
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
            niri: !var("NIRI_SOCKET").is_empty(),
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
        } else if e.niri {
            Some(Self::Niri)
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

/// Follows niri's event stream: which windows there are and which has focus.
#[derive(Default)]
pub struct NiriState {
    windows: std::collections::HashMap<u64, String>,
    focus: Option<u64>,
}

impl NiriState {
    fn window(&mut self, w: &serde_json::Value) {
        let Some(id) = w.get("id").and_then(|i| i.as_u64()) else {
            return;
        };
        let app = w.get("app_id").and_then(|a| a.as_str()).unwrap_or("");
        self.windows.insert(id, app.to_owned());
        if w.get("is_focused").and_then(|f| f.as_bool()) == Some(true) {
            self.focus = Some(id);
        } else if self.focus == Some(id) {
            self.focus = None;
        }
    }

    /// Takes one line. Returns the focused window's app id (empty when no
    /// window has focus) if the line could have changed it.
    pub fn line(&mut self, line: &str) -> Option<String> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if let Some(e) = v.get("WindowsChanged") {
            self.windows.clear();
            self.focus = None;
            for w in e.get("windows")?.as_array()? {
                self.window(w);
            }
        } else if let Some(e) = v.get("WindowOpenedOrChanged") {
            self.window(e.get("window")?);
        } else if let Some(e) = v.get("WindowClosed") {
            let id = e.get("id")?.as_u64()?;
            self.windows.remove(&id);
            if self.focus == Some(id) {
                self.focus = None;
            }
        } else {
            let e = v.get("WindowFocusChanged")?;
            self.focus = e.get("id")?.as_u64();
        }
        Some(
            self.focus
                .and_then(|id| self.windows.get(&id))
                .cloned()
                .unwrap_or_default(),
        )
    }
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

    fn hyprland_socket() -> Option<PathBuf> {
        let run = std::env::var_os("XDG_RUNTIME_DIR")?;
        let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        Some(
            PathBuf::from(run)
                .join("hypr")
                .join(sig)
                .join(".socket2.sock"),
        )
    }

    pub(super) fn hyprland(sock: &Path, tx: &Sender<String>) {
        use std::os::unix::net::UnixStream;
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

    pub(super) fn niri(sock: &Path, tx: &Sender<String>) {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let Ok(mut stream) = UnixStream::connect(sock) else {
            return;
        };
        if stream.write_all(b"\"EventStream\"\n").is_err() {
            return;
        }
        let mut state = NiriState::default();
        let mut last: Option<String> = None;
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { return };
            let Some(c) = state.line(&line) else { continue };
            if last.as_deref() != Some(&c) {
                if tx.send(c.clone()).is_err() {
                    return;
                }
                last = Some(c);
            }
        }
    }

    pub(super) fn sway(swaymsg: &str, tx: &Sender<String>) {
        let Ok(mut child) = Command::new(swaymsg)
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
            Backend::Hyprland => {
                if let Some(s) = hyprland_socket() {
                    hyprland(&s, tx);
                }
            }
            Backend::Niri => {
                if let Some(s) = std::env::var_os("NIRI_SOCKET") {
                    niri(Path::new(&s), tx);
                }
            }
            Backend::Sway => sway("swaymsg", tx),
            Backend::X11 => x11(tx),
            Backend::Kde => kde(tx),
        }
    }
}

/// Whether the active window can be told on this desktop.
pub fn supported() -> bool {
    cfg!(unix) && Backend::detect(&Env::current()).is_some()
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
            let mut sw = Switcher::default();
            loop {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(c) => sw.changed(&c, Instant::now()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                for f in fed() {
                    sw.hear(f, &load);
                }
                let mut h = held();
                let name = sw.step(Instant::now(), &load, h.0);
                if h.0 && sw.waiting().is_some() {
                    h.1 = sw.waiting().map(str::to_owned);
                }
                drop(h);
                let Some(name) = name else { continue };
                match crate::profiles::load(&name) {
                    Some(p) => send.send(crate::worker::Cmd::ApplyProfile {
                        profile: Box::new(p),
                        auto: true,
                    }),
                    None => sw.failed(),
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
        let niri = Env {
            niri: true,
            display: true,
            session_type: "wayland".into(),
            ..env()
        };
        assert_eq!(Backend::detect(&niri), Some(Backend::Niri));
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
    fn follows_niri_events() {
        let mut s = NiriState::default();
        assert_eq!(s.line(r#"{"Ok":"Handled"}"#), None);
        let all = r#"{"WindowsChanged":{"windows":[
            {"id":1,"title":"a","app_id":"foot","is_focused":false},
            {"id":2,"title":"b","app_id":"firefox","is_focused":true}]}}"#
            .replace('\n', "");
        assert_eq!(s.line(&all), Some("firefox".into()));
        assert_eq!(
            s.line(r#"{"WindowFocusChanged":{"id":1}}"#),
            Some("foot".into())
        );
        assert_eq!(
            s.line(r#"{"WorkspaceActivated":{"id":1,"focused":true}}"#),
            None
        );
        assert_eq!(
            s.line(
                r#"{"WindowOpenedOrChanged":{"window":{"id":3,"app_id":"mpv","is_focused":true}}}"#
            ),
            Some("mpv".into())
        );
        assert_eq!(s.line(r#"{"WindowClosed":{"id":3}}"#), Some(String::new()));
        assert_eq!(
            s.line(r#"{"WindowFocusChanged":{"id":null}}"#),
            Some(String::new())
        );
        // A window without an app id.
        assert_eq!(
            s.line(
                r#"{"WindowOpenedOrChanged":{"window":{"id":4,"app_id":null,"is_focused":true}}}"#
            ),
            Some(String::new())
        );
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
    fn a_held_profile_waits_until_it_may_go() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let cfg = || Config {
            enabled: true,
            rules: vec![
                ("firefox".into(), "Web".into()),
                ("foot".into(), "Term".into()),
            ],
        };
        let mut w = Switcher::default();
        w.changed("firefox", s(0));
        assert_eq!(w.step(s(2), &cfg, true), None);
        assert_eq!(w.waiting(), Some("Web"));
        // Another program took over while it waited.
        w.changed("foot", s(3));
        assert_eq!(w.step(s(5), &cfg, true), None);
        assert_eq!(w.step(s(6), &cfg, false), Some("Term".into()));
        assert_eq!(w.step(s(7), &cfg, false), None);
        // A program without a profile leaves nothing waiting.
        w.changed("firefox", s(20));
        assert_eq!(w.step(s(22), &cfg, true), None);
        w.changed("nd75", s(23));
        assert_eq!(w.step(s(25), &cfg, true), None);
        assert_eq!(w.step(s(26), &cfg, false), None);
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

    fn rules() -> Config {
        Config {
            enabled: true,
            rules: vec![
                ("firefox".into(), "Web".into()),
                ("foot".into(), "Term".into()),
            ],
        }
    }

    /// Focus goes to `class` at `t` seconds; what is sent two seconds later.
    fn focus(w: &mut Switcher, t0: Instant, class: &str, t: u64) -> Option<String> {
        w.changed(class, t0 + Duration::from_secs(t));
        w.step(t0 + Duration::from_secs(t + 2), &rules, false)
    }

    #[test]
    fn a_failed_profile_is_tried_again_but_not_for_ever() {
        let t0 = Instant::now();
        let mut w = Switcher::default();
        assert_eq!(focus(&mut w, t0, "firefox", 0), Some("Web".into()));
        for t in [20, 40] {
            w.hear(Feed::Failed, &rules);
            let now = t0 + Duration::from_secs(t);
            assert_eq!(w.step(now, &rules, false), Some("Web".into()));
        }
        w.hear(Feed::Failed, &rules);
        assert_eq!(w.step(t0 + Duration::from_secs(60), &rules, false), None);
        // A new title of the same window is no reason to write again.
        assert_eq!(focus(&mut w, t0, "firefox", 70), None);
        // Coming back to the program is.
        assert_eq!(focus(&mut w, t0, "nd75", 80), None);
        assert_eq!(focus(&mut w, t0, "firefox", 90), Some("Web".into()));
    }

    #[test]
    fn a_reconnect_or_a_change_by_hand_applies_again() {
        let t0 = Instant::now();
        let mut w = Switcher::default();
        assert_eq!(focus(&mut w, t0, "firefox", 0), Some("Web".into()));
        w.hear(Feed::Applied, &rules);
        assert_eq!(focus(&mut w, t0, "nd75", 20), None);
        assert_eq!(focus(&mut w, t0, "firefox", 40), None);
        // Replugged while the program is in front: at once.
        w.hear(Feed::Reconnected, &rules);
        let now = t0 + Duration::from_secs(60);
        assert_eq!(w.step(now, &rules, false), Some("Web".into()));
        w.hear(Feed::Applied, &rules);
        // Changed by hand: that stays until the program is switched to again.
        assert_eq!(focus(&mut w, t0, "nd75", 80), None);
        w.hear(Feed::ByHand, &rules);
        assert_eq!(w.step(t0 + Duration::from_secs(95), &rules, false), None);
        assert_eq!(focus(&mut w, t0, "firefox", 100), Some("Web".into()));
    }

    #[test]
    fn a_profile_that_couldnt_be_sent_waits() {
        let t0 = Instant::now();
        let mut w = Switcher::default();
        assert_eq!(focus(&mut w, t0, "foot", 0), Some("Term".into()));
        for t in [20, 40, 60, 80] {
            w.hear(Feed::Later, &rules);
            let now = t0 + Duration::from_secs(t);
            assert_eq!(w.step(now, &rules, false), Some("Term".into()));
        }
    }

    /// The window class sources against stand-ins for the compositors.
    #[cfg(unix)]
    #[test]
    fn follows_each_compositor() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;
        use std::sync::mpsc::channel;

        let dir = std::env::temp_dir().join(format!("nd75-wm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let serve = |name: &str, lines: &'static str, ask: bool| {
            let path = dir.join(name);
            let _ = std::fs::remove_file(&path);
            let l = UnixListener::bind(&path).unwrap();
            std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                if ask {
                    let mut request = String::new();
                    BufReader::new(&s).read_line(&mut request).unwrap();
                    assert_eq!(request, "\"EventStream\"\n");
                }
                s.write_all(lines.as_bytes()).unwrap();
            });
            path
        };
        let got = |read: &dyn Fn(&std::sync::mpsc::Sender<String>)| {
            let (tx, rx) = channel();
            // Returns when the other end closes.
            read(&tx);
            drop(tx);
            rx.iter().collect::<Vec<_>>()
        };

        let niri = serve(
            "niri",
            "{\"Ok\":\"Handled\"}\n\
             {\"WindowsChanged\":{\"windows\":[{\"id\":1,\"app_id\":\"foot\",\"is_focused\":true},{\"id\":2,\"app_id\":\"firefox\",\"is_focused\":false}]}}\n\
             {\"WindowFocusChanged\":{\"id\":2}}\n",
            true,
        );
        assert_eq!(got(&|tx| watch::niri(&niri, tx)), ["foot", "firefox"]);
        let hypr = serve(
            "hypr",
            "activewindow>>foot,a\nworkspace>>2\nactivewindow>>firefox,b\n",
            false,
        );
        assert_eq!(got(&|tx| watch::hyprland(&hypr, tx)), ["foot", "firefox"]);

        let sway = dir.join("swaymsg");
        std::fs::write(
            &sway,
            "#!/bin/sh\necho '{\"change\":\"focus\",\"container\":{\"app_id\":\"foot\"}}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&sway, std::fs::Permissions::from_mode(0o755)).unwrap();
        let sway = sway.to_str().unwrap().to_owned();
        assert_eq!(got(&|tx| watch::sway(&sway, tx)), ["foot"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
