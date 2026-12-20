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
    NewTab, NewWindow, BeginDrag(usize), Detach(usize), Close(usize), Select(usize), Go(String), Back, Forward, Reload,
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
    edge: Color32, highlight: Color32, hover: Color32, shadow: Color32,
    gradient: [Color32; 4],
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                ink: Color32::from_rgb(233, 239, 251), muted: Color32::from_rgb(159, 174, 197),
                accent: Color32::from_rgb(132, 186, 255),
                glass: Color32::from_rgba_unmultiplied(31,43,65,161),
                active: Color32::from_rgba_unmultiplied(94,120,164,92),
                edge: Color32::from_rgba_unmultiplied(211,228,255,58),
                highlight: Color32::from_rgba_unmultiplied(235,247,255,106),
                shadow: Color32::from_black_alpha(77),
                hover: Color32::from_rgba_unmultiplied(175,200,245,30),
                gradient: [Color32::from_rgb(13,20,36), Color32::from_rgb(38,59,103),
                    Color32::from_rgb(27,71,81), Color32::from_rgb(61,44,89)],
            }
        } else {
            Self {
                ink: Color32::from_rgb(27,39,62), muted: Color32::from_rgb(87,105,135),
                accent: Color32::from_rgb(42,101,194),
                glass: Color32::from_rgba_unmultiplied(255,255,255,139),
                active: Color32::from_rgba_unmultiplied(255,255,255,195),
                edge: Color32::from_rgba_unmultiplied(255,255,255,221),
                highlight: Color32::WHITE,
                shadow: Color32::from_rgba_unmultiplied(58,85,133,36),
                hover: Color32::from_rgba_unmultiplied(255,255,255,105),
                gradient: [Color32::from_rgb(242,246,253), Color32::from_rgb(181,207,250),
                    Color32::from_rgb(199,235,230), Color32::from_rgb(226,199,244)],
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
        widget.bg_stroke = Stroke::new(1.0_f32, p.edge);
        widget.fg_stroke.color = p.ink;
    }
    visuals.widgets.inactive.bg_fill = p.glass;
    visuals.widgets.hovered.bg_fill = p.active;
    visuals.widgets.active.bg_fill = p.active;
    ctx.set_visuals(visuals);
}

// Gaussian color fields form a soft, non-photographic native backdrop.
// The glass surfaces transmit this backdrop; they do not capture web pixels.
fn backdrop_color(p: &Palette, x: f32, y: f32) -> Color32 {
    let gaussian = |cx: f32, cy: f32, sx: f32, sy: f32| {
        let dx = (x-cx)/sx;
        let dy = (y-cy)/sy;
        (-0.5*(dx*dx+dy*dy)).exp()
    };
    let weights = [0.76, 0.94*gaussian(0.13,0.12,0.36,0.32),
        0.88*gaussian(0.91,0.34,0.34,0.4), 0.84*gaussian(0.58,0.94,0.42,0.34)];
    let sum: f32 = weights.iter().sum();
    let channel = |get: fn(Color32)->u8| -> u8 {
        (p.gradient.iter().zip(weights).map(|(&c,w)| get(c) as f32*w).sum::<f32>()/sum)
            .round().clamp(0.0,255.0) as u8
    };
    Color32::from_rgb(channel(|c| c.r()),channel(|c| c.g()),channel(|c| c.b()))
}

fn background(ui: &egui::Ui, p: &Palette) {
    let r = ui.max_rect();
    if !r.is_positive() { return; }
    const COLS: u32 = 32;
    const ROWS: u32 = 22;
    let mut mesh = egui::epaint::Mesh::default();
    for row in 0..=ROWS {
        let y = row as f32 / ROWS as f32;
        for col in 0..=COLS {
            let x = col as f32 / COLS as f32;
            mesh.colored_vertex(Pos2::new(r.left()+x*r.width(),r.top()+y*r.height()),backdrop_color(p,x,y));
        }
    }
    for row in 0..ROWS {
        for col in 0..COLS {
            let a = row*(COLS+1)+col;
            mesh.add_triangle(a,a+1,a+COLS+2);
            mesh.add_triangle(a,a+COLS+2,a+COLS+1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn glass(p: &Palette, selected: bool, radius: u8, margin: egui::Margin) -> egui::Frame {
    egui::Frame::default().fill(if selected { p.active } else { p.glass })
        .stroke(Stroke::new(1.0_f32, p.edge)).corner_radius(CornerRadius::same(radius))
        .shadow(egui::epaint::Shadow { offset: [0,4], blur: 16, spread: 0, color: p.shadow })
        .inner_margin(margin)
}

// A narrow, fading specular highlight across the upper glass surface.
fn specular(ui: &egui::Ui, rect: egui::Rect, radius: f32, p: &Palette) {
    let left = rect.left()+radius;
    let right = rect.right()-radius;
    if right <= left { return; }
    let y = rect.top()+1.0;
    let mut mesh = egui::epaint::Mesh::default();
    for (x, alpha) in [(left,0.0),(left+(right-left)*0.22,0.9),
        (left+(right-left)*0.65,0.48),(right,0.0)] {
        mesh.colored_vertex(Pos2::new(x,y),p.highlight.gamma_multiply(alpha));
        mesh.colored_vertex(Pos2::new(x,y+1.6),Color32::TRANSPARENT);
    }
    for i in [0,2,4] {
        mesh.add_triangle(i,i+1,i+2);
        mesh.add_triangle(i+1,i+3,i+2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

// Original line icons, rendered by egui (no icon fonts or web chrome).
#[derive(Clone, Copy)]
enum Glyph { Back, Forward, Reload, Plus, Close, Bookmark, Menu, Search, Go, Home }
fn icon(ui: &mut egui::Ui, p: &Palette, glyph: Glyph, tooltip: &str, enabled: bool, selected: bool, size: f32) -> bool {
    let (r, response) = ui.allocate_exact_size(Vec2::splat(size), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let response = response.on_hover_text(tooltip);
    let painter = ui.painter();
    let amount = ui.ctx().animate_bool_with_time(response.id, selected || (response.hovered() && enabled), 0.16);
    if amount > 0.001 {
        let fill = if selected { p.active } else { p.hover };
        painter.rect_filled(r.shrink(1.0), CornerRadius::same((size / 2.0) as u8), fill.gamma_multiply(amount));
    }
    let c = r.center();
    let color = if !enabled { p.muted.gamma_multiply(0.55) } else if selected { p.accent } else { p.ink };
    let s = Stroke::new(1.7_f32, color);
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
            .show_separator_line(false)
            .frame(egui::Frame::default().fill(Color32::TRANSPARENT).inner_margin(egui::Margin::symmetric(14,8)))
            .show_inside(root, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("liquid").color(p.ink).size(19.0).strong());
                    ui.add_space(6.0);
                    if icon(ui,&p,Glyph::Plus,"New tab · Ctrl+T",true,false,30.0) { commands.push(Command::NewTab); }
                    egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, tab) in tabs.iter().enumerate() {
                                let active = i == selected;
                                let active_amount = ui.ctx().animate_bool_with_time(ui.id().with(("tab-active",i)),active,0.18);
                                let fill = p.active.gamma_multiply(active_amount);
                                egui::Frame::default().fill(fill).corner_radius(CornerRadius::same(18))
                                    .stroke(Stroke::new(1.0_f32,p.edge.gamma_multiply(active_amount)))
                                    .inner_margin(egui::Margin::symmetric(5,1)).show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let label = RichText::new(tab_caption(tab)).size(13.0).color(if active { p.ink } else { p.muted });
                                            let tab_response = ui.add(egui::Button::new(label).frame(false)
                                                .sense(egui::Sense::click_and_drag()).min_size(Vec2::new(78.0,26.0)))
                                                .on_hover_text(tab.label());
                                            if tab_response.clicked() { commands.push(Command::Select(i)); }
                                            if tab_response.drag_started() { commands.push(Command::BeginDrag(i)); }
                                            tab_response.context_menu(|ui| {
                                                if ui.button("Move to new window").clicked() {
                                                    commands.push(Command::Detach(i)); ui.close();
                                                }
                                            });
                                            if icon(ui,&p,Glyph::Close,"Close tab",true,false,24.0) { commands.push(Command::Close(i)); }
                                        });
                                    });
                            }
                        });
                    });
                });
                ui.add_space(4.0);
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(),46.0),egui::Layout::left_to_right(egui::Align::Center),|ui| {
                    let nav = glass(&p,false,24,egui::Margin::symmetric(5,3)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icon(ui,&p,Glyph::Back,"Back · Alt+Left",current.view.can_go_back(),false,36.0) { commands.push(Command::Back); }
                            if icon(ui,&p,Glyph::Forward,"Forward · Alt+Right",current.view.can_go_forward(),false,36.0) { commands.push(Command::Forward); }
                            if icon(ui,&p,Glyph::Reload,"Reload · Ctrl+R",true,false,36.0) { commands.push(Command::Reload); }
                        });
                    });
                    specular(ui,nav.response.rect,24.0,&p);
                    // Keep the address pill flexible while reserving width for the trailing actions.
                    let width = (ui.available_width()-96.0).max(100.0);
                    let focused = self.focus_address || ui.memory(|m| m.has_focus(egui::Id::new("address")));
                    let mut field = glass(&p,true,24,egui::Margin::symmetric(8,3));
                    if focused { field.stroke = Stroke::new(1.0_f32,p.accent.gamma_multiply(0.72)); }
                    let address = field.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            icon(ui,&p,Glyph::Search,"Address and search",false,false,30.0);
                            let editor = ui.add_sized([(width-90.0).max(55.0),36.0], egui::TextEdit::singleline(&mut self.address)
                                .id(egui::Id::new("address")).hint_text("Search or enter an address")
                                .font(egui::FontId::proportional(14.0))
                                .frame(egui::Frame::default().inner_margin(egui::Margin::symmetric(3,8))));
                            if self.focus_address { editor.request_focus(); self.focus_address = false; }
                            if editor.changed() { self.edited = true; }
                            if editor.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                                commands.push(Command::Go(self.address.clone())); self.edited = false;
                            }
                            if icon(ui,&p,Glyph::Go,"Open address",true,false,36.0) {
                                commands.push(Command::Go(self.address.clone())); editor.surrender_focus();
                            }
                        });
                    });
                    specular(ui,address.response.rect,24.0,&p);
                    let actions = glass(&p,false,24,egui::Margin::symmetric(5,3)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icon(ui,&p,Glyph::Bookmark,"Toggle bookmark",true,bookmarked,36.0) { commands.push(Command::Bookmark); }
                            if icon(ui,&p,Glyph::Menu,"Menu",true,self.menu_open,36.0) { self.menu_open = !self.menu_open; }
                        });
                    });
                    specular(ui,actions.response.rect,24.0,&p);
                });
                if loading && current.url.as_str() != HOME {
                    let top = ui.cursor().min;
                    ui.painter().line_segment([top,Pos2::new(top.x + ui.available_width()*0.22,top.y)],Stroke::new(2.0_f32,p.accent));
                    ui.add_space(2.0);
                }
                if self.menu_open {
                    glass(&p,false,16,egui::Margin::symmetric(9,5)).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if icon(ui,&p,Glyph::Home,"Home",true,false,30.0) { commands.push(Command::Home); self.menu_open=false; }
                            if ui.button("New window · Ctrl+N").clicked() { commands.push(Command::NewWindow); self.menu_open=false; }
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
                    ui.add_space((ui.available_height() * 0.265).max(22.0));
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("liquid").size(82.0).color(p.ink).strong());
                        ui.add_space(24.0);
                    });
                    let width = (ui.available_width() * 0.58).clamp(250.0, 590.0);
                    let inset = ((ui.available_width()-width)/2.0).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(inset);
                        let focus_id = egui::Id::new("home-search");
                        let mut field = glass(&p,true,30,egui::Margin::symmetric(9,5));
                        if ui.memory(|m| m.has_focus(focus_id)) { field.stroke = Stroke::new(1.0_f32,p.accent.gamma_multiply(0.72)); }
                        let search = field.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                icon(ui,&p,Glyph::Search,"Search the web",false,false,38.0);
                                let editor = ui.add_sized([(width-110.0).max(120.0),44.0],
                                    egui::TextEdit::singleline(&mut self.home_query).id(focus_id)
                                        .hint_text("Search the web or enter a URL")
                                        .font(egui::FontId::proportional(16.0))
                                        .frame(egui::Frame::default().inner_margin(egui::Margin::symmetric(3,10))));
                                let submitted = editor.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                let clicked = icon(ui,&p,Glyph::Go,"Search",true,false,44.0);
                                if (submitted || clicked) && !self.home_query.trim().is_empty() {
                                    commands.push(Command::Go(std::mem::take(&mut self.home_query)));
                                }
                            });
                        });
                        specular(ui,search.response.rect,30.0,&p);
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_backdrop_is_opaque_and_differs_by_theme() {
        let light = Palette::new(false);
        let dark = Palette::new(true);
        for (x,y) in [(0.0,0.0),(0.5,0.5),(1.0,1.0)] {
            let a = backdrop_color(&light,x,y);
            let b = backdrop_color(&dark,x,y);
            assert_eq!(a.a(),255);
            assert_eq!(b.a(),255);
            assert!(a.r() > b.r() && a.g() > b.g() && a.b() > b.b());
        }
        assert_ne!(backdrop_color(&light,0.0,0.0),backdrop_color(&light,1.0,1.0));
    }
}
