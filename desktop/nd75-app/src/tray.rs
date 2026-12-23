//! Tray icon (StatusNotifierItem, via the pure-Rust `ksni` crate). Linux
//! only; elsewhere, and when no tray host is running, `start` gives `None`
//! and the window behaves as before.

use crate::worker::Handle;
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

    /// Lets the tray wake the UI once the window exists, and wait for the
    /// writes when quitting.
    pub fn set_app(&self, _ctx: &egui::Context, _usb: Handle) {
        #[cfg(target_os = "linux")]
        {
            let mut app = self.inner.app.lock().unwrap_or_else(|e| e.into_inner());
            *app = Some((_ctx.clone(), _usb));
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

    type SharedApp = Arc<Mutex<Option<(egui::Context, Handle)>>>;

    pub struct Inner {
        pub handle: ksni::blocking::Handle<NdTray>,
        pub app: SharedApp,
    }

    pub struct NdTray {
        tx: Sender<TrayEvent>,
        app: SharedApp,
    }

    impl NdTray {
        fn send(&self, e: TrayEvent) {
            let _ = self.tx.send(e);
            let app = self.app.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some((ctx, _)) = &app {
                ctx.request_repaint();
            }
            match e {
                TrayEvent::Show => {
                    std::thread::spawn(crate::instance::raise);
                }
                TrayEvent::Quit => {
                    // At once, so that a new start waits for this one to go.
                    crate::worker::hurry();
                    std::thread::spawn(|| crate::leave::watch(app.map(|a| a.1)));
                }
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
        let app: SharedApp = Arc::default();
        let handle = NdTray {
            tx,
            app: app.clone(),
        }
        .spawn()
        .ok()?;
        Some(Tray {
            rx,
            inner: Inner { handle, app },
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
