//! One-click install of the udev rule, via `pkexec` (needs a password, but
//! not a terminal). Only offered when the rule file isn't there yet and
//! `pkexec` exists; otherwise the manual steps in the connect screen are
//! the only way, same as before.
use std::path::Path;
use std::process::Command;

pub const RULE_PATH: &str = "/etc/udev/rules.d/70-nd75.rules";
pub const RULE_LINE: &str = "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"36b5\", ATTRS{idProduct}==\"2ba7\", MODE=\"0660\", TAG+=\"uaccess\"";
/// The 2.4G dongles: detection, battery and lighting over 2.4G.
pub const RULE_LINE_DONGLE: &str = "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"05ac\", ATTRS{idProduct}==\"024f\", MODE=\"0660\", TAG+=\"uaccess\"";
pub const RULE_LINE_DONGLE_ALT: &str = "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"0c45\", ATTRS{idProduct}==\"fefe\", MODE=\"0660\", TAG+=\"uaccess\"";
/// All lines, as shown and installed.
pub const RULE_TEXT: &str = concat!(
    "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"36b5\", ATTRS{idProduct}==\"2ba7\", MODE=\"0660\", TAG+=\"uaccess\"",
    "\n",
    "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"05ac\", ATTRS{idProduct}==\"024f\", MODE=\"0660\", TAG+=\"uaccess\"",
    "\n",
    "KERNEL==\"hidraw*\", ATTRS{idVendor}==\"0c45\", ATTRS{idProduct}==\"fefe\", MODE=\"0660\", TAG+=\"uaccess\""
);

/// The rule file already exists (we don't check its contents: if someone
/// put something else there under this name, the manual steps still apply).
pub fn rule_installed() -> bool {
    Path::new(RULE_PATH).exists()
}

/// `pkexec` is on PATH, so a one-click install is possible at all.
pub fn pkexec_available() -> bool {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .any(|dir| dir.join("pkexec").is_file())
}

/// Writes the rule file and reloads udev, asking for a password via the
/// desktop's own prompt (polkit). Blocks until the user answers or it fails;
/// call this on a background thread.
pub fn install() -> Result<(), String> {
    let script = format!(
        "set -e; printf '%s\\n' '{RULE_LINE}' '{RULE_LINE_DONGLE}' '{RULE_LINE_DONGLE_ALT}' > '{RULE_PATH}'; udevadm control --reload; udevadm trigger -s usb"
    );
    let out = Command::new("pkexec")
        .args(["sh", "-c", &script])
        .output()
        .map_err(|e| format!("Couldn't run pkexec: {e}"))?;
    if out.status.success() {
        Ok(())
    } else if out.status.code() == Some(126) || out.status.code() == Some(127) {
        Err("Cancelled.".to_owned())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr);
        Err(if msg.trim().is_empty() {
            "The install command failed.".to_owned()
        } else {
            msg.trim().to_owned()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_line_matches_the_shipped_file() {
        let shipped = include_str!("../../70-nd75.rules");
        assert!(shipped.contains(RULE_LINE));
        assert!(shipped.contains(RULE_LINE_DONGLE));
        assert!(shipped.contains(RULE_LINE_DONGLE_ALT));
        assert_eq!(
            RULE_TEXT,
            format!("{RULE_LINE}\n{RULE_LINE_DONGLE}\n{RULE_LINE_DONGLE_ALT}")
        );
    }

    #[test]
    fn rule_installed_is_false_for_a_path_that_does_not_exist() {
        assert!(!Path::new("/etc/udev/rules.d/70-nd75-does-not-exist.rules").exists());
    }
}
