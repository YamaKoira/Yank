//! One function per kind of setting. Each works on a setting's path in
//! yank.toml ("fps.size"), so pages.rs is little more than a list.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ComboBox, CornerRadius, DragValue, FontId, Frame, Id,
    Layout, Margin, Rect, RichText, Sense, Slider, Stroke, StrokeKind, TextEdit, Ui,
};

use crate::config::{parse_color, parse_corner, Corner, Rgb};
use crate::monitors;
use crate::platform::{self, Keys, Pick};
use crate::store::Store;
use crate::theme;

const CONTROL_W: f32 = 300.0;
pub const CORNERS: [(Corner, &str); 4] = [
    (Corner::TopLeft, "top left"),
    (Corner::TopRight, "top right"),
    (Corner::BottomLeft, "bottom left"),
    (Corner::BottomRight, "bottom right"),
];

/// Things that outlive a frame.
#[derive(Default)]
pub struct State {
    /// The setting whose hotkey is being chosen, since when, and whether all
    /// keys were up since (the click may have been a key press).
    hotkey: Option<(String, Instant, bool)>,
    /// "Ctrl+" while only that is down.
    held: String,
    folder: Option<(String, Receiver<Option<PathBuf>>)>,
    programs: Option<(Instant, Vec<(String, String)>)>,
    monitors: Option<Vec<String>>,
}

impl State {
    /// Once per frame, before anything is drawn.
    pub fn update(&mut self, ctx: &egui::Context, store: &mut Store) {
        if let Some((path, answer)) = &self.folder {
            match answer.try_recv() {
                Ok(folder) => {
                    if let Some(f) = folder {
                        store.set_text(path, &f.display().to_string());
                    }
                    self.folder = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.folder = None,
                Err(_) => {}
            }
        }
        self.choose_hotkey(ctx, store);
    }

    fn choose_hotkey(&mut self, ctx: &egui::Context, store: &mut Store) {
        let Some((path, since, ready)) = &mut self.hotkey else { return };
        // Yank takes its hotkeys back after 15 s by itself.
        let mut done = since.elapsed() > Duration::from_secs(12) || !ctx.input(|i| i.focused);
        match platform::keys_down() {
            Keys::Cancelled => done = true,
            Keys::Chosen(keys) if *ready => {
                store.set_text(path, &keys);
                done = true;
            }
            Keys::Chosen(_) => {}
            Keys::Waiting(held) => {
                *ready = true;
                self.held = held;
                // Clicked on something else instead.
                done |= since.elapsed() > Duration::from_millis(200) && ctx.input(|i| i.pointer.any_pressed());
            }
        }
        if done {
            self.hotkey = None;
            platform::pause_hotkeys(false);
        }
        ctx.request_repaint_after(Duration::from_millis(15));
    }

    pub fn choosing(&self) -> bool {
        self.hotkey.is_some()
    }
}

/// Where a page puts its settings.
pub struct Form<'a> {
    pub ui: &'a mut Ui,
    pub store: &'a mut Store,
    pub state: &'a mut State,
}

/// A box of related settings.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !title.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new(title).strong().color(theme::WEAK));
    }
    let frame = Frame::new()
        .fill(theme::CARD)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(16, 10));
    frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

impl Form<'_> {
    pub fn card(&mut self, title: &str, add: impl FnOnce(&mut Form)) {
        let (store, state) = (&mut *self.store, &mut *self.state);
        card(self.ui, title, |ui| add(&mut Form { ui, store, state }));
    }

    /// Settings that only matter sometimes: greyed out otherwise.
    pub fn when(&mut self, on: bool, add: impl FnOnce(&mut Form)) {
        let (store, state) = (&mut *self.store, &mut *self.state);
        self.ui.add_enabled_ui(on, |ui| add(&mut Form { ui, store, state }));
    }

    /// Name and explanation on the left, the control on the right.
    fn row(&mut self, path: &str, label: &str, hint: &str, control: impl FnOnce(&mut Ui, &mut Store, &mut State)) {
        let (store, state) = (&mut *self.store, &mut *self.state);
        self.ui.add_space(3.0);
        self.ui.horizontal(|ui| {
            let left = (ui.available_width() - CONTROL_W).max(120.0);
            ui.allocate_ui_with_layout(vec2(left, 28.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(left - 12.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(label);
                    if !store.is_default(path) {
                        let reset = egui::Button::new(RichText::new("reset").small().color(theme::WEAK)).frame(false);
                        if ui.add(reset).on_hover_text("Back to the default").clicked() {
                            store.reset(path);
                        }
                    }
                });
                if !hint.is_empty() {
                    ui.label(RichText::new(hint).small().color(theme::WEAK));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| control(ui, store, state));
        });
        self.ui.add_space(3.0);
    }

    pub fn switch(&mut self, path: &str, label: &str, hint: &str) {
        self.row(path, label, hint, |ui, store, _| {
            let mut on = store.bool(path);
            if switch(ui, &mut on) {
                store.set_bool(path, on);
            }
        });
    }

    pub fn choice(&mut self, path: &str, label: &str, hint: &str, options: &[(&str, &str)]) {
        self.row(path, label, hint, |ui, store, _| {
            let now = store.text(path).trim().to_lowercase();
            let shown = options.iter().find(|(v, _)| *v == now).map_or(now.as_str(), |(_, l)| l);
            ComboBox::from_id_salt(path).selected_text(shown).width(200.0).show_ui(ui, |ui| {
                for (value, label) in options {
                    if ui.selectable_label(*value == now, *label).clicked() {
                        store.set_text(path, value);
                    }
                }
            });
        });
    }

    /// `active`: may also follow the active window.
    pub fn monitor(&mut self, path: &str, label: &str, hint: &str, active: bool) {
        self.row(path, label, hint, |ui, store, state| {
            let names = state.monitors.get_or_insert_with(monitor_names);
            let now = store.text(path);
            let number = now.trim().parse::<usize>().ok();
            let shown = match number {
                None => "The active one".to_string(),
                Some(n) => names.get(n).cloned().unwrap_or(format!("Monitor {n}, not connected")),
            };
            let menu = ComboBox::from_id_salt(path).selected_text(shown).width(200.0).show_ui(ui, |ui| {
                if active && ui.selectable_label(number.is_none(), "The active one").clicked() {
                    store.set_text(path, "active");
                }
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(number == Some(i), name).clicked() {
                        store.set_number(path, i as f64);
                    }
                }
            });
            // One may have been plugged in since.
            if menu.response.clicked() {
                *names = monitor_names();
            }
        });
    }

    pub fn number(&mut self, path: &str, label: &str, hint: &str, range: std::ops::RangeInclusive<u32>, unit: &str) {
        self.row(path, label, hint, |ui, store, _| {
            let mut n = store.number(path);
            let decimals = if path.ends_with("_seconds") && *range.end() < 100 { 1 } else { 0 };
            let drag = DragValue::new(&mut n)
                .range(*range.start() as f64..=*range.end() as f64)
                .max_decimals(decimals)
                .speed(if decimals == 1 { 0.05 } else { 0.5 })
                .suffix(unit);
            if ui.add_sized([100.0, 28.0], drag).changed() {
                store.set_number(path, n);
            }
        });
    }

    pub fn percent(&mut self, path: &str, label: &str, from: u32) {
        self.row(path, label, "", |ui, store, _| {
            let mut n = store.number(path) as u32;
            ui.spacing_mut().slider_width = 180.0;
            if ui.add(Slider::new(&mut n, from..=100).suffix("%")).changed() {
                store.set_number(path, n as f64);
            }
        });
    }

    pub fn text(&mut self, path: &str, label: &str, hint: &str, empty: &str) {
        self.row(path, label, hint, |ui, store, _| {
            let mut t = store.text(path);
            let edit = TextEdit::singleline(&mut t).hint_text(empty).desired_width(260.0).margin(Margin::symmetric(8, 5));
            if ui.add(edit).changed() {
                store.set_text(path, &t);
            }
        });
    }

    /// Free text with the usual answers in a menu.
    pub fn suggest(&mut self, path: &str, label: &str, hint: &str, options: &[(&str, &str)]) {
        self.row(path, label, hint, |ui, store, _| {
            ui.menu_button("Choose", |ui| {
                for (value, what) in options {
                    let text = if what.is_empty() { value.to_string() } else { format!("{value}   {what}") };
                    if ui.button(text).clicked() {
                        store.set_text(path, value);
                        ui.close();
                    }
                }
            });
            let mut t = store.text(path);
            let edit = TextEdit::singleline(&mut t).desired_width(120.0).margin(Margin::symmetric(8, 5));
            if ui.add(edit).changed() {
                store.set_text(path, t.trim());
            }
        });
    }

    /// Several words, quotes around ones with spaces.
    pub fn words(&mut self, path: &str, label: &str, hint: &str, empty: &str) {
        self.row(path, label, hint, |ui, store, _| {
            let id = Id::new(("words", path));
            // The text being typed; a half-typed quote or space must not vanish.
            let mut t = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| join(&store.list(path)));
            let edit = TextEdit::singleline(&mut t).hint_text(empty).desired_width(260.0).margin(Margin::symmetric(8, 5));
            let r = ui.add(edit);
            if r.changed() {
                store.set_list(path, &split(&t));
            }
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, t));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
        });
    }

    pub fn folder(&mut self, path: &str, label: &str, hint: &str, empty: &str) {
        self.row(path, label, hint, |ui, store, state| {
            if ui.add_enabled(state.folder.is_none(), egui::Button::new("Browse...")).clicked() {
                let now = store.text(path);
                let start = (!now.trim().is_empty()).then(|| PathBuf::from(now.trim()));
                let ctx = ui.ctx().clone();
                state.folder = Some((path.into(), platform::pick(Pick::Folder, start, move || ctx.request_repaint())));
            }
            let mut t = store.text(path);
            let edit = TextEdit::singleline(&mut t).hint_text(empty).desired_width(180.0).margin(Margin::symmetric(8, 5));
            if ui.add(edit).on_hover_text(if t.is_empty() { empty.to_string() } else { t.clone() }).changed() {
                store.set_text(path, &t);
            }
        });
    }

    pub fn padding(&mut self, path: &str) {
        self.row(path, "Padding", "Space around the text: sideways, up and down", |ui, store, _| {
            let (mut x, mut y) = store.pair(path);
            let b = ui.add_sized([70.0, 28.0], DragValue::new(&mut y).range(0..=64).speed(0.2).suffix(" px"));
            let a = ui.add_sized([70.0, 28.0], DragValue::new(&mut x).range(0..=64).speed(0.2).suffix(" px"));
            if a.changed() || b.changed() {
                store.set_pair(path, (x, y));
            }
        });
    }

    /// `special`: a value that isn't a colour, and what it's called.
    pub fn color(&mut self, path: &str, label: &str, hint: &str, special: Option<(&str, &str)>) {
        self.row(path, label, hint, |ui, store, _| {
            let mut t = store.text(path);
            let known = parse_color(&t);
            let Rgb(r, g, b) = known.unwrap_or(Rgb(255, 255, 255));
            let mut rgb = [r, g, b];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                store.set_text(path, &format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]));
            }
            let is_special = special.is_some_and(|(v, _)| v == t.trim());
            let mut edit = TextEdit::singleline(&mut t).desired_width(90.0).margin(Margin::symmetric(8, 5));
            if known.is_none() && !is_special {
                edit = edit.text_color(theme::BAD);
            }
            if ui.add(edit).on_hover_text("A colour name (white, red, orange...) or #RRGGBB").changed() {
                store.set_text(path, t.trim());
            }
            if let Some((value, name)) = special {
                if ui.selectable_label(is_special, name).clicked() {
                    store.set_text(path, value);
                }
            }
        });
    }

    /// `same`: may be empty, meaning "like the messages".
    pub fn corner(&mut self, path: &str, label: &str, hint: &str, same: bool) {
        self.row(path, label, hint, |ui, store, _| {
            let now = store.text(path);
            let corner = parse_corner(&now);
            let (rect, _) = ui.allocate_exact_size(vec2(76.0, 44.0), Sense::hover());
            ui.painter().rect(rect, 4, theme::BACKGROUND, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
            for (c, name) in CORNERS {
                let half = rect.size() / 2.0;
                let at = pos2(
                    if c.left() { rect.left() } else { rect.center().x },
                    if c.top() { rect.top() } else { rect.center().y },
                );
                let quarter = Rect::from_min_size(at, half);
                let r = ui.interact(quarter, Id::new((path, name)), Sense::click()).on_hover_text(name);
                let fill = if corner == Some(c) {
                    theme::ACCENT
                } else if r.hovered() {
                    theme::ACCENT.gamma_multiply(0.4)
                } else {
                    theme::LINE
                };
                ui.painter().rect_filled(quarter.shrink2(vec2(6.0, 5.0)), 2, fill);
                if r.clicked() {
                    store.set_text(path, name);
                }
            }
            if same && ui.selectable_label(corner.is_none(), "Same as messages").clicked() {
                store.set_text(path, "");
            }
        });
    }

    pub fn hotkey(&mut self, path: &str, label: &str, hint: &str) {
        self.row(path, label, hint, |ui, store, state| {
            let choosing = state.hotkey.as_ref().is_some_and(|(p, ..)| p == path);
            if choosing {
                let held = if state.held.is_empty() { "Press the keys..." } else { &state.held };
                ui.label(RichText::new("Esc cancels").small().color(theme::WEAK));
                let (rect, _) = ui.allocate_exact_size(vec2(170.0, 30.0), Sense::hover());
                ui.painter().rect(rect, 6, theme::ACCENT.gamma_multiply(0.25), Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, held, FontId::proportional(14.0), theme::TEXT);
                return;
            }
            let now = store.text(path);
            let none = now.trim().is_empty();
            if ui.add_enabled(!none, egui::Button::new("Off")).on_hover_text("No hotkey").clicked() {
                store.set_text(path, "");
            }
            let text = if none { RichText::new("None").color(theme::WEAK) } else { RichText::new(now.trim()).strong() };
            let button = egui::Button::new(text).min_size(vec2(170.0, 30.0));
            if ui.add(button).on_hover_text("Click, then press the keys").clicked() {
                platform::pause_hotkeys(true);
                state.held.clear();
                state.hotkey = Some((path.into(), Instant::now(), false));
            }
        });
    }

    /// A list of programs, with the ones that are open to pick from.
    pub fn programs(&mut self, path: &str, label: &str, hint: &str) {
        self.row(path, label, hint, |ui, store, state| {
            ui.menu_button("Add program", |ui| add_program(ui, path, store, state));
        });
        let mut list = store_list(self.store, path);
        let before = list.len();
        self.ui.horizontal_wrapped(|ui| {
            if list.is_empty() {
                ui.label(RichText::new("No programs yet").small().color(theme::WEAK));
            }
            list.retain(|name| {
                let chip = egui::Button::new(format!("{name}   \u{00D7}")).corner_radius(14);
                !ui.add(chip).on_hover_text("Click to remove").clicked()
            });
        });
        if list.len() != before {
            self.store.set_list(path, &list);
        }
        self.ui.add_space(4.0);
    }
}

fn monitor_names() -> Vec<String> {
    let name = |(i, m): (usize, &monitors::Monitor)| {
        let (w, h) = (m.area.right - m.area.left, m.area.bottom - m.area.top);
        let main = if (m.area.left, m.area.top) == (0, 0) { ", main" } else { "" };
        format!("{i}: {w} x {h}{main}")
    };
    monitors::list().iter().enumerate().map(name).collect()
}

fn store_list(store: &Store, path: &str) -> Vec<String> {
    store.list(path)
}

fn add_program(ui: &mut Ui, path: &str, store: &mut Store, state: &mut State) {
    let fresh = |(at, _): &(Instant, Vec<_>)| at.elapsed() < Duration::from_secs(3);
    if !state.programs.as_ref().is_some_and(fresh) {
        state.programs = Some((Instant::now(), platform::open_programs()));
    }
    ui.set_min_width(300.0);
    let mut add = None;

    let id = Id::new(("typed", path));
    let mut typed = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        let edit = TextEdit::singleline(&mut typed).hint_text("game.exe").desired_width(200.0).margin(Margin::symmetric(8, 5));
        let r = ui.add(edit);
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Add").clicked() || enter) && !typed.trim().is_empty() {
            add = Some(typed.trim().to_string());
        }
    });
    ui.data_mut(|d| d.insert_temp(id, typed));

    ui.separator();
    ui.label(RichText::new("Open right now").small().color(theme::WEAK));
    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
        let list = state.programs.as_ref().map(|p| p.1.as_slice()).unwrap_or_default();
        if list.is_empty() {
            ui.label(RichText::new("Nothing found").small().color(theme::WEAK));
        }
        for (name, title) in list {
            let short: String = title.chars().take(34).collect();
            if ui.button(name).on_hover_text(short).clicked() {
                add = Some(name.clone());
            }
        }
    });
    if let Some(name) = add {
        let mut list = store.list(path);
        if !list.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            list.push(name);
            store.set_list(path, &list);
        }
        ui.data_mut(|d| d.remove::<String>(id));
        ui.close();
    }
}

/// True if it was flipped.
fn switch(ui: &mut Ui, on: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if r.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_responsive(r.id, *on);
    let off = if r.hovered() { Color32::from_gray(80) } else { Color32::from_gray(62) };
    let mut fill = egui::lerp(egui::Rgba::from(off)..=egui::Rgba::from(theme::ACCENT), t).into();
    if !ui.is_enabled() {
        fill = Color32::from_gray(50);
    }
    ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 8.5, Color32::WHITE);
    r.clicked()
}

/// `-quality "very good"` <-> ["-quality", "very good"]
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut word, mut quoted, mut any) = (String::new(), false, false);
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}

fn join(words: &[String]) -> String {
    let quote = |w: &String| {
        if w.is_empty() || w.contains(char::is_whitespace) { format!("\"{w}\"") } else { w.clone() }
    };
    words.iter().map(quote).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_and_join() {
        let words = split("-quality  \"very good\" -x \"\"");
        assert_eq!(words, ["-quality", "very good", "-x", ""]);
        assert_eq!(split(&join(&words)), words);
        assert!(split("  ").is_empty());
    }
}
