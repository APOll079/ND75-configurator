//! `nd75 --background`: keeps the clock or weather on the keyboard's screen
//! up to date after the window is closed. No window, no tray: it runs until
//! the app is opened again (which stops it and takes over) or the job file
//! is removed.
//!
//! Files, in the app's state directory (see `paths.rs`): `background.json`
//! (what to show) and `background.pid`.
//!
//! The detach/stop machinery below (`spawn`, `running_pid`, `stop_running`)
//! uses `setsid`, signal 0 and `SIGTERM` on Unix, and `DETACHED_PROCESS`,
//! `OpenProcess` and `taskkill` on Windows. Other OSes get an error/no-ops.

use crate::screen::{self, Job};
use nd75_protocol::tft::rgba_to_rgb565;
use nd75_protocol::Nd75Device;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

fn dir() -> PathBuf {
    crate::paths::state_dir()
}

fn job_path() -> PathBuf {
    dir().join("background.json")
}

fn pid_path() -> PathBuf {
    dir().join("background.pid")
}

pub fn load_job() -> Option<Job> {
    let text = std::fs::read_to_string(job_path()).ok()?;
    Job::from_json(&text)
}

pub fn save_job(job: &Job) -> std::io::Result<()> {
    std::fs::create_dir_all(dir())?;
    std::fs::write(job_path(), job.to_json())
}

pub fn clear_job() {
    let _ = std::fs::remove_file(job_path());
}

/// The app is starting: stops a running helper and returns what it was, or
/// after a reboot would have been, showing. The file stays.
pub fn take_over() -> Option<Job> {
    stop_running();
    load_job()
}

/// Start `nd75 --background`, detached from this process and its terminal.
#[cfg(unix)]
pub fn spawn() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--background")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // SAFETY: setsid is async-signal-safe and only detaches the child from
    // the terminal's session, so closing the terminal doesn't stop it.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn()?;
    Ok(())
}

#[cfg(windows)]
pub fn spawn() -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let exe = std::env::current_exe()?;
    std::process::Command::new(exe)
        .arg("--background")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()?;
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub fn spawn() -> std::io::Result<()> {
    Err(std::io::Error::other(
        "the background screen-update helper isn't available on this OS yet",
    ))
}

/// The running helper's pid, if the pid file points at one that is still
/// alive. On Linux this also checks the process's command line; elsewhere
/// (no `/proc`) it trusts the pid file once the process itself is alive.
#[cfg(unix)]
fn running_pid() -> Option<i32> {
    let pid: i32 = std::fs::read_to_string(pid_path())
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if pid == std::process::id() as i32 {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let args: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
        if !args.iter().any(|a| *a == b"--background") {
            return None;
        }
    }
    // SAFETY: signal 0 only probes whether `pid` exists and is ours to
    // signal; nothing is actually sent to it.
    (unsafe { libc::kill(pid, 0) } == 0).then_some(pid)
}

/// Windows: the pid file's process is alive (exit code `STILL_ACTIVE`).
#[cfg(windows)]
fn running_pid() -> Option<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    let pid: u32 = std::fs::read_to_string(pid_path())
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if pid == std::process::id() {
        return None;
    }
    // SAFETY: plain query on a pid; the handle is closed before returning.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        (ok && code == STILL_ACTIVE).then_some(pid)
    }
}

#[cfg(not(any(unix, windows)))]
fn running_pid() -> Option<i32> {
    None
}

/// Stop a running helper so the app can use the keyboard. Waits up to 3 s.
#[cfg(unix)]
pub fn stop_running() -> bool {
    let Some(pid) = running_pid() else {
        return false;
    };
    // SAFETY: plain kill(2) on a pid checked above to be our helper.
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    let until = Instant::now() + Duration::from_secs(3);
    // SAFETY: signal 0, see `running_pid`.
    while Instant::now() < until && unsafe { libc::kill(pid, 0) } == 0 {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(pid_path());
    true
}

#[cfg(windows)]
pub fn stop_running() -> bool {
    use std::os::windows::process::CommandExt;
    let Some(pid) = running_pid() else {
        return false;
    };
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until && running_pid().is_some() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(pid_path());
    true
}

#[cfg(not(any(unix, windows)))]
pub fn stop_running() -> bool {
    false
}

/// Main loop of `nd75 --background`.
pub fn run() {
    if running_pid().is_some() {
        return; // one helper is enough
    }
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(pid_path(), std::process::id().to_string());

    let mut dev: Option<Nd75Device> = None;
    let mut live = screen::Live::new();
    // Fetched weather or price, and when by the wall clock: the PC may sleep.
    let mut remote: Option<(screen::Remote, SystemTime)> = None;
    let mut last: Option<Vec<u8>> = None;
    let mut shown_job: Option<Job> = None;
    // Stops once the app removes the job file.
    while let Some(job) = load_job() {
        if dev.is_none() {
            dev = nd75_protocol::hid::open_nd75()
                .ok()
                .map(|(c, s)| Nd75Device::new(c, s));
        }
        if shown_job.as_ref() != Some(&job) {
            if !shown_job.as_ref().is_some_and(|j| j.same_source(&job)) {
                remote = None;
                live = screen::Live::new();
            }
            last = None;
            shown_job = Some(job.clone());
        }

        let frames = if screen::is_remote(&job) {
            if remote
                .as_ref()
                .is_none_or(|(_, at)| at.elapsed().map_or(true, |age| age >= job.ttl()))
            {
                let known = match &remote {
                    Some((screen::Remote::Weather(_, p), _)) => Some(p.clone()),
                    _ => None,
                };
                if let Ok(r) = screen::fetch_remote(&job, known) {
                    remote = Some((r, SystemTime::now()));
                }
            }
            remote
                .as_ref()
                .and_then(|(r, _)| screen::job_frames(&mut live, &job, Some(r)))
        } else {
            screen::job_frames(&mut live, &job, None)
        };

        let mut sent = false;
        if let (Some(d), Some(f)) = (dev.as_mut(), frames) {
            // Same picture as last time: nothing to send.
            if last.as_ref() == Some(&f.rgba) {
                sent = true;
            } else {
                match d.upload_image(&rgba_to_rgb565(&f.rgba), &f.delays, &mut |_, _| {}) {
                    Ok(()) => {
                        sent = true;
                        last = Some(f.rgba);
                    }
                    Err(_) => {
                        dev = None; // unplugged or busy: try again next time
                        last = None;
                    }
                }
            }
        }

        // Retry sooner when nothing could be sent.
        let wait = job.next_wait(sent);
        // Sleep in steps so a removed job file is noticed quickly.
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if !job_path().exists() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    let _ = std::fs::remove_file(pid_path());
}
