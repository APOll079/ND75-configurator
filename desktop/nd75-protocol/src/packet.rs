//! Port of `packet.ts`: low-level packet builders.
use crate::commands::{op, CATEGORY, PACKET_SIZE, TERMINATOR_HI, TERMINATOR_LO};
use crate::Packet;

pub fn empty_packet() -> Packet {
    [0; PACKET_SIZE]
}

/// `[0]=0x04`, `[1]=opcode`, other bytes zero.
pub fn command_packet(opcode: u8) -> Packet {
    let mut p = empty_packet();
    p[0] = CATEGORY;
    p[1] = opcode;
    p
}

/// Command packet with the parameter byte at `[8]`.
pub fn command_packet_param(opcode: u8, param: u8) -> Packet {
    let mut p = command_packet(opcode);
    p[8] = param;
    p
}

pub fn begin_tx_packet() -> Packet {
    command_packet(op::BEGIN_TX)
}

pub fn begin_tx_rgb_packet() -> Packet {
    command_packet(op::BEGIN_TX_RGB)
}

/// END packet with `[8]=0` (RGB, config). Keymap writes use [`end_packet_param`] with 1.
pub fn end_packet() -> Packet {
    command_packet(op::END)
}

pub fn end_packet_param(param: u8) -> Packet {
    command_packet_param(op::END, param)
}

/// Set bytes 62-63 to 0xAA 0x55.
pub fn apply_terminator(packet: &mut Packet) {
    packet[62] = TERMINATOR_HI;
    packet[63] = TERMINATOR_LO;
}

/// ACK is byte `[3] == 0x01`.
pub fn is_ack(response: &[u8]) -> bool {
    response.len() >= 4 && response[3] == 0x01
}

/// Space-separated lowercase hex, e.g. `04 18 00`.
pub fn to_hex(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A zeroed packet with the ACK byte set.
pub fn ack_packet() -> Packet {
    let mut p = empty_packet();
    p[3] = 0x01;
    p
}
