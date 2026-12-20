use crate::{address, browser::Tab};
use egui::{Color32, CornerRadius, FontId, RichText, Stroke, Vec2};
use euclid::{Point2D, Rect, Scale, Size2D};
use servo::{LoadStatus, RenderingContext};
use std::sync::Arc;
use winit::dpi::PhysicalSize;

pub(crate) enum Command {
    Navigate,
    Back,
    Forward,
    Reload,
    New,
    Select(usize),
    Close(usize),
}

#[derive(Default)]
pub(crate) struct Chrome {
    pub address: String,
    pub editing: bool,
    pub error: String,
    pub tabs_open: bool,
    pub viewport: Option<egui::Rect>,
}

const INK: Color32 = Color32::from_rgb(28, 44, 49);
const BASE: Color32 = Color32::from_rgb(239, 246, 245);
const EDGE: Color32 = Color32::from_rgb(202, 220, 219);
const MINT: Color32 = Color32::from_rgb(211, 235, 230);

pub(crate) fn style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::light());
    ctx.style_mut(|s| {
        s.spacing.interact_size = Vec2::new(44.0, 44.0);
        s.spacing.item_spacing = Vec2::new(6.0, 6.0);
        s.visuals.override_text_color = Some(INK);
        s.visuals.panel_fill = BASE;
        s.visuals.window_fill = BASE;
        s.visuals.widgets.inactive.bg_fill = Color32::from_white_alpha(230);
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, EDGE);
        s.visuals.widgets.hovered.bg_fill = MINT;
        s.visuals.widgets.active.bg_fill = MINT;
        s.visuals.widgets.inactive.corner_radius = CornerRadius::same(18);
        s.visuals.widgets.hovered.corner_radius = CornerRadius::same(18);
        s.visuals.widgets.active.corner_radius = CornerRadius::same(18);
    });
}

fn surface() -> egui::Frame {
    egui::Frame::default()
        .fill(BASE)
        .inner_margin(egui::Margin::symmetric(10, 7))
}

fn action(ui: &mut egui::Ui, glyph: &str, description: &str, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(glyph).size(20.0))
        .min_size(Vec2::new(44.0, 44.0)))
        .on_hover_text(description).clicked()
}

impl Chrome {
    pub fn draw(&mut self, root: &mut egui::Ui, tabs: &[Tab], selected: usize, max_tabs: usize) -> Vec<Command> {
        let mut commands = Vec::new();
        let tab = &tabs[selected];
        let loading = matches!(tab.view.load_status(), LoadStatus::Started | LoadStatus::HeadParsed);
        self.viewport = None;

        egui::Panel::top("address").resizable(false).show_separator_line(false)
            .frame(surface()).show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 52.0).max(64.0);
                    let edit = ui.add_sized([width, 44.0], egui::TextEdit::singleline(&mut self.address)
                        .hint_text("Search or enter address").font(FontId::proportional(16.0)));
                    self.editing = edit.has_focus();
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if action(ui, "→", "Open address", true) || enter {
                        edit.surrender_focus();
                        commands.push(Command::Navigate);
                    }
                });
                if !self.error.is_empty() {
                    ui.colored_label(Color32::from_rgb(155, 44, 44), &self.error);
                }
                if loading {
                    ui.horizontal(|ui| { ui.spinner(); ui.label("Loading…"); });
                }
            });
        egui::Panel::bottom("navigation").resizable(false).show_separator_line(false)
            .frame(surface()).show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    if action(ui, "‹", "Back", tab.view.can_go_back()) { commands.push(Command::Back); }
                    if action(ui, "›", "Forward", tab.view.can_go_forward()) { commands.push(Command::Forward); }
                    if action(ui, "↻", "Reload", true) { commands.push(Command::Reload); }
                    if action(ui, "+", "New tab", tabs.len() < max_tabs) { commands.push(Command::New); }
                    if action(ui, &tabs.len().to_string(), "Tabs", true) {
                        self.tabs_open = true;
                        #[cfg(feature = "smoke-test")]
                        log::info!("SMOKE_TAB_OVERLAY_OPEN");
                    }
                });
            });
        let rect = root.available_rect_before_wrap();
        if rect.is_positive() {
            if tab.crashed {
                egui::CentralPanel::default().show_inside(root, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(36.0);
                        ui.heading("Page unavailable");
                        ui.label("The web engine closed this page.");
                        if ui.button("Reload page").clicked() { commands.push(Command::Reload); }
                    });
                });
            } else if tab.url.as_str() == address::HOME && !loading {
                egui::CentralPanel::default().show_inside(root, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space((rect.height() * 0.26).max(20.0));
                        let (symbol, _) = ui.allocate_exact_size(Vec2::splat(72.0), egui::Sense::hover());
                        let p = ui.painter();
                        p.circle_filled(symbol.center(), 33.0, MINT);
                        p.circle_stroke(symbol.center(), 33.0, Stroke::new(1.5, Color32::WHITE));
                        p.circle_filled(symbol.center() - Vec2::new(9.0, 10.0), 8.0, Color32::from_white_alpha(200));
                        ui.add_space(14.0);
                        ui.label(RichText::new("Luminary").size(30.0).strong());
                        ui.label("Enter an address to start browsing");
                    });
                });
            } else {
                let ppp = root.ctx().pixels_per_point();
                self.viewport = Some(egui::Rect::from_min_max(rect.min * ppp, rect.max * ppp));
                let size = PhysicalSize::new((rect.width() * ppp).round().max(1.0) as u32,
                    (rect.height() * ppp).round().max(1.0) as u32);
                tab.view.set_hidpi_scale_factor(Scale::new(ppp));
                if tab.context.size() != size { tab.view.resize(size); }
                root.painter().rect_filled(rect, 0.0, Color32::WHITE);
                if tab.ready {
                    tab.view.paint();
                    if let Some(blit) = tab.context.render_to_parent_callback() {
                        let callback = egui_glow::CallbackFn::new(move |info, painter| {
                            let vp = info.viewport_in_pixels();
                            blit(painter.gl(), Rect::new(Point2D::new(vp.left_px, vp.from_bottom_px),
                                Size2D::new(vp.width_px, vp.height_px)));
                        });
                        root.painter().add(egui::PaintCallback { rect, callback: Arc::new(callback) });
                    }
                }
            }
        }
        if self.tabs_open {
            let width = (root.ctx().content_rect().width() - 36.0).clamp(180.0, 440.0);
            let response = egui::Modal::new(egui::Id::new("mobile-tabs"))
                .backdrop_color(Color32::from_black_alpha(85))
                .frame(egui::Frame::default().fill(BASE).stroke(Stroke::new(1.0, Color32::WHITE))
                    .corner_radius(24).inner_margin(14))
                .show(root.ctx(), |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.heading("Tabs");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Done").clicked() { self.tabs_open = false; }
                        });
                    });
                    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        for (i, tab) in tabs.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let label = if i == selected { format!("• {}", tab.label()) } else { tab.label() };
                                if ui.add_sized([ui.available_width() - 52.0, 48.0], egui::Button::new(label)).clicked() {
                                    commands.push(Command::Select(i));
                                    self.tabs_open = false;
                                }
                                if action(ui, "×", "Close tab", true) { commands.push(Command::Close(i)); }
                            });
                        }
                    });
                    if ui.add_enabled(tabs.len() < max_tabs, egui::Button::new("New tab").min_size(Vec2::new(width, 44.0))).clicked() {
                        commands.push(Command::New);
                        self.tabs_open = false;
                    }
                });
            if response.should_close() { self.tabs_open = false; }
        }
        commands
    }
}
