mod stages;
mod review;
type Details = Vec<(&'static str, String)>;
use eframe::egui::{self, Color32, RichText};
use luminary_zapret::adaptive::{self, Failure, Sample};
use luminary_zapret::policy::{Decision, Route};
use std::sync::mpsc::{self, Receiver};
use tokio::sync::oneshot;

const GOLD: Color32 = Color32::from_rgb(225, 188, 118);
const GREEN: Color32 = Color32::from_rgb(119, 207, 165);
const MUTED: Color32 = Color32::from_rgb(150, 155, 162);

struct Report {
    name: &'static str,
    observations: Vec<Sample>,
    decision: Decision,
}

enum Event {
    Report(Report),
    Detail(&'static str, String),
    Begin(Option<i64>),
    Done(&'static str),
}

struct ProbeApp {
    app: android_activity::AndroidApp,
    network: Option<i64>,
    last: Option<(Option<i64>, std::time::Instant, Details)>,
    previous: Details,
    details: Vec<(&'static str, String)>,
    logo: Option<egui::TextureHandle>,
    reports: Vec<Report>,
    events: Option<Receiver<Event>>,
    cancel: Option<oneshot::Sender<()>>,
    status: &'static str,
}

impl ProbeApp {
    fn new(app: android_activity::AndroidApp, cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(18, 19, 23);
        visuals.window_fill = Color32::from_rgb(25, 27, 32);
        visuals.selection.bg_fill = Color32::from_rgb(84, 68, 42);
        ctx.set_visuals(visuals);
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 10.0);
        style.spacing.interact_size.y = 44.0;
        ctx.set_style(style);
        let logo = image::load_from_memory(include_bytes!(
            "../../luminary-modules/modules/luminary-zapret/assets/logo-star.png"
        ))
        .ok()
        .map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            ctx.load_texture(
                "luminary-star",
                egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                egui::TextureOptions::LINEAR,
            )
        });
        Self {
            app, network: None, last: None, previous: Vec::new(), details: Vec::new(), logo,
            reports: Vec::new(),
            events: None,
            cancel: None,
            status: "Готов к проверке",
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        let (cancel, mut cancelled) = oneshot::channel();
        let ctx = ctx.clone();
        let app = self.app.clone();
        let worker = std::thread::Builder::new()
            .name("network-probe".to_owned())
            .spawn(move || {
                let status = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime.block_on(async {
                    let mut restarts = 0;
                    loop {
                        let initial = current_network(&app);
                        let _ = tx.send(Event::Begin(initial));
                        ctx.request_repaint();
                        let changed = async {
                            loop {
                                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                                if initial.is_some() && current_network(&app) != initial { break; }
                            }
                        };
                        let status = tokio::select! {
                            biased;
                            _ = changed => {
                                if restarts >= 1 {
                                    let _ = tx.send(Event::Begin(None));
                                    break "Сеть нестабильна. Повторите проверку";
                                }
                                restarts += 1;
                                continue;
                            },
                            _ = &mut cancelled => "Проверка отменена",
                            result = async {
                            let routes = adaptive::run(|name, observations, decision| {
                                let _ = tx.send(Event::Report(Report {
                                    name, observations, decision,
                                }));
                                ctx.request_repaint();
                            });
                            let trace = async {
                                let one = |name, host, path| {
                                    let sender = tx.clone();
                                    let repaint = ctx.clone();
                                    async move {
                                        let data = stages::diagnose(host, path).await;
                                        let _ = sender.send(Event::Detail(name, data));
                                        repaint.request_repaint();
                                    }
                                };
                                tokio::join!(
                                    one("YouTube", "www.youtube.com", "/"),
                                    one("Instagram", "www.instagram.com", "/"),
                                    one("Discord Gateway API", "discord.com", "/api/v10/gateway"),
                                    one("Example", "example.com", "/"),
                                    one("MP4 · MDN", "interactive-examples.mdn.mozilla.net", "/media/cc0-videos/flower.mp4"),
                                    one("Превью YouTube", "i.ytimg.com", "/vi/M7lc1UVf-VE/default.jpg")
                                );
                            };
                            tokio::join!(routes, trace).0
                            } => if result.is_ok() {
                                "Проверка завершена"
                            } else {
                                "Ошибка запуска или завершения проверки"
                            },
                        };
                        if status == "Проверка завершена" && initial.is_some() && current_network(&app) != initial {
                            if restarts == 0 { restarts += 1; continue; }
                            let _ = tx.send(Event::Begin(None));
                            break "Сеть изменилась. Повторите проверку";
                        }
                        break status;
                    }
                    }),
                    Err(_) => "Не удалось запустить сетевой модуль",
                };
                log::info!("Diagnostic worker finished: {status}");
                let _ = tx.send(Event::Done(status));
                ctx.request_repaint();
            });
        if worker.is_err() {
            self.status = "Не удалось запустить проверку";
            return;
        }
        self.reports.clear(); self.details.clear();
        self.events = Some(rx);
        self.cancel = Some(cancel);
        self.status = "Проверяю соединения…";
    }

    fn receive(&mut self) {
        let mut done = None;
        if let Some(rx) = &self.events {
            loop {
                match rx.try_recv() {
                    Ok(Event::Begin(net)) => {
                        self.network = net;
                        self.details.clear();
                        self.reports.clear();
                        self.previous.clear();
                        if let Some((old, when, details)) = &self.last {
                            if review::reuse(*old, net, when.elapsed().as_secs()) {
                                self.previous = details.clone();
                            } else { self.last = None; }
                        }
                    }
                    Ok(Event::Report(report)) => self.reports.push(report),
                    Ok(Event::Detail(name, data)) => self.details.push((name, data)),
                    Ok(Event::Done(status)) => {
                        done = Some(status);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        done = Some("Сетевой модуль остановился");
                        break;
                    }
                }
            }
        }
        if let Some(status) = done {
            if status == "Проверка завершена" && self.details.len() == 6 {
                self.last = Some((self.network, std::time::Instant::now(), self.details.clone()));
            }
            self.events = None;
            self.cancel = None;
            self.status = status;
        }
    }
}

impl eframe::App for ProbeApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive();
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.image((logo.id(), egui::vec2(42.0, 42.0)));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new("LUMINARY").size(23.0).strong().color(GOLD));
                        ui.label(RichText::new("ZAPRET · Android 0.3.0").size(15.0).color(MUTED));
                    });
                });
                ui.separator();
                ui.heading("Диагностика сети");
                ui.label("Прямые проверки IPv4 и IPv6, превью YouTube, MP4 с MDN и сравнение маршрутов.");
                if self.events.is_none() {
                    if ui.add_sized(
                        [ui.available_width(), 48.0],
                        egui::Button::new(RichText::new("Проверить сеть").strong().color(Color32::BLACK))
                            .fill(GOLD),
                    ).clicked() {
                        self.start(ctx);
                    }
                } else if ui.add_enabled(
                    self.cancel.is_some(), egui::Button::new("Остановить"),
                ).clicked() {
                    if let Some(cancel) = self.cancel.take() {
                        let _ = cancel.send(());
                    }
                    self.status = "Останавливаю…";
                }
                ui.label(RichText::new(self.status).color(GOLD));
                ui.add(egui::ProgressBar::new(
                    (self.reports.len()+self.details.len()) as f32 / 10.0,
                ).text(format!("{} / {}", self.reports.len()+self.details.len(), 10)));
                if self.events.is_none() && !self.details.is_empty() && ui.button("Копировать отчёт").clicked() {
                    let mut out = String::from("Luminary 0.3.0 · прямые проверки\n");
                    for (name, line) in &self.details {
                        out.push_str(&format!("{name}\n{line}\n"));
                    }
                    if !self.previous.is_empty() {
                        out.push_str("Предыдущая проверка той же сети (<5 мин)\n");
                        for (name,line) in &self.previous {
                            out.push_str(&format!("{name}\n{line}\n"));
                        }
                    }
                    out.push_str("Сравнение маршрутов · HTTP 2xx / попытки · лучшее время до заголовков\n");
                    for r in &self.reports {
                        for route in [Route::Direct, Route::Early, Route::Midpoint] {
                            let samples: Vec<_> = r.observations.iter().map(|s|s.observation).filter(|o|o.route == route).collect();
                            let good: Vec<_> = samples.iter().filter(|o|o.is_candidate_success()).map(|o|o.elapsed_ms).collect();
                            let best = good.iter().min().map(|ms|format!("{ms} мс")).unwrap_or_else(||"—".into());
                            out.push_str(&format!("{} {} {}/{} {}\n",r.name,route.label(),good.len(),samples.len(),best));
                        }
                    }
                    out.push_str("Все попытки\n");
                    for r in &self.reports {
                        out.push_str(&format!("{} {:?}\n",r.name,r.decision));
                        for s in &r.observations {
                            let o = s.observation;
                            let code = o.status.map(|v|v.to_string()).unwrap_or_else(||format!("{:?}",s.failure));
                            out.push_str(&format!("{} {} {}ms applied={}\n",o.route.label(),code,o.elapsed_ms,o.applied));
                        }
                    }
                    self.status = if clipboard(&self.app, &out) { "Отчёт скопирован" } else { "Ошибка копирования" };
                }
                if !self.previous.is_empty() {
                    ui.collapsing("Предыдущий замер в этой сети", |ui| {
                        for (name,line) in &self.previous { ui.strong(*name); ui.label(line.as_str()); }
                    });
                }
                for (name,data) in self.details.iter().filter(|d| matches!(d.0,"Превью YouTube" | "MP4 · MDN")) {
                    ui.strong(*name);
                    ui.label(data.as_str());
                }
                for (name, _) in adaptive::SITES {
                    egui::Frame::group(ui.style())
                        .fill(Color32::from_rgb(25, 27, 32))
                        .show(ui, |ui| {
                            ui.set_min_width((ui.available_width() - 12.0).max(0.0));
                            ui.label(RichText::new(*name).size(18.0).strong());
                            if let Some((_,line)) = self.details.iter().find(|d| d.0 == *name) {
                                ui.label(line.as_str());
                            }
                            if let Some(report) = self.reports.iter().find(|r| r.name == *name) {
                                for route in [Route::Direct, Route::Early, Route::Midpoint] {
                                    ui.label(RichText::new(match route {
                                        Route::Direct => "Прямое соединение",
                                        Route::Early => "TLS early",
                                        Route::Midpoint => "TLS midpoint",
                                    }).color(MUTED));
                                    for sample in report.observations.iter().filter(|s| s.observation.route == route) {
                                        let obs = sample.observation;
                                        let status = obs.status.map_or_else(
                                            || match sample.failure {
                                                Some(Failure::Timeout) => "Тайм-аут",
                                                Some(Failure::Reset) => "Сброс соединения",
                                                Some(Failure::Refused) => "Соединение отклонено",
                                                Some(Failure::Closed) => "Соединение закрыто",
                                                Some(Failure::Tls) => "Ошибка TLS",
                                                Some(Failure::Connect) => "Ошибка подключения",
                                                Some(Failure::Request) => "Ошибка запроса",
                                                None => "Нет ответа",
                                            }.to_owned(),
                                            |code| format!("HTTP {code}"),
                                        );
                                        let applied = if route != Route::Direct {
                                            if obs.applied { " · TLS изменён" } else { " · TLS без изменений" }
                                        } else { "" };
                                        ui.label(RichText::new(format!(
                                            "{status} · {} мс{applied}", obs.elapsed_ms
                                        )).color(if obs.is_candidate_success() { GREEN } else { MUTED }));
                                    }
                                }
                                let result = match report.decision {
                                    Decision::KeepDirect => "Прямое соединение работает".to_owned(),
                                    Decision::Candidate(route) => format!("Кандидат: {}", route.label()),
                                    Decision::Inconclusive => {
                                        if report.observations.iter().any(|s| {
                                            s.observation.route == Route::Direct
                                                && s.observation.is_candidate_success()
                                        }) {
                                            "Прямое соединение нестабильно".to_owned()
                                        } else {
                                            "Нет надёжного кандидата".to_owned()
                                        }
                                    },
                                };
                                ui.label(RichText::new(result).color(GOLD).strong());
                            } else {
                                ui.label(RichText::new("Ожидает проверки").color(MUTED));
                            }
                        });
                }
                ui.separator();
                ui.label(RichText::new("Только диагностика. Не меняет системную сеть, не открывает сайты и не проверяет воспроизведение видео. TLS-проверка включена.").small().color(MUTED));
                ui.add_space(20.0);
            });
        });
    }
}

impl Drop for ProbeApp {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(());
        }
    }
}

#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_tag("LuminaryZapret"));
    let options = eframe::NativeOptions {
        android_app: Some(app.clone()),
        ..Default::default()
    };
    if let Err(error) = eframe::run_native(
        "Luminary Zapret",
        options,
        Box::new(move |cc| Ok(Box::new(ProbeApp::new(app, cc)))),
    ) {
        log::error!("GUI startup failed: {error}");
    }
}

fn clipboard(app: &android_activity::AndroidApp, text: &str) -> bool {
    use jni::objects::{JObject,JValue};
    // The NativeActivity global reference belongs to AndroidApp and is
    // borrowed only while the activity is alive. Release local refs per call.
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else { return false };
    let Ok(mut env) = vm.attach_current_thread() else { return false };
    let result: jni::errors::Result<()> = env.with_local_frame(12, |env| {
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        let key = env.new_string("clipboard")?;
        let manager = env.call_method(&activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&key)])?.l()?;
        let label = env.new_string("Luminary")?;
        let body = env.new_string(text)?;
        let clip = env.call_static_method("android/content/ClipData","newPlainText",
            "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
            &[JValue::Object(&label), JValue::Object(&body)])?.l()?;
        env.call_method(manager,"setPrimaryClip","(Landroid/content/ClipData;)V",&[JValue::Object(&clip)])?;
        Ok(())
    });
    if result.is_err() { let _ = env.exception_clear(); }
    result.is_ok()
}

// Only compare the Android network handle in RAM. Never include it in reports.
fn current_network(app:&android_activity::AndroidApp) -> Option<i64> {
    use jni::objects::{JObject,JValue};
    // AndroidApp owns the VM and activity reference for the lifetime of this borrow.
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let result: jni::errors::Result<i64> = env.with_local_frame(10, |env| {
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        let key = env.new_string("connectivity")?;
        let manager = env.call_method(&activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&key)])?.l()?;
        let network = env.call_method(manager,"getActiveNetwork","()Landroid/net/Network;",&[])?.l()?;
        if network.is_null() { return Ok(0); }
        env.call_method(network,"getNetworkHandle","()J",&[])?.j()
    });
    if result.is_err() { let _ = env.exception_clear(); }
    result.ok()
}
