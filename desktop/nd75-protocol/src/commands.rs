//! Port of `commands.ts`: USB ids, opcodes and packet constants.
use crate::Layer;

pub const CATEGORY: u8 = 0x04;
/// All ND75 feature reports are 64 bytes.
pub const PACKET_SIZE: usize = 64;
/// Terminator at bytes 62-63 of the final packet of a multi-packet write.
pub const TERMINATOR_HI: u8 = 0xaa;
pub const TERMINATOR_LO: u8 = 0x55;

pub const VENDOR_ID: u16 = 0x36b5;
pub const PRODUCT_ID: u16 = 0x2ba7;
pub const CONTROL_USAGE_PAGE: u16 = 0xff13;
pub const CONTROL_USAGE: u16 = 0x01;
pub const SCREEN_USAGE_PAGE: u16 = 0xff68;
pub const SCREEN_USAGE: u16 = 0x61;

/// Opcodes: the second byte of a control packet.
pub mod op {
    pub const END: u8 = 0x02;
    pub const DEVICE_INFO: u8 = 0x05;
    pub const READ_KEYMAP_L0: u8 = 0x10;
    pub const WRITE_KEYMAP_L0: u8 = 0x11;
    pub const READ_RGB_STATE: u8 = 0x12;
    pub const WRITE_RGB_STATE: u8 = 0x13;
    /// Per-key colour page (9 packets, 144 slots x `[slot, R, G, B]`).
    pub const READ_PERKEY: u8 = 0x22;
    pub const WRITE_PERKEY: u8 = 0x23;
    /// Write every macro (after BEGIN_TX_MACROS); `[8]` = packet count.
    pub const READ_MACROS: u8 = 0x14;
    pub const WRITE_MACROS: u8 = 0x15;
    /// Settings page (1 packet): read / write.
    pub const READ_SETTINGS: u8 = 0x16;
    pub const WRITE_SETTINGS: u8 = 0x17;
    pub const BEGIN_TX: u8 = 0x18;
    pub const BEGIN_TX_RGB: u8 = 0x19;
    /// The official configurator opens a macro write with this.
    pub const BEGIN_TX_MACROS: u8 = 0x19;
    pub const READ_KEYMAP_L1: u8 = 0x26;
    pub const WRITE_KEYMAP_L1: u8 = 0x27;
    pub const WRITE_CONFIG: u8 = 0x28;
    pub const TFT_BEGIN: u8 = 0x72;
    pub const SERIAL: u8 = 0xf0;
    /// Battery bucket in the ACK's `[4]`; needs no END.
    pub const READ_BATTERY: u8 = 0xf6;
}

/// Payload packets after a keymap write opcode.
pub const KEYMAP_PACKET_COUNT: usize = 9;
/// Bytes per key entry in a keymap packet.
pub const KEY_ENTRY_SIZE: usize = 4;
/// 9 packets x 16 keys.
pub const MAX_KEY_SLOTS: usize = KEYMAP_PACKET_COUNT * (PACKET_SIZE / KEY_ENTRY_SIZE);

pub const fn read_keymap_op(layer: Layer) -> u8 {
    match layer {
        Layer::Base => op::READ_KEYMAP_L0,
        Layer::Fn => op::READ_KEYMAP_L1,
    }
}

pub const fn write_keymap_op(layer: Layer) -> u8 {
    match layer {
        Layer::Base => op::WRITE_KEYMAP_L0,
        Layer::Fn => op::WRITE_KEYMAP_L1,
    }
}
