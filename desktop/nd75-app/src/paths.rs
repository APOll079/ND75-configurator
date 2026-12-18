//! Where the app keeps its files, across OSes.
//!
//! On Linux this matches what the app always used (`$XDG_DATA_HOME/nd75`,
//! `$XDG_STATE_HOME/nd75`, both falling back under `$HOME`), so existing
//! installs keep their files. Windows and macOS get their own standard
//! locations instead (`directories::BaseDirs`); neither OS has a separate
//! "state" directory, so `state_dir()` there is the same as `data_dir()`.

use std::path::PathBuf;

/// Where persisted data goes (configs, screen history/presets, ...).
pub fn data_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|b| b.data_dir().to_path_buf())
        .unwrap_or_else(|| ".".into())
        .join("nd75")
}

/// Where the background helper's small run-state files go.
pub fn state_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|b| b.state_dir().unwrap_or_else(|| b.data_dir()).to_path_buf())
        .unwrap_or_else(|| ".".into())
        .join("nd75")
}
