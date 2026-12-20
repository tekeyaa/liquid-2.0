use std::sync::Arc;
use egui::{self, Color32, RichText};
use egui_glow::CallbackFn;
use euclid::{Point2D, Rect, Size2D, Scale};
use servo::{LoadStatus, RenderingContext};
use winit::dpi::PhysicalSize;
use crate::{address::HOME, engine::Tab, profile::Profile};

const ACCENT: Color32 = Color32::from_rgb(89, 217, 189);
const BACKGROUND: Color32 = Color32::from_rgb(19, 24, 30);
const PANEL: Color32 = Color32::from_rgb(25, 32, 39);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shelf { History, Bookmarks }

pub enum Command {
    NewTab, Close(usize), Select(usize), Go(String), Back, Forward, Reload,
    Bookmark, Home, ClearHistory, RemoveBookmark(String), Shelf(Shelf), RestartToUpdate,
}

pub struct Chrome {
    pub address: String,
    pub edited: bool,
    pub focus_address: bool,
    pub shelf: Option<Shelf>,
    pub viewport: Option<egui::Rect>,
    pub home_query: String,
}

impl Default for Chrome {
    fn default() -> Self {
        Self { address: String::new(), edited: false, focus_address: true,
            shelf: None, viewport: None, home_query: String::new() }
    }
}

pub fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = BACKGROUND;
    visuals.extreme_bg_color = BACKGROUND;
    visuals.selection.bg_fill = Color32::from_rgb(25, 93, 82);
    visuals.selection.stroke.color = ACCENT;
    ctx.set_visuals(visuals);
}

fn tab_caption(tab: &Tab) -> String {
    let label = tab.label();
    if label.chars().count() > 25 {
        format!("{}…", label.chars().take(24).collect::<String>())
    } else { label }
}

impl Chrome {
    pub fn sync_address(&mut self, tab: &Tab) {
        if !self.edited {
            self.address = if tab.url.as_str() == HOME { String::new() } else { tab.url.to_string() };
        }
    }

    pub fn draw(
        &mut self, root: &mut egui::Ui, tabs: &[Tab], selected: usize,
        profile: &Profile, notice: &str, updates: &crate::update::State,
    ) -> Vec<Command> {
        let mut commands = Vec::new();
        let current = &tabs[selected];
        let bookmarked = profile.is_bookmarked(&current.url);
        let loading = matches!(current.view.load_status(), LoadStatus::Started | LoadStatus::HeadParsed);

        egui::Panel::top("liquid_chrome")
            .resizable(false)
            .frame(egui::Frame::default().fill(PANEL).inner_margin(8.0))
            .show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("liquid").color(ACCENT).size(22.0).strong());
                    ui.separator();
                    if ui.button("+").on_hover_text("New tab · Ctrl+T").clicked() { commands.push(Command::NewTab); }
                    egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, tab) in tabs.iter().enumerate() {
                                if ui.selectable_label(i == selected, tab_caption(tab)).clicked() {
                                    commands.push(Command::Select(i));
                                }
                                if ui.small_button("×").on_hover_text("Close tab").clicked() {
                                    commands.push(Command::Close(i));
                                }
                                ui.separator();
                            }
                        });
                    });
                });
                ui.add_space(7.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(current.view.can_go_back(), egui::Button::new("←")).on_hover_text("Back · Alt+Left").clicked() { commands.push(Command::Back); }
                    if ui.add_enabled(current.view.can_go_forward(), egui::Button::new("→")).on_hover_text("Forward · Alt+Right").clicked() { commands.push(Command::Forward); }
                    if ui.button("↻").on_hover_text("Reload · Ctrl+R").clicked() { commands.push(Command::Reload); }
                    if ui.button("⌂").on_hover_text("New tab page").clicked() { commands.push(Command::Home); }
                    let width = (ui.available_width() - 230.0).max(68.0);
                    let editor = ui.add_sized([width, 33.0], egui::TextEdit::singleline(&mut self.address)
                        .id(egui::Id::new("address")).hint_text("Search or enter an address"));
                    if self.focus_address {
                        editor.request_focus();
                        self.focus_address = false;
                    }
                    if editor.changed() { self.edited = true; }
                    if editor.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        commands.push(Command::Go(self.address.clone()));
                        self.edited = false;
                    }
                    if ui.button("Go").clicked() {
                        commands.push(Command::Go(self.address.clone()));
                        editor.surrender_focus();
                    }
                    if ui.button(if bookmarked { "★" } else { "☆" }).on_hover_text("Toggle bookmark").clicked() { commands.push(Command::Bookmark); }
                    if ui.selectable_label(self.shelf == Some(Shelf::Bookmarks), "Bookmarks").clicked() { commands.push(Command::Shelf(Shelf::Bookmarks)); }
                    if ui.selectable_label(self.shelf == Some(Shelf::History), "History").clicked() { commands.push(Command::Shelf(Shelf::History)); }
                });
            });
        egui::Panel::bottom("liquid_status")
            .resizable(false)
            .frame(egui::Frame::default().fill(PANEL).inner_margin(5.0))
            .show_inside(root, |ui| {
                ui.horizontal(|ui| {
                    let status = if !notice.is_empty() { notice.to_owned() }
                        else if let Some(crash) = &current.crash { format!("Page crashed: {crash}") }
                        else if loading && current.url.as_str() != HOME { "Loading…".to_owned() }
                        else { current.view.status_text().unwrap_or_else(|| "Ready".into()) };
                    ui.label(RichText::new(status).small().color(Color32::LIGHT_GRAY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if updates.ready.is_some() && ui.button("Restart to update").on_hover_text("Install the downloaded update and reopen liquid. Current tabs will close.").clicked() {
                            commands.push(Command::RestartToUpdate);
                        }
                        ui.label(RichText::new(&updates.label).small().color(ACCENT));
                    });
                });
            });
        if let Some(shelf) = self.shelf {
            egui::Panel::left("shelf").default_size(275.0).min_size(180.0).max_size(350.0)
                .frame(egui::Frame::default().fill(BACKGROUND).inner_margin(12.0))
                .show_inside(root, |ui| {
                    let name = match shelf { Shelf::History => "History", Shelf::Bookmarks => "Bookmarks" };
                    ui.heading(name);
                    if shelf == Shelf::History && !profile.history.is_empty() && ui.button("Clear history").clicked() {
                        commands.push(Command::ClearHistory);
                    }
                    ui.separator();
                    let sites = match shelf { Shelf::History => &profile.history, Shelf::Bookmarks => &profile.bookmarks };
                    if sites.is_empty() { ui.weak("Nothing saved yet."); }
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for site in sites {
                            ui.horizontal(|ui| {
                                let label = if site.title.is_empty() { &site.url } else { &site.title };
                                let caption = label.chars().take(35).collect::<String>();
                                if ui.link(caption).on_hover_text(&site.url).clicked() {
                                    commands.push(Command::Go(site.url.clone()));
                                }
                                if shelf == Shelf::Bookmarks && ui.small_button("×").clicked() {
                                    commands.push(Command::RemoveBookmark(site.url.clone()));
                                }
                            });
                            ui.weak(site.url.chars().take(42).collect::<String>());
                            ui.separator();
                        }
                    });
                });
        }

        let rect = root.available_rect_before_wrap();
        self.viewport = None;

        if current.url.as_str() == HOME {
            // New tab is native egui, not an internal HTML page.
            egui::CentralPanel::default().frame(egui::Frame::default().fill(BACKGROUND))
                .show_inside(root, |ui| {
                    ui.add_space((ui.available_height() * 0.28).max(16.0));
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("liquid").size(74.0).color(ACCENT).strong());
                        ui.add_space(16.0);
                        let width = (ui.available_width() * 0.74).clamp(100.0, 620.0);
                        let search = ui.add_sized([width, 38.0], egui::TextEdit::singleline(&mut self.home_query)
                            .hint_text("Search the web"));
                        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            commands.push(Command::Go(std::mem::take(&mut self.home_query)));
                        }
                        if ui.button("Search").clicked() {
                            commands.push(Command::Go(std::mem::take(&mut self.home_query)));
                        }
                    });
                });
        } else if current.crash.is_some() {
            egui::CentralPanel::default().show_inside(root, |ui| {
                ui.vertical_centered(|ui| {
                    ui.heading("This page has crashed");
                    ui.label("Use Reload or open a new tab.");
                });
            });
        } else if rect.is_positive() {
            // Servo and egui share the same OpenGL context. Paint into Servo's FBO,
            // then use its GPU blit callback, avoiding CPU readback.
            let ppp = root.ctx().pixels_per_point();
            self.viewport = Some(egui::Rect::from_min_max(rect.min * ppp, rect.max * ppp));
            let size = PhysicalSize::new((rect.width() * ppp).round().max(1.0) as u32,
                                         (rect.height() * ppp).round().max(1.0) as u32);
            current.view.set_hidpi_scale_factor(Scale::new(ppp));
            if current.context.size() != size {
                current.view.resize(size);
            }
            if current.ready {
                current.view.paint();
                if let Some(blit) = current.context.render_to_parent_callback() {
                    let callback = CallbackFn::new(move |info, painter| {
                        let vp = info.viewport_in_pixels();
                        blit(painter.gl(), Rect::new(Point2D::new(vp.left_px, vp.from_bottom_px),
                                                    Size2D::new(vp.width_px, vp.height_px)));
                    });
                    root.painter().add(egui::PaintCallback { rect, callback: Arc::new(callback) });
                }
            } else {
                root.painter().rect_filled(rect, 0.0, Color32::WHITE);
                root.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Loading…",
                    egui::FontId::proportional(16.0), Color32::DARK_GRAY);
            }
        }
        commands
    }
}
