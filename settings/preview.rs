//! What the notifications and the FPS counter will look like, and a little
//! screen to drag them around on.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Id, Mesh, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::config::{Config, Corner, Look, Rgb, Slot};
use crate::store::Store;
use crate::theme;
use crate::widgets::CORNERS;

fn color(Rgb(r, g, b): Rgb, opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (opacity.clamp(0.0, 1.0) * 255.0) as u8)
}

/// Something bright and dark behind it, like a game.
fn scenery(ui: &Ui, rect: Rect) {
    let mut mesh = Mesh::default();
    for (at, c) in [
        (rect.left_top(), Color32::from_rgb(70, 110, 170)),
        (rect.right_top(), Color32::from_rgb(235, 170, 120)),
        (rect.right_bottom(), Color32::from_rgb(50, 70, 50)),
        (rect.left_bottom(), Color32::from_rgb(24, 30, 40)),
    ] {
        mesh.colored_vertex(at, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
    ui.painter().rect_stroke(rect, 0, Stroke::new(1.0, theme::LINE), StrokeKind::Inside);
}

/// One panel the way Yank draws it.
fn panel(ui: &Ui, at: Pos2, text: &str, look: &Look, text_color: Rgb, background: Option<(Rgb, f32)>) -> Vec2 {
    let ink = color(text_color, look.opacity);
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(look.size as f32), ink);
    let pad = vec2(look.padding.x as f32, look.padding.y as f32);
    let size = galley.size() + pad * 2.0;
    let own = look.background.then_some((look.background_color, look.background_opacity));
    match background.or(own) {
        Some((c, o)) => {
            ui.painter().rect_filled(Rect::from_min_size(at, size), look.radius as f32, color(c, o * look.opacity));
        }
        None => {
            ui.painter().galley_with_override_text_color(
                at + pad + vec2(1.0, 1.0),
                galley.clone(),
                Color32::from_black_alpha(190),
            );
        }
    }
    ui.painter().galley(at + pad, galley, ink);
    size
}

pub fn notifications(ui: &mut Ui, cfg: &Config) {
    let (Ok(full), Ok(minimal)) = (cfg.notification.full_look(), cfg.notification.minimal_look()) else { return };
    let height = (full.size * 3 + full.padding.y * 2 + 24).max(minimal.size * 2 + minimal.padding.y * 2 + 24) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    scenery(ui, rect);
    let ui = &ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let mut clipped = ui.painter().clone();
    clipped.set_clip_rect(rect);
    let seconds = cfg.recording.buffer_seconds;
    let text = format!("Clip saved ({seconds} s)\nYank_2026-12-24_18-00-00.mp4");
    let at = rect.min + vec2(12.0, 12.0);
    let size = panel(ui, at, &text, &full, full.color, None);
    panel(ui, at + vec2(size.x + 24.0, 0.0), "Clip saved", &minimal, minimal.color, None);
}

pub fn counter(ui: &mut Ui, cfg: &Config) {
    let Ok(look) = cfg.fps.look() else { return };
    let height = (look.size as f32 * 1.4 + look.padding.y as f32 * 2.0 + 24.0).max(56.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    scenery(ui, rect);
    let text = cfg.fps.text(144, 6.9);
    let mut at = rect.min + vec2(12.0, 12.0);
    let mut each = |text: &str, c: Rgb, bg| at.x += panel(ui, at, text, &look, c, bg).x + 28.0;
    each(&text, look.color, None);
    if let Ok(Some(c)) = cfg.fps.not_recording() {
        each(&text, c, None);
    }
    if cfg.notification.style == "flash" {
        if let Ok(f) = cfg.notification.flash.look(false) {
            each(&text, f.text, Some((f.color, 1.0)));
        }
    }
}

/// A small screen with everything Yank shows in its corner. Drag one to
/// another corner.
pub fn screen(ui: &mut Ui, store: &mut Store, cfg: &Config) {
    let width = ui.available_width().min(460.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::hover());
    scenery(ui, rect);

    let n = &cfg.notification;
    let mut things = vec![
        ("FPS counter", "fps.position", cfg.fps.corner(), vec2(92.0, 24.0)),
        ("Messages", "notification.position", n.corner(Slot::Message), vec2(110.0, 30.0)),
        ("Clip saved", "notification.clip_position", n.corner(Slot::Clip), vec2(110.0, 30.0)),
    ];
    things.push(if cfg.screenshots.preview {
        ("Screenshot preview", "notification.preview_position", n.corner(Slot::Preview), vec2(134.0, 62.0))
    } else {
        ("Screenshot saved", "notification.screenshot_position", n.corner(Slot::Screenshot), vec2(134.0, 30.0))
    });

    let dragged = things.iter().any(|(_, path, ..)| ui.ctx().is_being_dragged(Id::new(("screen", *path))));
    if dragged {
        if let Some(p) = ui.ctx().pointer_latest_pos() {
            let quarter = quarter(rect, nearest(rect, p));
            ui.painter().rect_filled(quarter, 0, theme::ACCENT.gamma_multiply(0.35));
        }
    }

    let mut used = [0.0f32; 4];
    for (name, path, corner, size) in things {
        let slot = CORNERS.iter().position(|(c, _)| *c == corner).unwrap_or(0);
        let margin = 8.0;
        let x = if corner.left() { rect.left() + margin } else { rect.right() - margin - size.x };
        let y = if corner.top() {
            rect.top() + margin + used[slot]
        } else {
            rect.bottom() - margin - used[slot] - size.y
        };
        used[slot] += size.y + 5.0;
        let mut at = Rect::from_min_size(pos2(x, y), size);
        let r = ui.interact(at, Id::new(("screen", path)), Sense::drag());
        if r.dragged() {
            if let (Some(p), Some(from)) = (r.interact_pointer_pos(), ui.input(|i| i.pointer.press_origin())) {
                at = at.translate(p - from);
            }
        }
        if r.drag_stopped() {
            if let Some(p) = r.interact_pointer_pos() {
                let to = nearest(rect, p);
                let name = CORNERS.iter().find(|(c, _)| *c == to).map_or("top left", |(_, n)| n);
                store.set_text(path, name);
            }
        }
        let edge = if r.hovered() || r.dragged() { theme::ACCENT } else { Color32::from_white_alpha(60) };
        ui.painter().rect(at, 5, Color32::from_black_alpha(215), Stroke::new(1.5, edge), StrokeKind::Inside);
        ui.painter().text(at.center(), Align2::CENTER_CENTER, name, FontId::proportional(12.5), theme::TEXT);
        r.on_hover_cursor(egui::CursorIcon::Grab);
    }
}

fn nearest(rect: Rect, p: Pos2) -> Corner {
    let (left, top) = (p.x < rect.center().x, p.y < rect.center().y);
    match (top, left) {
        (true, true) => Corner::TopLeft,
        (true, false) => Corner::TopRight,
        (false, true) => Corner::BottomLeft,
        (false, false) => Corner::BottomRight,
    }
}

fn quarter(rect: Rect, corner: Corner) -> Rect {
    let x = if corner.left() { rect.left() } else { rect.center().x };
    let y = if corner.top() { rect.top() } else { rect.center().y };
    Rect::from_min_size(pos2(x, y), rect.size() / 2.0)
}
