#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[path = "desktop/design.rs"]
mod design;
#[path = "desktop/diagnostics.rs"]
mod diagnostics;

use design::{card, heading, label, Palette};
use diagnostics::{Event, Job, SiteResult, SITES};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Rules,
    Lists,
    Statistics,
    Settings,
    About,
}

const NAV: [(Page, &str, &str); 6] = [
    (Page::Home, "Главная", "⌂"),
    (Page::Rules, "Правила", "≋"),
    (Page::Lists, "Списки", "☷"),
    (Page::Statistics, "Статистика", "▥"),
    (Page::Settings, "Настройки", "⚙"),
    (Page::About, "О программе", "ⓘ"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Starting,
    Running,
    Stopping,
    Complete,
    Cancelled,
    Failed(&'static str),
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Idle => "Готов к проверке",
            Self::Starting => "Запуск диагностики",
            Self::Running => "Диагностика выполняется",
            Self::Stopping => "Остановка",
            Self::Complete => "Проверка завершена",
            Self::Cancelled => "Проверка отменена",
            Self::Failed(_) => "Ошибка диагностики",
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Idle => "Сравните прямой доступ и тестовый транспорт",
            Self::Starting => "Подготовка локального HTTPS-транспорта",
            Self::Running => "Запросы к четырём сайтам выполняются в фоне",
            Self::Stopping => "Ожидание остановки сетевого транспорта",
            Self::Complete => "Результаты доступны ниже и в статистике",
            Self::Cancelled => "Транспорт остановлен",
            Self::Failed(message) => message,
        }
    }
}

struct App {
    logo: egui::TextureHandle,
    page: Page,
    dark: bool,
    state: State,
    job: Option<Job>,
    results: Vec<SiteResult>,
    started_at: Option<Instant>,
    duration: Option<Duration>,
    autorun: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, autorun: bool) -> Self {
        let ctx = &cc.egui_ctx;
        let mut fonts = egui::FontDefinitions::default();
        for path in [
            "C:/Windows/Fonts/segoeui.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ] {
            if let Ok(data) = std::fs::read(path) {
                fonts.font_data.insert(
                    "luminary-ui".to_owned(),
                    egui::FontData::from_owned(data).into(),
                );
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .insert(0, "luminary-ui".to_owned());
                break;
            }
        }
        ctx.set_fonts(fonts);
        let decoded = image::load_from_memory(include_bytes!("../../assets/logo-star.png"))
            .expect("bundled Luminary logo")
            .to_rgba8();
        let size = [decoded.width() as usize, decoded.height() as usize];
        let logo = ctx.load_texture(
            "luminary-star",
            egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw()),
            egui::TextureOptions::LINEAR,
        );
        ctx.set_visuals(egui::Visuals::dark());
        ctx.style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(12.0, 10.0);
            style.spacing.button_padding = Vec2::new(14.0, 9.0);
        });
        Self {
            logo,
            page: Page::Home,
            dark: true,
            state: State::Idle,
            job: None,
            results: Vec::new(),
            started_at: None,
            duration: None,
            autorun,
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.job.is_some() {
            return;
        }
        match diagnostics::launch(ctx.clone()) {
            Ok(job) => {
                self.results.clear();
                self.state = State::Starting;
                self.started_at = Some(Instant::now());
                self.duration = None;
                self.job = Some(job);
            }
            Err(error) => self.state = State::Failed(error),
        }
    }

    fn stop(&mut self) {
        if let Some(job) = &mut self.job {
            if let Some(cancel) = job.cancel.take() {
                let _ = cancel.send(());
                self.state = State::Stopping;
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut pending = Vec::new();
        let mut disconnected = false;
        if let Some(job) = &self.job {
            loop {
                match job.events.try_recv() {
                    Ok(event) => pending.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        for event in pending {
            match event {
                Event::Ready => {
                    if self.state != State::Stopping {
                        self.state = State::Running;
                    }
                }
                Event::Sample(sample) => self.results.push(sample),
                Event::Finished => self.finish(State::Complete),
                Event::Cancelled => self.finish(State::Cancelled),
                Event::Failed(error) => self.finish(State::Failed(error)),
            }
        }
        if disconnected && self.job.is_some() {
            self.finish(State::Failed("Соединение с сетевым worker потеряно"));
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn finish(&mut self, state: State) {
        self.duration = self.started_at.take().map(|started| started.elapsed());
        self.state = state;
        self.job = None;
    }

    fn elapsed(&self) -> String {
        if let Some(duration) = self.started_at.map(|t| t.elapsed()).or(self.duration) {
            format!(
                "{:02}:{:02}",
                duration.as_secs() / 60,
                duration.as_secs() % 60
            )
        } else {
            "—".to_owned()
        }
    }

    fn status(&mut self, ui: &mut egui::Ui, p: Palette) {
        let active = self.state == State::Running;
        let running = self.job.is_some();
        let can_click = self.state != State::Stopping;
        let status_color = match self.state {
            State::Running => p.success,
            State::Failed(_) => p.danger,
            _ => p.gold,
        };
        let mut command = false;
        card(ui, p, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                command |= design::power(ui, active, p, can_click).clicked();
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(self.state.label())
                            .size(24.0)
                            .strong()
                            .color(status_color),
                    );
                    label(ui, self.state.detail(), 14.0, p.muted);
                    ui.horizontal_wrapped(|ui| {
                        let action = if running {
                            "Остановить"
                        } else {
                            "Запустить проверку"
                        };
                        command |= ui
                            .add_enabled(
                                can_click,
                                egui::Button::new(RichText::new(action).strong().color(p.gold)),
                            )
                            .clicked();
                        label(ui, format!("Время  {}", self.elapsed()), 13.0, p.muted);
                    });
                });
            });
        });
        if command {
            if running {
                self.stop();
            } else {
                self.start(ui.ctx());
            }
        }
    }

    fn metrics(&self, ui: &mut egui::Ui, p: Palette) {
        let responded = self
            .results
            .iter()
            .filter(|r| matches!(r.via.status, Some(200..=299)))
            .count();
        let fragments: u64 = self.results.iter().map(|r| r.fragmented).sum();
        let results = [
            (
                "Проверено",
                format!("{}/{}", self.results.len(), SITES.len()),
            ),
            (
                "HTTP 2xx",
                if self.results.is_empty() {
                    "—".to_owned()
                } else {
                    responded.to_string()
                },
            ),
            (
                "TLS-записи",
                if self.results.is_empty() {
                    "—".to_owned()
                } else {
                    fragments.to_string()
                },
            ),
        ];
        ui.columns(3, |cols| {
            for (column, (title, value)) in cols.iter_mut().zip(results) {
                card(column, p, |ui| {
                    ui.set_min_width(ui.available_width());
                    label(ui, title, 13.0, p.muted);
                    ui.label(RichText::new(value).size(25.0).strong().color(p.text));
                });
            }
        });
    }

    fn current_strategy(ui: &mut egui::Ui, p: Palette) {
        card(ui, p, |ui| {
            ui.set_min_width(ui.available_width());
            heading(ui, "Режим работы", p);
            ui.add_space(5.0);
            egui::Frame::new()
                .fill(if p.dark {
                    Color32::from_rgb(62, 58, 60)
                } else {
                    Color32::from_rgb(241, 231, 217)
                })
                .stroke(egui::Stroke::new(1.0_f32, p.gold))
                .corner_radius(12.0)
                .inner_margin(egui::Margin::same(14))
                .show(ui, |ui| {
                    label(ui, "◉   Экспериментальная TLS-стратегия", 16.0, p.text);
                    label(
                        ui,
                        "Проверка стартовых TLS-записей · 4 тестовых сайта",
                        13.0,
                        p.muted,
                    );
                });
            ui.add_space(8.0);
            label(
                ui,
                "Системный прокси не изменяется. Сертификаты HTTPS проверяются.",
                14.0,
                p.muted,
            );
            label(ui, "Транспорт пока не подключён к браузеру.", 13.0, p.gold);
        });
    }

    fn site_results(&self, ui: &mut egui::Ui, p: Palette) {
        card(ui, p, |ui| {
            ui.set_min_width(ui.available_width());
            heading(ui, "Проверка сайтов", p);
            label(
                ui,
                format!("{} из {} завершено", self.results.len(), SITES.len()),
                13.0,
                p.muted,
            );
            for (i, (name, _)) in SITES.iter().enumerate() {
                ui.add_space(7.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("◈").size(23.0).color(p.gold));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(*name).size(17.0).strong().color(p.text));
                        if let Some(result) = self.results.iter().find(|r| r.index == i) {
                            let tone = match result.via.status {
                                Some(200..=299) => p.success,
                                Some(300..=399) => p.gold,
                                _ => p.danger,
                            };
                            label(
                                ui,
                                format!("{} · {} мс", result.via.label(), result.via.ms),
                                14.0,
                                tone,
                            );
                            label(
                                ui,
                                format!(
                                    "TLS: {} обработано · {} без изменений",
                                    result.fragmented, result.unchanged
                                ),
                                12.0,
                                p.muted,
                            );
                        } else {
                            label(ui, "Нет результата", 13.0, p.muted);
                        }
                    });
                });
            }
        });
    }

    fn chart(&self, ui: &mut egui::Ui, p: Palette) {
        card(ui, p, |ui| {
            ui.set_min_width(ui.available_width());
            heading(ui, "Время ответа", p);
            label(ui, "HTTPS-заголовки, мс", 13.0, p.muted);
            if self.results.is_empty() {
                ui.add_space(24.0);
                label(ui, "Данные появятся после проверки", 14.0, p.muted);
                ui.add_space(24.0);
                return;
            }
            ui.horizontal_wrapped(|ui| {
                label(ui, "● Напрямую", 12.0, p.blue);
                label(ui, "● Через тест", 12.0, p.gold);
            });
            let max = self
                .results
                .iter()
                .flat_map(|x| [x.direct.ms, x.via.ms])
                .max()
                .unwrap_or(1)
                .max(1);
            for result in &self.results {
                ui.add_space(5.0);
                label(ui, SITES[result.index].0, 14.0, p.text);
                for (value, color) in [(result.direct.ms, p.blue), (result.via.ms, p.gold)] {
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 65.0).max(24.0);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(width, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 5.0, p.background);
                        let fill = egui::Rect::from_min_size(
                            rect.min,
                            Vec2::new((width * value as f32 / max as f32).max(1.0), 10.0),
                        );
                        ui.painter().rect_filled(fill, 5.0, color);
                        label(ui, format!("{value}"), 12.0, p.muted);
                    });
                }
            }
        });
    }

    fn center_column(&mut self, ui: &mut egui::Ui, p: Palette) {
        design::hero(ui, p, &self.logo);
        self.status(ui, p);
        self.metrics(ui, p);
        Self::current_strategy(ui, p);
    }

    fn right_column(&self, ui: &mut egui::Ui, p: Palette) {
        self.chart(ui, p);
        self.site_results(ui, p);
    }

    fn home(&mut self, ui: &mut egui::Ui, p: Palette) {
        let width = ui.available_width();
        if width >= 930.0 {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(width - 332.0, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width - 332.0);
                        self.center_column(ui, p);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(320.0, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(320.0);
                        self.right_column(ui, p);
                    },
                );
            });
        } else {
            self.center_column(ui, p);
            self.right_column(ui, p);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.autorun) {
            self.start(ctx);
        }
        self.poll(ctx);
        let p = Palette::new(self.dark);
        let compact = ctx.screen_rect().width() < 850.0;
        egui::TopBottomPanel::top("title")
            .exact_height(60.0)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), Vec2::splat(35.0)));
                    ui.label(RichText::new("Luminary Zapret").size(22.0).color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        label(ui, "Экспериментальная версия", 13.0, p.muted);
                    });
                });
            });
        egui::SidePanel::left("nav")
            .exact_width(if compact { 69.0 } else { 216.0 })
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.background)
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.add_space(8.0);
                for (page, title, glyph) in NAV {
                    if design::nav(ui, title, glyph, self.page == page, p, compact).clicked() {
                        self.page = page;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if !compact {
                        label(ui, "Luminary · v0.1.0", 12.0, p.muted);
                    }
                });
            });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.background).inner_margin(egui::Margin::same(16))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                match self.page {
                    Page::Home => self.home(ui, p),
                    Page::Rules => Self::current_strategy(ui, p),
                    Page::Lists => self.site_results(ui, p),
                    Page::Statistics => {
                        self.metrics(ui, p);
                        self.chart(ui, p);
                        self.site_results(ui, p);
                        label(ui, "Источник: HTTPS-диагностика. Это не скорость воспроизведения видео.", 13.0, p.muted);
                    }
                    Page::Settings => {
                        card(ui, p, |ui| {
                            heading(ui, "Настройки", p);
                            if ui.checkbox(&mut self.dark, "Тёмная тема").changed() {
                                ctx.set_visuals(if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() });
                            }
                            label(ui, "Проверка запускается вручную. Системные параметры и TLS не изменяются.", 14.0, p.muted);
                        });
                    }
                    Page::About => {
                        card(ui, p, |ui| {
                            heading(ui, "Luminary Zapret 0.1.0", p);
                            label(ui, "Нативная экспериментальная HTTPS-диагностика на Rust.", 16.0, p.text);
                            label(ui, "Проверяет доступ к тестовым сайтам напрямую и через локальный транспорт. Не VPN, не готовый системный сервис и не доказательство обхода блокировок.", 14.0, p.muted);
                        });
                    }
                }
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    let autorun = std::env::args().any(|arg| arg == "--autorun-check");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([760.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Luminary Zapret",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, autorun)))),
    )
}
