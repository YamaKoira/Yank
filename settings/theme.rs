//! Colours and fonts: dark, with the violet of Yank's lens.

use std::sync::Arc;

use eframe::egui::{
    self, vec2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke,
    TextStyle, Visuals,
};

pub const ACCENT: Color32 = Color32::from_rgb(168, 112, 255);
pub const BACKGROUND: Color32 = Color32::from_rgb(20, 20, 25);
pub const SIDE: Color32 = Color32::from_rgb(26, 26, 32);
pub const CARD: Color32 = Color32::from_rgb(31, 31, 38);
pub const LINE: Color32 = Color32::from_rgb(48, 48, 58);
pub const TEXT: Color32 = Color32::from_rgb(232, 232, 238);
pub const WEAK: Color32 = Color32::from_rgb(158, 158, 172);
pub const BAD: Color32 = Color32::from_rgb(255, 120, 120);
pub const WARN: Color32 = Color32::from_rgb(255, 190, 90);
pub const GOOD: Color32 = Color32::from_rgb(110, 220, 140);

pub fn apply(ctx: &egui::Context, font: Option<Vec<u8>>) {
    if let Some(font) = font {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("system".into(), Arc::new(FontData::from_owned(font)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "system".into());
        ctx.set_fonts(fonts);
    }
    ctx.set_theme(egui::Theme::Dark);
    let mut v = Visuals::dark();
    v.panel_fill = BACKGROUND;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0, LINE);
    v.extreme_bg_color = Color32::from_rgb(16, 16, 20);
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    for (state, fill, edge) in [
        (&mut w.inactive, Color32::from_rgb(44, 44, 54), LINE),
        (&mut w.hovered, Color32::from_rgb(56, 54, 70), ACCENT.gamma_multiply(0.6)),
        (&mut w.active, Color32::from_rgb(68, 62, 90), ACCENT),
        (&mut w.open, Color32::from_rgb(50, 48, 62), ACCENT.gamma_multiply(0.6)),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, edge);
        state.corner_radius = CornerRadius::same(6);
        state.expansion = 0.0;
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 28.0;
        s.text_styles = [
            (TextStyle::Heading, FontId::proportional(22.0)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.5)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into_iter()
        .collect();
    });
}
