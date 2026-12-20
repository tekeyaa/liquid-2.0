use super::theme;
use eframe::egui::{self, Color32, Stroke, Vec2};

pub fn transport(
    ui: &mut egui::Ui,
    glyph: &str,
    tooltip: &str,
    enabled: bool,
    primary: bool,
    selected: bool,
) -> egui::Response {
    let size = if primary { 52. } else { 40. };
    let response = ui.scope(|ui| {
        if primary {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.weak_bg_fill = Color32::from_rgb(79, 68, 56);
            widgets.hovered.weak_bg_fill = Color32::from_rgb(98, 79, 56);
            widgets.inactive.bg_stroke = Stroke::new(1., theme::ACCENT);
        }
        let button = egui::Button::new("")
            .min_size(Vec2::splat(size))
            .corner_radius(if primary { 26 } else { 12 })
            .selected(selected);
        ui.add_enabled(enabled, button)
    }).inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, tooltip));
    let color = if !enabled {
        Color32::from_rgb(124, 132, 146)
    } else if primary || selected {
        theme::GOLD
    } else {
        theme::TEXT
    };
    let painter = ui.painter();
    let center = response.rect.center();
    let scale = if primary { 1.25 } else { 1. };
    let p = |x: f32, y: f32| center + egui::vec2(x, y) * scale;
    let stroke = Stroke::new(1.7, color);
    let line = |x: f32, y: f32, a: f32, b: f32| {
        painter.line_segment([p(x, y), p(a, b)], stroke);
    };
    let polygon = |points: Vec<egui::Pos2>| {
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    match glyph {
        "▶" => polygon(vec![p(-5., -8.), p(8., 0.), p(-5., 8.)]),
        "Ⅱ" => {
            line(-3., -7., -3., 7.);
            line(3., -7., 3., 7.);
        }
        "■" => {
            painter.rect_filled(egui::Rect::from_two_pos(p(-6., -6.), p(6., 6.)), 1., color);
        }
        "◀◀" | "▶▶" => {
            let dir = if glyph == "◀◀" { -1. } else { 1. };
            polygon(vec![p(-6. * dir, -7.), p(4. * dir, 0.), p(-6. * dir, 7.)]);
            line(7. * dir, -7., 7. * dir, 7.);
        }
        "♪" | "×" => {
            polygon(vec![p(-9., -3.), p(-5., -3.), p(0., -7.), p(0., 7.), p(-5., 3.), p(-9., 3.)]);
            if glyph == "×" {
                line(4., -3., 9., 3.);
                line(4., 3., 9., -3.);
            } else {
                line(4., -4., 7., 0.);
                line(7., 0., 4., 4.);
            }
        }
        "↻" => {
            line(-7., -4., 7., -4.);
            line(7., -4., 4., -7.);
            line(7., -4., 4., -1.);
            line(7., 4., -7., 4.);
            line(-7., 4., -4., 7.);
            line(-7., 4., -4., 1.);
        }
        "⛶" => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    line(x * 3., y * 8., x * 8., y * 8.);
                    line(x * 8., y * 8., x * 8., y * 3.);
                }
            }
        }
        _ => {}
    }
    response.on_hover_text(tooltip)
}
