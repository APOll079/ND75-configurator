//! Key capture for macro recording while another window has the focus.
//!
//! The Windows driver does this with one low-level keyboard hook
//! (`SetWindowsHookExW`, `WH_KEYBOARD_LL`) and records keys only; mouse steps
//! are added by hand. Windows does the same here. Linux reads the kernel's
//! event devices (needs read access to `/dev/input`, normally the `input`
//! group), which also works on Wayland. Events are HID usages, as the macro
//! steps use them. Capture runs only while a recording is on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub usage: u8,
    pub down: bool,
}

/// A running capture; stops when dropped.
pub struct GlobalKeys {
    rx: Receiver<KeyEvent>,
    stop: Arc<AtomicBool>,
    #[cfg(windows)]
    thread_id: u32,
}

impl GlobalKeys {
    /// The key events since the last call.
    pub fn drain(&self) -> Vec<KeyEvent> {
        self.rx.try_iter().collect()
    }
}

impl Drop for GlobalKeys {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        win::quit(self.thread_id);
    }
}

/// Start capturing, or say why it can't.
pub fn start() -> Result<GlobalKeys, String> {
    let (tx, rx) = channel::<KeyEvent>();
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(target_os = "linux")]
    {
        linux::start(tx, stop.clone())?;
        Ok(GlobalKeys { rx, stop })
    }
    #[cfg(windows)]
    {
        let thread_id = win::start(tx)?;
        Ok(GlobalKeys {
            rx,
            stop,
            thread_id,
        })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (tx, rx, stop);
        Err("Recording outside the window is not available on this system.".into())
    }
}

/// HID usage for a Linux evdev key code (`KEY_*`). Right-hand modifiers count
/// as the left ones, like the in-window recorder; the Windows key has none.
#[cfg(any(target_os = "linux", test))]
pub fn usage_from_evdev(code: u16) -> Option<u8> {
    Some(match code {
        1 => 0x29,
        2..=10 => 0x1e + (code - 2) as u8,
        11 => 0x27,
        12 => 0x2d,
        13 => 0x2e,
        14 => 0x2a,
        15 => 0x2b,
        16..=25 => {
            [0x14, 0x1a, 0x08, 0x15, 0x17, 0x1c, 0x18, 0x0c, 0x12, 0x13][(code - 16) as usize]
        }
        26 => 0x2f,
        27 => 0x30,
        28 => 0x28,
        29 | 97 => 0xe0,
        30..=38 => [0x04, 0x16, 0x07, 0x09, 0x0a, 0x0b, 0x0d, 0x0e, 0x0f][(code - 30) as usize],
        39 => 0x33,
        40 => 0x34,
        41 => 0x35,
        42 | 54 => 0xe1,
        43 => 0x31,
        44..=50 => [0x1d, 0x1b, 0x06, 0x19, 0x05, 0x11, 0x10][(code - 44) as usize],
        51 => 0x36,
        52 => 0x37,
        53 => 0x38,
        55 => 0x55,
        56 | 100 => 0xe2,
        57 => 0x2c,
        58 => 0x39,
        59..=68 => 0x3a + (code - 59) as u8,
        69 => 0x53,
        70 => 0x47,
        71..=73 => 0x5f + (code - 71) as u8,
        74 => 0x56,
        75..=77 => 0x5c + (code - 75) as u8,
        78 => 0x57,
        79..=81 => 0x59 + (code - 79) as u8,
        82 => 0x62,
        83 => 0x63,
        86 => 0x64,
        87 => 0x44,
        88 => 0x45,
        96 => 0x58,
        98 => 0x54,
        99 => 0x46,
        102 => 0x4a,
        103 => 0x52,
        104 => 0x4b,
        105 => 0x50,
        106 => 0x4f,
        107 => 0x4d,
        108 => 0x51,
        109 => 0x4e,
        110 => 0x49,
        111 => 0x4c,
        119 => 0x48,
        183..=194 => 0x68 + (code - 183) as u8,
        _ => return None,
    })
}

/// HID usage for a Windows virtual-key code (same rules as above).
#[cfg(any(windows, test))]
pub fn usage_from_vk(vk: u32) -> Option<u8> {
    Some(match vk {
        0x08 => 0x2a,
        0x09 => 0x2b,
        0x0d => 0x28,
        0x10 | 0xa0 | 0xa1 => 0xe1,
        0x11 | 0xa2 | 0xa3 => 0xe0,
        0x12 | 0xa4 | 0xa5 => 0xe2,
        0x13 => 0x48,
        0x14 => 0x39,
        0x1b => 0x29,
        0x20 => 0x2c,
        0x21 => 0x4b,
        0x22 => 0x4e,
        0x23 => 0x4d,
        0x24 => 0x4a,
        0x25 => 0x50,
        0x26 => 0x52,
        0x27 => 0x4f,
        0x28 => 0x51,
        0x2c => 0x46,
        0x2d => 0x49,
        0x2e => 0x4c,
        0x30 => 0x27,
        0x31..=0x39 => 0x1e + (vk - 0x31) as u8,
        0x41..=0x5a => 0x04 + (vk - 0x41) as u8,
        0x60 => 0x62,
        0x61..=0x69 => 0x59 + (vk - 0x61) as u8,
        0x6a => 0x55,
        0x6b => 0x57,
        0x6d => 0x56,
        0x6e => 0x63,
        0x6f => 0x54,
        0x70..=0x7b => 0x3a + (vk - 0x70) as u8,
        0x7c..=0x87 => 0x68 + (vk - 0x7c) as u8,
        0x90 => 0x53,
        0x91 => 0x47,
        0xba => 0x33,
        0xbb => 0x2e,
        0xbc => 0x36,
        0xbd => 0x2d,
        0xbe => 0x37,
        0xbf => 0x38,
        0xc0 => 0x35,
        0xdb => 0x2f,
        0xdc => 0x31,
        0xdd => 0x30,
        0xde => 0x34,
        0xe2 => 0x64,
        _ => return None,
    })
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{usage_from_evdev, KeyEvent};
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::Arc;

    const EV_KEY: u16 = 1;
    const KEY_A: usize = 30;
    const KEY_ENTER: usize = 28;

    /// `EVIOCGBIT(ev, len)`.
    fn eviocgbit(ev: u32, len: u32) -> libc::c_ulong {
        ((2u32 << 30) | (len << 16) | ((b'E' as u32) << 8) | (0x20 + ev)) as libc::c_ulong
    }

    /// Whether the device has the letter and Enter keys (a real keyboard).
    fn is_keyboard(f: &std::fs::File) -> bool {
        let mut bits = [0u8; 96];
        // SAFETY: the buffer is as long as the length in the request.
        let r = unsafe {
            libc::ioctl(
                f.as_raw_fd(),
                eviocgbit(EV_KEY as u32, bits.len() as u32),
                bits.as_mut_ptr(),
            )
        };
        let has = |k: usize| r >= 0 && bits[k / 8] & (1 << (k % 8)) != 0;
        has(KEY_A) && has(KEY_ENTER)
    }

    pub fn start(tx: Sender<KeyEvent>, stop: Arc<AtomicBool>) -> Result<(), String> {
        use std::os::unix::fs::OpenOptionsExt;
        let mut files = Vec::new();
        let mut denied = false;
        if let Ok(dir) = std::fs::read_dir("/dev/input") {
            for e in dir.flatten() {
                let name = e.file_name();
                if !name.to_string_lossy().starts_with("event") {
                    continue;
                }
                match std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(e.path())
                {
                    Ok(f) if is_keyboard(&f) => files.push(f),
                    Ok(_) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => denied = true,
                    Err(_) => {}
                }
            }
        }
        if files.is_empty() {
            return Err(if denied {
                "Can't read the keyboards. Add your user to the input group and log in again."
                    .into()
            } else {
                "No keyboard found to record from.".into()
            });
        }
        std::thread::Builder::new()
            .name("nd75-keys".into())
            .spawn(move || {
                let size = std::mem::size_of::<libc::input_event>();
                let mut buf = vec![0u8; size * 32];
                while !stop.load(Ordering::SeqCst) {
                    let mut fds: Vec<libc::pollfd> = files
                        .iter()
                        .map(|f| libc::pollfd {
                            fd: f.as_raw_fd(),
                            events: libc::POLLIN,
                            revents: 0,
                        })
                        .collect();
                    // SAFETY: `fds` is a valid array of the given length.
                    let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 100) };
                    if n <= 0 {
                        continue;
                    }
                    for (f, p) in files.iter().zip(&fds) {
                        if p.revents & libc::POLLIN == 0 {
                            continue;
                        }
                        // SAFETY: reading into a buffer of the length given.
                        let got = unsafe {
                            libc::read(f.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len())
                        };
                        if got <= 0 {
                            continue;
                        }
                        for ev in buf[..got as usize].chunks_exact(size) {
                            // SAFETY: `ev` is one whole `input_event`; unaligned read.
                            let ev: libc::input_event =
                                unsafe { std::ptr::read_unaligned(ev.as_ptr().cast()) };
                            // Value 2 is auto-repeat.
                            if ev.type_ == EV_KEY && ev.value != 2 {
                                if let Some(usage) = usage_from_evdev(ev.code) {
                                    let _ = tx.send(KeyEvent {
                                        usage,
                                        down: ev.value != 0,
                                    });
                                }
                            }
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use super::{usage_from_vk, KeyEvent};
    use std::sync::mpsc::Sender;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
        KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_QUIT,
    };

    static SINK: Mutex<Option<Sender<KeyEvent>>> = Mutex::new(None);
    const LLKHF_UP: u32 = 0x80;

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == 0 && lparam != 0 {
            // SAFETY: for WH_KEYBOARD_LL, `lparam` points at a KBDLLHOOKSTRUCT.
            let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            if let Some(usage) = usage_from_vk(k.vkCode) {
                if let Ok(g) = SINK.lock() {
                    if let Some(tx) = g.as_ref() {
                        let _ = tx.send(KeyEvent {
                            usage,
                            down: k.flags & LLKHF_UP == 0,
                        });
                    }
                }
            }
        }
        // SAFETY: passes the hook arguments on unchanged.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    /// Run the hook on its own thread (it needs a message loop); returns the
    /// thread id to post the quit to.
    pub fn start(tx: Sender<KeyEvent>) -> Result<u32, String> {
        if let Ok(mut g) = SINK.lock() {
            *g = Some(tx);
        }
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("nd75-keys".into())
            .spawn(move || {
                // SAFETY: plain Win32 calls; the hook is removed before return.
                unsafe {
                    let h = SetWindowsHookExW(
                        WH_KEYBOARD_LL,
                        Some(hook),
                        GetModuleHandleW(std::ptr::null()),
                        0,
                    );
                    if h.is_null() {
                        let _ =
                            ready_tx.send(Err("Windows refused the keyboard hook.".to_string()));
                        return;
                    }
                    let _ = ready_tx.send(Ok(GetCurrentThreadId()));
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
                    UnhookWindowsHookEx(h);
                }
                if let Ok(mut g) = SINK.lock() {
                    *g = None;
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx
            .recv()
            .map_err(|_| "The keyboard hook did not start.".to_string())?
    }

    pub fn quit(thread_id: u32) {
        // SAFETY: posts a message to our own hook thread.
        unsafe {
            PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_and_virtual_keys_agree() {
        // (evdev code, virtual key, usage)
        for (code, vk, usage) in [
            (30u16, 0x41u32, 0x04u8),
            (44, 0x5a, 0x1d),
            (2, 0x31, 0x1e),
            (11, 0x30, 0x27),
            (28, 0x0d, 0x28),
            (1, 0x1b, 0x29),
            (57, 0x20, 0x2c),
            (59, 0x70, 0x3a),
            (88, 0x7b, 0x45),
            (103, 0x26, 0x52),
            (111, 0x2e, 0x4c),
            (42, 0xa0, 0xe1),
            (54, 0xa1, 0xe1),
            (29, 0xa2, 0xe0),
            (100, 0xa5, 0xe2),
            (39, 0xba, 0x33),
            (86, 0xe2, 0x64),
            (82, 0x60, 0x62),
            (79, 0x61, 0x59),
            (183, 0x7c, 0x68),
        ] {
            assert_eq!(usage_from_evdev(code), Some(usage), "evdev {code}");
            assert_eq!(usage_from_vk(vk), Some(usage), "vk {vk:#x}");
        }
        assert_eq!(usage_from_evdev(125), None);
        assert_eq!(usage_from_vk(0x5b), None);
    }

    #[test]
    fn every_usage_stays_inside_the_hid_keyboard_page() {
        for c in 0..300u16 {
            if let Some(u) = usage_from_evdev(c) {
                assert!(
                    u < 0x78 || (0xe0..=0xe2).contains(&u),
                    "evdev {c} -> {u:#x}"
                );
            }
        }
        for v in 0..0x100u32 {
            if let Some(u) = usage_from_vk(v) {
                assert!(
                    u < 0x78 || (0xe0..=0xe2).contains(&u),
                    "vk {v:#x} -> {u:#x}"
                );
            }
        }
    }

    #[test]
    fn letters_cover_the_alphabet_once() {
        let mut seen: Vec<u8> = (30..=38)
            .chain(44..=50)
            .chain(16..=25)
            .filter_map(usage_from_evdev)
            .collect();
        seen.sort();
        assert_eq!(seen, (0x04..=0x1d).collect::<Vec<u8>>());
    }
}
