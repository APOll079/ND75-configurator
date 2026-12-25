//! "Reset keyboard": puts factory-like defaults on the board through the
//! profile writer (`Cmd::ApplyProfile`), so the keymap is backed up first,
//! only what differs is written and the first error stops it.
//! There is no USB factory-reset command; the hardware route is Fn+Esc.
use crate::lighting::PerKeyMap;
use crate::profiles::Profile;
use crate::theme;
use crate::worker::Cmd;
use eframe::egui::Ui;
use nd75_protocol::keymap::{complete_blank_layer, Layer9};
use nd75_protocol::packet::empty_packet;
use nd75_protocol::rgb::DEFAULT_RGB_STATE;
use nd75_protocol::settings_page::{DEBOUNCE_DEFAULT, SLEEP_DEFAULT};

pub const NAME: &str = "Reset";

/// What a freshly erased keyboard holds: both keymap layers empty (all-zero
/// entries plus the terminator), default lighting, no per-key colours, no
/// macros, settings page defaults with every flag off.
pub fn factory_profile() -> Profile {
    let mut layer: Layer9 = std::array::from_fn(|_| empty_packet());
    complete_blank_layer(&mut layer);
    Profile {
        name: NAME.into(),
        base: layer,
        fn_layer: layer,
        rgb: DEFAULT_RGB_STATE,
        perkey: PerKeyMap::new(),
        macros: Vec::new(),
        debounce: DEBOUNCE_DEFAULT,
        sleep: SLEEP_DEFAULT,
        flags: [false; 4],
    }
}

#[derive(Default)]
pub struct ResetBox {
    confirm: bool,
    busy: bool,
    status: Option<Result<(), String>>,
}

impl ResetBox {
    /// The result of any profile apply; only ours is shown here.
    pub fn on_applied(&mut self, r: Result<(), String>) {
        if self.busy {
            self.busy = false;
            self.status = Some(r);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, send: &dyn Fn(Cmd)) {
        ui.horizontal(|ui| {
            if theme::danger(ui, "Reset keyboard", !self.busy).clicked() {
                self.confirm = true;
                self.status = None;
            }
            if self.busy {
                ui.spinner();
                ui.label("Resetting");
            }
            match &self.status {
                Some(Ok(())) => theme::note(ui, true, "Keyboard reset."),
                Some(Err(e)) => theme::note(ui, false, &format!("Couldn't reset: {e}")),
                None => {}
            }
        });
        if !self.confirm {
            return;
        }
        let mut go = false;
        let mut cancel = crate::keymap::escaped(ui.ctx());
        theme::dialog(ui.ctx(), "confirm-reset", "Reset keyboard?", 420.0, |ui| {
            ui.label("Keymap, lighting, macros and settings go back to defaults.");
            ui.label("Only the keymap is backed up first.");
            theme::small(ui, "Holding Fn+Esc resets on the keyboard itself.");
            theme::dialog_buttons(ui, |ui| {
                if theme::danger(ui, "Reset", true).clicked() {
                    go = true;
                }
                if theme::secondary(ui, "Cancel", true).clicked() {
                    cancel = true;
                }
            });
        });
        if cancel {
            self.confirm = false;
        }
        if go {
            self.confirm = false;
            self.busy = true;
            send(Cmd::ApplyProfile {
                profile: Box::new(factory_profile()),
                auto: false,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::{apply_profile, capture_profile};
    use nd75_protocol::fake::FakeNd75;
    use nd75_protocol::keymap::{patch_slot, raw_layer_problems};
    use nd75_protocol::Nd75Device;

    #[test]
    fn factory_layers_are_blank_with_a_terminator() {
        let p = factory_profile();
        assert!(raw_layer_problems(&p.base).is_empty());
        assert_eq!(p.base, p.fn_layer);
        assert!(p.base[..8].iter().all(|k| k.iter().all(|b| *b == 0)));
        assert_eq!(p.base[8][62..], [0xaa, 0x55]);
        assert_eq!((p.debounce, p.sleep, p.flags), (2, 2, [false; 4]));
    }

    #[test]
    fn reset_restores_defaults_on_the_fake_keyboard() {
        let (c, s, state) = FakeNd75::new();
        let mut d = Nd75Device::new(c, Some(s));
        let mut p = capture_profile(&mut d).unwrap();
        p.base = patch_slot(&p.base, 65, [2, 0, 0x68, 0]);
        p.fn_layer = patch_slot(&p.fn_layer, 3, [2, 0, 0x05, 0]);
        p.rgb.mode = nd75_protocol::rgb::MODE_PER_KEY;
        p.rgb.color = nd75_protocol::rgb::Color { r: 0, g: 0, b: 0 };
        p.perkey
            .insert(nd75_protocol::perkey::LED_SLOTS[0], [9, 8, 7]);
        p.macros = vec![crate::macros::Macro {
            name: "M".into(),
            steps: vec![nd75_protocol::macros::MacroStep {
                usage: 4,
                down: true,
                delay: 2,
                kind: nd75_protocol::macros::StepKind::Key,
            }],
            mode: nd75_protocol::macros::RunMode::PlayOnce,
            count: 1,
            slot: Some(0),
            waiting: Vec::new(),
        }];
        p.debounce = 5;
        p.sleep = 0;
        p.flags = [true, false, true, true];
        apply_profile(&mut d, &p, &|_, _| Ok(std::path::PathBuf::new())).unwrap();

        let backups = std::cell::Cell::new(0);
        let backup = |_: &Layer9, _: &Layer9| {
            backups.set(backups.get() + 1);
            Ok(std::path::PathBuf::new())
        };
        let msg = apply_profile(&mut d, &factory_profile(), &backup).unwrap();
        assert_eq!(msg.text, "Applied Reset.");
        assert_eq!(backups.get(), 1, "keymap backed up before writing");
        let mut got = capture_profile(&mut d).unwrap();
        got.name = NAME.into();
        assert_eq!(got, factory_profile());
        let st = state.lock().unwrap();
        assert!(st.violations.is_empty(), "{:?}", st.violations);
        assert!(st.macros.len() <= nd75_protocol::macros::MAX_PACKETS);
    }

    #[test]
    fn only_our_apply_is_reported() {
        let mut r = ResetBox::default();
        r.on_applied(Ok(()));
        assert!(r.status.is_none());
        r.busy = true;
        r.on_applied(Err("Reset: keymap failed. x".into()));
        assert!(!r.busy && matches!(r.status, Some(Err(_))));
    }
}
