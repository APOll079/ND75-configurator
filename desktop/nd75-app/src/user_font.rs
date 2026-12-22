//! A font of the user's own for the app's text. Only the path is kept; the
//! file stays where it is and nothing of it is copied.

use crate::{settings, theme};
use eframe::egui::{Context, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

pub const STORAGE_KEY: &str = "font";

#[derive(Default)]
pub struct UserFont {
    path: Option<PathBuf>,
    error: Option<String>,
    picking: Option<Receiver<Option<PathBuf>>>,
}

/// The file's bytes, if it is a font the app can draw. egui panics on others.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Can't open the font: {e}"))?;
    match ab_glyph::FontRef::try_from_slice(&bytes) {
        Ok(_) => Ok(bytes),
        Err(_) => Err("Not a TTF or OTF font.".into()),
    }
}

impl UserFont {
    /// `saved` is what [`Self::saved`] gave last time.
    pub fn new(ctx: &Context, saved: Option<String>) -> Self {
        let mut f = Self::default();
        if let Some(p) = saved.filter(|p| !p.is_empty()) {
            f.path = Some(p.into());
            f.apply(ctx);
        }
        f
    }

    pub fn saved(&self) -> String {
        self.path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn apply(&mut self, ctx: &Context) {
        self.error = None;
        let bytes = self.path.as_deref().map(read).transpose();
        match bytes {
            Ok(b) => theme::set_font(ctx, b),
            Err(e) => {
                self.error = Some(e);
                theme::set_font(ctx, None);
            }
        }
    }

    pub fn row(&mut self, ui: &mut Ui) {
        if let Some(r) = self.picking.as_ref().map(|rx| rx.try_recv()) {
            match r {
                Ok(p) => {
                    self.picking = None;
                    if p.is_some() {
                        self.path = p;
                        self.apply(ui.ctx());
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picking = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        settings::row(ui, "Font", &name, |ui| {
            if theme::secondary(ui, "Choose file", self.picking.is_none()).clicked() {
                let (tx, rx) = channel();
                self.picking = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let p = rfd::FileDialog::new()
                        .add_filter("Font", &["ttf", "otf", "TTF", "OTF"])
                        .pick_file();
                    let _ = tx.send(p);
                    ctx.request_repaint();
                });
            }
            if self.path.is_some() && theme::quiet(ui, "Default", true).clicked() {
                self.path = None;
                self.apply(ui.ctx());
            }
            if let Some(e) = &self.error {
                theme::note(ui, false, e);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fonts_are_accepted() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(read(&d.join("assets/fonts/IBMPlexSans-Regular.ttf")).is_ok());
        assert!(read(&d.join("Cargo.toml")).is_err());
        assert!(read(&d.join("missing.ttf")).is_err());
    }

    #[test]
    fn a_missing_file_is_remembered_and_the_default_font_used() {
        let ctx = Context::default();
        let f = UserFont::new(&ctx, Some("/nowhere/x.otf".into()));
        assert!(f.error.is_some());
        assert_eq!(f.saved(), "/nowhere/x.otf");
        assert_eq!(UserFont::new(&ctx, Some(String::new())).saved(), "");
    }
}
