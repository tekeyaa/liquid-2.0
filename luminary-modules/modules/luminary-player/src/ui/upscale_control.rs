use eframe::egui;
use luminary_player::{
    playback::{Action, Update},
    upscale::{self, BlockReason, Decision, Guard, Mode, Size, Source},
};
use std::time::{Duration, Instant};

pub struct UpscaleControl {
    mode: Mode,
    source: Option<Source>,
    fps: Option<f64>,
    decision: Decision,
    guard: Guard,
    revision: u32,
    configured: bool,
    pending: Option<(bool, Instant)>,
    stats_wait: Option<Instant>,
    next_stats: Instant,
    disable_failed: bool,
}

impl Default for UpscaleControl {
    fn default() -> Self {
        Self {
            mode: Mode::Off, source: None, fps: None, decision: Decision::Off,
            guard: Guard::default(), revision: 0, configured: false,
            pending: None, stats_wait: None, next_stats: Instant::now(), disable_failed: false,
        }
    }
}

impl UpscaleControl {
    pub fn new_session(&mut self) {
        let mode = self.mode;
        let revision = self.revision;
        *self = Self { mode, revision, ..Self::default() };
    }
    pub fn event(&mut self, update: &Update) {
        match update {
            Update::VideoSource(s) => self.source = *s,
            Update::VideoFps(fps) => self.fps = *fps,
            Update::UpscaleApplied { revision, enabled, ok } if *revision == self.revision => {
                if self.pending.is_some_and(|(desired, _)| desired == *enabled) {
                    self.pending = None;
                    if *ok {
                        self.configured = *enabled;
                        self.stats_wait = None;
                        self.guard.last_stats = None;
                        self.next_stats = Instant::now() + Duration::from_secs(2);
                    } else {
                        self.guard.blocked = Some(BlockReason::DriverRejected);
                        if !*enabled { self.disable_failed = true; }
                        // A failed enable may have partially applied. Ask for explicit removal.
                        self.configured = true;
                    }
                }
            }
            Update::UpscaleSuspended { revision, ok } if *revision == self.revision => {
                self.pending = None;
                self.stats_wait = None;
                self.guard.last_stats = None;
                if *ok { self.configured = false; }
                else { self.guard.blocked = Some(BlockReason::DriverRejected); self.disable_failed = true; }
            }
            Update::UpscaleStats { revision, stats } if *revision == self.revision && self.stats_wait.is_some() => {
                self.stats_wait = None;
                if self.configured && self.pending.is_none() {
                    self.guard.accept(*stats, self.fps);
                }
            }
            _ => {}
        }
    }
    pub fn command_failed(&mut self, action: &Action) {
        match action {
            Action::SetUpscale { enabled, .. } => {
                self.pending = None;
                self.guard.blocked = Some(BlockReason::CommandTimeout);
                if !*enabled { self.disable_failed = true; }
                self.configured = true;
            }
            Action::UpscaleStats { .. } => {
                self.stats_wait = None;
                self.guard.accept(None, self.fps);
            }
            _ => {}
        }
    }
    pub fn tick(&mut self, viewport: Size, visible: bool, playing: bool) -> Option<Action> {
        self.decision = upscale::decide(self.mode, self.source, viewport, visible);
        let now = Instant::now();
        if let Some((enabled, start)) = self.pending {
            if now.duration_since(start) < Duration::from_secs(4) {
                // Invalidate a pending enable immediately if visibility or mode changed.
                if enabled && (!self.decision.enabled() || self.guard.blocked.is_some()) {
                    self.pending = None;
                    self.configured = true;
                } else { return None; }
            } else {
                self.pending = None;
                self.guard.blocked = Some(BlockReason::CommandTimeout);
                self.configured = true;
                if !enabled { self.disable_failed = true; }
            }
        }
        let desired = self.decision.enabled() && self.guard.blocked.is_none();
        if desired != self.configured && !self.disable_failed {
            self.revision = self.revision.wrapping_add(1);
            self.pending = Some((desired, now));
            self.stats_wait = None;
            self.guard.last_stats = None;
            return Some(Action::SetUpscale { enabled: desired, revision: self.revision });
        }
        if !desired || !playing || !self.configured { return None; }
        if let Some(start) = self.stats_wait {
            if now.duration_since(start) < Duration::from_secs(3) { return None; }
            self.stats_wait = None;
            self.guard.accept(None, self.fps);
        }
        if now >= self.next_stats && self.guard.blocked.is_none() {
            self.stats_wait = Some(now);
            self.next_stats = now + Duration::from_secs(1);
            return Some(Action::UpscaleStats { revision: self.revision });
        }
        None
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let old = self.mode;
        egui::ComboBox::from_id_salt("luminary-ai-upscale")
            .selected_text(match self.mode { Mode::Off => "AI: выкл.", Mode::Eco => "AI: авто / экономия", Mode::Quality => "AI: 4K" })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.mode, Mode::Off, "Выкл.");
                ui.selectable_value(&mut self.mode, Mode::Eco, "Авто / экономия");
                ui.selectable_value(&mut self.mode, Mode::Quality, "4K / повышенный бюджет");
            });
        if old != self.mode {
            self.guard.reset();
            self.disable_failed = false;
        }
        let status = if self.disable_failed {
            "Не удалось отключить AI; переоткройте файл".to_owned()
        } else if let Some(reason) = self.guard.blocked {
            match reason {
                BlockReason::DriverRejected => "AI отключается: драйвер отклонил команду",
                BlockReason::NoTelemetry => "AI отключается: нет подтверждения GPU",
                BlockReason::OverBudget => "AI отключается: не хватает скорости GPU",
                BlockReason::CommandTimeout => "AI отключается: нет ответа движка",
            }.to_owned()
        } else if self.pending.is_some() {
            "AI: переключение…".to_owned()
        } else if let Some(s) = self.guard.last_stats.filter(|s| s.shader_passes > 0) {
            format!("ArtCNN: {:.1} мс (GPU)", s.shader_ms)
        } else {
            match self.decision {
                Decision::Off => "AI выключен".to_owned(),
                Decision::Hidden => "AI приостановлен".to_owned(),
                Decision::NoVideo => "AI: ожидает видео".to_owned(),
                Decision::Hdr => "AI: HDR не поддержан".to_owned(),
                Decision::NotUpscaling => "AI: масштабирование не требуется".to_owned(),
                Decision::InputTooLarge => "AI: исходное разрешение слишком велико".to_owned(),
                Decision::Budget { estimated_mib } => format!("AI: оценка текстур {estimated_mib} МиБ выше бюджета"),
                Decision::Enable { .. } if self.configured => "AI: ожидает подтверждение GPU".to_owned(),
                Decision::Enable { .. } => "AI: готов к запуску".to_owned(),
            }
        };
        ui.label(egui::RichText::new(status).small())
            .on_hover_text("ArtCNN x2: расход текстур оценочный, не измерение VRAM. При сбое используется обычное воспроизведение, если отключение подтверждено.");
    }
}
