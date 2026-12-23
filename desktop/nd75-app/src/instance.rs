//! One window at a time: two programs must not write to one keyboard.
//! Starting the app again brings the running window up instead.
//!
//! The running app holds a lock on `window.lock` in the state directory (the
//! system lets go of it if the app dies) and listens on a local port, which
//! is written to `window.port`.

#[cfg(unix)]
use crate::autoswitch::{Backend, Env};
use crate::worker;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type SharedCtx = Arc<Mutex<Option<eframe::egui::Context>>>;

/// How long a running app that doesn't answer is given.
const PATIENCE: Duration = Duration::from_secs(20);
const ANSWER: Duration = Duration::from_secs(2);

const SHOW: &str = "nd75 show";
const PING: &str = "nd75 ping";
const OK: &str = "ok";
const LEAVING: &str = "leaving";

/// This is the running app. Lets the next one start when dropped.
pub struct Instance {
    _lock: Option<File>,
    shows: Receiver<()>,
    ctx: SharedCtx,
}

impl Instance {
    /// Lets a request wake the window once it exists.
    pub fn set_ctx(&self, ctx: &eframe::egui::Context) {
        *self.ctx.lock().unwrap_or_else(|e| e.into_inner()) = Some(ctx.clone());
    }

    /// The app was started again since the last call.
    pub fn asked_to_show(&self) -> bool {
        self.shows.try_iter().count() > 0
    }
}

/// `None` when the app is already running; its window is then shown, unless
/// `hidden`. Waits for one that is on its way out.
pub fn claim(name: &str, hidden: bool) -> Option<Instance> {
    claim_in(&crate::paths::state_dir(), name, hidden, PATIENCE)
}

fn claim_in(dir: &Path, name: &str, hidden: bool, patience: Duration) -> Option<Instance> {
    let (tx, shows) = channel();
    let ctx = SharedCtx::default();
    let instance = |lock| Instance {
        _lock: lock,
        shows,
        ctx: ctx.clone(),
    };
    let port: PathBuf = dir.join(format!("{name}.port"));
    let _ = std::fs::create_dir_all(dir);
    let Ok(lock) = File::create(dir.join(format!("{name}.lock"))) else {
        // Nowhere to keep a lock: better to run than not.
        return Some(instance(None));
    };
    let mut silent = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => {
                listen(&port, tx, ctx.clone());
                return Some(instance(Some(lock)));
            }
            Err(std::fs::TryLockError::Error(_)) => return Some(instance(None)),
            Err(std::fs::TryLockError::WouldBlock) => {}
        }
        match ask(&port, if hidden { PING } else { SHOW }).as_deref() {
            Some(OK) => return None,
            Some(LEAVING) => silent = Instant::now(),
            _ if silent.elapsed() > patience => {
                eprintln!("nd75 is already running, but doesn't answer.");
                return None;
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn ask(port: &Path, what: &str) -> Option<String> {
    let port: u16 = std::fs::read_to_string(port).ok()?.trim().parse().ok()?;
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    s.set_read_timeout(Some(ANSWER)).ok()?;
    s.write_all(format!("{what}\n").as_bytes()).ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    Some(line.trim().to_owned())
}

fn listen(port: &Path, tx: Sender<()>, ctx: SharedCtx) {
    let Ok(l) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else {
        return;
    };
    let Ok(at) = l.local_addr() else { return };
    let _ = std::fs::write(port, at.port().to_string());
    let _ = std::thread::Builder::new()
        .name("nd75-instance".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                let _ = answer(s, &tx, &ctx);
            }
        });
}

fn answer(mut s: TcpStream, tx: &Sender<()>, ctx: &SharedCtx) -> std::io::Result<()> {
    s.set_read_timeout(Some(ANSWER))?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line)?;
    let line = line.trim();
    if line != SHOW && line != PING {
        return Ok(());
    }
    if worker::quitting() {
        return writeln!(s, "{LEAVING}");
    }
    if line == SHOW {
        let _ = tx.send(());
        if let Some(c) = ctx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            c.request_repaint();
        }
        raise();
    }
    writeln!(s, "{OK}")
}

/// Focus the app's window through the compositor. On Wayland a window can't
/// take the focus itself.
pub fn raise() {
    #[cfg(unix)]
    match Backend::detect(&Env::current()) {
        Some(Backend::Niri) => {
            let _ = niri_focus();
        }
        Some(Backend::Hyprland) => run(
            "hyprctl",
            &[
                "dispatch",
                "focuswindow",
                &format!("pid:{}", std::process::id()),
            ],
        ),
        Some(Backend::Sway) => run("swaymsg", &[&format!("[pid={}] focus", std::process::id())]),
        _ => {}
    }
}

#[cfg(unix)]
fn run(prog: &str, args: &[&str]) {
    use std::process::{Command, Stdio};
    let _ = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The id of the window of process `pid` in niri's answer to `"Windows"`.
#[cfg(any(unix, test))]
fn niri_window(reply: &str, pid: u32) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(reply).ok()?;
    let w = v["Ok"]["Windows"]
        .as_array()?
        .iter()
        .find(|w| w["pid"].as_u64() == Some(u64::from(pid)))?;
    w["id"].as_u64()
}

#[cfg(unix)]
fn niri_focus() -> Option<()> {
    use std::os::unix::net::UnixStream;
    let request = |what: &str| {
        let mut s = UnixStream::connect(std::env::var_os("NIRI_SOCKET")?).ok()?;
        s.set_read_timeout(Some(ANSWER)).ok()?;
        s.write_all(format!("{what}\n").as_bytes()).ok()?;
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).ok()?;
        Some(line)
    };
    let id = niri_window(&request("\"Windows\"")?, std::process::id())?;
    request(&serde_json::json!({"Action": {"FocusWindow": {"id": id}}}).to_string())?;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_shows_the_first() {
        let d = std::env::temp_dir().join(format!("nd75-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let claim = |hidden| claim_in(&d, "window", hidden, ANSWER);
        let first = claim(false).unwrap();
        assert!(!first.asked_to_show());
        // Started at login while it is already open: stays as it is.
        assert!(claim(true).is_none());
        assert!(!first.asked_to_show());
        assert!(claim(false).is_none());
        assert!(first.asked_to_show());
        // The pretend keyboard has its own.
        assert!(claim_in(&d, "fake", false, ANSWER).is_some());
        drop(first);
        assert!(claim(false).is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn finds_its_window_in_niri() {
        let r = r#"{"Ok":{"Windows":[{"id":3,"app_id":"foot","pid":10},{"id":7,"app_id":"nd75","pid":42},{"id":8,"app_id":null,"pid":null}]}}"#;
        assert_eq!(niri_window(r, 42), Some(7));
        assert_eq!(niri_window(r, 5), None);
        assert_eq!(niri_window(r#"{"Err":"no"}"#, 42), None);
    }
}
