//! HID protocol for the Chilkey ND75, first ported from the upstream TypeScript package.
//!
//! The API is blocking: the app runs device calls on a worker thread.
//! Everything that touches the keyboard goes through [`Transport`], so the
//! whole crate is testable with [`fake::FakeNd75`].
//!
//! PUBLIC SIGNATURES IN THIS FILE ARE A CONTRACT with `nd75-app`. Keep them.

pub mod commands;
pub mod config;
pub mod device;
#[cfg(feature = "hid")]
pub mod dongle;
pub mod fake;
pub mod fwlight;
pub mod input;
pub mod keycodes;
pub mod keymap;
pub mod live;
pub mod macros;
pub mod packet;
pub mod perkey;
pub mod radio_image;
pub mod rgb;
pub mod settings_page;
pub mod shadow;
pub mod tft;
pub mod transport;

#[cfg(feature = "hid")]
pub mod hid;

pub use device::{wireless_note, FirmwareInfo, Nd75Device};
pub use keycodes::{KeyBinding, KeyPage};
pub use transport::Transport;

/// One 64-byte HID report.
pub type Packet = [u8; 64];

/// The two keymap layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    Base,
    Fn,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("ND75 not found. Is it plugged in by USB and switched to USB mode?")]
    NotFound,
    #[error("No permission to open the ND75. On Linux, add the udev rule (see README).")]
    Permission,
    #[error("The keyboard didn't acknowledge {0}")]
    NoAck(&'static str),
    #[error("The keyboard sent something unexpected: {0}")]
    Unexpected(String),
    #[error("The screen interface isn't open")]
    NoScreen,
    #[error("Timed out waiting for {0}")]
    Timeout(&'static str),
    #[error("USB error: {0}")]
    Io(String),
    /// A write that may have left the keyboard with part of it.
    #[error("{0}")]
    Unfinished(String),
}

pub type Result<T> = std::result::Result<T, Error>;
