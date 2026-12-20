use eframe::egui::{self, Color32, CornerRadius, Stroke};
pub const BACKGROUND: Color32 = Color32::from_rgb(26, 29, 36);
pub const SURFACE: Color32 = Color32::from_rgb(37, 42, 53);
pub const TEXT: Color32 = Color32::from_rgb(245, 247, 250);
pub const MUTED: Color32 = Color32::from_rgb(184, 191, 202);
pub const GOLD: Color32 = Color32::from_rgb(251, 228, 197);
pub const ACCENT: Color32 = Color32::from_rgb(255, 200, 122);
pub const DANGER: Color32 = Color32::from_rgb(255, 133, 133);
pub const BORDER: Color32 = Color32::from_rgb(79, 82, 91);

pub fn install(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = Color32::from_rgb(13, 15, 20);
    visuals.selection.bg_fill = Color32::from_rgb(79, 74, 69);
    visuals.selection.stroke = Stroke::new(1.0, GOLD);
    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1., BORDER);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(67, 63, 63);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1., GOLD);
    visuals.widgets.active.bg_fill = Color32::from_rgb(84, 76, 65);
    visuals.widgets.active.bg_stroke = Stroke::new(2., ACCENT);
    for widget in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active] {
        widget.corner_radius = CornerRadius::same(8);
    }
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8., 8.);
    style.spacing.interact_size = egui::vec2(32., 32.);
    style.animation_time = 0.12;
    ctx.set_style(style);
}
pub fn panel() -> egui::Frame {
    egui::Frame::new().fill(SURFACE).stroke(Stroke::new(1., BORDER))
        .corner_radius(16).inner_margin(12)
}
