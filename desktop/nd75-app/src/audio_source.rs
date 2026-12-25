//! Which audio the music effects listen to. The Windows driver lists the PC's
//! audio endpoints (outputs through WASAPI loopback, inputs directly) and
//! saves the picked index per layer. Here the choice is a PulseAudio or
//! PipeWire source name; none means the default output.

use eframe::egui::{self, Ui};
use std::process::{Command, Stdio};
use std::sync::Mutex;

/// The source picked in the UI; `None` is the default output.
static CHOSEN: Mutex<Option<String>> = Mutex::new(None);

pub fn chosen() -> Option<String> {
    CHOSEN.lock().ok().and_then(|g| g.clone())
}

pub fn set_chosen(name: Option<String>) {
    if let Ok(mut g) = CHOSEN.lock() {
        *g = name.filter(|n| !n.is_empty());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioSource {
    pub name: String,
    pub label: String,
    /// What a speaker plays (the monitor of an output), not a microphone.
    pub is_output: bool,
}

/// Parse `pactl list sources` (blocks with `Name:` and `Description:`).
pub fn parse_sources(text: &str) -> Vec<AudioSource> {
    let mut out = Vec::new();
    let (mut name, mut desc): (Option<String>, Option<String>) = (None, None);
    let mut flush = |name: &mut Option<String>, desc: &mut Option<String>| {
        if let Some(n) = name.take() {
            let is_output = n.ends_with(".monitor");
            let d = desc.take().unwrap_or_else(|| n.clone());
            let label = if is_output {
                d.strip_prefix("Monitor of ").unwrap_or(&d).to_string()
            } else {
                d
            };
            out.push(AudioSource {
                name: n,
                label,
                is_output,
            });
        }
        *desc = None;
    };
    for line in text.lines() {
        let t = line.trim();
        if line.starts_with("Source #") {
            flush(&mut name, &mut desc);
        } else if let Some(v) = t.strip_prefix("Name:") {
            name = Some(v.trim().to_string());
        } else if let Some(v) = t.strip_prefix("Description:") {
            desc = Some(v.trim().to_string());
        }
    }
    flush(&mut name, &mut desc);
    out
}

/// The sources `pactl` knows (works on PipeWire through its Pulse layer).
pub fn list() -> Result<Vec<AudioSource>, String> {
    let out = Command::new("pactl")
        .args(["list", "sources"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                "pactl is not installed, so only the default output can be used.".to_string()
            }
            _ => format!("pactl: {e}"),
        })?;
    if !out.status.success() {
        return Err("pactl could not list the audio sources".into());
    }
    Ok(parse_sources(&String::from_utf8_lossy(&out.stdout)))
}

/// A drop-down for the Music screens.
#[derive(Default)]
pub struct Picker {
    sources: Option<Result<Vec<AudioSource>, String>>,
}

impl Picker {
    /// Returns true when the choice changed.
    pub fn ui(&mut self, ui: &mut Ui, id: &str) -> bool {
        let cur = chosen();
        let list = self.sources.get_or_insert_with(list);
        let shown = match (&cur, &*list) {
            (None, _) => "Default output".to_string(),
            (Some(n), Ok(l)) => l
                .iter()
                .find(|s| &s.name == n)
                .map_or_else(|| n.clone(), |s| s.label.clone()),
            (Some(n), Err(_)) => n.clone(),
        };
        let mut pick: Option<Option<String>> = None;
        let mut refresh = false;
        ui.horizontal(|ui| {
            crate::theme::label_cell(ui, "Audio source");
            egui::ComboBox::from_id_salt(id)
                .selected_text(shown)
                .width(260.0)
                .truncate()
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(cur.is_none(), "Default output")
                        .clicked()
                    {
                        pick = Some(None);
                    }
                    if let Ok(l) = &*list {
                        for s in l {
                            let text = if s.is_output {
                                s.label.clone()
                            } else {
                                format!("{} (input)", s.label)
                            };
                            if ui
                                .selectable_label(cur.as_deref() == Some(&s.name), text)
                                .clicked()
                            {
                                pick = Some(Some(s.name.clone()));
                            }
                        }
                    }
                });
            if crate::theme::secondary(ui, "Refresh", true).clicked() {
                refresh = true;
            }
        });
        if let Err(e) = &*list {
            crate::theme::note(ui, false, e);
        }
        if refresh {
            self.sources = None;
        }
        match pick {
            Some(p) => {
                set_chosen(p);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Source #1\n\tState: RUNNING\n\tName: alsa_output.pci.analog-stereo.monitor\n\tDescription: Monitor of Built-in Audio Analog Stereo\n\tDriver: PipeWire\n\nSource #2\n\tState: SUSPENDED\n\tName: alsa_input.usb-mic.mono\n\tDescription: USB Microphone\n\tDriver: PipeWire\n";

    #[test]
    fn lists_outputs_and_inputs() {
        let l = parse_sources(SAMPLE);
        assert_eq!(l.len(), 2);
        assert!(l[0].is_output);
        assert_eq!(l[0].label, "Built-in Audio Analog Stereo");
        assert!(!l[1].is_output);
        assert_eq!(l[1].name, "alsa_input.usb-mic.mono");
        assert!(parse_sources("").is_empty());
    }

    #[test]
    fn an_empty_name_means_the_default() {
        set_chosen(Some("x.monitor".into()));
        assert_eq!(chosen().as_deref(), Some("x.monitor"));
        set_chosen(Some(String::new()));
        assert_eq!(chosen(), None);
    }
}
