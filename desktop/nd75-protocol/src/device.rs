//! Port of `device.ts`. Blocking; call from a worker thread.
use crate::commands::{op, read_keymap_op, write_keymap_op, KEYMAP_PACKET_COUNT};
use crate::keymap::Layer9;
use crate::packet::{
    apply_terminator, begin_tx_packet, begin_tx_rgb_packet, command_packet_param, end_packet,
    end_packet_param, is_ack,
};
use crate::rgb::{encode_rgb_state, RgbState};
use crate::tft::{chunk_image, tft_begin_packet};
use crate::{Error, Layer, Result, Transport};
use std::thread::sleep;
use std::time::Duration;

const STEP_MS: u64 = 5;
const LONG_MS: u64 = 20;
const KEYMAP_PACKET_MS: u64 = 50;
/// The upload fails if the keyboard is silent this long between chunks.
const STALL: Duration = Duration::from_millis(5000);

fn ms(n: u64) {
    sleep(Duration::from_millis(n));
}

#[derive(Clone, Debug)]
pub struct FirmwareInfo {
    /// e.g. "V12"
    pub version: String,
    pub raw: Vec<u8>,
}

pub struct Nd75Device {
    control: Box<dyn Transport>,
    screen: Option<Box<dyn Transport>>,
}

impl Nd75Device {
    pub fn new(control: Box<dyn Transport>, screen: Option<Box<dyn Transport>>) -> Self {
        Self { control, screen }
    }
    /// DEVICE_INFO: version is `"V" + (r[9] * 10 + r[8])`.
    pub fn firmware_version(&mut self) -> Result<FirmwareInfo> {
        self.control
            .send_feature(&command_packet_param(op::DEVICE_INFO, 0x02))?;
        ms(STEP_MS * 2);
        self.control.receive_feature()?; // ACK
        ms(STEP_MS * 2);
        let payload = self.control.receive_feature()?;
        let version = format!("V{}", u32::from(payload[9]) * 10 + u32::from(payload[8]));
        self.end_transaction()?;
        Ok(FirmwareInfo {
            version,
            raw: payload.to_vec(),
        })
    }

    pub fn read_keymap_raw(&mut self, layer: Layer) -> Result<Layer9> {
        self.begin_transaction()?;
        let cmd = command_packet_param(read_keymap_op(layer), KEYMAP_PACKET_COUNT as u8);
        self.control.send_feature(&cmd)?;
        ms(LONG_MS / 2);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("the keymap read"));
        }
        let mut packets: Layer9 = [[0; 64]; 9];
        for p in packets.iter_mut() {
            ms(KEYMAP_PACKET_MS);
            *p = self.control.receive_feature()?;
        }
        self.end_transaction()?;
        Ok(packets)
    }

    /// Read-only probe: `04 18`, then `04 <opcode>` with `[8] = packets`, then
    /// `packets` replies, then `04 02`. Only for read opcodes found in the
    /// firmware (0x05, 0x10, 0x12, 0x14, 0x16, 0x22, 0x26). Returns the
    /// acknowledgement followed by the packets.
    pub fn read_raw(&mut self, opcode: u8, packets: u8) -> Result<Vec<crate::Packet>> {
        self.begin_transaction()?;
        self.control
            .send_feature(&command_packet_param(opcode, packets))?;
        ms(LONG_MS / 2);
        let mut out = vec![self.control.receive_feature()?];
        if is_ack(&out[0]) {
            for _ in 0..packets {
                ms(KEYMAP_PACKET_MS);
                out.push(self.control.receive_feature()?);
            }
        }
        self.end_transaction()?;
        Ok(out)
    }

    /// Sends the 9 packets exactly as given (END has `[8]=1`).
    pub fn write_keymap_raw(&mut self, layer: Layer, packets: &Layer9) -> Result<()> {
        self.begin_transaction()?;
        let cmd = command_packet_param(write_keymap_op(layer), KEYMAP_PACKET_COUNT as u8);
        ms(STEP_MS);
        self.control.send_feature(&cmd)?;
        ms(STEP_MS);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("the keymap write"));
        }
        for p in packets {
            self.control.send_feature(p)?;
            ms(KEYMAP_PACKET_MS);
        }
        ms(LONG_MS);
        self.control.send_feature(&end_packet_param(1))?;
        ms(30);
        self.control.receive_feature()?;
        Ok(())
    }

    pub fn set_rgb_state(&mut self, state: &RgbState) -> Result<()> {
        self.begin_transaction()?;
        ms(STEP_MS);
        self.control
            .send_feature(&command_packet_param(op::WRITE_RGB_STATE, 1))?;
        ms(STEP_MS);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("the RGB state write"));
        }
        ms(STEP_MS);
        self.control.send_feature(&encode_rgb_state(state))?;
        ms(STEP_MS);
        self.end_transaction()
    }

    /// Replace every macro on the keyboard with `packets` from
    /// [`crate::macros::encode_macros`]. Same steps as the official
    /// configurator: 04 19, 04 15 with the packet count, the packets, 04 02.
    pub fn write_macros(&mut self, packets: &[crate::Packet]) -> Result<()> {
        self.control.send_feature(&begin_tx_rgb_packet())?;
        ms(STEP_MS);
        self.control.receive_feature()?;
        ms(STEP_MS);
        self.control
            .send_feature(&command_packet_param(op::WRITE_MACROS, packets.len() as u8))?;
        ms(STEP_MS);
        self.control.receive_feature()?;
        ms(STEP_MS);
        for p in packets {
            self.control.send_feature(p)?;
            ms(LONG_MS);
        }
        self.end_transaction()
    }

    /// One WRITE_CONFIG payload from `config::*_payload`. The AA 55 terminator is
    /// applied to a copy before sending.
    pub fn write_config(&mut self, payload: &crate::Packet) -> Result<()> {
        self.begin_transaction()?;
        ms(STEP_MS);
        self.control
            .send_feature(&command_packet_param(op::WRITE_CONFIG, 1))?;
        ms(STEP_MS);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("the config write"));
        }
        let mut payload = *payload;
        apply_terminator(&mut payload);
        ms(STEP_MS);
        self.control.send_feature(&payload)?;
        ms(LONG_MS);
        self.end_transaction()
    }

    /// RGB565 frames (see tft.rs). `progress(sent, total)` after each chunk.
    ///
    /// Sends the first chunk, then waits (up to 5 s) for an input report on the
    /// screen interface before each following chunk and after the last. A stall
    /// is reported as `Error::Unexpected("TFT upload stalled at chunk i/n ...")`
    /// because `Error::Timeout` only carries a static string.
    pub fn upload_image(
        &mut self,
        rgb565: &[u8],
        frame_delays: &[u8],
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<()> {
        if self.screen.is_none() {
            return Err(Error::NoScreen);
        }
        let chunks = chunk_image(rgb565, frame_delays);
        let total = chunks.len();

        self.begin_transaction()?;
        ms(STEP_MS);
        self.control.send_feature(&tft_begin_packet(total))?;
        ms(STEP_MS);
        if !is_ack(&self.control.receive_feature()?) {
            return Err(Error::NoAck("TFT_BEGIN"));
        }

        let screen = self.screen.as_mut().ok_or(Error::NoScreen)?;
        screen.send_output(&chunks[0])?;
        for i in 0..total {
            if screen.read_input(STALL)?.is_none() {
                return Err(Error::Unexpected(format!(
                    "TFT upload stalled at chunk {i}/{total} (no ack for {}ms)",
                    STALL.as_millis()
                )));
            }
            progress(i + 1, total);
            if i + 1 < total {
                screen.send_output(&chunks[i + 1])?;
            }
        }
        self.end_transaction()
    }

    fn begin_transaction(&mut self) -> Result<()> {
        self.control.send_feature(&begin_tx_packet())?;
        ms(STEP_MS);
        self.control.receive_feature()?;
        Ok(())
    }

    fn end_transaction(&mut self) -> Result<()> {
        self.control.send_feature(&end_packet())?;
        ms(STEP_MS);
        self.control.receive_feature()?;
        Ok(())
    }
}
