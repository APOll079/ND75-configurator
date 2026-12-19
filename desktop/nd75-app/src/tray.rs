//! Tray icon (StatusNotifierItem, via the pure-Rust `ksni` crate). Linux
//! only; elsewhere, and when no tray host is running, `start` gives `None`
//! and the window behaves as before.

use eframe::egui;
use std::sync::mpsc::Receiver;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Show,
    Quit,
}

pub struct Tray {
    rx: Receiver<TrayEvent>,
    #[cfg(target_os = "linux")]
    inner: linux::Inner,
}

impl Tray {
    /// Events since the last call.
    pub fn poll(&self) -> Vec<TrayEvent> {
        self.rx.try_iter().collect()
    }

    /// Lets the tray wake the UI once the window exists.
    pub fn set_ctx(&self, _ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        {
            *self.inner.ctx.lock().unwrap_or_else(|e| e.into_inner()) = Some(_ctx.clone());
        }
    }

    pub fn shutdown(&self) {
        #[cfg(target_os = "linux")]
        {
            let _ = self.inner.handle.shutdown();
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use ksni::blocking::TrayMethods;
    use ksni::menu::StandardItem;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type SharedCtx = Arc<Mutex<Option<egui::Context>>>;

    pub struct Inner {
        pub handle: ksni::blocking::Handle<NdTray>,
        pub ctx: SharedCtx,
    }

    pub struct NdTray {
        tx: Sender<TrayEvent>,
        ctx: SharedCtx,
    }

    impl NdTray {
        fn send(&self, e: TrayEvent) {
            let _ = self.tx.send(e);
            if let Some(c) = self.ctx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                c.request_repaint();
            }
            if e == TrayEvent::Quit {
                // A hidden window may never get the frame that handles Quit.
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_secs(3));
                    std::process::exit(0);
                });
            }
        }
    }

    impl ksni::Tray for NdTray {
        fn id(&self) -> String {
            "nd75".into()
        }
        fn title(&self) -> String {
            "ND75".into()
        }
        fn icon_name(&self) -> String {
            "input-keyboard".into()
        }
        fn activate(&mut self, _x: i32, _y: i32) {
            self.send(TrayEvent::Show);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            vec![
                StandardItem {
                    label: "Show".into(),
                    activate: Box::new(|t: &mut Self| t.send(TrayEvent::Show)),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Quit".into(),
                    activate: Box::new(|t: &mut Self| t.send(TrayEvent::Quit)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub fn start() -> Option<Tray> {
        let (tx, rx) = channel();
        let ctx: SharedCtx = Arc::default();
        let handle = NdTray {
            tx,
            ctx: ctx.clone(),
        }
        .spawn()
        .ok()?;
        Some(Tray {
            rx,
            inner: Inner { handle, ctx },
        })
    }
}

/// A tray icon, if this platform and desktop have somewhere to show one.
pub fn start() -> Option<Tray> {
    #[cfg(target_os = "linux")]
    {
        linux::start()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
