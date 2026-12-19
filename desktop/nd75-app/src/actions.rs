//! "Run on this PC" keys: the keyboard only sends key codes, so such a key is
//! bound to a spare F13..F24 and `nd75 --helper` runs the matching action
//! when it sees that code in the keyboard's input reports (read only).
//!
//! Actions live in `actions.json` next to the saved configs. Every action
//! ends up as a shell command line; `Text` is typed instead.

use nd75_protocol::input::{Held, Watcher};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// F13..F24 keyboard usages.
pub const CODES: std::ops::RangeInclusive<u8> = 0x68..=0x73;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Program,
    Website,
    File,
    Text,
    Calculator,
    Mail,
    Homepage,
    ShowDesktop,
    MyComputer,
    Lock,
    CloseWindow,
    SwitchWindows,
    LogOff,
    Sleep,
    Shutdown,
    Restart,
}

impl Kind {
    pub const ALL: [Kind; 16] = [
        Kind::Program,
        Kind::Website,
        Kind::File,
        Kind::Text,
        Kind::Calculator,
        Kind::Mail,
        Kind::Homepage,
        Kind::ShowDesktop,
        Kind::MyComputer,
        Kind::Lock,
        Kind::CloseWindow,
        Kind::SwitchWindows,
        Kind::LogOff,
        Kind::Sleep,
        Kind::Shutdown,
        Kind::Restart,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Program => "program",
            Kind::Website => "website",
            Kind::File => "file",
            Kind::Text => "text",
            Kind::Calculator => "calculator",
            Kind::Mail => "mail",
            Kind::Homepage => "homepage",
            Kind::ShowDesktop => "show-desktop",
            Kind::MyComputer => "my-computer",
            Kind::Lock => "lock",
            Kind::CloseWindow => "close-window",
            Kind::SwitchWindows => "switch-windows",
            Kind::LogOff => "log-off",
            Kind::Sleep => "sleep",
            Kind::Shutdown => "shutdown",
            Kind::Restart => "restart",
        }
    }

    pub fn from_id(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Program => "Open program",
            Kind::Website => "Open website",
            Kind::File => "Open file",
            Kind::Text => "Send text",
            Kind::Calculator => "Calculator",
            Kind::Mail => "Mail",
            Kind::Homepage => "Homepage",
            Kind::ShowDesktop => "Show desktop",
            Kind::MyComputer => "My computer",
            Kind::Lock => "Lock",
            Kind::CloseWindow => "Close window",
            Kind::SwitchWindows => "Switch windows",
            Kind::LogOff => "Log off",
            Kind::Sleep => "Sleep",
            Kind::Shutdown => "Shut down",
            Kind::Restart => "Restart",
        }
    }

    /// Label for the text box, if the kind takes one.
    pub fn text_label(self) -> Option<&'static str> {
        match self {
            Kind::Program => Some("Command"),
            Kind::Website => Some("Address"),
            Kind::File => Some("Path"),
            Kind::Text => Some("Text"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// The F13..F24 usage that triggers it.
    pub code: u8,
    pub kind: Kind,
    pub text: String,
    /// Shell command to run. Empty for `Text`. Editable in the JSON file.
    pub command: String,
}

impl Action {
    pub fn new(code: u8, kind: Kind, text: &str) -> Action {
        Action {
            code,
            kind,
            text: text.to_string(),
            command: build_command(kind, text),
        }
    }

    /// F13..F24.
    pub fn key_name(&self) -> String {
        key_name(self.code)
    }
}

pub fn key_name(code: u8) -> String {
    format!("F{}", code - 0x68 + 13)
}

/// Single-quote `s` for `sh`.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn url_of(text: &str) -> String {
    let t = text.trim();
    if t.contains("://") || t.starts_with("mailto:") {
        t.to_string()
    } else {
        format!("https://{t}")
    }
}

/// The default command line for a kind. Empty for `Text`.
pub fn build_command(kind: Kind, text: &str) -> String {
    let t = text.trim();
    match kind {
        Kind::Program => t.to_string(),
        Kind::Website => format!("xdg-open {}", quote(&url_of(t))),
        Kind::File => match t.strip_prefix("~/") {
            Some(rest) => format!("xdg-open \"$HOME\"/{}", quote(rest)),
            None => format!("xdg-open {}", quote(t)),
        },
        Kind::Text => String::new(),
        Kind::Calculator => "for c in gnome-calculator kcalc qalculate-gtk galculator mate-calc; \
             do command -v $c >/dev/null && exec $c; done"
            .into(),
        Kind::Mail => "xdg-open mailto:".into(),
        Kind::Homepage => "gtk-launch \"$(xdg-settings get default-web-browser)\" \
             || xdg-open https://"
            .into(),
        Kind::ShowDesktop => "hyprctl dispatch workspace empty".into(),
        Kind::MyComputer => "xdg-open \"$HOME\"".into(),
        Kind::Lock => "loginctl lock-session".into(),
        Kind::CloseWindow => "hyprctl dispatch killactive".into(),
        Kind::SwitchWindows => "hyprctl dispatch cyclenext".into(),
        Kind::LogOff => "hyprctl dispatch exit".into(),
        Kind::Sleep => "systemctl suspend".into(),
        Kind::Shutdown => "systemctl poweroff".into(),
        Kind::Restart => "systemctl reboot".into(),
    }
}

/// The command line that types `text`, using the first tool `have` reports.
/// Without a typing tool the text goes to the clipboard and a notice is shown.
pub fn type_command(text: &str, have: &dyn Fn(&str) -> bool) -> String {
    let q = quote(text);
    if have("wtype") {
        format!("wtype -- {q}")
    } else if have("ydotool") {
        format!("ydotool type -- {q}")
    } else {
        format!("printf %s {q} | wl-copy && notify-send ND75 'Text copied, paste it with Ctrl+V'")
    }
}

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
        .unwrap_or(false)
}

/// What to hand to `sh -c` for this action.
pub fn shell_line(a: &Action, have: &dyn Fn(&str) -> bool) -> Option<String> {
    if a.kind == Kind::Text {
        return (!a.text.is_empty()).then(|| type_command(&a.text, have));
    }
    let c = a.command.trim();
    (!c.is_empty()).then(|| c.to_string())
}

pub fn path() -> PathBuf {
    crate::config_file::folder().join("actions.json")
}

const FORMAT: &str = "nd75-actions/1";

pub fn to_json(actions: &[Action]) -> String {
    let list: Vec<_> = actions
        .iter()
        .map(|a| {
            serde_json::json!({
                "key": a.key_name(),
                "kind": a.kind.id(),
                "text": a.text,
                "command": a.command,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({ "format": FORMAT, "actions": list }))
        .unwrap_or_default()
}

fn code_of(name: &str) -> Option<u8> {
    let n: u8 = name.strip_prefix('F')?.parse().ok()?;
    (13..=24).contains(&n).then(|| 0x68 + n - 13)
}

/// Parse the file; entries that don't make sense are skipped, and a second
/// entry for the same key replaces the first.
pub fn from_json(text: &str) -> Vec<Action> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let mut out: Vec<Action> = Vec::new();
    for e in v["actions"].as_array().into_iter().flatten() {
        let (Some(code), Some(kind)) = (
            e["key"].as_str().and_then(code_of),
            e["kind"].as_str().and_then(Kind::from_id),
        ) else {
            continue;
        };
        let text = e["text"].as_str().unwrap_or("").to_string();
        let command = match e["command"].as_str() {
            Some(c) => c.to_string(),
            None => build_command(kind, &text),
        };
        out.retain(|a| a.code != code);
        out.push(Action {
            code,
            kind,
            text,
            command,
        });
    }
    out.sort_by_key(|a| a.code);
    out
}

pub fn load() -> Vec<Action> {
    std::fs::read_to_string(path())
        .map(|t| from_json(&t))
        .unwrap_or_default()
}

pub fn save(actions: &[Action]) -> std::io::Result<()> {
    let p = path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, to_json(actions))
}

/// Insert or replace the action for its key.
pub fn with_action(mut list: Vec<Action>, a: Action) -> Vec<Action> {
    list.retain(|x| x.code != a.code);
    list.push(a);
    list.sort_by_key(|x| x.code);
    list
}

/// The first of F13..F24 not in `used`.
pub fn free_code(used: &[u8]) -> Option<u8> {
    CODES.into_iter().find(|c| !used.contains(c))
}

/// Hyprland bind lines, one per action.
pub fn hyprland_binds(actions: &[Action], have: &dyn Fn(&str) -> bool) -> String {
    let mut s = String::from("# ND75 actions\n");
    for a in actions {
        if let Some(line) = shell_line(a, have) {
            let line = line.replace('\n', " ");
            s.push_str(&format!("bind = , {}, exec, {line}\n", a.key_name()));
        }
    }
    s
}

pub fn export_binds_path() -> PathBuf {
    crate::config_file::folder().join("nd75-actions.conf")
}

/// Write the bind lines next to the configs; returns the text and the file.
pub fn export_binds(actions: &[Action]) -> std::io::Result<(String, PathBuf)> {
    let text = hyprland_binds(actions, &on_path);
    let p = export_binds_path();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, &text)?;
    Ok((text, p))
}

/// Usages that just went down.
pub fn pressed(before: &Held, now: &Held) -> Vec<u8> {
    now.difference(before).copied().collect()
}

fn run(line: &str) {
    let child = Command::new("sh")
        .arg("-c")
        .arg(line)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut c) = child {
        // Reap it so it doesn't linger as a zombie.
        std::thread::spawn(move || {
            let _ = c.wait();
        });
    }
}

fn pid_path() -> PathBuf {
    crate::paths::state_dir().join("helper.pid")
}

#[cfg(unix)]
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[cfg(not(unix))]
fn alive(_pid: i32) -> bool {
    false
}

fn already_running() -> bool {
    std::fs::read_to_string(pid_path())
        .ok()
        .and_then(|t| t.trim().parse::<i32>().ok())
        .is_some_and(|p| p != std::process::id() as i32 && alive(p))
}

/// `nd75 --helper`: runs the bound action when its key is pressed. Reads the
/// keyboard's input reports only; never writes to it.
pub fn run_helper() {
    if already_running() {
        return;
    }
    let _ = std::fs::create_dir_all(crate::paths::state_dir());
    let _ = std::fs::write(pid_path(), std::process::id().to_string());
    let mut actions = load();
    let mut loaded = Instant::now();
    let mut before = Held::new();
    let mut watcher = Watcher::start();
    let mut restart_at: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(25));
        if loaded.elapsed() > Duration::from_secs(2) {
            actions = load();
            loaded = Instant::now();
        }
        if watcher.done() {
            // Keyboard unplugged or not there yet: try again in a few seconds.
            let at = *restart_at.get_or_insert_with(|| Instant::now() + Duration::from_secs(5));
            if Instant::now() >= at {
                watcher = Watcher::start();
                restart_at = None;
                before = Held::new();
            }
            continue;
        }
        let now = watcher.held();
        for code in pressed(&before, &now) {
            if let Some(line) = actions
                .iter()
                .find(|a| a.code == code)
                .and_then(|a| shell_line(a, &on_path))
            {
                run(&line);
            }
        }
        before = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> bool {
        false
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn commands_per_kind() {
        assert_eq!(build_command(Kind::Program, " foot "), "foot");
        assert_eq!(
            build_command(Kind::Website, "example.com"),
            "xdg-open 'https://example.com'"
        );
        assert_eq!(
            build_command(Kind::Website, "http://x.org/a b"),
            "xdg-open 'http://x.org/a b'"
        );
        assert_eq!(
            build_command(Kind::File, "~/My Docs/a.pdf"),
            "xdg-open \"$HOME\"/'My Docs/a.pdf'"
        );
        assert_eq!(build_command(Kind::Lock, ""), "loginctl lock-session");
        assert_eq!(build_command(Kind::Sleep, ""), "systemctl suspend");
        assert_eq!(build_command(Kind::Text, "hi"), "");
        for k in Kind::ALL {
            if k.text_label().is_none() {
                assert!(!build_command(k, "").is_empty());
            }
        }
    }

    #[test]
    fn typing_picks_a_tool() {
        assert_eq!(type_command("a'b", &|t| t == "wtype"), "wtype -- 'a'\\''b'");
        assert_eq!(
            type_command("x", &|t| t == "ydotool"),
            "ydotool type -- 'x'"
        );
        assert!(type_command("x", &none).contains("wl-copy"));
    }

    #[test]
    fn shell_line_uses_text_for_text_and_command_otherwise() {
        let t = Action::new(0x68, Kind::Text, "hello");
        assert_eq!(shell_line(&t, &|_| true).unwrap(), "wtype -- 'hello'");
        assert_eq!(shell_line(&Action::new(0x68, Kind::Text, ""), &none), None);
        let mut p = Action::new(0x69, Kind::Program, "foot");
        assert_eq!(shell_line(&p, &none).unwrap(), "foot");
        p.command = "foot -e htop".into();
        assert_eq!(shell_line(&p, &none).unwrap(), "foot -e htop");
        p.command.clear();
        assert_eq!(shell_line(&p, &none), None);
    }

    #[test]
    fn json_round_trip_and_bad_entries() {
        let list = vec![
            Action::new(0x69, Kind::Lock, ""),
            Action::new(0x68, Kind::Text, "hi"),
        ];
        let list = with_action(list, Action::new(0x73, Kind::Website, "a.org"));
        assert_eq!(list[0].code, 0x68);
        let back = from_json(&to_json(&list));
        assert_eq!(back, list);
        assert_eq!(back[2].key_name(), "F24");

        let text = r#"{"actions":[
            {"key":"F12","kind":"lock"},
            {"key":"F13","kind":"nope"},
            {"key":"F14","kind":"program","text":"foot"},
            {"key":"F14","kind":"program","text":"kitty","command":"kitty -1"}]}"#;
        let v = from_json(text);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].code, v[0].command.as_str()), (0x69, "kitty -1"));
        assert!(from_json("not json").is_empty());
    }

    #[test]
    fn free_codes() {
        assert_eq!(free_code(&[]), Some(0x68));
        assert_eq!(free_code(&[0x68, 0x6a]), Some(0x69));
        let all: Vec<u8> = CODES.collect();
        assert_eq!(free_code(&all), None);
    }

    #[test]
    fn hyprland_lines() {
        let list = vec![
            Action::new(0x68, Kind::Lock, ""),
            Action::new(0x69, Kind::Text, "x"),
            Action::new(0x6a, Kind::Program, ""),
        ];
        let s = hyprland_binds(&list, &|t| t == "wtype");
        assert!(s.contains("bind = , F13, exec, loginctl lock-session\n"));
        assert!(s.contains("bind = , F14, exec, wtype -- 'x'\n"));
        assert!(!s.contains("F15"));
    }

    #[test]
    fn presses_are_new_usages_only() {
        let a: Held = [0x68, 0x04].into_iter().collect();
        let b: Held = [0x68, 0x69].into_iter().collect();
        assert_eq!(pressed(&a, &b), vec![0x69]);
    }
}
