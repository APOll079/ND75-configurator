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
    MultiKey,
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
    pub const ALL: [Kind; 17] = [
        Kind::Program,
        Kind::Website,
        Kind::File,
        Kind::Text,
        Kind::MultiKey,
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
            Kind::MultiKey => "multi-key",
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
            Kind::MultiKey => "Multi-key",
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
            Kind::MultiKey => Some("Keys"),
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

/// A window manager command that works on niri and Hyprland.
fn on_wm(niri: &str, hyprland: &str) -> String {
    format!(
        "if [ -n \"$NIRI_SOCKET\" ]; then niri msg action {niri}; else hyprctl dispatch {hyprland}; fi"
    )
}

/// What versions before niri support saved for these kinds.
fn old_command(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::ShowDesktop => "hyprctl dispatch workspace empty",
        Kind::CloseWindow => "hyprctl dispatch killactive",
        Kind::SwitchWindows => "hyprctl dispatch cyclenext",
        Kind::LogOff => "hyprctl dispatch exit",
        _ => return None,
    })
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
        Kind::Text | Kind::MultiKey => String::new(),
        Kind::Calculator => "for c in gnome-calculator kcalc qalculate-gtk galculator mate-calc; \
             do command -v $c >/dev/null && exec $c; done"
            .into(),
        Kind::Mail => "xdg-open mailto:".into(),
        Kind::Homepage => "gtk-launch \"$(xdg-settings get default-web-browser)\" \
             || xdg-open https://"
            .into(),
        // niri keeps an empty workspace last and stops there.
        Kind::ShowDesktop => on_wm("focus-workspace 255", "workspace empty"),
        Kind::MyComputer => "xdg-open \"$HOME\"".into(),
        Kind::Lock => "loginctl lock-session".into(),
        Kind::CloseWindow => on_wm("close-window", "killactive"),
        Kind::SwitchWindows => on_wm("focus-window-previous", "cyclenext"),
        Kind::LogOff => on_wm("quit --skip-confirmation", "exit"),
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

/// A key combination such as `ctrl+shift+t`: modifiers, then one key.
#[derive(Debug, PartialEq, Eq)]
pub struct Chord {
    /// (wtype modifier, evdev code), in the order typed.
    mods: Vec<(&'static str, u16)>,
    /// (wtype key name, evdev code)
    key: (String, u16),
}

fn modifier(word: &str) -> Option<(&'static str, u16)> {
    Some(match word {
        "ctrl" | "control" => ("ctrl", 29),
        "shift" => ("shift", 42),
        "alt" => ("alt", 56),
        "win" | "super" | "logo" | "meta" => ("logo", 125),
        "altgr" => ("mod5", 100),
        _ => return None,
    })
}

fn main_key(word: &str) -> Option<(String, u16)> {
    const LETTERS: &str = "qwertyuiop";
    const HOME_ROW: &str = "asdfghjkl";
    const BOTTOM: &str = "zxcvbnm";
    let mut chars = word.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let code = if let Some(i) = LETTERS.find(c) {
            16 + i as u16
        } else if let Some(i) = HOME_ROW.find(c) {
            30 + i as u16
        } else if let Some(i) = BOTTOM.find(c) {
            44 + i as u16
        } else {
            match c.to_digit(10)? {
                0 => 11,
                d => 1 + d as u16,
            }
        };
        return Some((c.to_string(), code));
    }
    if let Some(n) = word.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        let code = match n {
            1..=10 => 58 + n,
            11 => 87,
            12 => 88,
            13..=24 => 170 + n,
            _ => return None,
        };
        return Some((format!("F{n}"), code));
    }
    let (name, code) = match word {
        "enter" | "return" => ("Return", 28),
        "tab" => ("Tab", 15),
        "esc" | "escape" => ("Escape", 1),
        "space" => ("space", 57),
        "backspace" => ("BackSpace", 14),
        "delete" | "del" => ("Delete", 111),
        "insert" | "ins" => ("Insert", 110),
        "home" => ("Home", 102),
        "end" => ("End", 107),
        "pageup" | "pgup" => ("Prior", 104),
        "pagedown" | "pgdn" => ("Next", 109),
        "up" => ("Up", 103),
        "down" => ("Down", 108),
        "left" => ("Left", 105),
        "right" => ("Right", 106),
        _ => return None,
    };
    Some((name.to_string(), code))
}

/// Parse `ctrl+shift+t`: any modifiers, then exactly one key.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    let words: Vec<String> = text.split('+').map(|w| w.trim().to_lowercase()).collect();
    if words.iter().all(String::is_empty) {
        return Err("Type the keys, like ctrl+shift+t.".into());
    }
    let (last, front) = words.split_last().expect("not empty");
    let mut mods = Vec::new();
    for w in front {
        let m = modifier(w).ok_or_else(|| format!("'{w}' is not a modifier."))?;
        if !mods.contains(&m) {
            mods.push(m);
        }
    }
    let key = main_key(last).ok_or_else(|| {
        if last.is_empty() {
            "Finish with a key, like ctrl+shift+t.".to_string()
        } else {
            format!("Unknown key '{last}'.")
        }
    })?;
    Ok(Chord { mods, key })
}

/// The command line that presses `text` as one chord, using the first tool
/// `have` reports. Without one the text is a notice only.
pub fn chord_command(text: &str, have: &dyn Fn(&str) -> bool) -> Result<String, String> {
    let c = parse_chord(text)?;
    if have("wtype") {
        let mut s = String::from("wtype");
        for (m, _) in &c.mods {
            s.push_str(&format!(" -M {m}"));
        }
        s.push_str(&format!(" -k {}", c.key.0));
        for (m, _) in c.mods.iter().rev() {
            s.push_str(&format!(" -m {m}"));
        }
        Ok(s)
    } else if have("ydotool") {
        let mut s = String::from("ydotool key");
        for (_, code) in &c.mods {
            s.push_str(&format!(" {code}:1"));
        }
        s.push_str(&format!(" {0}:1 {0}:0", c.key.1));
        for (_, code) in c.mods.iter().rev() {
            s.push_str(&format!(" {code}:0"));
        }
        Ok(s)
    } else {
        Ok("notify-send ND75 'Install wtype or ydotool to press key combinations'".into())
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
    if a.kind == Kind::MultiKey {
        return chord_command(&a.text, have).ok();
    }
    let c = a.command.trim();
    (!c.is_empty()).then(|| c.to_string())
}

/// The emulated keyboard's actions are kept apart: its keys never run
/// anything, and they mustn't change what the real keyboard's keys do.
pub fn path(emulated: bool) -> PathBuf {
    crate::config_file::folder().join(if emulated {
        "actions-emulated.json"
    } else {
        "actions.json"
    })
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
            Some(c) if old_command(kind) != Some(c) => c.to_string(),
            _ => build_command(kind, &text),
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

pub fn load(emulated: bool) -> Vec<Action> {
    std::fs::read_to_string(path(emulated))
        .map(|t| from_json(&t))
        .unwrap_or_default()
}

pub fn save(actions: &[Action], emulated: bool) -> std::io::Result<()> {
    let p = path(emulated);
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

/// A code for a new action: the first of F13..F24 that no key sends and
/// that has no action, else one whose action no key uses any more.
pub fn free_code(in_keys: &[u8], saved: &[Action]) -> Option<u8> {
    let free = || CODES.into_iter().filter(|c| !in_keys.contains(c));
    free()
        .find(|c| saved.iter().all(|a| a.code != *c))
        .or_else(|| free().next())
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

/// The name niri matches for F13..F24. XKB gives these keys other symbols;
/// F19 and F24 have none.
fn niri_key(code: u8) -> Option<&'static str> {
    Some(match code - 0x68 + 13 {
        13 => "XF86Tools",
        14 => "XF86Launch5",
        15 => "XF86Launch6",
        16 => "XF86Launch7",
        17 => "XF86Launch8",
        18 => "XF86Launch9",
        20 => "XF86AudioMicMute",
        21 => "XF86TouchpadToggle",
        22 => "XF86TouchpadOn",
        23 => "XF86TouchpadOff",
        _ => return None,
    })
}

/// A `binds` block for niri, one bind per action.
pub fn niri_binds(actions: &[Action], have: &dyn Fn(&str) -> bool) -> String {
    let mut s = String::from("// ND75 actions\nbinds {\n");
    for a in actions {
        let Some(line) = shell_line(a, have) else {
            continue;
        };
        let line = line
            .replace('\n', " ")
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        match niri_key(a.code) {
            Some(k) => s.push_str(&format!(
                "    {k} repeat=false {{ spawn-sh \"{line}\"; }} // {}\n",
                a.key_name()
            )),
            None => s.push_str(&format!("    // {}: niri can't bind it\n", a.key_name())),
        }
    }
    s.push_str("}\n");
    s
}

pub fn on_niri() -> bool {
    std::env::var_os("NIRI_SOCKET").is_some_and(|v| !v.is_empty())
}

pub fn export_binds_path() -> PathBuf {
    crate::config_file::folder().join(if on_niri() {
        "nd75-actions.kdl"
    } else {
        "nd75-actions.conf"
    })
}

/// Write the bind lines next to the configs; returns the text and the file.
pub fn export_binds(actions: &[Action]) -> std::io::Result<(String, PathBuf)> {
    let text = if on_niri() {
        niri_binds(actions, &on_path)
    } else {
        hyprland_binds(actions, &on_path)
    };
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
    // A pid file left from before a restart can point at any process.
    #[cfg(target_os = "linux")]
    if !std::fs::read(format!("/proc/{pid}/cmdline"))
        .is_ok_and(|c| c.split(|b| *b == 0).any(|a| a == b"--helper"))
    {
        return false;
    }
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

fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

/// The window manager's own config takes in the exported binds, so it runs
/// the actions and this app mustn't run them a second time.
fn bound_by_the_desktop_in(config: &std::path::Path) -> bool {
    ["niri/config.kdl", "hypr/hyprland.conf"]
        .iter()
        .any(|f| std::fs::read_to_string(config.join(f)).is_ok_and(|t| t.contains("nd75-actions.")))
}

pub fn bound_by_the_desktop() -> bool {
    config_home().is_some_and(|c| bound_by_the_desktop_in(&c))
}

/// Start `nd75 --helper` on its own, so the keys work with the window closed.
#[cfg(unix)]
fn spawn_helper() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    if already_running() {
        return Ok(());
    }
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("--helper")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe and only detaches the child.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(not(unix))]
fn spawn_helper() -> std::io::Result<()> {
    Err(std::io::Error::other("not on this system"))
}

fn login_entry() -> Option<PathBuf> {
    config_home().map(|c| c.join("autostart/nd75-actions.desktop"))
}

/// Start it again at login, so the keys also work after a restart.
fn start_at_login() -> std::io::Result<()> {
    let Some(entry) = login_entry() else {
        return Ok(());
    };
    let exe = std::env::current_exe()?;
    let exe = exe
        .to_string_lossy()
        .replace('\\', "\\\\\\\\")
        .replace('"', "\\\\\"");
    if let Some(dir) = entry.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(
        entry,
        format!(
            "[Desktop Entry]\nType=Application\nName=ND75 keys\nExec=\"{exe}\" --helper\nTerminal=false\nNoDisplay=true\n"
        ),
    )
}

/// Whether actions can run at all here: they are shell commands.
pub const SUPPORTED: bool = cfg!(target_os = "linux");

/// Whatever has to happen for the saved actions to run, without being asked.
pub fn run_in_background() -> std::io::Result<()> {
    if !SUPPORTED || cfg!(test) {
        return Ok(());
    }
    if load(false).is_empty() || bound_by_the_desktop() {
        // Nothing left for it to do.
        if let Some(entry) = login_entry() {
            let _ = std::fs::remove_file(entry);
        }
        return Ok(());
    }
    start_at_login()?;
    spawn_helper()
}

/// What this computer lacks to run the action, in words for the user.
pub fn missing(a: &Action, have: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    let typist = have("wtype") || have("ydotool");
    match a.kind {
        Kind::Text if !typist => Some(if have("wl-copy") {
            "Without wtype or ydotool the text is only copied: install one to have it typed."
        } else {
            "Install wtype or ydotool, or nothing will be typed."
        }),
        Kind::MultiKey if !typist => Some("Install wtype or ydotool, or nothing will be pressed."),
        Kind::Website | Kind::File | Kind::Mail if !have("xdg-open") => {
            Some("Install xdg-utils (xdg-open), or nothing will open.")
        }
        _ => None,
    }
}

/// What to tell someone who just saved an action.
pub fn saved_note(a: &Action, emulated: bool) -> (bool, String) {
    let key = a.key_name();
    let what = a.kind.name();
    if emulated {
        return (
            true,
            format!("The key now sends {key}. {what} runs only from a real keyboard."),
        );
    }
    if !SUPPORTED {
        return (
            false,
            format!("The key now sends {key}, but running actions works only on Linux so far."),
        );
    }
    if bound_by_the_desktop() {
        let done = export_binds(&load(false));
        return match done {
            Ok(_) => (
                true,
                format!("{key} runs {what} through your desktop's binds."),
            ),
            Err(e) => (false, format!("Couldn't update the exported binds: {e}")),
        };
    }
    if let Err(e) = run_in_background() {
        return (false, format!("Saved, but {what} can't be run: {e}"));
    }
    match missing(a, &on_path) {
        Some(m) => (false, format!("{key} is set to {what}. {m}")),
        None => (
            true,
            format!("{key} runs {what}, also with ND75 closed. If it stops after a restart, open ND75 once."),
        ),
    }
}

/// `nd75 --helper`: runs the bound action when its key is pressed. Reads the
/// keyboard's input reports only; never writes to it.
pub fn run_helper() {
    if already_running() {
        return;
    }
    let _ = std::fs::create_dir_all(crate::paths::state_dir());
    let _ = std::fs::write(pid_path(), std::process::id().to_string());
    let mut actions = load(false);
    let mut loaded = Instant::now();
    let mut before = Held::new();
    let mut watcher = Watcher::start();
    let mut restart_at: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(25));
        if loaded.elapsed() > Duration::from_secs(2) {
            actions = if bound_by_the_desktop() {
                Vec::new()
            } else {
                load(false)
            };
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
    fn chords_build_commands_only() {
        let wt = |t: &str| t == "wtype";
        assert_eq!(
            chord_command("Ctrl+Shift+T", &wt).unwrap(),
            "wtype -M ctrl -M shift -k t -m shift -m ctrl"
        );
        assert_eq!(
            chord_command("super + F5", &wt).unwrap(),
            "wtype -M logo -k F5 -m logo"
        );
        assert_eq!(chord_command("pgdn", &wt).unwrap(), "wtype -k Next");
        assert_eq!(
            chord_command("ctrl+alt+delete", &|t| t == "ydotool").unwrap(),
            "ydotool key 29:1 56:1 111:1 111:0 56:0 29:0"
        );
        assert_eq!(
            chord_command("ctrl+shift+t", &|t| t == "ydotool").unwrap(),
            "ydotool key 29:1 42:1 20:1 20:0 42:0 29:0"
        );
        assert!(chord_command("ctrl+c", &none)
            .unwrap()
            .contains("notify-send"));
        assert!(chord_command("", &wt).is_err());
        assert!(chord_command("ctrl+", &wt).is_err());
        assert!(chord_command("ctrl+shift", &wt).is_err());
        assert!(chord_command("a+b", &wt).is_err());
        assert!(chord_command("ctrl+nope", &wt).is_err());
        let a = Action::new(0x68, Kind::MultiKey, "ctrl+t");
        assert_eq!(shell_line(&a, &wt).unwrap(), "wtype -M ctrl -k t -m ctrl");
        assert_eq!(
            shell_line(&Action::new(0x68, Kind::MultiKey, "x+"), &wt),
            None
        );
        let j = from_json(&to_json(std::slice::from_ref(&a)));
        assert_eq!(j, vec![a]);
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
        assert_eq!(free_code(&[], &[]), Some(0x68));
        assert_eq!(free_code(&[0x68, 0x6a], &[]), Some(0x69));
        let all: Vec<u8> = CODES.collect();
        assert_eq!(free_code(&all, &[]), None);
        // Actions no key sends don't use the codes up for good.
        let saved: Vec<Action> = CODES.map(|c| Action::new(c, Kind::Lock, "")).collect();
        assert_eq!(free_code(&[0x68], &saved), Some(0x69));
        assert_eq!(free_code(&[], &saved[..1]), Some(0x69));
    }

    #[test]
    fn missing_tools_are_named() {
        let a = |k, t| Action::new(0x68, k, t);
        assert_eq!(missing(&a(Kind::Text, "x"), &|_| true), None);
        assert!(missing(&a(Kind::Text, "x"), &none)
            .unwrap()
            .contains("wtype"));
        assert!(missing(&a(Kind::MultiKey, "ctrl+t"), &none)
            .unwrap()
            .contains("ydotool"));
        assert!(missing(&a(Kind::Website, "a.org"), &none)
            .unwrap()
            .contains("xdg-open"));
        assert_eq!(missing(&a(Kind::Program, "foot"), &none), None);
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
    fn niri_lines() {
        let list = vec![
            Action::new(0x68, Kind::File, "~/a b"),
            Action::new(0x6e, Kind::Lock, ""),
        ];
        assert_eq!(
            niri_binds(&list, &none),
            "// ND75 actions\nbinds {\n    XF86Tools repeat=false { spawn-sh \
             \"xdg-open \\\"$HOME\\\"/'a b'\"; } // F13\n    // F19: niri can't bind it\n}\n"
        );
    }

    #[test]
    fn old_window_commands_are_updated() {
        let t = |c: &str| {
            format!(r#"{{"actions":[{{"key":"F13","kind":"close-window","command":"{c}"}}]}}"#)
        };
        let new = from_json(&t("hyprctl dispatch killactive"));
        assert!(new[0].command.contains("niri msg action close-window"));
        assert_eq!(from_json(&t("my-own"))[0].command, "my-own");
    }

    #[test]
    fn exported_binds_in_the_desktop_config_are_noticed() {
        let d = std::env::temp_dir().join(format!("nd75-wm-{}", std::process::id()));
        std::fs::create_dir_all(d.join("niri")).unwrap();
        assert!(!bound_by_the_desktop_in(&d));
        std::fs::write(
            d.join("niri/config.kdl"),
            "include \"~/x/nd75-actions.kdl\"\n",
        )
        .unwrap();
        assert!(bound_by_the_desktop_in(&d));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn presses_are_new_usages_only() {
        let a: Held = [0x68, 0x04].into_iter().collect();
        let b: Held = [0x68, 0x69].into_iter().collect();
        assert_eq!(pressed(&a, &b), vec![0x69]);
    }
}
