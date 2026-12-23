//! Quitting from the tray when the window gets no frames. A window that is
//! hidden may not be drawn at all, and then nothing handles Quit. The writes
//! are finished first here too; the window's own way out is in `main.rs`.

use crate::background;
use crate::screen::Job;
use crate::worker::{self, Cmd, Handle};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// No frame for this long: the window isn't being drawn.
const NO_FRAMES: Duration = Duration::from_secs(3);

struct State {
    last_frame: Option<Instant>,
    /// What the background helper goes on with.
    job: Option<Job>,
    /// Everything is written and saved.
    left: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    last_frame: None,
    job: None,
    left: false,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Called every frame, with what should go on when the app is closed.
pub fn frame(job: Option<Job>) {
    let mut s = state();
    if !s.left {
        s.last_frame = Some(Instant::now());
        s.job = job;
    }
}

/// The keyboard is free: the background helper takes over, if it has a job.
pub fn hand_over() {
    let job = {
        let mut s = state();
        s.left = true;
        s.job.take()
    };
    if let Some(job) = job {
        if background::save_job(&job).is_ok() {
            let _ = background::spawn();
        }
    }
}

/// After Quit in the tray menu: ends the program if the window doesn't.
pub fn watch(usb: Option<Handle>) {
    let asked = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let (left, seen) = {
            let s = state();
            (s.left, s.last_frame.map_or(asked, |t| t.max(asked)))
        };
        if left {
            // Nothing is left to do; only the window hasn't gone.
            std::thread::sleep(NO_FRAMES);
            std::process::exit(0);
        }
        if seen.elapsed() < NO_FRAMES {
            continue;
        }
        if let Some(usb) = &usb {
            worker::hurry();
            usb.send(Cmd::Quit);
            while !usb.done() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        // The emulator saves its memory a second after the last write.
        std::thread::sleep(Duration::from_millis(1500));
        hand_over();
        std::process::exit(0);
    }
}
