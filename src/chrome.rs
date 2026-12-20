use std::sync::Arc;
use egui::{self, Color32, RichText, Stroke, Pos2, Vec2, CornerRadius};
use egui_glow::CallbackFn;
use euclid::{Point2D, Rect, Size2D, Scale};
use servo::{LoadStatus, RenderingContext};
use winit::dpi::PhysicalSize;
use crate::{address::HOME, engine::Tab, profile::Profile};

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
    menu_open: bool,
    dark: bool,
}

impl Default for Chrome {
    fn default() -> Self {
        Self { address: String::new(), edited: false, focus_address: true,
            shelf: None, viewport: None, home_query: String::new(),
            menu_open: false, dark: initial_dark() }
    }
}

struct Palette {
    ink: Color32, muted: Color32, accent: Color32, glass: Color32, active: Color32,
    edge: Color32, hover: Color32, gradient: [Color32; 4],
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                ink: Color32::from_rgb(233, 239, 251), muted: Color32::from_rgb(159, 174, 197),
                accent: Color32::from_rgb(132, 186, 255),
                glass: Color32::from_rgba_unmultiplied(35,47,69,178),
                active: Color32::from_rgba_unmultiplied(110,139,185,71),
                edge: Color32::from_rgba_unmultiplied(197,218,250,42),
                hover: Color32::from_rgba_unmultiplied(175,200,245,30),
                gradient: [Color32::from_rgb(17,26,43), Color32::from_rgb(35,47,77),
                    Color32::from_rgb(26,35,57), Color32::from_rgb(18,30,49)],
            }
        } else {
            Self {
                ink: Color32::from_rgb(27,39,62), muted: Color32::from_rgb(87,105,135),
                accent: Color32::from_rgb(42,101,194),
                glass: Color32::from_rgba_unmultiplied(255,255,255,150),
                active: Color32::from_rgba_unmultiplied(255,255,255,220),
                edge: Color32::from_rgba_unmultiplied(255,255,255,210),
                hover: Color32::from_rgba_unmultiplied(255,255,255,105),
                gradient: [Color32::from_rgb(228,237,251), Color32::from_rgb(218,228,251),
                    Color32::from_rgb(242,235,250), Color32::from_rgb(237,245,250)],
            }
        }
    }
}

fn initial_dark() -> bool { std::env::var("LIQUID_DARK").as_deref() == Ok("1") }
pub fn style(ctx: &egui::Context) { apply_theme(ctx, initial_dark()); }

fn apply_theme(ctx: &egui::Context, dark: bool) {
    let p = Palette::new(dark);
    let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = p.gradient[0];
    visuals.extreme_bg_color = p.glass;
    visuals.override_text_color = Some(p.ink);
    visuals.selection.bg_fill = p.active;
    visuals.selection.stroke.color = p.accent;
    for widget in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active] {
        widget.corner_radius = CornerRadius::same(14);
        widget.bg_stroke = Stroke::new(1.0, p.edge);
        widget.fg_stroke.color = p.ink;
    }
    visuals.widgets.inactive.bg_fill = p.glass;
    visuals.widgets.hovered.bg_fill = p.active;
    visuals.widgets.active.bg_fill = p.active;
    ctx.set_visuals(visuals);
}

fn background(ui: &egui::Ui, p: &Palette) {
    let r = ui.max_rect();
    let mut mesh = egui::epaint::Mesh::default();
    for (point, color) in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
        .into_iter().zip(p.gradient) {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn glass(p: &Palette, selected: bool, radius: u8, margin: egui::Margin) -> egui::Frame {
    egui::Frame::default().fill(if selected { p.active } else { p.glass })
        .stroke(Stroke::new(1.0, p.edge)).corner_radius(CornerRadius::same(radius))
        .inner_margin(margin)
}

// Original line icons, rendered by egui (no icon fonts or web chrome).
#[derive(Clone, Copy)]
enum Glyph { Back, Forward, Reload, Plus, Close, Bookmark, Menu, Search, Go, Home }
fn icon(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, tooltip: &str, enabled: bool, selected: bool, size: f32) -> bool {
    let (r, response) = ui.allocate_exact_size(Vec2::splat(size), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let response = response.on_hover_text(tooltip);
    let painter = ui.painter();
    if selected || (response.hovered() && enabled) {
        painter.rect_filled(r, CornerRadius::same((size / 2.0) as u8), if selected { p.active } else { p.hover });
    }
    let c = r.center();
    let color = if !enabled { p.muted.gamma_multiply(0.55) } else if selected { p.accent } else { p.ink };
    let s = Stroke::new(1.7, color);
    let pt = |x: f32, y: f32| Pos2::new(c.x + x, c.y + y);
    let line = |a: (f32,f32), b: (f32,f32)| { painter.line_segment([pt(a.0,a.1), pt(b.0,b.1)], s); };
    match glyph {
        Glyph::Back => { line((3.0,-6.0),(-3.0,0.0)); line((-3.0,0.0),(3.0,6.0)); }
        Glyph::Forward => { line((-3.0,-6.0),(3.0,0.0)); line((3.0,0.0),(-3.0,6.0)); }
        Glyph::Plus => { line((-6.0,0.0),(6.0,0.0)); line((0.0,-6.0),(0.0,6.0)); }
        Glyph::Close => { line((-4.0,-4.0),(4.0,4.0)); line((-4.0,4.0),(4.0,-4.0)); }
        Glyph::Go => { line((-6.0,0.0),(6.0,0.0)); line((1.0,-5.0),(6.0,0.0)); line((1.0,5.0),(6.0,0.0)); }
        Glyph::Reload => {
            let points = (0..=24).map(|i| {
                let t = -0.5_f32 + i as f32 * 5.4 / 24.0;
                pt(t.cos()*6.0,t.sin()*6.0)
            }).collect::<Vec<_>>();
            painter.add(egui::Shape::line(points,s));
            line((6.0,-6.0),(6.0,-2.5)); line((2.5,-2.5),(6.0,-2.5));
        }
        Glyph::Bookmark => {
            let points = vec![pt(-4.5,-6.0),pt(4.5,-6.0),pt(4.5,6.0),
                pt(0.0,2.0),pt(-4.5,6.0),pt(-4.5,-6.0)];
            painter.add(egui::Shape::line(points,s));
        }
        Glyph::Menu => { for x in [-5.0,0.0,5.0] { painter.circle_filled(pt(x,0.0),1.25,color); } }
        Glyph::Search => { painter.circle_stroke(pt(-1.5,-1.5),4.8,s); line((2.0,2.0),(6.0,6.0)); }
        Glyph::Home => { line((-6.0,0.0),(0.0,-6.0)); line((0.0,-6.0),(6.0,0.0)); line((-4.0,-2.0),(-4.0,6.0)); line((-4.0,6.0),(4.0,6.0)); line((4.0,6.0),(4.0,-2.0)); }
    }
    enabled && response.clicked()
}

fn tab_caption(tab: &Tab) -> String {
    let label = tab.label();
    if label.chars().count() > 19 {
        format!("{}…", label.chars().take(18).collect::<String>())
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
        let p = Palette::new(self.dark);
        background(root, &p);
        let mut commands = Vec::new();
        let current = &tabs[selected];
        let bookmarked = profile.is_bookmarked(&current.url);
        let loading = matches!(current.view.load_status(), LoadStatus::Started | LoadStatus::HeadParsed);

        egui::Panel::top("liquid_chrome")
            .resizable(false)
            .frame(egui::Frame::default().fill(Color32::TRANSPARENT).inner_margin(egui::Margin::symmetric(10,6)))
            .show_inside(root, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("liquid").color(p.ink).size(19.0).strong());
                    ui.add_space(6.0);
                    if icon(ui,&p,Glyph::Plus,"New tab · Ctrl+T",true,false,30.0) { commands.push(Command::NewTab); }
                    egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, tab) in tabs.iter().enumerate() {
                                let active = i == selected;
                                let fill = if active { p.active } else { Color32::TRANSPARENT };
                                egui::Frame::default().fill(fill).corner_radius(CornerRadius::same(16))
                                    .stroke(if active { Stroke::new(1.0,p.edge) } else { Stroke::NONE })
                                    .inner_margin(egui::Margin::symmetric(5,1)).show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let label = RichText::new(tab_caption(tab)).size(13.0).color(if active { p.ink } else { p.muted });
                                            if ui.add(egui::Button::new(label).frame(false).min_size(Vec2::new(78.0,26.0)))
                                                .on_hover_text(tab.label()).clicked() { commands.push(Command::Select(i)); }
                                            if icon(ui,&p,Glyph::Close,"Close tab",true,false,24.0) { commands.push(Command::Close(i)); }
                                        });
                                    });
                            }
                        });
                    });
                });
                ui.add_space(3.0);
                glass(&p,false,23,egui::Margin::symmetric(7,4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if icon(ui,&p,Glyph::Back,"Back · Alt+Left",current.view.can_go_back(),false,32.0) { commands.push(Command::Back); }
                        if icon(ui,&p,Glyph::Forward,"Forward · Alt+Right",current.view.can_go_forward(),false,32.0) { commands.push(Command::Forward); }
                        if icon(ui,&p,Glyph::Reload,"Reload · Ctrl+R",true,false,32.0) { commands.push(Command::Reload); }
                        ui.add_space(3.0);
                        let width = (ui.available_width() - 112.0).max(70.0);
                        let editor = ui.add_sized([width,36.0], egui::TextEdit::singleline(&mut self.address)
                            .id(egui::Id::new("address")).hint_text("Search or enter an address")
                            .font(egui::TextStyle::Body).margin(egui::Margin::symmetric(13,7))
                            .background_color(p.active));
                        if self.focus_address { editor.request_focus(); self.focus_address = false; }
                        if editor.changed() { self.edited = true; }
                        if editor.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                            commands.push(Command::Go(self.address.clone())); self.edited = false;
                        }
                        if icon(ui,&p,Glyph::Go,"Open address",true,false,32.0) {
                            commands.push(Command::Go(self.address.clone())); editor.surrender_focus();
                        }
                        if icon(ui,&p,Glyph::Bookmark,"Toggle bookmark",true,bookmarked,32.0) { commands.push(Command::Bookmark); }
                        if icon(ui,&p,Glyph::Menu,"Menu",true,self.menu_open,32.0) { self.menu_open = !self.menu_open; }
                    });
                    if loading && current.url.as_str() != HOME {
                        let top = ui.cursor().min;
                        ui.painter().line_segment([top,Pos2::new(top.x + ui.available_width()*0.22,top.y)],Stroke::new(2.0,p.accent));
                        ui.add_space(2.0);
                    }
                });
                if self.menu_open {
                    glass(&p,false,16,egui::Margin::symmetric(9,5)).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if icon(ui,&p,Glyph::Home,"Home",true,false,30.0) { commands.push(Command::Home); self.menu_open=false; }
                            if ui.selectable_label(self.shelf == Some(Shelf::Bookmarks),"Bookmarks").clicked() { commands.push(Command::Shelf(Shelf::Bookmarks)); self.menu_open=false; }
                            if ui.selectable_label(self.shelf == Some(Shelf::History),"History").clicked() { commands.push(Command::Shelf(Shelf::History)); self.menu_open=false; }
                            if ui.button(if self.dark { "Light appearance" } else { "Dark appearance" }).clicked() {
                                self.dark = !self.dark; apply_theme(ui.ctx(),self.dark);
                            }
                            ui.label(RichText::new(&updates.label).size(12.0).color(p.muted));
                            if updates.ready.is_some() && ui.button("Restart to update").clicked() { commands.push(Command::RestartToUpdate); }
                        });
                    });
                }
                if updates.ready.is_some() && !self.menu_open {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&updates.label).small().color(p.accent));
                        if ui.button("Restart to update").clicked() { commands.push(Command::RestartToUpdate); }
                    });
                }
            });
        let page_status = if !notice.is_empty() { Some(notice.to_owned()) } else { current.view.status_text().filter(|s| !s.is_empty()) };
        if let Some(status) = page_status {
            egui::Panel::bottom("liquid_status").resizable(false)
                .frame(egui::Frame::default().fill(p.glass).inner_margin(egui::Margin::symmetric(10,3)))
                .show_inside(root, |ui| {
                    ui.label(RichText::new(status.chars().take(140).collect::<String>()).size(12.0).color(p.muted));
                });
        }

        if let Some(shelf) = self.shelf {
            egui::Panel::left("shelf").default_size(250.0).min_size(180.0).max_size(340.0)
                .frame(glass(&p,false,18,egui::Margin::same(12)))
                .show_inside(root, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(match shelf { Shelf::History => "History", Shelf::Bookmarks => "Bookmarks" }).size(19.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon(ui,&p,Glyph::Close,"Close sidebar",true,false,26.0) { commands.push(Command::Shelf(shelf)); }
                        });
                    });
                    if shelf == Shelf::History && !profile.history.is_empty() && ui.small_button("Clear history").clicked() { commands.push(Command::ClearHistory); }
                    ui.add_space(6.0);
                    let sites = match shelf { Shelf::History => &profile.history, Shelf::Bookmarks => &profile.bookmarks };
                    if sites.is_empty() { ui.label(RichText::new("Nothing saved yet.").color(p.muted)); }
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for site in sites {
                            glass(&p,false,12,egui::Margin::same(7)).show(ui, |ui| {
                                let label = if site.title.is_empty() { &site.url } else { &site.title };
                                let caption = label.chars().take(28).collect::<String>();
                                ui.horizontal(|ui| {
                                    if ui.link(caption).on_hover_text(&site.url).clicked() { commands.push(Command::Go(site.url.clone())); }
                                    if shelf == Shelf::Bookmarks && icon(ui,&p,Glyph::Close,"Remove bookmark",true,false,22.0) {
                                        commands.push(Command::RemoveBookmark(site.url.clone()));
                                    }
                                });
                                ui.label(RichText::new(site.url.chars().take(30).collect::<String>()).size(11.0).color(p.muted));
                            });
                            ui.add_space(4.0);
                        }
                    });
                });
        }

        let rect = root.available_rect_before_wrap();
        self.viewport = None;

        if current.url.as_str() == HOME {
            egui::CentralPanel::default().frame(egui::Frame::default().fill(Color32::TRANSPARENT))
                .show_inside(root, |ui| {
                    ui.add_space((ui.available_height() * 0.28).max(20.0));
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("liquid").size(76.0).color(p.ink).strong());
                        ui.add_space(18.0);
                        let width = (ui.available_width() * 0.64).clamp(100.0, 600.0);
                        let search = ui.add_sized([width,50.0], egui::TextEdit::singleline(&mut self.home_query)
                            .hint_text("Search the web").margin(egui::Margin::symmetric(16,12))
                            .background_color(p.active).font(egui::TextStyle::Heading));
                        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            commands.push(Command::Go(std::mem::take(&mut self.home_query)));
                        }
                        if icon(ui,&p,Glyph::Search,"Search",true,false,38.0) {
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
