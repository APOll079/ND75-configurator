//! Port of `adapter.ts`: the only thing that touches USB.
use crate::{Packet, Result};
use std::time::Duration;

pub trait Transport: Send {
    /// Set_Report on report id 0 (the 64 data bytes, without the id).
    fn send_feature(&mut self, data: &Packet) -> Result<()>;
    /// Get_Report on report id 0.
    fn receive_feature(&mut self) -> Result<Packet>;
    /// Output report on report id 0 (screen interface only).
    fn send_output(&mut self, data: &[u8]) -> Result<()>;
    /// Wait for one input report. `Ok(None)` on timeout.
    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>>;
}

/// Records what was sent and replays canned responses (port of MockHIDAdapter).
#[derive(Default)]
pub struct MockTransport {
    pub sent: Vec<Packet>,
    pub sent_output: Vec<Vec<u8>>,
    pub responses: std::collections::VecDeque<Packet>,
    pub inputs: std::collections::VecDeque<Vec<u8>>,
}

impl MockTransport {
    pub fn new() -> Self {
        Self::default()
    }
    /// Queue a response for the next `receive_feature` call.
    pub fn queue_response(&mut self, p: Packet) {
        self.responses.push_back(p);
    }
    /// Queue an input report for the next `read_input` call.
    pub fn queue_input(&mut self, data: Vec<u8>) {
        self.inputs.push_back(data);
    }
    /// Forget everything recorded or queued.
    pub fn reset(&mut self) {
        self.sent.clear();
        self.sent_output.clear();
        self.responses.clear();
        self.inputs.clear();
    }
}

impl Transport for MockTransport {
    fn send_feature(&mut self, data: &Packet) -> Result<()> {
        self.sent.push(*data);
        Ok(())
    }
    /// Next queued response, or a zeroed packet with `[3] = 1` (the TS mock's default ACK).
    fn receive_feature(&mut self) -> Result<Packet> {
        Ok(self
            .responses
            .pop_front()
            .unwrap_or_else(crate::packet::ack_packet))
    }
    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        self.sent_output.push(data.to_vec());
        Ok(())
    }
    /// Next queued input report, or `None` (timeout) without waiting.
    fn read_input(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>> {
        Ok(self.inputs.pop_front())
    }
}

/// A [`MockTransport`] you can keep a handle to after boxing it into an
/// [`crate::Nd75Device`], so tests can inspect what was sent.
#[derive(Clone, Default)]
pub struct SharedMock(pub std::sync::Arc<std::sync::Mutex<MockTransport>>);

impl SharedMock {
    pub fn new() -> Self {
        Self::default()
    }
    /// Lock the inner mock. Panics if a previous holder panicked.
    pub fn lock(&self) -> std::sync::MutexGuard<'_, MockTransport> {
        self.0.lock().unwrap()
    }
}

impl Transport for SharedMock {
    fn send_feature(&mut self, data: &Packet) -> Result<()> {
        self.lock().send_feature(data)
    }
    fn receive_feature(&mut self) -> Result<Packet> {
        self.lock().receive_feature()
    }
    fn send_output(&mut self, data: &[u8]) -> Result<()> {
        self.lock().send_output(data)
    }
    fn read_input(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        self.lock().read_input(timeout)
    }
}
