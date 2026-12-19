//! Start with the desktop session: `~/.config/autostart/nd75.desktop`
//! running `nd75 --hide`. Linux only.

use std::path::{Path, PathBuf};

fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

pub fn file() -> Option<PathBuf> {
    Some(config_home()?.join("autostart").join("nd75.desktop"))
}

pub fn supported() -> bool {
    cfg!(target_os = "linux")
}

pub fn enabled() -> bool {
    file().is_some_and(|f| f.is_file())
}

fn entry(exe: &str) -> String {
    let quoted = exe.replace('\\', "\\\\\\\\").replace('"', "\\\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName=ND75\nExec=\"{quoted}\" --hide\nIcon=input-keyboard\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
    )
}

pub fn set(on: bool) -> Result<(), String> {
    set_at(&file().ok_or("no config folder")?, on)
}

pub fn set_at(path: &Path, on: bool) -> Result<(), String> {
    if !on {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| "nd75".into());
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, entry(&exe)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_removes_the_entry() {
        let d = std::env::temp_dir().join(format!("nd75-auto-{}", std::process::id()));
        let f = d.join("autostart").join("nd75.desktop");
        set_at(&f, true).unwrap();
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("--hide") && t.starts_with("[Desktop Entry]"));
        set_at(&f, false).unwrap();
        assert!(!f.exists());
        set_at(&f, false).unwrap();
        let _ = std::fs::remove_dir_all(d);
    }
}
