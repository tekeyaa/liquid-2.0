use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke,
    Ui, Vec2,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub surface: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub gold: Color32,
    pub blue: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub border: Color32,
    pub dark: bool,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        let c = Color32::from_rgb;
        if dark {
            Self {
                background: c(26, 29, 36),
                surface: c(39, 43, 53),
                text: c(245, 247, 250),
                muted: c(184, 191, 202),
                gold: c(255, 213, 160),
                blue: c(168, 198, 255),
                success: c(169, 217, 139),
                danger: c(255, 133, 133),
                border: c(88, 90, 101),
                dark,
            }
        } else {
            Self {
                background: c(236, 238, 242),
                surface: c(248, 249, 251),
                text: c(32, 36, 44),
                muted: c(83, 92, 105),
                gold: c(128, 81, 28),
                blue: c(36, 84, 154),
                success: c(50, 107, 40),
                danger: c(165, 34, 34),
                border: c(190, 195, 205),
                dark,
            }
        }
    }
}

pub fn card<R>(ui: &mut Ui, p: Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(18))
        .inner_margin(egui::Margin::same(16))
        .show(ui, add)
        .inner
}

pub fn label(ui: &mut Ui, text: impl Into<String>, size: f32, color: Color32) {
    ui.label(egui::RichText::new(text.into()).size(size).color(color));
}

pub fn heading(ui: &mut Ui, text: &str, p: Palette) {
    ui.label(egui::RichText::new(text).size(20.0).strong().color(p.text));
}

pub fn nav(
    ui: &mut Ui,
    title: &str,
    glyph: &str,
    selected: bool,
    p: Palette,
    compact: bool,
) -> Response {
    let text = if compact {
        glyph.to_owned()
    } else {
        format!("{glyph}     {title}")
    };
    let fill = if selected {
        if p.dark {
            Color32::from_rgb(77, 72, 76)
        } else {
            Color32::from_rgb(234, 224, 211)
        }
    } else {
        Color32::TRANSPARENT
    };
    ui.add_sized(
        [ui.available_width(), 48.0],
        egui::Button::new(egui::RichText::new(text).size(16.0).color(p.text))
            .fill(fill)
            .stroke(if selected {
                Stroke::new(1.0_f32, p.gold)
            } else {
                Stroke::NONE
            })
            .corner_radius(12.0),
    )
    .on_hover_text(title)
}

pub fn power(ui: &mut Ui, active: bool, p: Palette, enabled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(88.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let center = rect.center();
    let painter = ui.painter();
    let tone = if active { p.success } else { p.gold };
    for radius in (36..=44).rev() {
        painter.circle_filled(
            center,
            radius as f32,
            tone.gamma_multiply(if response.hovered() { 0.13 } else { 0.08 }),
        );
    }
    painter.circle_filled(center, 35.0, p.surface);
    painter.circle_stroke(center, 35.0, Stroke::new(2.0_f32, tone));
    let points: Vec<Pos2> = (0..=32)
        .map(|i| {
            let angle = -0.75 * std::f32::consts::PI + i as f32 / 32.0 * 1.5 * std::f32::consts::PI;
            center + Vec2::new(angle.sin() * 18.0, angle.cos() * 18.0)
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(3.0_f32, p.text)));
    painter.line_segment(
        [
            center + Vec2::new(0.0, -23.0),
            center + Vec2::new(0.0, -4.0),
        ],
        Stroke::new(3.0_f32, p.text),
    );
    response
}

pub fn hero(ui: &mut Ui, p: Palette, logo: &egui::TextureHandle) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 126.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 18.0, p.surface);
    painter.rect_stroke(
        rect,
        18.0,
        Stroke::new(1.0_f32, p.border),
        egui::StrokeKind::Inside,
    );
    // Decorative colored light ribbons are painted inside the hero only,
    // never sampling the desktop or web content.
    let start = rect.right() - rect.width() * 0.43;
    for (offset, color) in [(0.0, p.gold), (24.0, p.blue)] {
        let mut mesh = Mesh::default();
        for i in 0..=40 {
            let t = i as f32 / 40.0;
            let x = start + t * (rect.right() - start);
            let y = rect.bottom() - 15.0 - 81.0 * (t * 2.4 - 0.5).sin().max(-0.2) + offset;
            let index = mesh.vertices.len() as u32;
            mesh.colored_vertex(Pos2::new(x, y - 19.0), Color32::TRANSPARENT);
            mesh.colored_vertex(Pos2::new(x, y), color.gamma_multiply(0.45));
            mesh.colored_vertex(Pos2::new(x, y + 22.0), Color32::TRANSPARENT);
            if i > 0 {
                for j in 0..2 {
                    mesh.add_triangle(index - 3 + j, index + j, index + j + 1);
                    mesh.add_triangle(index - 3 + j, index + j + 1, index - 2 + j);
                }
            }
        }
        painter.add(Shape::mesh(mesh));
    }
    let icon = Rect::from_min_size(rect.left_top() + Vec2::new(17.0, 29.0), Vec2::splat(64.0));
    painter.image(
        logo.id(),
        icon,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
    let x = icon.right() + 14.0;
    let size = if rect.width() < 430.0 { 24.0 } else { 32.0 };
    painter.text(
        Pos2::new(x, rect.top() + 32.0),
        Align2::LEFT_TOP,
        "Luminary Zapret",
        FontId::proportional(size),
        p.text,
    );
    painter.text(
        Pos2::new(x, rect.top() + 77.0),
        Align2::LEFT_TOP,
        "Диагностика сетевых ограничений",
        FontId::proportional(14.0),
        p.muted,
    );
}
