//! yank-settings: a window for yank.toml.
//!
//! It only edits the file; a running Yank picks the changes up by itself.
//! Closing it frees everything, Yank doesn't need it.

#![windows_subsystem = "windows"]

/// config.rs logs with these; here there's no log.
macro_rules! info { ($($t:tt)*) => { let _ = format_args!($($t)*); }; }
macro_rules! warn { ($($t:tt)*) => { let _ = format_args!($($t)*); }; }

// The same code Yank itself uses.
#[path = "../src/config.rs"]
#[allow(dead_code)]
mod config;
#[path = "../src/hotkey.rs"]
#[allow(dead_code)]
mod hotkey;
#[path = "../src/monitors.rs"]
mod monitors;
#[path = "../src/procs.rs"]
#[allow(dead_code)]
mod procs;
#[path = "../src/remote.rs"]
mod remote;
#[path = "../src/upgrade.rs"]
#[allow(dead_code)]
mod upgrade;

mod pages;
mod platform;
mod preview;
mod store;
mod theme;
mod widgets;

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, vec2, Align, Align2, FontId, Frame, Key, Layout, Margin, Modifiers, RichText, ScrollArea,
    Sense, Ui,
};

use pages::{Page, PAGES};
use store::Store;
use widgets::{card, Form, State};

pub const TITLE: &str = "Yank settings";

fn main() -> eframe::Result {
    if platform::show_existing(TITLE) {
        return Ok(());
    }
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/yank.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(icon)
            .with_inner_size([860.0, 680.0])
            .with_min_inner_size([680.0, 420.0]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(TITLE, options, Box::new(move |cc| {
        theme::apply(&cc.egui_ctx, platform::system_font());
        Ok(Box::new(App::new(dir)))
    }))
}

struct App {
    dir: PathBuf,
    store: Store,
    state: State,
    page: Page,
    /// The file being chosen for an import.
    import: Option<Receiver<Option<PathBuf>>>,
    /// Good or bad news for the bottom bar.
    news: Option<(bool, String)>,
    looked: Instant,
    yank_running: bool,
    asked_reset: bool,
}

impl App {
    fn new(dir: PathBuf) -> Self {
        Self {
            store: Store::open(dir.join("yank.toml")),
            state: State::default(),
            page: Page::General,
            import: None,
            news: None,
            looked: Instant::now(),
            yank_running: platform::yank_running(),
            asked_reset: false,
            dir,
        }
    }

    /// Once a second: did the file change, is Yank still there?
    fn look_around(&mut self, ctx: &egui::Context) {
        let every = Duration::from_secs(1);
        if self.looked.elapsed() >= every {
            self.looked = Instant::now();
            self.yank_running = platform::yank_running();
            self.store.reread_if_changed();
        }
        ctx.request_repaint_after(every);
    }

    fn import(&mut self, path: &Path) {
        let name = path.display();
        let result = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| self.store.import(&text));
        self.news = Some(match result {
            Ok((0, _)) => (false, format!("There are no Yank settings in {name}")),
            Ok((n, dropped)) => {
                let s = if n == 1 { "setting" } else { "settings" };
                let mut text = format!("Imported {n} {s}. Look them over, then save.");
                if !dropped.is_empty() {
                    text += &format!(" Not used: {}", dropped.join(", "));
                }
                (true, text)
            }
            Err(e) => (false, format!("Can't import {name}: {e}")),
        });
    }

    fn save(&mut self) {
        let yank_notices = self.store.auto_reload();
        self.news = Some(match self.store.save() {
            Ok(()) => {
                if !yank_notices {
                    platform::reload_yank();
                }
                (true, "Saved".into())
            }
            Err(e) => (false, e),
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("Yank").size(20.0).strong());
            ui.label(RichText::new(env!("CARGO_PKG_VERSION")).small().color(theme::WEAK));
        });
        ui.add_space(8.0);
        for (page, name) in PAGES {
            let on = self.page == page;
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
            if on || r.hovered() {
                let fill = if on { theme::ACCENT.gamma_multiply(0.28) } else { theme::CARD };
                ui.painter().rect_filled(rect, 6, fill);
            }
            let color = if on { theme::TEXT } else { theme::WEAK };
            let at = rect.left_center() + vec2(12.0, 0.0);
            ui.painter().text(at, Align2::LEFT_CENTER, name, FontId::proportional(14.5), color);
            if r.clicked() {
                self.page = page;
                self.asked_reset = false;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            if self.yank_running {
                ui.label(RichText::new("Yank is running").small().color(theme::GOOD));
            } else {
                if ui.button("Start Yank").clicked() && !platform::open(&self.dir.join("yank.exe")) {
                    self.news = Some((false, "yank.exe isn't next to yank-settings.exe".into()));
                }
                ui.label(RichText::new("Yank isn't running").small().color(theme::WARN));
            }
        });
    }

    fn bottom_bar(&mut self, ui: &mut Ui) {
        let unsaved = self.store.unsaved();
        let problem = self.store.config().as_ref().err().cloned();
        ui.horizontal_centered(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can = problem.is_none() && (unsaved > 0 || self.store.broken.is_some());
                let save = egui::Button::new(RichText::new("Save").strong())
                    .fill(if can { theme::ACCENT.gamma_multiply(0.75) } else { theme::CARD })
                    .min_size(vec2(92.0, 32.0));
                let key = ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S));
                if ui.add_enabled(can, save).on_hover_text("Ctrl+S").clicked() || (can && key) {
                    self.save();
                }
                let discard = egui::Button::new("Discard").min_size(vec2(80.0, 32.0));
                if ui.add_enabled(unsaved > 0, discard).clicked() {
                    self.store.discard();
                    self.news = None;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let (color, text) = if let Some(e) = &problem {
                        (theme::BAD, e.clone())
                    } else if let Some((good, text)) = self.news.as_ref().filter(|(good, t)| !good || t != "Saved" || unsaved == 0) {
                        (if *good { theme::GOOD } else { theme::BAD }, text.clone())
                    } else if unsaved > 0 && self.yank_running && self.store.restarts_recording() {
                        (theme::WARN, "Saving restarts the recording, so the replay starts from empty.".into())
                    } else if unsaved > 0 {
                        let s = if unsaved == 1 { "change" } else { "changes" };
                        (theme::WEAK, format!("{unsaved} {s} not saved yet"))
                    } else {
                        (theme::WEAK, String::new())
                    };
                    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                });
            });
        });
    }

    fn general(&mut self, ui: &mut Ui) {
        let mut form = Form { ui, store: &mut self.store, state: &mut self.state };
        form.card("", |f| {
            f.switch("start_with_windows", "Start with Windows", "");
            f.switch("auto_reload", "Apply changes to yank.toml by itself", "Also ones you make in a text editor.");
        });
        form.card("Games that don't tolerate overlays", |f| {
            f.programs(
                "no_overlay",
                "Never draw over",
                "No FPS counter, notifications or region screenshots while one of these is in front. \
                 Clips and normal screenshots still work.",
            );
        });
        card(ui, "Settings file", |ui| {
            ui.label(
                RichText::new(
                    "After an update Yank keeps your settings by itself. Import is for a yank.toml from \
                     another folder; any version works. You can also drop the file on this window.",
                )
                .small()
                .color(theme::WEAK),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.import.is_none(), egui::Button::new("Import settings...")).clicked() {
                    let ctx = ui.ctx().clone();
                    self.import = Some(platform::pick(platform::Pick::Toml, None, move || ctx.request_repaint()));
                }
                if ui.button("Open yank.toml").clicked() && !platform::open(self.store.file()) {
                    self.news = Some((false, "There's no yank.toml yet. Save once to make it.".into()));
                }
                if !self.asked_reset {
                    self.asked_reset = ui.button("Reset everything").clicked();
                } else if ui.button(RichText::new("Really reset everything?").color(theme::WARN)).clicked() {
                    self.asked_reset = false;
                    self.store.all_defaults();
                    self.news = Some((true, "Everything is back to the defaults once you save.".into()));
                }
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.look_around(&ctx);
        self.state.update(&ctx, &mut self.store);

        if let Some(answer) = &self.import {
            match answer.try_recv() {
                Ok(path) => {
                    self.import = None;
                    if let Some(path) = path {
                        self.import(&path);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.import = None,
                Err(_) => {}
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            self.import(&path);
        }

        egui::Panel::left("pages")
            .exact_size(196.0)
            .resizable(false)
            .frame(Frame::new().fill(theme::SIDE).inner_margin(10))
            .show(root, |ui| self.sidebar(ui));
        egui::Panel::bottom("save")
            .exact_size(56.0)
            .frame(Frame::new().fill(theme::SIDE).inner_margin(Margin::symmetric(16, 8)))
            .show(root, |ui| self.bottom_bar(ui));
        egui::CentralPanel::default().frame(Frame::new().fill(theme::BACKGROUND)).show(root, |ui| {
            let page = self.page;
            ScrollArea::vertical().id_salt(page as u8).auto_shrink(false).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 22 }).show(ui, |ui| {
                    // No clicks elsewhere while a hotkey is being pressed.
                    if self.state.choosing() {
                        ui.style_mut().interaction.selectable_labels = false;
                    }
                    let name = PAGES.iter().find(|(p, _)| *p == page).map_or("", |(_, n)| n);
                    ui.heading(name);
                    ui.add_space(4.0);
                    if let Some(e) = self.store.broken.clone() {
                        card(ui, "", |ui| {
                            ui.label(RichText::new("yank.toml can't be read, so these are the defaults.").color(theme::BAD));
                            ui.label(RichText::new(e).small().color(theme::WEAK));
                            ui.label("Saving starts a new file and keeps the old one as yank.old.toml.");
                        });
                    }
                    if page == Page::General {
                        self.general(ui);
                    } else {
                        pages::show(page, &mut Form { ui, store: &mut self.store, state: &mut self.state });
                    }
                });
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        platform::pause_hotkeys(false);
    }
}
