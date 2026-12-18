//! Port of the upstream web app's `lib/` data: physical layouts, printed legends,
//! binding labels, the key list and the Fn-layer built-ins.
//! PUBLIC SIGNATURES ARE A CONTRACT with `nd75-app`. Keep them.

pub mod catalog;
pub mod fn_defaults;
pub mod labels;
pub mod layout;
pub mod legends;
pub mod typing;

pub use nd75_protocol::{KeyBinding, KeyPage};
