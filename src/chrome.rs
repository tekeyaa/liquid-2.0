mod material;
use std::sync::Arc;
use egui::{self, Color32, RichText, Stroke, Pos2, Vec2, CornerRadius};
use egui_glow::CallbackFn;
use euclid::{Point2D, Rect, Size2D, Scale};
use servo::{LoadStatus, RenderingContext};
use winit::dpi::PhysicalSize;
use crate::{address::HOME, engine::Tab, profile::Profile, features::settings::{Settings, Theme, SearchEngine}};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shelf { History, Bookmarks }

pub enum Command {
    NewTab, NewWindow, PrivateWindow, ToggleSettings, Settings(Settings), RemoveHistory(String), BeginDrag(usize), Detach(usize), Close(usize), Select(usize), Go(String), Back, Forward, Reload,
    Bookmark, Home, ClearHistory, RemoveBookmark(String), Shelf(Shelf), RestartToUpdate,
}

pub struct Chrome {
    pub address: String,
    pub edited: bool,
    pub focus_address: bool,
    pub shelf: Option<Shelf>,
    pub settings_open: bool,
    pub viewport: Option<egui::Rect>,
    pub home_query: String,
    menu_open: bool,
    shelf_query: String,
    confirm_clear: bool,
    dark: bool,
}

impl Default for Chrome {
    fn default() -> Self {
        Self { address: String::new(), edited: false, focus_address: true,
            shelf: None, settings_open: false, viewport: None, home_query: String::new(),
            menu_open: false, shelf_query: String::new(), confirm_clear: false, dark: initial_dark() }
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
                ink: Color32::from_rgb(245,245,244), muted: Color32::from_rgb(196,199,204),
                accent: Color32::from_rgb(233,183,125),
                glass: Color32::from_rgb(53,57,65),
                active: Color32::from_rgb(78,75,72),
                edge: Color32::from_rgb(145,151,164),
                highlight: Color32::from_rgba_unmultiplied(255,235,203,200),
                shadow: Color32::from_black_alpha(77),
                hover: Color32::from_rgba_unmultiplied(175,200,245,30),
                gradient: [Color32::from_rgb(32,35,41), Color32::from_rgb(68,59,52),
                    Color32::from_rgb(44,49,58), Color32::from_rgb(52,42,38)],
            }
        } else {
            Self {
                ink: Color32::from_rgb(32,35,41), muted: Color32::from_rgb(83,89,99),
                accent: Color32::from_rgb(135,81,29),
                glass: Color32::from_rgb(245,244,241),
                active: Color32::from_rgb(255,250,242),
                edge: Color32::from_rgb(174,172,168),
                highlight: Color32::WHITE,
                shadow: Color32::from_rgba_unmultiplied(58,85,133,36),
                hover: Color32::from_rgba_unmultiplied(255,255,255,105),
                gradient: [Color32::from_rgb(231,229,225), Color32::from_rgb(244,214,177),
                    Color32::from_rgb(208,219,229), Color32::from_rgb(226,218,206)],
            }
        }
    }
}

fn initial_dark() -> bool { true }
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
    visuals.widgets.inactive.bg_fill = p.glass.gamma_multiply(0.72);
    visuals.widgets.hovered.bg_fill = p.active;
    visuals.widgets.active.bg_fill = p.active;
    ctx.set_visuals(visuals);
}

// Paint glass behind native controls, using the trusted analytic wallpaper.
fn surface<R>(ui: &mut egui::Ui, p: &Palette, selected: bool, radius: u8,
    margin: egui::Margin, content: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let painter = ui.painter().clone();
    let slot = painter.add(egui::Shape::Noop);
    let screen = ui.ctx().content_rect();
    let response = glass(p, selected, radius, margin)
        .fill(Color32::TRANSPARENT)
        // The procedural surface is opaque. A shadow drawn over it with a
        // transparent egui Frame would wrongly darken the entire interior.
        .shadow(egui::epaint::Shadow::default())
        .show(ui, content);
    painter.set(slot, material::surface(p,screen,response.response.rect.shrink(1.0),radius as f32,selected));
    specular(ui,response.response.rect,radius as f32,p);
    response
}

fn glass(p: &Palette, selected: bool, radius: u8, margin: egui::Margin) -> egui::Frame {
    egui::Frame::default().fill(if selected { p.active.gamma_multiply(0.90) } else { p.glass.gamma_multiply(0.84) })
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
enum Glyph { Back, Forward, Reload, Plus, Close, Bookmark, Menu, Search, Go, Home, Settings, History, Private, Window }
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
        Glyph::Window => {
            painter.rect_stroke(egui::Rect::from_center_size(c,Vec2::new(15.0,12.0)),3.0,s,egui::StrokeKind::Inside);
            line((-6.0,-2.0),(6.0,-2.0));
        }
        Glyph::History => {
            painter.circle_stroke(c,7.0,s);
            line((0.0,-4.0),(0.0,0.0)); line((0.0,0.0),(3.0,2.0));
        }
        Glyph::Private => {
            painter.add(egui::Shape::line(vec![pt(0.0,-8.0),pt(7.0,-5.0),pt(6.0,3.0),pt(0.0,8.0),pt(-6.0,3.0),pt(-7.0,-5.0),pt(0.0,-8.0)],s));
            line((-3.0,0.0),(-1.0,2.0)); line((-1.0,2.0),(3.0,-2.0));
        }
        Glyph::Settings => {
            painter.circle_stroke(c, 4.0, s);
            for i in 0..8 {
                let t = i as f32 * std::f32::consts::TAU / 8.0;
                let (sin, cos) = t.sin_cos();
                painter.line_segment([pt(cos*5.0,sin*5.0),pt(cos*8.0,sin*8.0)],s);
            }
        }
        Glyph::Menu => { for x in [-5.0,0.0,5.0] { painter.circle_filled(pt(x,0.0),1.25,color); } }
        Glyph::Search => { painter.circle_stroke(pt(-1.5,-1.5),4.8,s); line((2.0,2.0),(6.0,6.0)); }
        Glyph::Home => { line((-6.0,0.0),(0.0,-6.0)); line((0.0,-6.0),(6.0,0.0)); line((-4.0,-2.0),(-4.0,6.0)); line((-4.0,6.0),(4.0,6.0)); line((4.0,6.0),(4.0,-2.0)); }
    }
    enabled && response.clicked()
}

fn navigation_row(ui: &mut egui::Ui, p: &Palette, label: &str, glyph: Glyph,
    command: Command, active: bool, commands: &mut Vec<Command>) {
    surface(ui,p,active,10,egui::Margin::symmetric(6,2),|ui| {
        ui.horizontal(|ui| {
            let clicked = icon(ui,p,glyph,label,true,active,32.0);
            let label_clicked = ui.add_sized([ui.available_width().max(20.0),32.0],
                egui::Button::new(RichText::new(label).size(14.0)).frame(false)).clicked();
            if clicked || label_clicked { commands.push(command); }
        });
    });
}

fn brand(ui: &mut egui::Ui, p: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let points = [(64.,5.),(71.,47.),(94.,32.),(81.,56.),(123.,64.),(81.,71.),(94.,96.),(71.,81.),(64.,123.),(56.,81.),(32.,96.),(47.,71.),(5.,64.),(47.,56.),(32.,32.),(56.,47.)];
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(rect.center(), p.accent);
    for (x,y) in points {
        mesh.colored_vertex(rect.min + Vec2::new(x*size/128., y*size/128.), p.accent);
    }
    for i in 1..=16 { mesh.add_triangle(0, i, if i == 16 { 1 } else { i+1 }); }
    ui.painter().add(egui::Shape::mesh(mesh));
}

// A native, centered overlay in the existing browser window. The underlying
// page keeps its full viewport; the modal owns interaction until dismissed.
fn settings_dialog(
    ctx: &egui::Context, p: &Palette, current: Settings, private: bool, home: bool,
    commands: &mut Vec<Command>,
) -> bool {
    let mut next = current;
    let mut close = false;
    let screen = ctx.content_rect();
    let width = (screen.width() - 64.0).clamp(160.0, 508.0);
    let response = egui::Modal::new(egui::Id::new("luminary-settings-dialog"))
        .backdrop_color(Color32::from_black_alpha(125))
        .frame(glass(p, false, 22, egui::Margin::same(20)).fill(p.glass))
        .show(ctx, |ui| {
            let paint = ui.painter().clone();
            let slot = paint.add(egui::Shape::Noop);
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Settings").size(26.0).strong().color(p.ink));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close |= icon(ui, p, Glyph::Close, "Close settings", true, false, 32.0);
                });
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("settings-content")
                .max_height((screen.height() - 196.0).max(64.0).min(450.0))
                .show(ui, |ui| {
                    ui.label(RichText::new("Appearance").size(18.0).strong());
                    ui.label(RichText::new("Browser theme").color(p.muted));
                    ui.horizontal(|ui| {
                        let card_width = ((ui.available_width() - 10.0) / 2.0).max(50.0);
                        for (theme, label, colors) in [
                            (Theme::Dark, "Dark", [Color32::from_rgb(35,38,44), Color32::from_rgb(71,73,80)]),
                            (Theme::Light, "Light", [Color32::from_rgb(226,224,220), Color32::WHITE]),
                        ] {
                            let selected = next.theme == theme;
                            let (rect, hit) = ui.allocate_exact_size(Vec2::new(card_width, 98.0), egui::Sense::click());
                            let painter = ui.painter();
                            painter.rect_filled(rect, 14.0, if selected { p.active } else { p.glass });
                            painter.rect_stroke(rect, 14.0,
                                Stroke::new(if selected || hit.has_focus() { 2.0 } else { 1.0 }, if selected || hit.hovered() || hit.has_focus() { p.accent } else { p.edge }),
                                egui::StrokeKind::Inside);
                            let preview = egui::Rect::from_min_max(rect.min + Vec2::new(9.0,9.0), Pos2::new(rect.right()-9.0,rect.top()+64.0));
                            painter.rect_filled(preview, 7.0, colors[0]);
                            painter.rect_filled(egui::Rect::from_min_size(preview.min+Vec2::new(5.0,5.0),
                                Vec2::new((preview.width()-10.0).max(1.0),7.0)), 3.0, colors[1]);
                            painter.rect_filled(egui::Rect::from_min_size(Pos2::new(preview.left()+5.0,preview.top()+17.0),
                                Vec2::new((preview.width()-10.0).max(1.0), (preview.height()-22.0).max(1.0))), 4.0, colors[1]);
                            painter.text(Pos2::new(rect.left()+12.0,rect.bottom()-17.0),egui::Align2::LEFT_CENTER,
                                label,egui::FontId::proportional(14.0),p.ink);
                            if selected {
                                let dot = Pos2::new(rect.right()-15.0,rect.bottom()-17.0);
                                painter.circle_filled(dot, 5.0, p.accent);
                            }
                            if hit.on_hover_text(label).clicked() { next.theme = theme; }
                        }
                    });
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("Search").size(18.0).strong());
                    ui.label(RichText::new("Default search engine").color(p.muted));
                    for engine in [SearchEngine::DuckDuckGo, SearchEngine::Google, SearchEngine::Bing] {
                        ui.radio_value(&mut next.search, engine, engine.label());
                    }
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("History & privacy").size(18.0).strong());
                    ui.add_enabled_ui(!private, |ui| {
                        ui.checkbox(&mut next.record_history, "Save browsing history");
                    });
                    ui.label(RichText::new(if private {
                        "Preferences apply to this private session only."
                    } else {
                        "Turning off history does not delete existing entries."
                    }).color(p.muted));
                });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Changes apply immediately").small().color(p.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close |= ui.add_sized([92.0, 36.0], egui::Button::new(
                        RichText::new("Done").strong().color(p.gradient[0])).fill(p.accent)
                        .corner_radius(12.0)).clicked();
                });
            });
            if home {
                // Use the trusted wallpaper for the elevated surface only on
                // the new-tab page. On real websites the frame remains opaque.
                paint.set(slot,material::surface(p,screen,ui.min_rect().expand(19.0),21.0,true));
            }
        });
    if next != current { commands.push(Command::Settings(next)); }
    close || response.should_close()
}

fn tab_caption(tab: &Tab) -> String {
    let label = tab.label();
    if label.chars().count() > 19 {
        format!("{}…", label.chars().take(18).collect::<String>())
    } else { label }
}

impl Chrome {
    pub fn toggle_settings(&mut self) {
        self.settings_open = !self.settings_open;
        self.menu_open = false;
        self.focus_address = false;
    }

    pub fn toggle_shelf(&mut self, shelf: Shelf) {
        self.shelf = (self.shelf != Some(shelf)).then_some(shelf);
        self.shelf_query.clear();
        self.confirm_clear = false;
    }

    pub fn sync_address(&mut self, tab: &Tab) {
        if !self.edited {
            self.address = if tab.url.as_str() == HOME { String::new() } else { tab.url.to_string() };
        }
    }

    pub fn draw(
        &mut self, root: &mut egui::Ui, tabs: &[Tab], selected: usize,
        profile: &Profile, notice: &str, updates: &crate::update::State, private: bool,
    ) -> Vec<Command> {
        let dark = profile.settings.theme == Theme::Dark;
        if self.dark != dark { self.dark = dark; apply_theme(root.ctx(), dark); }
        let p = Palette::new(self.dark);
        material::background(root, &p);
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
                    brand(ui, &p, 24.0);
                    ui.label(RichText::new(if private { "Private window" } else { "Luminary" }).color(p.ink).size(19.0).strong());
                    ui.add_space(6.0);
                    if icon(ui,&p,Glyph::Plus,"New tab · Ctrl+T",true,false,30.0) { commands.push(Command::NewTab); }
                    egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, tab) in tabs.iter().enumerate() {
                                let active = i == selected;
                                let active_amount = ui.ctx().animate_bool_with_time(ui.id().with(("tab-active",i)),active,0.18);
                                let fill = p.active.gamma_multiply(0.85*active_amount);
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
                    surface(ui,&p,false,24,egui::Margin::symmetric(5,3), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icon(ui,&p,Glyph::Back,"Back · Alt+Left",current.view.can_go_back(),false,36.0) { commands.push(Command::Back); }
                            if icon(ui,&p,Glyph::Forward,"Forward · Alt+Right",current.view.can_go_forward(),false,36.0) { commands.push(Command::Forward); }
                            if icon(ui,&p,Glyph::Reload,"Reload · Ctrl+R",true,false,36.0) { commands.push(Command::Reload); }
                        });
                    });

                    // Keep the address pill flexible while reserving width for the trailing actions.
                    let width = (ui.available_width()-134.0).max(100.0);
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
                    surface(ui,&p,false,24,egui::Margin::symmetric(5,3), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if icon(ui,&p,Glyph::Bookmark,"Toggle bookmark",!private,bookmarked,36.0) { commands.push(Command::Bookmark); }
                            if icon(ui,&p,Glyph::Settings,"Settings · Ctrl+,",true,self.settings_open,36.0) { commands.push(Command::ToggleSettings); }
                            if icon(ui,&p,Glyph::Menu,"Menu",true,self.menu_open,36.0) { self.menu_open = !self.menu_open; }
                        });
                    });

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
                            if ui.button("New private window · Ctrl+Shift+N").clicked() { commands.push(Command::PrivateWindow); self.menu_open=false; }
                            if ui.button("Settings · Ctrl+,").clicked() { commands.push(Command::ToggleSettings); self.menu_open=false; }
                            if ui.selectable_label(self.shelf == Some(Shelf::Bookmarks),"Bookmarks").clicked() { commands.push(Command::Shelf(Shelf::Bookmarks)); self.menu_open=false; }
                            if ui.selectable_label(self.shelf == Some(Shelf::History),"History").clicked() { commands.push(Command::Shelf(Shelf::History)); self.menu_open=false; }
                            if !private { ui.label(RichText::new(&updates.label).size(12.0).color(p.muted)); }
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

        if self.shelf.is_none() && current.url.as_str() == HOME && !private && root.available_width() >= 900.0 {
            egui::Panel::left("home_navigation").default_size(192.0).resizable(false)
                .frame(glass(&p,false,16,egui::Margin::same(12)))
                .show_inside(root, |ui| {
                    ui.horizontal(|ui| {
                        brand(ui,&p,28.0);
                        ui.label(RichText::new("Workspace").size(17.0).strong());
                    });
                    ui.add_space(16.0);
                    for (label, glyph, command, active) in [
                        ("Home", Glyph::Home, Command::Home, true),
                        ("New tab", Glyph::Plus, Command::NewTab, false),
                        ("History", Glyph::History, Command::Shelf(Shelf::History), false),
                        ("Bookmarks", Glyph::Bookmark, Command::Shelf(Shelf::Bookmarks), false),
                        ("Private window", Glyph::Private, Command::PrivateWindow, false),
                        ("Settings", Glyph::Settings, Command::ToggleSettings, false),
                    ] {
                        navigation_row(ui,&p,label,glyph,command,active,&mut commands);
                        ui.add_space(5.0);
                    }
                    ui.separator();
                    ui.label(RichText::new(format!("{} open tabs", tabs.len())).small().color(p.muted));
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
                    if private {
                        ui.label("Ordinary history and bookmarks are not available in a private session.");
                        return;
                    }
                    if shelf == Shelf::History && !profile.history.is_empty() {
                        if !self.confirm_clear && ui.small_button("Clear history").clicked() { self.confirm_clear = true; }
                        if self.confirm_clear {
                            ui.label("Delete all saved history? Website data is not affected.");
                            ui.horizontal(|ui| {
                                if ui.button("Delete").clicked() { commands.push(Command::ClearHistory); self.confirm_clear = false; }
                                if ui.button("Cancel").clicked() { self.confirm_clear = false; }
                            });
                        }
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.shelf_query).hint_text("Search saved sites"));
                    ui.add_space(6.0);
                    let sites = match shelf { Shelf::History => &profile.history, Shelf::Bookmarks => &profile.bookmarks };
                    let query = self.shelf_query.trim().to_lowercase();
                    if sites.is_empty() { ui.label(RichText::new("Nothing saved yet.").color(p.muted)); }
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for site in sites.iter().filter(|site| query.is_empty() || site.title.to_lowercase().contains(&query) || site.url.to_lowercase().contains(&query)) {
                            glass(&p,false,12,egui::Margin::same(7)).show(ui, |ui| {
                                let label = if site.title.is_empty() { &site.url } else { &site.title };
                                let caption = label.chars().take(28).collect::<String>();
                                ui.horizontal(|ui| {
                                    if ui.link(caption).on_hover_text(&site.url).clicked() { commands.push(Command::Go(site.url.clone())); }
                                    if icon(ui,&p,Glyph::Close,"Remove saved entry",true,false,22.0) {
                                        commands.push(if shelf == Shelf::Bookmarks { Command::RemoveBookmark(site.url.clone()) } else { Command::RemoveHistory(site.url.clone()) });
                                    }
                                });
                                ui.label(RichText::new(site.url.chars().take(30).collect::<String>()).size(11.0).color(p.muted));
                            });
                            ui.add_space(4.0);
                        }
                    });
                });
        }

        if self.shelf.is_none() && current.url.as_str() == HOME && !private && root.ctx().content_rect().width() >= 1200.0 {
            egui::Panel::right("workspace_context").default_size(292.0).resizable(false)
                .frame(egui::Frame::default().inner_margin(egui::Margin::symmetric(10,12)))
                .show_inside(root, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    surface(ui,&p,false,16,egui::Margin::same(14),|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("Open tabs").size(20.0).strong());
                        for (i,tab) in tabs.iter().enumerate().take(6) {
                            if ui.add_sized([ui.available_width(),36.0],egui::Button::new(tab_caption(tab)).selected(i==selected)).on_hover_text(tab.label()).clicked() {
                                commands.push(Command::Select(i));
                            }
                        }
                        if ui.add_sized([ui.available_width(),34.0],egui::Button::new("+  New tab")).clicked() { commands.push(Command::NewTab); }
                    });
                    surface(ui,&p,false,16,egui::Margin::same(14),|ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new("Recent history").size(20.0).strong());
                        if profile.history.is_empty() { ui.label(RichText::new("Pages you visit will appear here.").color(p.muted)); }
                        for site in profile.history.iter().take(5) {
                            let label = if site.title.is_empty() { &site.url } else { &site.title };
                            if ui.add_sized([ui.available_width(),32.0],egui::Button::new(label.chars().take(30).collect::<String>())).on_hover_text(&site.url).clicked() {
                                commands.push(Command::Go(site.url.clone()));
                            }
                        }
                        if ui.button("View history").clicked() { commands.push(Command::Shelf(Shelf::History)); }
                    });
                });
        }

        let rect = root.available_rect_before_wrap();
        self.viewport = None;

        if current.url.as_str() == HOME {
            egui::CentralPanel::default().frame(egui::Frame::default().inner_margin(egui::Margin::same(12)))
                .show_inside(root, |ui| {
                    let compact = ui.available_height() < 450.0;
                    egui::ScrollArea::vertical().id_salt("workspace-scroll").auto_shrink([false,false]).show(ui, |ui| {
                        surface(ui,&p,false,22,egui::Margin::same(if compact {12} else {24}),|ui| {
                            ui.set_width(ui.available_width());
                            ui.add_space(if compact {4.0} else {24.0});
                            ui.vertical_centered(|ui| {
                                brand(ui, &p, if compact {38.0} else {70.0});
                                ui.label(RichText::new(if private { "Private browsing" } else { "Luminary" }).size(if compact {30.0} else {44.0}).color(p.ink).strong());
                                if private { ui.label("Separate session · No saved browser history"); }
                                ui.add_space(if compact {10.0} else {24.0});
                            });
                            let width = ui.available_width().min(660.0);
                            let inset = ((ui.available_width()-width)/2.0).max(0.0);
                            ui.horizontal(|ui| {
                                ui.add_space(inset);
                                let focus_id = egui::Id::new("home-search");
                                surface(ui,&p,true,26,egui::Margin::symmetric(9,5), |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        icon(ui,&p,Glyph::Search,"Search the web",false,false,38.0);
                                        let editor = ui.add_sized([(width-110.0).max(55.0),44.0],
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
                            });
                            ui.add_space(if compact {10.0} else {28.0});
                        });
                        ui.add_space(12.0);
                        if private {
                            ui.label("Private browsing does not hide your activity from websites or your network.");
                        } else {
                            surface(ui,&p,false,16,egui::Margin::same(14),|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new("Quick actions").size(20.0).strong());
                                ui.add_space(6.0);
                                let tile_width = if compact {76.0} else {90.0};
                                ui.horizontal_wrapped(|ui| {
                                    for (label, glyph, command) in [
                                        ("New tab",Glyph::Plus,Command::NewTab),
                                        ("New window",Glyph::Window,Command::NewWindow),
                                        ("History",Glyph::History,Command::Shelf(Shelf::History)),
                                        ("Bookmarks",Glyph::Bookmark,Command::Shelf(Shelf::Bookmarks)),
                                        ("Private",Glyph::Private,Command::PrivateWindow),
                                        ("Settings",Glyph::Settings,Command::ToggleSettings),
                                    ] {
                                        surface(ui,&p,false,12,egui::Margin::same(6),|ui| {
                                            ui.allocate_ui_with_layout(Vec2::new(tile_width,70.0),egui::Layout::top_down(egui::Align::Center),|ui| {
                                                let icon_clicked = icon(ui,&p,glyph,label,true,false,34.0);
                                                let text_clicked = ui.add_sized([tile_width,28.0],egui::Button::new(label).frame(false)).clicked();
                                                if icon_clicked || text_clicked { commands.push(command); }
                                            });
                                        });
                                    }
                                });
                            });
                            if !compact {
                                ui.add_space(12.0);
                                surface(ui,&p,false,16,egui::Margin::same(14),|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new("Bookmarks").size(20.0).strong());
                                    if profile.bookmarks.is_empty() { ui.label(RichText::new("Save a page using the bookmark icon in the toolbar.").color(p.muted)); }
                                    ui.horizontal_wrapped(|ui| {
                                        for site in profile.bookmarks.iter().take(6) {
                                            let label = if site.title.is_empty() { &site.url } else { &site.title };
                                            if ui.add_sized([132.0,46.0],egui::Button::new(label.chars().take(18).collect::<String>())).on_hover_text(&site.url).clicked() {
                                                commands.push(Command::Go(site.url.clone()));
                                            }
                                        }
                                    });
                                });
                            }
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
        if self.settings_open {
            // Never dispatch actions from chrome beneath the modal, including
            // on the first frame before egui has registered its modal layer.
            commands.clear();
            if settings_dialog(root.ctx(), &p, profile.settings, private, current.url.as_str() == HOME, &mut commands) {
                commands.push(Command::ToggleSettings);
            }
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_overlay_preserves_shelf_and_viewport() {
        let mut chrome = Chrome::default();
        let viewport = egui::Rect::from_min_size(egui::pos2(0.0, 100.0), Vec2::new(700.0, 360.0));
        chrome.viewport = Some(viewport);
        chrome.shelf = Some(Shelf::History);
        chrome.menu_open = true;
        chrome.toggle_settings();
        assert!(chrome.settings_open);
        assert!(!chrome.menu_open);
        assert!(!chrome.focus_address);
        assert!(chrome.shelf == Some(Shelf::History));
        assert_eq!(chrome.viewport, Some(viewport));
        chrome.toggle_settings();
        assert!(!chrome.settings_open);
        assert_eq!(chrome.viewport, Some(viewport));
    }

    #[test]
    fn native_backdrop_is_opaque_and_differs_by_theme() {
        let light = Palette::new(false);
        let dark = Palette::new(true);
        for (x,y) in [(0.0,0.0),(0.5,0.5),(1.0,1.0)] {
            let a = material::wallpaper(&light,x,y);
            let b = material::wallpaper(&dark,x,y);
            assert_eq!(a.a(),255);
            assert_eq!(b.a(),255);
            assert!(a.r() > b.r() && a.g() > b.g() && a.b() > b.b());
        }
        assert_ne!(material::wallpaper(&light,0.0,0.0),material::wallpaper(&light,1.0,1.0));
    }
}
