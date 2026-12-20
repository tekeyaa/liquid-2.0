mod components;
mod host;
mod material;
mod theme;
mod upscale_control;

use eframe::egui::{self, Align, Color32, Layout, RichText, Vec2};
use luminary_player::{
    playback::{mpv::MpvPort, Action, Phase, PlaybackPort, PlayerState, Update},
    queue::Queue,
    upscale::Size,
};
use std::{path::{Path, PathBuf}, sync::mpsc::{self, Receiver}, time::Duration};

pub fn run(managed: bool) -> eframe::Result<()> {
    let logo = image::load_from_memory(include_bytes!("../../assets/logo-star.png")).ok().map(|img| img.to_rgba8());
    let icon = logo.as_ref().map(|img| std::sync::Arc::new(egui::IconData {
        rgba: img.as_raw().clone(), width: img.width(), height: img.height(),
    }));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Luminary Player").with_inner_size([1440., 900.]).with_min_inner_size([640., 420.]);
    if let Some(icon) = icon { viewport = viewport.with_icon(icon); }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("Luminary Player", options, Box::new(move |cc| {
        theme::install(&cc.egui_ctx);
        let texture = logo.map(|img| {
            let size = [img.width() as usize, img.height() as usize];
            cc.egui_ctx.load_texture("luminary-original", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR)
        });
        Ok(Box::new(Player::new(texture, managed)))
    }))
}

struct Player {
    port: Option<MpvPort>,
    host: Option<host::VideoHost>,
    host_error: Option<String>,
    queue: Queue,
    state: PlayerState,
    logo: Option<egui::TextureHandle>,
    picker: Option<Receiver<Option<Vec<PathBuf>>>>,
    seek_draft: Option<f64>,
    volume_draft: Option<f64>,
    fullscreen: bool,
    queue_open: bool,
    details_open: bool,
    settings_open: bool,
    material: material::Settings,
    notice: Option<String>,
    managed_pending: bool,
    host_exit: Option<Receiver<()>>,
    upscale: upscale_control::UpscaleControl,
}

impl Player {
    fn new(logo: Option<egui::TextureHandle>, managed: bool) -> Self {
        let host_exit = if managed {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                use std::io::Read;
                let _ = std::io::stdin().read(&mut [0u8; 1]);
                let _ = tx.send(());
            });
            Some(rx)
        } else { None };
        Self { port: None, host: None, host_error: None, queue: Queue::default(), state: PlayerState::default(),
            logo, picker: None, seek_draft: None, volume_draft: None, fullscreen: false, queue_open: false, details_open: false, settings_open: false, material: Default::default(), notice: None, managed_pending: managed, host_exit, upscale: Default::default() }
    }
    fn initialize(&mut self, frame: &eframe::Frame) {
        if self.host.is_some() || self.host_error.is_some() { return; }
        match host::VideoHost::new(frame) {
            Ok(host) => {
                self.port = Some(MpvPort::spawn(host.id()));
                self.host = Some(host);
                if self.managed_pending {
                    self.send(Action::Prepare);
                    if self.notice.is_some() { self.report_ready(false); }
                }
            }
            Err(e) => {
                self.host_error = Some(format!("Ошибка видеоокна: {e}"));
                self.report_ready(false);
            }
        }
    }
    fn report_ready(&mut self, ready: bool) {
        if !self.managed_pending { return; }
        self.managed_pending = false;
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&[if ready { b'R' } else { b'E' }]);
        let _ = out.flush();
    }
    fn send(&mut self, action: Action) {
        let result = if let Some(port) = self.port.as_mut() { port.send(self.state.session, action) }
            else { Err(self.host_error.clone().unwrap_or_else(|| "Медиадвижок недоступен".into())) };
        if let Err(e) = result { self.notice = Some(e); }
    }
    fn open(&mut self, index: usize) {
        if let Some(path) = self.queue.select(index) {
            self.state.begin();
            self.upscale.new_session();
            self.seek_draft = None;
            self.notice = None;
            let action = Action::Open { path, volume: self.state.volume, muted: self.state.muted, repeat: self.state.repeat };
            let result = self.port.as_mut().ok_or_else(|| self.host_error.clone().unwrap_or("Медиадвижок недоступен".into()))
                .and_then(|port| port.send(self.state.session, action));
            if let Err(e) = result { self.state.phase = Phase::Error(e); }
        }
    }
    fn stop(&mut self) {
        self.state.stop();
        self.upscale.new_session();
        self.send(Action::Stop);
    }
    fn move_play(&mut self, forward: bool) {
        if let Some(i) = self.queue.adjacent(forward) { self.open(i); }
    }
    fn toggle(&mut self) {
        match self.state.phase {
            Phase::Playing => self.send(Action::Pause(true)),
            Phase::Paused => self.send(Action::Pause(false)),
            Phase::Ended | Phase::Error(_) | Phase::Idle => {
                if let Some(i) = self.queue.active().or_else(|| (!self.queue.items().is_empty()).then_some(0)) { self.open(i); }
                else { self.pick(); }
            }
            Phase::Loading => {}
        }
    }
    fn pick(&mut self) {
        if self.picker.is_some() || self.managed_pending { return; }
        let (tx, rx) = mpsc::channel();
        self.picker = Some(rx);
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .set_title("Добавить локальные медиафайлы")
                .add_filter("Видео и аудио", &["mp4","mkv","webm","mov","avi","m4v","mp3","flac","wav","ogg","opus","m4a","aac"])
                .pick_files();
            let _ = tx.send(result);
        });
    }
    fn poll(&mut self) {
        let mut events = Vec::new();
        if let Some(port) = self.port.as_mut() {
            for _ in 0..256 {
                if let Some(e) = port.poll() { events.push(e); } else { break; }
            }
        }
        for event in events {
            if event.session == self.state.session { self.upscale.event(&event.update); }
            if self.managed_pending {
                match &event.update {
                    Update::Ready if event.session == self.state.session => {
                        self.report_ready(true);
                        continue;
                    }
                    Update::Failed(e) if event.session == self.state.session => {
                        self.notice = Some(e.clone());
                        self.report_ready(false);
                        continue;
                    }
                    _ => {}
                }
            }
            let ended = matches!(event.update, Update::Ended);
            if self.state.apply(event) {
                if ended {
                    if self.queue.adjacent(true).is_some() { self.move_play(true); }
                    else { self.upscale.new_session(); self.send(Action::Stop); }
                } else if matches!(self.state.phase, Phase::Error(_)) {
                    self.upscale.new_session();
                    self.send(Action::Stop);
                }
            }
        }
        let picked = self.picker.as_ref().map(|r| r.try_recv());
        match picked {
            Some(Ok(files)) => {
                self.picker = None;
                if let Some(files) = files {
                    let dormant = matches!(self.state.phase, Phase::Idle | Phase::Ended | Phase::Error(_));
                    if let Some(first) = self.queue.extend(files) {
                        if dormant { self.open(first); }
                    }
                }
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => { self.picker = None; self.notice = Some("Диалог выбора файла закрыт с ошибкой".into()); }
            _ => {}
        }
    }
    fn fullscreen(&mut self, ctx: &egui::Context, value: bool) {
        if value && !self.state.active() { return; }
        self.fullscreen = value;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(value));
    }
    fn keyboard(&mut self, ctx: &egui::Context) {
        let (open, play, mute, full, escape, left, right) = ctx.input(|i| (
            i.modifiers.ctrl && i.key_pressed(egui::Key::O), i.key_pressed(egui::Key::Space),
            i.key_pressed(egui::Key::M), i.key_pressed(egui::Key::F), i.key_pressed(egui::Key::Escape),
            i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight),
        ));
        if open { self.pick(); }
        if play && ctx.memory(|m| m.focused().is_none()) { self.toggle(); }
        if mute { self.mute(); }
        if full { self.fullscreen(ctx, !self.fullscreen); }
        if escape && self.fullscreen { self.fullscreen(ctx, false); }
        if self.state.active() && ctx.memory(|m| m.focused().is_none()) {
            if left || right {
                let t = (self.state.position + if left { -5. } else { 5. }).max(0.);
                self.send(Action::Seek(self.state.duration.map_or(t, |d| t.min(d))));
            }
        }
    }
    fn mute(&mut self) {
        let muted = !self.state.muted;
        if self.state.active() { self.send(Action::Mute(muted)); } else { self.state.muted = muted; }
    }
    fn queue_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.details_open, false, "Плейлист");
            ui.selectable_value(&mut self.details_open, true, "Сведения");
        });
        ui.separator();
        if self.details_open {
            if let Some(path) = self.queue.active().and_then(|i| self.queue.items().get(i)) {
                ui.label(RichText::new(name(path)).size(18.).strong());
                ui.label(RichText::new("Расширение файла").small().color(theme::MUTED));
                ui.label(file_format(path));
                ui.label(RichText::new("Длительность").small().color(theme::MUTED));
                ui.label(self.state.duration.map(time).unwrap_or_else(|| "—".into()));
                ui.label(RichText::new("Позиция").small().color(theme::MUTED));
                ui.label(time(self.state.position));
            } else {
                ui.label(RichText::new("Нет выбранного файла").color(theme::MUTED));
            }
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Файлов: {}", self.queue.items().len())).color(theme::MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(self.picker.is_none(), egui::Button::new("+").min_size(Vec2::splat(32.))).on_hover_text("Добавить файлы").clicked() { self.pick(); }
            });
        });
        ui.separator();
        if self.queue.items().is_empty() {
            ui.label(RichText::new("Добавьте видео или музыку.").color(theme::MUTED));
            return;
        }
        enum QueueAction { Select(usize), Remove(usize), Move(usize, usize) }
        let mut action = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, path) in self.queue.items().iter().enumerate() {
                let selected = self.queue.active() == Some(i);
                let label = format!("{}  {}\n{}", if selected { "▶" } else { "·" }, name(path), file_format(path));
                let text = RichText::new(label).size(14.).color(if selected { theme::GOLD } else { theme::TEXT });
                let response = ui.add_sized([ui.available_width(), 60.], egui::Button::new(text).corner_radius(12).selected(selected).wrap());
                if response.clicked() { action = Some(QueueAction::Select(i)); }
                response.context_menu(|ui| {
                    if ui.button("Воспроизвести").clicked() { action = Some(QueueAction::Select(i)); ui.close_menu(); }
                    if ui.add_enabled(i > 0, egui::Button::new("Выше")).clicked() { action = Some(QueueAction::Move(i, i-1)); ui.close_menu(); }
                    if ui.add_enabled(i+1 < self.queue.items().len(), egui::Button::new("Ниже")).clicked() { action = Some(QueueAction::Move(i, i+1)); ui.close_menu(); }
                    if ui.button("Убрать из очереди").clicked() { action = Some(QueueAction::Remove(i)); ui.close_menu(); }
                });
            }
        });
        match action {
            Some(QueueAction::Select(i)) => self.open(i),
            Some(QueueAction::Move(a,b)) => { self.queue.move_item(a,b); }
            Some(QueueAction::Remove(i)) => {
                if self.queue.active() == Some(i) { self.stop(); }
                self.queue.remove(i);
            }
            None => {}
        }
    }
    fn video_surface(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, rect: egui::Rect) {
                ui.painter().rect_filled(rect, if self.fullscreen { 0. } else { 12. }, Color32::BLACK);
                let show_video = self.state.active() && rect.width() >= 16. && rect.height() >= 16.;
                let scale = ctx.pixels_per_point();
                let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
                if let Some(host) = self.host.as_mut() { host.place(rect, scale, show_video && !minimized); }
                if self.state.active() {
                    let viewport = Size { width: (rect.width() * scale).max(0.) as u32, height: (rect.height() * scale).max(0.) as u32 };
                    if let Some(action) = self.upscale.tick(viewport, show_video && !minimized, matches!(self.state.phase, Phase::Playing)) {
                        if self.port.as_mut().map_or(true, |port| port.send(self.state.session, action.clone()).is_err()) {
                            self.upscale.command_failed(&action);
                        }
                    }
                }
                if !show_video {
                    let message = match &self.state.phase {
                        Phase::Idle if self.managed_pending => "Запуск медиадвижка…",
                        Phase::Loading => "Открытие файла…",
                        Phase::Error(_) => "Не удалось воспроизвести",
                        Phase::Ended => "Воспроизведение завершено",
                        _ => "Ctrl+O — открыть видео или музыку",
                    };
                    if let Some(logo) = &self.logo {
                        let logo_rect = egui::Rect::from_center_size(rect.center() - egui::vec2(0., 40.), Vec2::splat(48.));
                        if rect.height() >= 130. {
                            ui.painter().image(logo.id(), logo_rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)), Color32::from_white_alpha(175));
                        }
                    }
                    ui.painter().with_clip_rect(rect).text(rect.center() + egui::vec2(0., if rect.height() >= 130. { 6. } else { 0. }), egui::Align2::CENTER_CENTER, message,
                        egui::FontId::proportional(16.), theme::MUTED);
                }
    }
    fn controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let current = self.state.position;
        if let Some(duration) = self.state.duration.filter(|_| self.state.active()) {
            let mut value = self.seek_draft.unwrap_or(current).clamp(0., duration);
            let width = ui.available_width();
            let response = ui.scope(|ui| {
                ui.spacing_mut().slider_width = (width - 10.).max(32.);
                ui.add(egui::Slider::new(&mut value, 0.0..=duration).show_value(false))
            }).inner;
            if response.dragged() { self.seek_draft = Some(value); }
            if response.drag_stopped() || (response.changed() && !response.dragged()) {
                self.send(Action::Seek(value)); self.seek_draft = None;
            }
        } else {
            ui.add(egui::ProgressBar::new(0.).desired_width(ui.available_width()));
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} / {}", time(self.seek_draft.unwrap_or(current)), self.state.duration.map(time).unwrap_or_else(|| "—:—".into()))).color(theme::MUTED));
            if self.state.buffering { ui.spinner(); ui.label("Буферизация"); }
        });
        ui.horizontal_wrapped(|ui| {
            if components::transport(ui, "◀◀", "Предыдущий файл", self.queue.adjacent(false).is_some(), false, false).clicked() { self.move_play(false); }
            let playing = matches!(self.state.phase, Phase::Playing);
            if components::transport(ui, if playing { "Ⅱ" } else { "▶" },
                if playing { "Пауза (Space)" } else { "Воспроизвести (Space)" },
                !matches!(self.state.phase, Phase::Loading), true, false).clicked() { self.toggle(); }
            if components::transport(ui, "▶▶", "Следующий файл", self.queue.adjacent(true).is_some(), false, false).clicked() { self.move_play(true); }
            if components::transport(ui, "■", "Остановить / отменить", !matches!(self.state.phase, Phase::Idle), false, false).clicked() { self.stop(); }
            ui.separator();
            if components::transport(ui, if self.state.muted { "×" } else { "♪" }, "Без звука (M)", true, false, self.state.muted).clicked() { self.mute(); }
            let mut vol = self.volume_draft.unwrap_or(self.state.volume);
            let response = ui.scope(|ui| {
                ui.spacing_mut().slider_width = 88.;
                ui.add(egui::Slider::new(&mut vol, 0.0..=100.0).show_value(false))
            }).inner;
            if response.dragged() { self.volume_draft = Some(vol); }
            if response.drag_stopped() || (response.changed() && !response.dragged()) {
                if self.state.active() { self.send(Action::Volume(vol)); } else { self.state.volume = vol; }
                self.volume_draft = None;
            }
            ui.label(RichText::new(format!("{:.0}%", vol)).small().color(theme::MUTED));
            if components::transport(ui, "↻", "Повтор", true, false, self.state.repeat).clicked() {
                self.state.repeat = !self.state.repeat;
                if self.state.active() { self.send(Action::Repeat(self.state.repeat)); }
            }
            if components::transport(ui, "⛶", "Полный экран (F / Esc)", self.state.active(), false, false).clicked() { self.fullscreen(ctx, !self.fullscreen); }
        });
    }
}

impl eframe::App for Player {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.host_exit.as_ref().is_some_and(|rx| rx.try_recv().is_ok()) {
            self.stop();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.initialize(frame);
        self.poll();
        self.keyboard(ctx);
        if self.fullscreen && (self.host.as_ref().is_some_and(|host| host.fullscreen_escape_down())
            || matches!(self.state.phase, Phase::Idle | Phase::Ended | Phase::Error(_))) {
            self.fullscreen(ctx, false);
        }
        theme::motion(ctx, self.material.reduced_motion);
        let width = ctx.screen_rect().width();
        if !self.fullscreen {
            egui::TopBottomPanel::top("title").exact_height(44.).show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(logo) = &self.logo { ui.image((logo.id(), Vec2::splat(28.))); }
                    ui.label(RichText::new("Luminary Player").size(21.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if width < 1100. && ui.add(egui::Button::new("Плейлист").selected(self.queue_open)).clicked() { self.queue_open = !self.queue_open; }
                        if ui.add(egui::Button::new("Вид").selected(self.settings_open)).clicked() { self.settings_open = !self.settings_open; }
                        if ui.add_enabled(self.picker.is_none(), egui::Button::new("Открыть файл")).clicked() { self.pick(); }
                    });
                });
            });
            if self.settings_open {
                egui::TopBottomPanel::top("appearance").show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.material.opaque, "Непрозрачный материал");
                        ui.checkbox(&mut self.material.reduced_motion, "Меньше анимаций");
                        if ui.button("Готово").clicked() { self.settings_open = false; }
                    });
                });
            }
            let material = self.material;
            if width >= 800. && !(width < 1100. && self.queue_open) {
                egui::SidePanel::left("navigation").exact_width(216.).resizable(false).show(ctx, |ui| {
                    material::panel(ui, material, |ui| {
                        ui.label(RichText::new("Сейчас играет").size(18.).strong().color(theme::GOLD));
                        ui.separator();
                        if ui.add_enabled(self.picker.is_none(), egui::Button::new("Добавить файлы").min_size(Vec2::new(150., 36.))).clicked() { self.pick(); }
                        ui.add_space(12.);
                        if let Some(path) = self.queue.active().and_then(|i| self.queue.items().get(i)) {
                            ui.label(RichText::new(file_format(path)).small().color(theme::MUTED));
                            ui.label(RichText::new(name(path)).strong());
                        } else {
                            ui.label(RichText::new("Нет выбранного файла").color(theme::MUTED));
                        }
                        ui.add_space(12.);
                        if ui.add(egui::Button::new("Оформление").selected(self.settings_open)).clicked() {
                            self.settings_open = !self.settings_open;
                        }
                    });
                });
            }
            if width >= 1100. || self.queue_open {
                egui::SidePanel::right("queue").exact_width(if width >= 1100. { 320. } else { 216. }).resizable(false).show(ctx, |ui| {
                    material::panel(ui, material, |ui| self.queue_panel(ui));
                });
            }
        }
        if self.fullscreen {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::BLACK).inner_margin(0))
                .show(ctx, |ui| {
                    let rect = ui.max_rect();
                    self.video_surface(ui, ctx, rect);
                });
        } else {
        let material = self.material;
        egui::CentralPanel::default().show(ctx, |ui| {
            material::panel(ui, material, |ui| {
                let title = self.queue.active().and_then(|i| self.queue.items().get(i)).map(|p| name(p)).unwrap_or_else(|| "Выберите медиафайл".into());
                ui.add(egui::Label::new(RichText::new(title.as_str()).size(20.).strong()).truncate()).on_hover_text(title);
                // Measure the real footer instead of reserving a fixed height:
                // wrapping at small widths, AI telemetry and errors can change it.
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.vertical(|ui| {
                        self.controls(ui, ctx);
                        ui.horizontal_wrapped(|ui| self.upscale.ui(ui));
                        if let Phase::Error(e) = &self.state.phase { ui.colored_label(theme::DANGER, e); }
                        if let Some(e) = self.host_error.as_ref().or(self.notice.as_ref()).or(self.state.warning.as_ref()) {
                            ui.colored_label(theme::DANGER, e);
                        }
                    });
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width().max(1.), ui.available_height().max(1.)),
                        egui::Sense::hover(),
                    );
                    self.video_surface(ui, ctx, rect);
                });
            });
        });
        }
        if self.state.active() || matches!(self.state.phase, Phase::Loading) || self.picker.is_some() || self.host_exit.is_some() {
            ctx.request_repaint_after(Duration::from_millis(if self.fullscreen { 50 } else { 100 }));
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        // Stop decoder before the native video surface is destroyed.
        if let Some(port) = self.port.as_mut() { let _ = port.send(self.state.session, Action::Stop); }
        self.port.take();
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}
fn file_format(path: &Path) -> String {
    path.extension().and_then(|ext| ext.to_str()).filter(|ext| !ext.is_empty())
        .map(|ext| ext.to_uppercase()).unwrap_or_else(|| "Медиафайл".into())
}
fn time(seconds: f64) -> String {
    let secs = seconds.max(0.) as u64;
    if secs >= 3600 { format!("{}:{:02}:{:02}", secs/3600, secs/60%60, secs%60) }
    else { format!("{:02}:{:02}", secs/60, secs%60) }
}
