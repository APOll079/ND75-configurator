//! ND75 desktop app: keymap, lighting and settings for the Chilkey ND75,
//! talking to the keyboard over USB with hidapi (no browser, no WebHID).
//!
//! `ND75_FAKE=1 nd75` runs against a pretend keyboard.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// The window watcher, tray, receiver notice and some helpers are Linux-only.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

mod actions;
mod audio_source;
mod autostart;
mod autoswitch;
mod background;
mod colour_picker;
mod config_file;
mod effect_icon;
mod emulator;
mod fw_preview;
mod global_keys;
mod instance;
mod key_tester;
mod keyboard;
mod keymap;
mod leave;
mod light_preview;
mod lighting;
#[cfg(test)]
mod lighting_emu_tests;
mod lighting_tools;
mod link;
mod live_fx;
mod live_music;
mod live_run;
mod live_screen;
mod live_ui;
mod macros;
mod paths;
mod profiles;
mod profiles_ui;
mod receiver;
mod run_editor;
mod screen;
mod settings;
mod theme;
mod tray;
mod udev_install;
mod user_font;
mod wireless_music;
mod worker;

use std::sync::mpsc::Receiver;

use eframe::egui::{self, RichText, Sense, Stroke, Vec2};
use nd75_data::layout::{layout, LayoutDef, Variant};
use nd75_data::legends::LegendSet;
use theme::{medium, semibold, TEXT_2};
use worker::{Cmd, Event, Worker};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Keymap,
    Lighting,
    Macros,
    Screen,
    Settings,
    Emulator,
}

enum Conn {
    Connecting,
    Connected {
        firmware: String,
        fake: bool,
        /// Linked through the 2.4G dongle.
        radio: bool,
    },
    Failed(String),
    Disconnected,
}

#[derive(Clone, Copy, PartialEq)]
enum Link {
    Usb,
    Dongle,
}

enum Install {
    Idle,
    Running,
    Done,
    Failed(String),
}

struct App {
    worker: Worker,
    conn: Conn,
    tab: Tab,
    variant: Variant,
    legends: LegendSet,
    case: keyboard::CaseColor,
    layout: LayoutDef,
    keymap: keymap::KeymapTab,
    lighting: lighting::LightingTab,
    macros: macros::MacrosTab,
    settings: settings::SettingsTab,
    profiles: profiles_ui::ProfilesPanel,
    font: user_font::UserFont,
    firmware: emulator::Firmware,
    machine: Option<emulator::Machine>,
    emulator_error: Option<String>,
    /// The real keyboard's link when the emulator took over.
    link_before: Option<Link>,
    /// The link the user asked for last; None after Disconnect.
    wanted: Option<Link>,
    /// The last connection was to the emulated keyboard.
    was_emulated: bool,
    /// What the background helper's job file holds.
    saved_job: Option<screen::Job>,
    screen: screen::ScreenTab,
    want_fake: bool,
    link: Link,
    music: Option<wireless_music::WirelessMusic>,
    music_lit: u8,
    music_rest: u8,
    music_source: audio_source::Picker,
    wireless_err: Option<String>,
    /// Started with `--hide`: minimise on the first frame.
    start_hidden: bool,
    battery: Option<u8>,
    /// Battery percent reported by the 2.4G dongle.
    dongle: Option<u8>,
    install: Install,
    install_rx: Option<Receiver<Result<(), String>>>,
    tray: Option<tray::Tray>,
    close: settings::CloseAction,
    instance: instance::Instance,
    /// On the way out: writes are being finished.
    quitting: bool,
    /// Everything is written and saved; the window may close.
    left: bool,
    /// The window had the focus on the last frame.
    focused: bool,
    seen: receiver::Seen,
    seen_at: Option<std::time::Instant>,
}

const HEADER_BG: egui::Color32 = egui::Color32::from_rgb(0x00, 0x8b, 0x77);
const HEADER_HOVER: egui::Color32 = egui::Color32::from_rgb(0x00, 0x76, 0x65);
/// The lower edge of the header, like the side of a keycap.
const HEADER_EDGE: egui::Color32 = egui::Color32::from_rgb(0x00, 0x6b, 0x5c);
const HEADER_KEY_SIDE: egui::Color32 = egui::Color32::from_rgb(0x00, 0x74, 0x63);
const HEADER_KEY_TOP: egui::Color32 = egui::Color32::from_rgb(0x00, 0x83, 0x70);
const HEADER_TEXT: egui::Color32 = egui::Color32::WHITE;
const HEADER_DIM: egui::Color32 = egui::Color32::from_rgb(0xdc, 0xf2, 0xee);

/// Space at the left and right of every panel.
const MARGIN_X: i8 = 20;
/// Widest a page gets.
const PAGE_W: f32 = 1200.0;

const K_VARIANT: &str = "layout";
const K_LEGENDS: &str = "legends";
const K_CASE: &str = "case";
const K_SCREEN_COLOURS: &str = "screen-colours";
const K_TAB: &str = "tab";
const K_CLOSE: &str = "close";
const K_SCREEN: &str = "screen";
const K_AUDIO_SOURCE: &str = "audio-source";

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        tray: Option<tray::Tray>,
        instance: instance::Instance,
    ) -> Self {
        theme::install(&cc.egui_ctx);
        instance.set_ctx(&cc.egui_ctx);
        let get = |k: &str| cc.storage.and_then(|s| s.get_string(k));
        let variant = match get(K_VARIANT).as_deref() {
            Some("ansi") => Variant::Ansi,
            _ => Variant::Iso,
        };
        let legends = get(K_LEGENDS)
            .as_deref()
            .and_then(LegendSet::from_key)
            .unwrap_or_default();
        let tab = match get(K_TAB).as_deref() {
            Some("lighting") => Tab::Lighting,
            Some("settings") => Tab::Settings,
            Some("macros") => Tab::Macros,
            Some("screen") => Tab::Screen,
            _ => Tab::Keymap,
        };
        audio_source::set_chosen(get(K_AUDIO_SOURCE));
        let want_fake = want_fake();
        // The background helper holds the keyboard while the window is
        // closed; stop it and carry on with what it was showing. The pretend
        // keyboard leaves the real one's alone.
        let mut screen = screen::ScreenTab::new();
        if let Some(c) = get(K_SCREEN_COLOURS) {
            screen.set_custom_colours(&c);
        }
        if let Some(j) = get(K_SCREEN) {
            screen.restore(&cc.egui_ctx, &j);
        }
        let saved_job = if want_fake {
            None
        } else {
            background::take_over()
        };
        if let Some(job) = &saved_job {
            screen.resume(&cc.egui_ctx, job);
        }
        // "Run on this PC" keys work from a plain start, nothing to set up.
        if !want_fake {
            let _ = actions::run_in_background();
        }
        let worker = Worker::spawn(cc.egui_ctx.clone());
        worker.send(Cmd::Connect { fake: want_fake });
        // The window may not be drawn for a long time (started hidden).
        if saved_job.is_some() {
            worker.send(Cmd::Keep(screen.background_job()));
        }
        autoswitch::spawn(worker.handle());
        if let Some(t) = &tray {
            t.set_app(&cc.egui_ctx, worker.handle());
        }
        Self {
            worker,
            conn: Conn::Connecting,
            tab,
            variant,
            legends,
            case: keyboard::CaseColor::from_key(&get(K_CASE).unwrap_or_default()),
            layout: layout(variant),
            keymap: keymap::KeymapTab::new(),
            lighting: lighting::LightingTab::new(
                get(lighting::STORAGE_KEY),
                get(lighting::PERKEY_KEY),
            ),
            macros: macros::MacrosTab::new(get(macros::STORAGE_KEY)),
            settings: settings::SettingsTab::new(),
            profiles: profiles_ui::ProfilesPanel::new(),
            font: user_font::UserFont::new(&cc.egui_ctx, get(user_font::STORAGE_KEY)),
            firmware: emulator::Firmware::new(get(emulator::STORAGE_KEY)),
            machine: None,
            emulator_error: None,
            link_before: None,
            wanted: Some(Link::Usb),
            was_emulated: false,
            saved_job,
            screen,
            want_fake,
            link: Link::Usb,
            music: None,
            music_lit: 1,
            music_rest: 0,
            music_source: audio_source::Picker::default(),
            wireless_err: None,
            start_hidden: std::env::args().any(|a| a == "--hide"),
            battery: None,
            dongle: None,
            install: Install::Idle,
            install_rx: None,
            tray,
            close: settings::CloseAction::from_key(&get(K_CLOSE).unwrap_or_default()),
            instance,
            quitting: false,
            left: false,
            focused: true,
            seen: receiver::Seen::default(),
            seen_at: None,
        }
    }

    fn handle_events(&mut self) {
        for e in self.worker.poll() {
            match e {
                Event::Connected {
                    firmware,
                    fake,
                    radio,
                } => {
                    self.conn = Conn::Connected {
                        firmware,
                        fake,
                        radio,
                    };
                    self.macros.stop_recording();
                    self.battery = None;
                    if self.machine.is_some() && !radio {
                        self.dongle = None;
                    }
                    self.keymap = keymap::KeymapTab::new();
                    let emulated = self.machine.is_some();
                    let another = std::mem::replace(&mut self.was_emulated, emulated) != emulated;
                    self.screen.new_keyboard();
                    self.lighting.new_keyboard();
                    self.lighting.live.new_keyboard();
                    self.macros.new_keyboard(another);
                    self.settings.new_keyboard();
                    self.profiles.new_keyboard();
                    self.wireless_err = None;
                    // The keymap is shown without asking.
                    let worker = &self.worker;
                    self.keymap.start_read(&|c| worker.send(c));
                    self.screen.forget_kept();
                    self.screen.wireless = radio;
                    self.macros.wireless = radio;
                    self.lighting.need_read = true;
                    if radio {
                        self.lighting.enter_wireless();
                    } else {
                        self.music = None;
                        self.lighting.on_connect();
                    }
                }
                Event::ConnectFailed(m) => self.conn = Conn::Failed(m),
                Event::Battery(b) => self.battery = b,
                Event::Dongle(p) => self.dongle = p,
                Event::Debounce { wrote, result } => self.settings.on_debounce(wrote, result),
                Event::Sleep { wrote, result } => self.settings.on_sleep(wrote, result),
                Event::Flags { wrote, result } => self.settings.on_flags(wrote, result),
                Event::PerKey(r) => self.lighting.on_perkey(r),
                Event::Rgb(r) => self.lighting.on_rgb(r),
                Event::Lost => {
                    self.battery = None;
                    self.music = None;
                    self.conn = Conn::Failed(
                        "Keyboard unplugged. It reconnects when you plug it back in.".into(),
                    );
                    self.screen.forget_kept();
                    self.lighting.live.stop();
                    self.macros.stop_recording();
                }
                Event::Disconnected => {
                    self.battery = None;
                    self.music = None;
                    self.conn = Conn::Disconnected;
                    self.screen.forget_kept();
                    self.lighting.live.stop();
                    self.macros.stop_recording();
                }
                // The emulated keyboard is still there, out of reach.
                Event::Away => {
                    self.battery = None;
                    self.dongle = None;
                    self.music = None;
                    self.conn = Conn::Disconnected;
                    self.screen.forget_kept();
                    self.lighting.live.stop();
                    self.macros.stop_recording();
                }
                Event::Read(r) => {
                    // To know whether a macro picked for a key is there yet.
                    if r.is_ok() && !self.macros.list.is_empty() {
                        self.worker.send(Cmd::PeekMacros);
                    }
                    self.keymap.on_read(r)
                }
                Event::MacrosSeen(steps) => self.macros.on_seen(steps),
                Event::MacrosWritten(out) => {
                    let changed = out.keys > 0 || out.started;
                    let failed = out.error.clone();
                    let picked = self.macros.on_written(out);
                    self.keymap
                        .on_macros_written(picked, failed, &self.layout, self.legends);
                    if changed && !matches!(self.keymap.read, keymap::ReadState::Idle) {
                        let worker = &self.worker;
                        self.keymap.start_read(&|c| worker.send(c));
                    }
                }
                Event::Step(worker::Source::Keymap, s) => self.keymap.on_step(s),
                Event::Wrote(worker::Source::Keymap, r) => {
                    self.keymap.on_written(r, &self.layout, self.legends)
                }
                Event::UploadProgress(sent, total) => self.screen.on_progress(sent, total),
                Event::UploadStopped => self.screen.on_stopped(),
                Event::Done {
                    what: "screen",
                    result,
                } => self.screen.on_done(result),
                Event::MacrosRead(r) => self.macros.on_read(r),
                Event::Captured(r) => self.profiles.on_captured(r, &self.macros.list),
                Event::Applied {
                    result,
                    profile: p,
                    auto,
                } => {
                    if let Ok(a) = &result {
                        // "Applied" beside a value the profile replaced.
                        self.settings.results.clear();
                        self.settings.on_debounce(false, Ok(p.debounce));
                        self.settings.on_sleep(false, Ok(p.sleep));
                        self.settings.on_flags(false, Ok(p.flags));
                        // The automatic switching never takes away work
                        // that was started while it was writing.
                        self.lighting.on_profile(p.rgb, &p.perkey, auto);
                        let before = auto.then_some(a.macros_before.as_slice());
                        self.macros.on_profile(p.macros, before);
                        let worker = &self.worker;
                        self.keymap.start_read(&|c| worker.send(c));
                    }
                    if !auto {
                        let r = result.as_ref().map(|_| ()).map_err(Clone::clone);
                        self.macros.on_applied(r);
                    }
                    self.profiles.on_applied(result.map(|a| a.text));
                }
                Event::Done {
                    what: "lighting",
                    result,
                } => self.lighting.on_done(result),
                Event::Done {
                    what: "live",
                    result,
                } => self.lighting.live.on_done(result),
                Event::Done { what, result } => {
                    self.settings.results.insert(what, result);
                }
            }
        }
    }

    /// Runs the chosen firmware; the other tabs then work on it.
    fn start_emulator(&mut self, ctx: &egui::Context) {
        let before = match self.conn {
            Conn::Connected { radio: true, .. } => Some(Link::Dongle),
            Conn::Connected { .. } => Some(Link::Usb),
            _ => None,
        };
        // A file that can't be used changes nothing.
        let image = match self.firmware.image() {
            Ok(i) => i,
            Err(e) => {
                self.emulator_error = Some(e);
                return;
            }
        };
        self.emulator_error = None;
        if self.machine.is_none() {
            self.link_before = before;
        }
        self.screen.use_emulated(true);
        // Saves what the last one stored before the next one reads it.
        self.machine = None;
        self.music = None;
        let m = emulator::Machine::with_memory(image, ctx.clone());
        self.conn = Conn::Connecting;
        // Readings of the real keyboard are not the emulated one's.
        self.battery = None;
        self.dongle = None;
        self.worker.send(Cmd::ConnectEmulator(m.emu.clone()));
        self.machine = Some(m);
    }

    /// Back to the real keyboard, unless the user had disconnected it.
    fn stop_emulator(&mut self) {
        let link = self.link_before.take().or(self.wanted);
        self.connect(link);
    }

    /// The header's Disconnect. With the emulator running it is its Stop: the
    /// real keyboard isn't the one connected.
    fn disconnect(&mut self) {
        self.music = None;
        if self.machine.is_some() {
            self.stop_emulator();
            return;
        }
        self.wanted = None;
        // Letting go of the keyboard also ends "Keep updated".
        self.screen.stop_keeping();
        self.worker.send(Cmd::Disconnect);
    }

    /// Connects to the emulated keyboard the way it can be reached now.
    fn follow_emulator(&mut self) {
        let Some(m) = &mut self.machine else { return };
        let wire = m.wire();
        if m.followed == Some(wire) {
            return;
        }
        m.followed = Some(wire);
        let e = m.emu.clone();
        self.music = None;
        let cmd = match wire {
            Some(emulator::Wire::Usb) => Cmd::ConnectEmulator(e),
            Some(emulator::Wire::Dongle) => Cmd::ConnectEmulatorRadio(e),
            None => Cmd::EmulatorAway,
        };
        self.conn = match wire {
            Some(_) => Conn::Connecting,
            None => Conn::Disconnected,
        };
        self.worker.send(cmd);
    }

    /// In place of the other tabs while the emulated keyboard is out of reach.
    fn away_page(&mut self, ui: &mut egui::Ui) {
        ui.add_space(20.0);
        ui.set_max_width(ui.available_width().min(480.0));
        theme::panel(ui, |ui| {
            theme::heading(ui, "Emulator");
            let Some(m) = &mut self.machine else { return };
            match &self.conn {
                Conn::Connecting => {
                    ui.label("Connecting.");
                }
                Conn::Failed(e) => {
                    theme::note(ui, false, e);
                    if theme::secondary(ui, "Try again", true).clicked() {
                        m.followed = None;
                        ui.ctx().request_repaint();
                    }
                }
                _ => {
                    ui.label(m.why_away());
                }
            }
            if theme::primary(ui, "Open Emulator", true).clicked() {
                self.tab = Tab::Emulator;
            }
        });
    }

    fn connect(&mut self, link: Option<Link>) {
        self.machine = None;
        self.screen.use_emulated(false);
        self.music = None;
        self.conn = Conn::Connecting;
        self.worker.send(match link {
            Some(Link::Dongle) => Cmd::ConnectRadio,
            Some(Link::Usb) => Cmd::Connect {
                fake: self.want_fake,
            },
            None => Cmd::Disconnect,
        });
    }

    fn emulator_page(&mut self, ui: &mut egui::Ui) {
        use emulator::Ask;
        let busy = matches!(self.conn, Conn::Connecting);
        let mut ask = None;
        if let Some(m) = &mut self.machine {
            if let Some(e) = &self.emulator_error {
                theme::note(ui, false, e);
            }
            ask = m.ui(ui, &self.layout, self.legends, &mut self.firmware);
        } else {
            ui.add_space(20.0);
            ui.set_max_width(ui.available_width().min(480.0));
            theme::panel(ui, |ui| {
                theme::heading(ui, "Emulator");
                ui.label("Runs firmware on this PC. The other tabs then work on it.");
                if self.firmware.row(ui) {
                    ask = Some(Ask::Load);
                }
                theme::small(ui, "Chilkey's V1.03 updater, or a changed image (.bin).");
                ui.add_space(4.0);
                if theme::primary(ui, "Start", !busy && self.firmware.chosen()).clicked() {
                    ask = Some(Ask::Load);
                }
                if let Some(e) = &self.emulator_error {
                    theme::note(ui, false, e);
                }
            });
        }
        match ask {
            Some(Ask::Load) => self.start_emulator(ui.ctx()),
            Some(Ask::Stop) => self.stop_emulator(),
            // If the firmware never answered before, it gets another chance.
            Some(Ask::Restarted) if !matches!(self.conn, Conn::Connected { .. }) => {
                if let Some(m) = &mut self.machine {
                    m.followed = None;
                }
            }
            _ => {}
        }
    }

    /// Teal band: name, tabs, and what is going on at the right. The open tab
    /// joins the toolbar below it.
    fn header(&mut self, ui: &mut egui::Ui) {
        const H: f32 = 48.0;
        let mut band = ui.max_rect().expand2(Vec2::new(f32::from(MARGIN_X), 0.0));
        band.max.y = band.min.y + H;
        let painter = ui.painter().with_clip_rect(band);
        let back = painter.add(egui::Shape::Noop);
        let mut tabs_end = band.left() + 120.0;
        let mut right = band.right() + 12.0;
        let connected = matches!(self.conn, Conn::Connected { .. });
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), H),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let name = match self.variant {
                    Variant::Iso => "ND75 ISO",
                    Variant::Ansi => "ND75 ANSI",
                };
                ui.label(RichText::new(name).font(semibold(15.0)).color(HEADER_TEXT));
                ui.add_space(16.0);
                if !connected && self.machine.is_none() {
                    // Any other tab shows the connect page.
                    if self.tab_button(ui, self.tab != Tab::Emulator, "Connect", H) {
                        self.tab = Tab::Keymap;
                    }
                    if self.tab_button(ui, self.tab == Tab::Emulator, "Emulator", H) {
                        self.tab = Tab::Emulator;
                    }
                    tabs_end = ui.cursor().left();
                    return;
                }
                for (tab, label) in [
                    (Tab::Keymap, "Keymap"),
                    (Tab::Lighting, "Lighting"),
                    (Tab::Macros, "Macros"),
                    (Tab::Screen, "Screen"),
                    (Tab::Settings, "Settings"),
                    (Tab::Emulator, "Emulator"),
                ] {
                    if self.tab_button(ui, self.tab == tab, label, H) {
                        self.tab = tab;
                    }
                }
                tabs_end = ui.cursor().left();
                theme::at_right(ui, |ui| {
                    if connected && header_key(ui, "Disconnect").clicked() {
                        self.disconnect();
                    }
                    if self.quitting
                        || self.keymap.writing()
                        || self.lighting.sending
                        || self.macros.sending
                    {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("Writing, don't unplug")
                                .font(medium(13.5))
                                .color(HEADER_TEXT),
                        );
                        ui.add_space(10.0);
                    }
                    right = ui.cursor().right();
                });
            },
        );
        painter.set(back, header_keys(band, tabs_end + 24.0, right));
    }

    /// True when clicked.
    fn tab_button(&self, ui: &mut egui::Ui, on: bool, label: &str, h: f32) -> bool {
        let g =
            ui.painter()
                .layout_no_wrap(label.to_owned(), medium(14.0), egui::Color32::PLACEHOLDER);
        let (rect, r) = ui.allocate_exact_size(Vec2::new(g.size().x + 28.0, h), Sense::click());
        let p = ui.painter();
        // The page below: white where the tab has a toolbar.
        let plain = matches!(self.tab, Tab::Settings | Tab::Screen | Tab::Emulator);
        let page = if plain || !matches!(self.conn, Conn::Connected { .. }) {
            theme::BG
        } else {
            theme::SURFACE
        };
        // A raised tab that runs into the page below it.
        let shape = rect.with_min_y(rect.top() + 7.0);
        let corners = egui::CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        };
        let color = if on {
            p.rect_filled(shape, corners, page);
            theme::TEXT
        } else if r.hovered() {
            p.rect_filled(shape.with_max_y(rect.bottom() - 3.0), corners, HEADER_HOVER);
            HEADER_TEXT
        } else {
            HEADER_DIM
        };
        let at = rect.center() - g.size() / 2.0 + Vec2::new(0.0, 1.0);
        p.galley(at, g, color);
        r.clicked()
    }

    /// The strip along the bottom: the connection, and updates being kept up.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.spacing_mut().interact_size.y = 18.0;
            let radio = self.radio();
            let mut cells = Vec::new();
            if self.machine.is_some() {
                cells.push("Emulator".to_owned());
                cells.push(
                    match self.conn {
                        Conn::Connected { radio: true, .. } => "2.4G dongle",
                        Conn::Connected { .. } => "USB",
                        _ => "Not connected",
                    }
                    .to_owned(),
                );
            }
            if let Conn::Connected { firmware, fake, .. } = &self.conn {
                if *fake {
                    cells.push("Pretend keyboard".to_owned());
                } else if self.machine.is_none() {
                    cells.push(if radio { "2.4G dongle" } else { "USB" }.to_owned());
                }
                cells.push(format!("Firmware {firmware}"));
                if let Some(b) = self.battery {
                    cells.push(format!("Battery {b}/5"));
                }
            }
            if let Some(p) = self.dongle {
                cells.push(if radio {
                    format!("Battery {p}%")
                } else {
                    format!("2.4G dongle battery {p}%")
                });
            }
            for (i, c) in cells.iter().enumerate() {
                if i > 0 {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(1.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(r, 0.0, theme::LINE_STRONG);
                }
                ui.label(RichText::new(c).color(TEXT_2).size(12.5));
            }
            theme::at_right(ui, |ui| {
                if let Some(name) = autoswitch::held_back() {
                    ui.label(
                        RichText::new(format!("{name} not applied, changes aren't written"))
                            .color(TEXT_2)
                            .size(12.5),
                    );
                }
                if let Some(label) = self.screen.keeping_label() {
                    if running(ui, label) {
                        self.screen.stop_keeping();
                        // Also when the other tabs aren't there to do it.
                        self.worker.send(Cmd::Keep(None));
                    }
                }
                // Nothing else can be written while it runs.
                if self.lighting.live.running() && running(ui, "Live lighting") {
                    self.lighting.live.stop();
                }
            });
        });
    }

    /// What the open tab can do, main action at the right.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let send = |c: Cmd| self.worker.send(c);
        ui.horizontal(|ui| match self.tab {
            Tab::Keymap => self.keymap.toolbar(ui, &self.layout, &send),
            Tab::Lighting => self.lighting.toolbar(ui, &send),
            Tab::Macros => self.macros.toolbar(ui, &send),
            Tab::Screen | Tab::Settings | Tab::Emulator => {}
        });
    }

    /// Over 2.4G.
    fn radio(&self) -> bool {
        matches!(self.conn, Conn::Connected { radio: true, .. })
    }

    /// One line above each tab over 2.4G: what the page shows.
    fn radio_note(&self, ui: &mut egui::Ui) {
        theme::small(
            ui,
            if self.saved_copy().exists() {
                "Last saved copy. The keyboard can't be read over 2.4G."
            } else {
                "No saved copy yet. Connect once with the cable."
            },
        );
    }

    /// The saved copy that 2.4G reads come from.
    fn saved_copy(&self) -> std::path::PathBuf {
        if self.machine.is_some() {
            worker::emulator_shadow_path()
        } else {
            worker::shadow_path()
        }
    }

    fn wireless_music_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(m) = &self.music {
            if let Some(e) = m.take_error() {
                self.wireless_err = Some(e);
            }
            if !m.running() {
                self.music = None;
            }
        }
        let mut changed = false;
        theme::heading(ui, "Music");
        theme::small(ui, "Uses more battery while it runs.");
        for (title, value) in [
            ("Bars", &mut self.music_lit),
            ("Background", &mut self.music_rest),
        ] {
            theme::row(ui, title, |ui| {
                let name = wireless_music::COLOURS
                    .iter()
                    .find(|(i, _)| i == value)
                    .map_or("", |(_, n)| *n);
                egui::ComboBox::from_id_salt(title)
                    .selected_text(name)
                    .width(200.0)
                    .height(340.0)
                    .show_ui(ui, |ui| {
                        for (idx, name) in wireless_music::COLOURS {
                            changed |= ui.selectable_value(value, idx, name).changed();
                        }
                    });
            });
        }
        self.music_source.ui(ui, "wireless_audio_source");
        let running = self.music.is_some();
        if theme::secondary(ui, if running { "Stop" } else { "Start" }, true).clicked() {
            self.music = if running {
                None
            } else {
                self.wireless_err = None;
                Some(wireless_music::WirelessMusic::start(
                    self.music_lit,
                    self.music_rest,
                    self.machine.as_ref().map(|m| m.emu.clone()),
                ))
            };
        }
        if changed {
            if let Some(m) = &self.music {
                m.set_colours(self.music_lit, self.music_rest);
            }
        }
        if self.music.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn connect_screen(&mut self, ui: &mut egui::Ui) {
        ui.add_space(20.0);
        // Two even columns, or one when the window is narrow.
        let w = ui.available_width().min(980.0);
        ui.allocate_ui_with_layout(
            Vec2::new(w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                theme::columns(ui, &[400.0, 400.0], theme::GAP, |ui, i| match i {
                    0 => {
                        theme::panel(ui, |ui| self.connect_form(ui));
                        ui.add_space(theme::GAP);
                        theme::panel(ui, Self::modes_table);
                    }
                    _ => theme::panel(ui, |ui| self.connect_help(ui)),
                });
            },
        );
    }

    fn connect_form(&mut self, ui: &mut egui::Ui) {
        theme::heading(ui, "Connect");
        theme::segmented(
            ui,
            &mut self.link,
            &[(Link::Usb, "USB cable"), (Link::Dongle, "2.4G dongle")],
        );
        ui.add_space(4.0);
        let steps: &[&str] = match self.link {
            Link::Dongle => &["Plug in the dongle.", "Press Fn+R on the keyboard."],
            Link::Usb => &["Plug in the cable.", "Press Fn+T on the keyboard."],
        };
        for (i, s) in steps.iter().enumerate() {
            ui.label(format!("{}. {s}", i + 1));
        }
        if self.link == Link::Dongle {
            theme::small(ui, "Screen images and live lighting need the cable.");
        }
        ui.add_space(4.0);
        let busy = matches!(self.conn, Conn::Connecting);
        if theme::primary(ui, if busy { "Connecting" } else { "Connect" }, !busy).clicked() {
            self.wanted = Some(self.link);
            self.connect(Some(self.link));
        }
        match &self.conn {
            Conn::Failed(m) => {
                theme::note(ui, false, m);
                if !self.want_fake && self.wanted.is_some() {
                    theme::small(ui, "It connects by itself once the keyboard is there.");
                }
            }
            Conn::Disconnected => theme::note(ui, true, "Disconnected."),
            _ => {}
        }
        if cfg!(target_os = "linux") {
            let due = self
                .seen_at
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2));
            if due {
                self.seen = receiver::scan();
                self.seen_at = Some(std::time::Instant::now());
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(2));
            if self.seen.dongle_only() && self.link == Link::Usb {
                ui.label(RichText::new(receiver::DONGLE_NOTE).color(TEXT_2));
            }
        }
    }

    fn modes_table(ui: &mut egui::Ui) {
        theme::heading(ui, "Connection modes");
        let row = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
        theme::table(
            ui,
            &[("Mode", 1.0, false), ("Keys", 1.0, false)],
            &[
                row("USB", "Fn+T"),
                row("Bluetooth 1, 2, 3", "Fn+Q, Fn+W, Fn+E"),
                row("2.4G", "Fn+R"),
            ],
        );
        ui.add_space(6.0);
        theme::small(ui, "Hold for 3 s to pair.");
    }

    fn connect_help(&mut self, ui: &mut egui::Ui) {
        theme::heading(
            ui,
            if matches!(self.conn, Conn::Failed(_)) {
                "Not found"
            } else {
                "If it isn't found"
            },
        );
        ui.label("Close the official configurator.");
        if cfg!(target_os = "linux") {
            let installed = udev_install::rule_installed();
            ui.label(if installed {
                "The udev rule is installed. Replug the keyboard."
            } else {
                "The udev rule is missing. Install it, then replug the keyboard."
            });
            let rule = udev_install::RULE_TEXT;
            egui::Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0_f32, theme::LINE_STRONG))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(rule).monospace().size(12.0));
                });
            theme::small(ui, "/etc/udev/rules.d/70-nd75.rules");
            ui.horizontal(|ui| {
                if !installed && udev_install::pkexec_available() {
                    let busy = matches!(self.install, Install::Running);
                    let label = if busy { "Installing" } else { "Install rule" };
                    if theme::secondary(ui, label, !busy).clicked() {
                        self.install = Install::Running;
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.install_rx = Some(rx);
                        std::thread::spawn(move || {
                            let _ = tx.send(udev_install::install());
                        });
                    }
                }
                if theme::secondary(ui, "Copy rule", true).clicked() {
                    ui.ctx().copy_text(rule.to_owned());
                }
            });
            match &self.install {
                Install::Done => theme::note(ui, true, "Installed. Replug the keyboard."),
                Install::Failed(m) => theme::note(ui, false, m),
                Install::Idle | Install::Running => {}
            }
            theme::small(ui, "After copying by hand: sudo udevadm control --reload");
        } else if cfg!(target_os = "macos") {
            ui.label("Allow this app in Privacy & Security, Input Monitoring.");
        } else {
            ui.label("Windows needs no driver.");
        }
    }
}

/// Something that goes on by itself, in the status bar (laid out from the
/// right). True when its Stop was clicked.
fn running(ui: &mut egui::Ui, label: &str) -> bool {
    let stop = ui
        .add(egui::Label::new(RichText::new("Stop").underline().size(12.5)).sense(Sense::click()));
    ui.label(RichText::new(label).color(TEXT_2).size(12.5));
    stop.clicked()
}

/// The rest of the band: rows of keycaps, a tone darker than it, from `left`
/// to `end`, and the band's lower edge.
fn header_keys(band: egui::Rect, left: f32, end: f32) -> egui::Shape {
    const KEY: f32 = 27.0;
    let step = KEY + HEADER_KEY_GAP;
    let mut shapes = Vec::new();
    // From the right, in quarters of a key: Backspace, Enter and Shift, then
    // plain keys, so that the rows are offset like on a keyboard.
    for (row, first) in [8.0, 9.0, 11.0].into_iter().enumerate() {
        let top = band.center().y - 1.5 - KEY / 2.0 + (row as f32 - 1.0) * step;
        let mut right = end;
        for w in std::iter::once(first).chain(std::iter::repeat(4.0)) {
            let x = right - w * step / 4.0;
            if x < left {
                break;
            }
            let rect = egui::Rect::from_min_max(
                egui::pos2(x, top),
                egui::pos2(right - HEADER_KEY_GAP, top + KEY),
            );
            shapes.extend(keycap(rect, HEADER_KEY_SIDE, HEADER_KEY_TOP));
            right = x;
        }
    }
    let edge = band.with_min_y(band.bottom() - 3.0);
    shapes.push(egui::Shape::rect_filled(edge, 0.0, HEADER_EDGE));
    egui::Shape::Vec(shapes)
}

const HEADER_KEY_GAP: f32 = 3.0;

fn keycap(rect: egui::Rect, side: egui::Color32, top: egui::Color32) -> [egui::Shape; 2] {
    let face = egui::Rect::from_min_max(
        rect.min + Vec2::new(2.5, 1.5),
        rect.max - Vec2::new(2.5, 5.0),
    );
    [
        egui::Shape::rect_filled(rect, 4.0, side),
        egui::Shape::rect_filled(face, 3.5, top),
    ]
}

/// A button in the header, as a keycap that goes down when pressed.
fn header_key(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), medium(13.5), HEADER_TEXT);
    let (rect, r) = ui.allocate_exact_size(Vec2::new(g.size().x + 26.0, 32.0), Sense::click());
    let rect = rect.translate(Vec2::new(0.0, 0.5));
    let down = if r.is_pointer_button_down_on() {
        2.0
    } else {
        0.0
    };
    let top = if r.hovered() { HEADER_BG } else { HEADER_HOVER };
    let cap = rect.with_min_y(rect.top() + down);
    ui.painter().extend(keycap(cap, HEADER_EDGE, top));
    let at = cap.center() - g.size() / 2.0 - Vec2::new(0.0, 2.0);
    ui.painter().galley(at, g, HEADER_TEXT);
    ui.add_space(HEADER_KEY_GAP);
    r
}

impl App {
    /// What the background helper goes on with after the app is closed.
    fn background_job(&self) -> Option<screen::Job> {
        if self.want_fake {
            return None;
        }
        self.screen.real_job()
    }

    /// Keeps the helper's job file as the real keyboard's job is, so that it
    /// survives a logout or a reboot, where the app is never asked to close.
    fn keep_job_file(&mut self) {
        let job = self.background_job();
        if self.want_fake || job == self.saved_job {
            return;
        }
        match &job {
            Some(j) => {
                let _ = background::save_job(j);
            }
            None => background::clear_job(),
        }
        self.saved_job = job;
    }

    /// Something here isn't on the keyboard yet, or is being recorded.
    fn unwritten(&self) -> bool {
        self.lighting.unwritten() || self.macros.unwritten()
    }

    /// Finishes the writes, saves, and then lets the window close.
    fn quit(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.left {
            return;
        }
        worker::hurry();
        // A config is written one layer at a time, so there may be more to send.
        if !self.keymap.writing() {
            self.worker.send(Cmd::Quit);
        }
        if !self.worker.done() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        self.handle_events();
        if let Some(s) = frame.storage_mut() {
            eframe::App::save(self, s);
            s.flush();
        }
        self.finish();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The worker has let go of the keyboard.
    fn finish(&mut self) {
        self.left = true;
        leave::frame(self.background_job());
        // Saves what the emulated keyboard has stored.
        self.machine = None;
        leave::hand_over();
    }

    fn show_window(ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Minimise, and with a tray icon also take it off the screen. Wayland
    /// ignores hiding, so the minimise is what counts there.
    fn hide_window(&mut self, ctx: &egui::Context) {
        self.macros.stop_recording();
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        if self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.handle_events();
        self.follow_emulator();
        leave::frame(self.background_job());
        self.keep_job_file();
        let focused = ctx.input(|i| i.focused);
        if !focused && std::mem::replace(&mut self.focused, focused) {
            // A hidden window may never be drawn again before the app quits.
            if let Some(s) = frame.storage_mut() {
                eframe::App::save(self, s);
                s.flush();
            }
        }
        self.focused = focused;
        if self.instance.asked_to_show() {
            Self::show_window(ctx);
        }
        if std::mem::take(&mut self.start_hidden) {
            self.hide_window(ctx);
        }
        let events = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for e in events {
            match e {
                tray::TrayEvent::Show => Self::show_window(ctx),
                tray::TrayEvent::Quit => self.quitting = true,
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.left {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            let to_tray = self.tray.is_some() && self.close == settings::CloseAction::Tray;
            if to_tray && !self.quitting {
                self.hide_window(ctx);
            } else {
                self.quitting = true;
            }
        }
        if let Some(rx) = &self.install_rx {
            if let Ok(result) = rx.try_recv() {
                self.install = match result {
                    Ok(()) => Install::Done,
                    Err(m) => Install::Failed(m),
                };
                self.install_rx = None;
            } else {
                ctx.request_repaint();
            }
        }
        self.case.store(ctx);
        let connected = matches!(self.conn, Conn::Connected { .. });
        if connected {
            let worker = &self.worker;
            self.screen.tick(ctx, &|c| worker.send(c));
            self.keymap.pump(&|c| worker.send(c));
            if let Some(bind) = self.keymap.macro_bind.take() {
                if !self.macros.write(Some(bind), &|c| worker.send(c)) {
                    let e = Some("the macros can't be written right now.".into());
                    let name = String::new();
                    self.keymap.on_macros_written(
                        Some((bind, name)),
                        e,
                        &self.layout,
                        self.legends,
                    );
                }
            }
        }
        if self.quitting {
            self.quit(ctx, frame);
        }
        if self.tab != Tab::Macros {
            self.macros.stop_recording();
        }
        autoswitch::hold(self.unwritten() || self.keymap.writing());
        if self.tab != Tab::Emulator {
            if let Some(m) = &mut self.machine {
                m.release();
            }
        }

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(HEADER_BG)
                    .inner_margin(egui::Margin::symmetric(MARGIN_X, 0)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| self.header(ui));
        if connected || self.machine.is_some() {
            egui::TopBottomPanel::bottom("status")
                .frame(
                    egui::Frame::new()
                        .fill(theme::SURFACE)
                        .inner_margin(egui::Margin::symmetric(MARGIN_X, 4)),
                )
                .show(ctx, |ui| self.status_bar(ui));
        }
        if connected && !matches!(self.tab, Tab::Settings | Tab::Screen | Tab::Emulator) {
            egui::TopBottomPanel::top("toolbar")
                .frame(
                    egui::Frame::new()
                        .fill(theme::SURFACE)
                        .inner_margin(egui::Margin::symmetric(MARGIN_X, 8)),
                )
                .show(ctx, |ui| {
                    if self.quitting {
                        ui.disable();
                    }
                    self.toolbar(ui)
                });
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    // The right margin is inside, so the scroll bar can use it.
                    .inner_margin(egui::Margin {
                        left: MARGIN_X,
                        ..egui::Margin::ZERO
                    }),
            )
            .show(ctx, |ui| {
                if self.quitting {
                    ui.disable();
                }
                // The bar floats over the page and shows only when the page
                // is taller than the window. It takes no width, so the page
                // column, and the board in it, sit in the same place on every
                // tab whether or not that tab scrolls.
                ui.spacing_mut().scroll.floating = true;
                egui::ScrollArea::vertical()
                    .scroll_source(
                        egui::scroll_area::ScrollSource::SCROLL_BAR
                            | egui::scroll_area::ScrollSource::MOUSE_WHEEL,
                    )
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        let mut outer = ui.max_rect();
                        *outer.right_mut() -= f32::from(MARGIN_X);
                        ui.set_max_width(outer.width());
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new(keyboard::PAGE_OUTER),
                                (outer.left(), outer.right()),
                            )
                        });
                        // The page is centred when the window is wider.
                        let pad = ((ui.available_width() - PAGE_W) / 2.0).max(0.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(pad);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.set_max_width(ui.available_width().min(PAGE_W));
                                ui.add_space(4.0);
                                if self.tab == Tab::Emulator {
                                    let top = ui.cursor().top();
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(egui::Id::new(keyboard::PAGE_TOP), top)
                                    });
                                    self.emulator_page(ui);
                                    ui.add_space(20.0);
                                    return;
                                }
                                if !connected {
                                    if self.machine.is_some() {
                                        self.away_page(ui);
                                    } else {
                                        self.connect_screen(ui);
                                    }
                                    return;
                                }
                                self.keymap.macros = self.macros.summary();
                                self.keymap.waiting = self.macros.waiting();
                                self.keymap.emulated = self.want_fake || self.machine.is_some();
                                self.macros.keys =
                                    self.keymap.macro_keys(&self.layout, self.legends);
                                let radio = self.radio();
                                if radio {
                                    self.radio_note(ui);
                                }
                                let send = |c: Cmd| self.worker.send(c);
                                let top = ui.cursor().top();
                                ui.ctx().data_mut(|d| {
                                    d.insert_temp(egui::Id::new(keyboard::PAGE_TOP), top)
                                });
                                match self.tab {
                                    Tab::Keymap => {
                                        self.keymap.ui(ui, &self.layout, self.legends, &send)
                                    }
                                    Tab::Lighting => {
                                        let map = match &self.keymap.read {
                                            keymap::ReadState::Ok(r) => Some(r.base.as_slice()),
                                            _ => None,
                                        };
                                        let fn_map = match &self.keymap.read {
                                            keymap::ReadState::Ok(r) => Some(r.fn_layer.as_slice()),
                                            _ => None,
                                        };
                                        self.lighting.set_fn_map(fn_map);
                                        self.lighting.ui(
                                            ui,
                                            &self.layout,
                                            self.legends,
                                            map,
                                            &send,
                                        );
                                        if radio {
                                            ui.add_space(theme::GAP);
                                            theme::panel(ui, |ui| {
                                                self.wireless_music_ui(ui);
                                                if let Some(e) = &self.wireless_err {
                                                    theme::note(ui, false, e);
                                                }
                                            });
                                        }
                                    }
                                    Tab::Macros => self.macros.ui(ui, self.legends, &send),
                                    Tab::Screen => {
                                        self.screen.emulated_now =
                                            self.machine.as_mut().map(|m| m.texture(ui.ctx()));
                                        self.screen.ui(ui, &send)
                                    }
                                    Tab::Emulator => {}
                                    Tab::Settings => {
                                        let before = self.variant;
                                        settings::page(ui, |ui| {
                                            self.settings.ui(
                                                ui,
                                                &mut self.variant,
                                                &mut self.legends,
                                                &mut self.case,
                                                self.tray.is_some().then_some(&mut self.close),
                                                &send,
                                                &mut |ui| {
                                                    self.font.row(ui);
                                                    self.profiles.login_row(ui);
                                                },
                                            );
                                            let replaces = |p: &profiles::Profile| {
                                                let mut what = Vec::new();
                                                if self.macros.replaced_by(&p.macros) {
                                                    what.push("macros");
                                                }
                                                if self.lighting.replaced_by(&p.perkey) {
                                                    what.push("lighting");
                                                }
                                                (!what.is_empty()).then(|| what.join(" and "))
                                            };
                                            self.profiles.ui(ui, connected, &replaces, &send);
                                            settings::section(ui, "Reset", |ui| {
                                                self.macros.reset_ui(ui, &send);
                                            });
                                        });
                                        if self.variant != before {
                                            self.layout = layout(self.variant);
                                        }
                                    }
                                }
                                ui.add_space(20.0);
                            });
                        });
                    });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(t) = &self.tray {
            t.shutdown();
        }
        if self.left {
            return;
        }
        // Closed without a close request.
        worker::hurry();
        self.worker.send(Cmd::Quit);
        while !self.worker.done() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        self.finish();
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(K_SCREEN_COLOURS, self.screen.custom_colours());
        storage.set_string(K_SCREEN, self.screen.settings_json());
        storage.set_string(K_AUDIO_SOURCE, audio_source::chosen().unwrap_or_default());
        storage.set_string(
            K_VARIANT,
            match self.variant {
                Variant::Iso => "iso",
                Variant::Ansi => "ansi",
            }
            .into(),
        );
        storage.set_string(K_LEGENDS, self.legends.key().into());
        storage.set_string(K_CASE, self.case.key().into());
        storage.set_string(user_font::STORAGE_KEY, self.font.saved());
        storage.set_string(emulator::STORAGE_KEY, self.firmware.saved());
        storage.set_string(K_CLOSE, self.close.key().into());
        storage.set_string(
            macros::STORAGE_KEY,
            self.macros.to_json(self.machine.is_some()),
        );
        storage.set_string(lighting::STORAGE_KEY, self.lighting.to_json());
        storage.set_string(lighting::PERKEY_KEY, self.lighting.perkey_json());
        storage.set_string(
            K_TAB,
            match self.tab {
                Tab::Keymap => "keymap",
                Tab::Lighting => "lighting",
                Tab::Macros => "macros",
                Tab::Screen => "screen",
                Tab::Settings => "settings",
                Tab::Emulator => "",
            }
            .into(),
        );
    }
}

/// Runs against a pretend keyboard.
fn want_fake() -> bool {
    std::env::var_os("ND75_FAKE").is_some_and(|v| v != "0")
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--helper") {
        actions::run_helper();
        return Ok(());
    }
    if std::env::args().any(|a| a == "--background") {
        background::run();
        return Ok(());
    }
    let name = if want_fake() { "pretend" } else { "window" };
    let hidden = std::env::args().any(|a| a == "--hide");
    let Some(instance) = instance::claim(name, hidden) else {
        return Ok(());
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ND75")
            .with_app_id("nd75")
            .with_inner_size(Vec2::new(1240.0, 860.0))
            .with_min_inner_size(Vec2::new(760.0, 560.0)),
        // With vsync, a frame waits for the compositor. On Wayland a window on
        // another workspace gets no frame callbacks, so that wait never ends
        // and the compositor shows "not responding". egui only redraws when
        // something changes, so vsync isn't needed.
        vsync: false,
        ..Default::default()
    };
    let tray = tray::start();
    eframe::run_native(
        "ND75",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, tray, instance)))),
    )
}
