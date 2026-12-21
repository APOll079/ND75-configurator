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
mod fw_preview;
mod global_keys;
mod key_tester;
mod keyboard;
mod keymap;
mod light_preview;
mod lighting;
mod lighting_tools;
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
mod wireless_music;
mod worker;

use std::sync::mpsc::Receiver;

use eframe::egui::{self, RichText, Sense, Stroke, Vec2};
use nd75_data::layout::{layout, LayoutDef, Variant};
use nd75_data::legends::LegendSet;
use theme::{medium, semibold, MUTED, TEXT_2};
use worker::{Cmd, Event, Worker};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Keymap,
    Lighting,
    Macros,
    Screen,
    Settings,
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
    /// Quit from the tray menu: let the close request through.
    quitting: bool,
    seen: receiver::Seen,
    seen_at: Option<std::time::Instant>,
}

const HEADER_BG: egui::Color32 = egui::Color32::from_rgb(0x00, 0x8b, 0x77);
const HEADER_HOVER: egui::Color32 = egui::Color32::from_rgb(0x00, 0x76, 0x65);
const HEADER_TEXT: egui::Color32 = egui::Color32::WHITE;
const HEADER_DIM: egui::Color32 = egui::Color32::from_rgb(0xdc, 0xf2, 0xee);

const K_VARIANT: &str = "layout";
const K_LEGENDS: &str = "legends";
const K_CASE: &str = "case";
const K_SCREEN_COLOURS: &str = "screen-colours";
const K_TAB: &str = "tab";
const K_CLOSE: &str = "close";
const K_SCREEN: &str = "screen";
const K_AUDIO_SOURCE: &str = "audio-source";

impl App {
    fn new(cc: &eframe::CreationContext<'_>, tray: Option<tray::Tray>) -> Self {
        theme::install(&cc.egui_ctx);
        if let Some(t) = &tray {
            t.set_ctx(&cc.egui_ctx);
        }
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
        let want_fake = std::env::var_os("ND75_FAKE").is_some_and(|v| v != "0");
        // The background helper holds the keyboard while the window is
        // closed; stop it and carry on with what it was showing.
        let mut screen = screen::ScreenTab::new();
        if let Some(c) = get(K_SCREEN_COLOURS) {
            screen.set_custom_colours(&c);
        }
        if let Some(j) = get(K_SCREEN) {
            screen.restore(&cc.egui_ctx, &j);
        }
        if !want_fake && background::stop_running() {
            if let Some(job) = background::load_job() {
                screen.resume(&cc.egui_ctx, &job);
            }
        }
        background::clear_job();
        let worker = Worker::spawn(cc.egui_ctx.clone());
        worker.send(Cmd::Connect { fake: want_fake });
        autoswitch::spawn(worker.handle());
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
            quitting: false,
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
                    self.battery = None;
                    self.keymap = keymap::KeymapTab::new();
                    self.screen.forget_kept();
                    self.screen.wireless = radio;
                    self.macros.wireless = radio;
                    self.lighting.live.stop();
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
                }
                Event::Disconnected => {
                    self.battery = None;
                    self.music = None;
                    self.conn = Conn::Disconnected;
                    self.screen.forget_kept();
                    self.lighting.live.stop();
                }
                Event::Read(r) => self.keymap.on_read(r),
                Event::Step(worker::Source::Keymap, s) => self.keymap.on_step(s),
                Event::Wrote(worker::Source::Keymap, r) => {
                    self.keymap.on_written(r, &self.layout, self.legends)
                }
                Event::UploadProgress(sent, total) => self.screen.on_progress(sent, total),
                Event::Done {
                    what: "screen",
                    result,
                } => self.screen.on_done(result),
                Event::MacrosRead(r) => self.macros.on_read(r),
                Event::Captured(r) => self.profiles.on_captured(r, &self.macros.list),
                Event::Applied(r, p) => {
                    if r.is_ok() {
                        self.settings.on_debounce(false, Ok(p.debounce));
                        self.settings.on_sleep(false, Ok(p.sleep));
                        self.settings.on_flags(false, Ok(p.flags));
                        self.lighting.on_profile(p.rgb, &p.perkey);
                        self.macros.on_profile(p.macros);
                        let worker = &self.worker;
                        self.keymap.start_read(&|c| worker.send(c));
                    }
                    self.macros.on_applied(&r);
                    self.profiles.on_applied(r);
                }
                Event::Done {
                    what: "macros",
                    result,
                } => self.macros.on_done(result),
                Event::Done {
                    what: "lighting",
                    result,
                } => {
                    self.lighting.sending = false;
                    self.lighting.status = Some(result);
                }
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

    /// Teal band: name and status on top, tabs along the bottom edge that
    /// join the page below.
    fn header(&mut self, ui: &mut egui::Ui) {
        let light = HEADER_TEXT;
        let dim = HEADER_DIM;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new("ND75").font(semibold(17.0)).color(light));
            let name = match self.variant {
                Variant::Iso => "ISO",
                Variant::Ansi => "ANSI",
            };
            ui.label(RichText::new(name).font(semibold(15.0)).color(light));
            let radio = self.radio();
            if let Conn::Connected { firmware, fake, .. } = &self.conn {
                let t = if *fake {
                    format!("Pretend keyboard \u{b7} firmware {firmware}")
                } else if radio {
                    format!("Connected by 2.4G dongle \u{b7} firmware {firmware}")
                } else {
                    format!("Connected by USB \u{b7} firmware {firmware}")
                };
                ui.label(RichText::new(t).font(semibold(15.0)).color(light));
                if let Some(b) = self.battery {
                    ui.label(
                        RichText::new(format!("Battery {b}/5"))
                            .font(semibold(15.0))
                            .color(light),
                    );
                }
                if self.keymap.writing() || self.lighting.sending || self.macros.sending {
                    ui.label(
                        RichText::new("Writing, don't unplug")
                            .font(semibold(15.0))
                            .color(light),
                    );
                }
            }
            if let Some(p) = self.dongle {
                let t = if radio {
                    format!("Battery {p}%")
                } else {
                    format!("2.4G dongle \u{b7} Battery {p}%")
                };
                ui.label(RichText::new(t).font(semibold(15.0)).color(light));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui
                    .add(
                        egui::Label::new(RichText::new("Disconnect").color(dim).size(13.5))
                            .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().hline(
                        r.rect.x_range(),
                        r.rect.bottom(),
                        Stroke::new(1.0_f32, dim),
                    );
                }
                if r.clicked() {
                    self.music = None;
                    self.worker.send(Cmd::Disconnect);
                }
                if let Some(label) = self.screen.keeping_label() {
                    ui.add_space(14.0);
                    let stop = ui
                        .add(
                            egui::Label::new(RichText::new("Stop").color(light).size(13.5))
                                .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if stop.hovered() {
                        ui.painter().hline(
                            stop.rect.x_range(),
                            stop.rect.bottom(),
                            Stroke::new(1.0_f32, light),
                        );
                    }
                    if stop.clicked() {
                        self.screen.stop_keeping();
                    }
                    ui.label(RichText::new(label).color(dim).size(13.5));
                }
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (tab, label) in [
                (Tab::Keymap, "Keymap"),
                (Tab::Lighting, "Lighting"),
                (Tab::Macros, "Macros"),
                (Tab::Screen, "Screen"),
                (Tab::Settings, "Settings"),
            ] {
                let on = self.tab == tab;
                let g = ui.painter().layout_no_wrap(
                    label.to_owned(),
                    medium(14.5),
                    egui::Color32::PLACEHOLDER,
                );
                let (rect, r) =
                    ui.allocate_exact_size(Vec2::new(g.size().x + 32.0, 36.0), Sense::click());
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                let cr = egui::CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                };
                let p = ui.painter();
                let color = if on {
                    p.rect_filled(rect, cr, theme::BG);
                    theme::ACCENT
                } else if r.hovered() {
                    p.rect_filled(rect, cr, HEADER_HOVER);
                    light
                } else {
                    dim
                };
                p.galley(rect.center() - g.size() / 2.0, g, color);
                if r.clicked() {
                    self.tab = tab;
                }
            }
        });
    }

    /// Over 2.4G.
    fn radio(&self) -> bool {
        matches!(self.conn, Conn::Connected { radio: true, .. })
    }

    /// One line above each tab over 2.4G: what the page shows.
    fn radio_note(&self, ui: &mut egui::Ui) {
        let t = if worker::shadow_path().exists() {
            "Over 2.4G: showing the app's last copy."
        } else {
            "Over 2.4G: no saved copy yet. Connect once with the cable."
        };
        ui.label(RichText::new(t).color(MUTED).size(13.5));
        ui.add_space(8.0);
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
        theme::panel(ui, |ui| {
            theme::heading(ui, "Music");
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "The keyboard draws 15 bars from what your PC plays. This keeps the radio busy, so expect more battery use while it runs.",
                )
                .color(MUTED)
                .size(13.5),
            );
            for (title, value) in [
                ("Bars", &mut self.music_lit),
                ("Background", &mut self.music_rest),
            ] {
                ui.add_space(8.0);
                ui.label(RichText::new(title).color(MUTED));
                let cols = 6usize;
                let gap = 8.0;
                let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
                egui::Grid::new(title).spacing([gap, gap]).show(ui, |ui| {
                    for (i, (idx, name)) in wireless_music::COLOURS.iter().enumerate() {
                        if theme::tile(ui, name, *value == *idx, w).clicked() {
                            *value = *idx;
                            changed = true;
                        }
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
            }
            ui.add_space(8.0);
            self.music_source.ui(ui, "wireless_audio_source");
            ui.add_space(10.0);
            let running = self.music.is_some();
            if theme::primary(ui, if running { "Stop" } else { "Start" }, true).clicked() {
                self.music = if running {
                    None
                } else {
                    self.wireless_err = None;
                    Some(wireless_music::WirelessMusic::start(
                        self.music_lit,
                        self.music_rest,
                    ))
                };
            }
        });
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
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(620.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(RichText::new("Connect your ND75").font(semibold(28.0)));
                ui.add_space(10.0);
                theme::segmented(
                    ui,
                    "",
                    &mut self.link,
                    &[(Link::Usb, "USB cable"), (Link::Dongle, "2.4G dongle")],
                );
                ui.add_space(10.0);
                let steps = if self.link == Link::Dongle {
                    [
                        "Plug in the 2.4G dongle.",
                        "Switch the keyboard to 2.4G with Fn+R.",
                        "Click Connect. Screen images and live lighting need the cable.",
                    ]
                } else {
                    [
                        "Plug the keyboard in with the USB cable.",
                        "Switch it to USB mode with Fn+T.",
                        "Click Connect.",
                    ]
                };
                for (i, s) in steps.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{}.", i + 1)).color(MUTED));
                        ui.label(*s);
                    });
                }
                ui.add_space(14.0);
                let busy = matches!(self.conn, Conn::Connecting);
                if theme::primary(ui, if busy { "Connecting…" } else { "Connect" }, !busy).clicked() {
                    self.conn = Conn::Connecting;
                    if self.link == Link::Dongle {
                        self.worker.send(Cmd::ConnectRadio);
                    } else {
                        self.worker.send(Cmd::Connect { fake: self.want_fake });
                    }
                }
                if let Conn::Failed(m) = &self.conn {
                    ui.add_space(8.0);
                    theme::note(ui, false, m);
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
                    if self.seen.dongle_only() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(receiver::DONGLE_NOTE).color(TEXT_2));
                    }
                }
                ui.add_space(26.0);
                theme::rule(ui);
                ui.add_space(12.0);
                ui.label(RichText::new("Not found?").font(medium(16.0)));
                ui.add_space(4.0);
                for t in [
                    "Needs the cable and USB mode (Fn+T).",
                    "Close the official configurator.",
                ] {
                    ui.label(RichText::new(t).color(TEXT_2));
                }
                if cfg!(target_os = "linux") {
                    let rule_installed = udev_install::rule_installed();
                    ui.label(
                        RichText::new(if rule_installed {
                            "The udev rule is installed. Unplug and replug the keyboard."
                        } else {
                            "Add this udev rule, then unplug and replug:"
                        })
                        .color(TEXT_2),
                    );
                    let rule = udev_install::RULE_TEXT;
                    ui.add_space(4.0);
                    theme::card_frame().inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                        ui.label(RichText::new(rule).monospace().size(12.5));
                    });
                    if !rule_installed && udev_install::pkexec_available() {
                        ui.add_space(6.0);
                        let busy = matches!(self.install, Install::Running);
                        if theme::primary(ui, if busy { "Installing…" } else { "Install rule (asks for your password)" }, !busy).clicked() {
                            self.install = Install::Running;
                            let (tx, rx) = std::sync::mpsc::channel();
                            self.install_rx = Some(rx);
                            std::thread::spawn(move || {
                                let _ = tx.send(udev_install::install());
                            });
                        }
                        match &self.install {
                            Install::Done => {
                                ui.add_space(4.0);
                                theme::note(ui, true, "Installed. Unplug and replug the keyboard.");
                            }
                            Install::Failed(m) => {
                                ui.add_space(4.0);
                                theme::note(ui, false, m);
                            }
                            Install::Idle | Install::Running => {}
                        }
                        ui.add_space(2.0);
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Or save it as /etc/udev/rules.d/70-nd75.rules and run sudo udevadm control --reload.").color(MUTED).size(13.5));
                        if theme::link(ui, "Copy rule").clicked() {
                            ui.ctx().copy_text(rule.to_owned());
                        }
                    });
                } else if cfg!(target_os = "macos") {
                    ui.label(
                        RichText::new("If macOS blocks it, allow this app under Privacy & Security → Input Monitoring.")
                            .color(TEXT_2),
                    );
                } else {
                    ui.label(
                        RichText::new("No driver needed on Windows.")
                            .color(TEXT_2),
                    );
                }
                ui.add_space(26.0);
                theme::rule(ui);
                ui.add_space(12.0);
                ui.label(RichText::new("Connection modes").font(medium(16.0)));
                ui.add_space(4.0);
                egui::Grid::new("modes").num_columns(2).spacing([28.0, 5.0]).show(ui, |ui| {
                    for (mode, keys) in [
                        ("USB cable", "Fn+T"),
                        ("Bluetooth 1, 2, 3", "Fn+Q, Fn+W, Fn+E (hold 3 s to pair)"),
                        ("2.4 GHz receiver", "Fn+R (hold 3 s to pair)"),
                    ] {
                        ui.label(RichText::new(mode).color(TEXT_2));
                        ui.label(RichText::new(keys).monospace().size(13.0));
                        ui.end_row();
                    }
                });
            });
        });
    }
}

impl App {
    /// Minimise, and with a tray icon also take it off the screen. Wayland
    /// ignores hiding, so the minimise is what counts there.
    fn hide_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        if self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_events();
        if std::mem::take(&mut self.start_hidden) {
            self.hide_window(ctx);
        }
        let events = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for e in events {
            match e {
                tray::TrayEvent::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                tray::TrayEvent::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested())
            && self.tray.is_some()
            && self.close == settings::CloseAction::Tray
            && !self.quitting
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_window(ctx);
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
        }

        if connected {
            egui::TopBottomPanel::top("header")
                .frame(
                    egui::Frame::new()
                        .fill(HEADER_BG)
                        .inner_margin(egui::Margin {
                            left: 28,
                            right: 28,
                            top: 12,
                            bottom: 0,
                        }),
                )
                .show_separator_line(false)
                .show(ctx, |ui| self.header(ui));
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(28, 22)),
            )
            .show(ctx, |ui| {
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
                        let outer = ui.max_rect();
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new(keyboard::PAGE_OUTER),
                                (outer.left(), outer.right()),
                            )
                        });
                        // Centre the page column when the window is wider.
                        let pad = ((ui.available_width() - 1180.0) / 2.0).max(0.0);
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            ui.add_space(pad);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                ui.set_max_width(ui.available_width().min(1180.0));
                                if !connected {
                                    self.connect_screen(ui);
                                    return;
                                }
                                self.keymap.macros = self.macros.summary();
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
                                            ui.add_space(12.0);
                                            self.wireless_music_ui(ui);
                                            if let Some(e) = &self.wireless_err {
                                                ui.add_space(10.0);
                                                theme::note(ui, false, e);
                                            }
                                        }
                                    }
                                    Tab::Macros => self.macros.ui(ui, self.legends, &send),
                                    Tab::Screen => self.screen.ui(ui, &send),
                                    Tab::Settings => {
                                        let before = self.variant;
                                        self.settings.ui(
                                            ui,
                                            &mut self.variant,
                                            &mut self.legends,
                                            &mut self.case,
                                            self.tray.is_some().then_some(&mut self.close),
                                            &send,
                                        );
                                        if self.variant != before {
                                            self.layout = layout(self.variant);
                                        }
                                        self.profiles.ui(ui, connected, &send);
                                    }
                                }
                            });
                        });
                    });
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(t) = &self.tray {
            t.shutdown();
        }
        if self.want_fake {
            return;
        }
        if let Some(job) = self.screen.background_job() {
            self.worker.send(Cmd::Disconnect);
            if background::save_job(&job).is_ok() {
                let _ = background::spawn();
            }
        }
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
        storage.set_string(K_CLOSE, self.close.key().into());
        storage.set_string(macros::STORAGE_KEY, self.macros.to_json());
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
            }
            .into(),
        );
    }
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
        Box::new(move |cc| Ok(Box::new(App::new(cc, tray)))),
    )
}
