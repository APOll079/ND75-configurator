//! The emulated keyboard as a USB device the rest of the app can open.

use crate::Emu;
use nd75_protocol::{Error, Packet, Result, Transport};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A keyboard shared by the window, the USB side and the thread that runs it.
#[derive(Clone)]
pub struct Emulator(Arc<Mutex<Emu>>);

const WAIT: Duration = Duration::from_secs(3);

/// By now the firmware has shown its first screen, in milliseconds.
const STARTED: u64 = 1500;

impl Emulator {
    pub fn new(e: Emu) -> Self {
        Self(Arc::new(Mutex::new(e)))
    }

    pub fn lock(&self) -> MutexGuard<'_, Emu> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether anyone else still holds it.
    pub fn shared(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }

    fn wait<T>(&self, what: &'static str, mut f: impl FnMut(&mut Emu) -> Option<T>) -> Result<T> {
        self.wait_for(WAIT, &mut f)?.ok_or(Error::Timeout(what))
    }

    fn wait_for<T>(
        &self,
        time: Duration,
        f: &mut dyn FnMut(&mut Emu) -> Option<T>,
    ) -> Result<Option<T>> {
        let until = Instant::now() + time;
        loop {
            {
                let mut e = self.lock();
                if let Some(v) = f(&mut e) {
                    return Ok(Some(v));
                }
                if e.stopped().is_some() {
                    return Err(Error::Io("the emulator stopped".into()));
                }
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    }

    fn finish(&self, id: u64, what: &'static str) -> Result<Vec<u8>> {
        self.wait(what, |e| e.host.reply(id))?
            .map_err(|()| Error::Io("the emulated keyboard refused the transfer".into()))
    }

    /// The control and the screen interface.
    pub fn open(&self) -> (Box<dyn Transport>, Box<dyn Transport>) {
        // Commands sent while it still starts up get the previous answer.
        // If it never gets there, the first transfer reports it.
        let _ = self.wait_for(WAIT, &mut |e| {
            (e.millis() >= STARTED && e.host.idle()).then_some(())
        });
        (
            Box::new(Interface(self.clone(), 2)),
            Box::new(Interface(self.clone(), 4)),
        )
    }
}

/// One interface; the number is the endpoint its reports come from.
pub struct Interface(Emulator, usize);

impl Transport for Interface {
    fn send_feature(&mut self, data: &Packet) -> Result<()> {
        let id = self.0.lock().host.set_feature(data);
        self.0.finish(id, "a feature report").map(|_| ())
    }

    fn receive_feature(&mut self) -> Result<Packet> {
        let id = self.0.lock().host.get_feature();
        let r = self.0.finish(id, "a reply")?;
        r.try_into()
            .map_err(|r: Vec<u8>| Error::Unexpected(format!("{} bytes", r.len())))
    }

    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        {
            let mut e = self.0.lock();
            for c in data.chunks(64) {
                let mut p = [0; 64];
                p[..c.len()].copy_from_slice(c);
                e.host.out.push_back(p);
            }
        }
        self.0
            .wait("screen data", |e| e.host.out.is_empty().then_some(()))
    }

    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let ep = self.1;
        self.0
            .wait_for(timeout, &mut |e| e.host.reports[ep].pop_front())
    }
}
