//! Low-cost optical treatment of the player's own procedural backdrop.
//! No video/desktop sampling, extra textures, readback or post-processing passes.
use super::theme;
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, Shape, Vec2};

#[derive(Clone, Copy, Default)]
pub struct Settings {
    pub opaque: bool,
    pub reduced_motion: bool,
}

pub fn panel<R>(
    ui: &mut egui::Ui,
    settings: Settings,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let backdrop = ui.ctx().screen_rect();
    let painter = ui.painter().clone();
    let slot = painter.add(Shape::Noop);
    let response = egui::Frame::new().inner_margin(12).show(ui, |ui| {
        ui.set_min_size(ui.available_size().max(Vec2::ZERO));
        content(ui)
    });
    let rect = response.response.rect;
    if !rect.is_positive() {
        return response;
    }
    if settings.opaque {
        painter.set(slot, Shape::rect_filled(rect, 16., theme::SURFACE));
    } else {
        painter.set(slot, Shape::mesh(glass_mesh(rect, backdrop)));
    }
    response
}

// The same continuous light field is sampled by each pane. A rounded rim
// displaces the sample position by at most 3 points, never the text or video.
fn light(p: Pos2, screen: Rect, tint: f32, highlight: f32) -> Color32 {
    let x = (p.x - screen.left()) / screen.width().max(1.);
    let y = (p.y - screen.top()) / screen.height().max(1.);
    let warm = (-3.5 * ((x - 0.18).powi(2) + (y + 0.08).powi(2))).exp();
    let cool = (-4. * ((x - 0.93).powi(2) + (y - 0.82).powi(2))).exp();
    let channel = |base: f32, w: f32, c: f32, edge: f32| {
        (base + w * warm + c * cool + tint + edge * highlight)
            .clamp(0., 255.) as u8
    };
    Color32::from_rgb(
        channel(26., 20., 4., 75.),
        channel(29., 11., 12., 65.),
        channel(36., 4., 24., 58.),
    )
}

fn glass_mesh(rect: Rect, screen: Rect) -> Mesh {
    const STEPS: usize = 8;
    const POINTS: usize = 4 * (STEPS + 1);
    let mut mesh = Mesh::default();
    let radius = 16_f32.min(rect.width().min(rect.height()) * 0.5);
    let band = 8_f32.min(radius * 0.5);
    let rings = [(0., 0.85, 3.), (band.min(1.), 0.15, 2.5), (band, 0., 0.)];
    for (inset, edge, shift) in rings {
        for corner in 0..4 {
            let center = match corner {
                0 => rect.right_top() + egui::vec2(-radius, radius),
                1 => rect.right_bottom() + egui::vec2(-radius, -radius),
                2 => rect.left_bottom() + egui::vec2(radius, -radius),
                _ => rect.left_top() + egui::vec2(radius, radius),
            };
            for step in 0..=STEPS {
                let angle = (-1. + corner as f32 + step as f32 / STEPS as f32)
                    * std::f32::consts::FRAC_PI_2;
                let normal = egui::vec2(angle.cos(), angle.sin());
                let p = center + normal * (radius - inset);
                // Gold from the upper-left; blue from the lower-right.
                let rim = edge * (0.32 + 0.68 * (-normal.x - normal.y).abs() * 0.5);
                mesh.colored_vertex(p, light(p + normal * shift, screen, 6., rim));
            }
        }
    }
    for ring in 0..2 {
        for i in 0..POINTS {
            let a = (ring * POINTS + i) as u32;
            let b = (ring * POINTS + (i + 1) % POINTS) as u32;
            let c = a + POINTS as u32;
            let d = b + POINTS as u32;
            mesh.add_triangle(a, b, d);
            mesh.add_triangle(a, d, c);
        }
    }
    let center = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.center(), light(rect.center(), screen, 6., 0.));
    for i in 0..POINTS {
        mesh.add_triangle(center, (2 * POINTS + i) as u32,
            (2 * POINTS + (i + 1) % POINTS) as u32);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_mesh_for_small_and_large_panels() {
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1440., 900.));
        for size in [egui::vec2(6., 6.), egui::vec2(320., 800.)] {
            let rect = Rect::from_min_size(Pos2::new(10., 10.), size);
            let mesh = glass_mesh(rect, screen);
            assert_eq!(mesh.vertices.len(), 109);
            assert!(mesh.indices.iter().all(|i| (*i as usize) < mesh.vertices.len()));
            assert!(mesh.vertices.iter().all(|v| rect.expand(0.01).contains(v.pos)));
        }
    }
}
