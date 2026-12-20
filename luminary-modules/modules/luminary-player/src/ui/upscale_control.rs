use eframe::egui;
use luminary_player::{
    playback::{Action, Update},
    upscale::{self, BlockReason, Decision, DropGuard, Effect, Guard, Mode, Size, Source, Transition},
};
use std::time::{Duration, Instant};

pub struct UpscaleControl {
    mode: Mode,
    source: Option<Source>,
    output: Option<Size>,
    native_d3d11: bool,
    dropped: Option<u64>,
    drops: DropGuard,
    fps: Option<f64>,
    decision: Decision,
    guard: Guard,
    revision: u32,
    configured: Option<Effect>,
    pending: Option<(Transition, Instant)>,
    stats_wait: Option<Instant>,
    next_stats: Instant,
    disable_failed: bool,
    rtx_output: Option<Size>,
    missing_rtx_output: u8,
    candidate: Option<(Option<Effect>, Instant)>,
}

impl Default for UpscaleControl {
    fn default() -> Self {
        Self {
            mode: Mode::Off, source: None, output: None, native_d3d11: false, dropped: None,
            drops: DropGuard::default(), fps: None, decision: Decision::Off, guard: Guard::default(),
            revision: 0, configured: None, pending: None, stats_wait: None,
            next_stats: Instant::now(), disable_failed: false, rtx_output: None, missing_rtx_output: 0, candidate: None,
        }
    }
}

impl UpscaleControl {
    pub fn new_session(&mut self) {
        let mode = self.mode;
        let revision = self.revision;
        *self = Self { mode, revision, ..Self::default() };
    }

    fn reset_telemetry(&mut self) {
        self.stats_wait = None;
        self.guard.last_stats = None;
        self.rtx_output = None;
        self.missing_rtx_output = 0;
        self.drops = DropGuard::default();
        self.next_stats = Instant::now() + Duration::from_secs(2);
    }

    fn acknowledge(&mut self, revision: u32, rtx: bool, enabled: bool, ok: bool) {
        if revision != self.revision { return; }
        let Some((transition, _)) = self.pending else { return; };
        let (effect, enabling) = match transition {
            Transition::Enable(effect) => (effect, true),
            Transition::Disable(effect) => (effect, false),
        };
        if enabling != enabled || matches!(effect, Effect::Rtx(_)) != rtx { return; }
        self.pending = None;
        if ok {
            self.configured = enabled.then_some(effect);
            self.reset_telemetry();
        } else {
            // An unsuccessful enable might have partially applied. Require a clear
            // acknowledgement before enabling the other backend.
            self.configured = Some(effect);
            self.guard.blocked = Some(BlockReason::DriverRejected);
            if !enabled { self.disable_failed = true; }
        }
    }

    fn suspended(&mut self, revision: u32, rtx: bool, ok: bool) {
        if revision != self.revision { return; }
        let effect = self.configured.or_else(|| self.pending.map(|(t, _)| match t {
            Transition::Enable(e) | Transition::Disable(e) => e,
        }));
        if !effect.is_some_and(|e| matches!(e, Effect::Rtx(_)) == rtx) { return; }
        self.pending = None;
        self.reset_telemetry();
        if ok { self.configured = None; }
        else {
            self.configured = effect;
            self.guard.blocked = Some(BlockReason::DriverRejected);
            self.disable_failed = true;
        }
    }

    pub fn event(&mut self, update: &Update) {
        match update {
            Update::VideoSource(s) => self.source = *s,
            Update::VideoFps(fps) => self.fps = *fps,
            Update::NativeD3d11(native) => self.native_d3d11 = *native,
            Update::VideoOutput(output) => self.output = *output,
            Update::DroppedFrames(dropped) => self.dropped = *dropped,
            Update::UpscaleApplied { revision, enabled, ok } => self.acknowledge(*revision, false, *enabled, *ok),
            Update::RtxApplied { revision, enabled, ok } => self.acknowledge(*revision, true, *enabled, *ok),
            Update::UpscaleSuspended { revision, ok } => self.suspended(*revision, false, *ok),
            Update::RtxSuspended { revision, ok } => self.suspended(*revision, true, *ok),
            Update::UpscaleStats { revision, stats } if *revision == self.revision && self.stats_wait.is_some() => {
                self.stats_wait = None;
                if self.configured == Some(Effect::ArtCnn) && self.pending.is_none() {
                    self.guard.accept(*stats, self.fps);
                }
            }
            _ => {}
        }
    }

    fn fail_transition(&mut self, transition: Transition) {
        self.pending = None;
        self.guard.blocked = Some(BlockReason::CommandTimeout);
        match transition {
            Transition::Enable(effect) => self.configured = Some(effect),
            Transition::Disable(effect) => {
                self.configured = Some(effect);
                self.disable_failed = true;
            }
        }
    }

    pub fn command_failed(&mut self, action: &Action) {
        match action {
            Action::SetUpscale { .. } | Action::SetRtx { .. } => {
                if let Some((transition, _)) = self.pending { self.fail_transition(transition); }
            }
            Action::UpscaleStats { .. } => {
                self.stats_wait = None;
                self.guard.accept(None, self.fps);
            }
            _ => {}
        }
    }

    fn desired(&self) -> Option<Effect> {
        if self.guard.blocked.is_some() { return None; }
        match self.decision {
            Decision::Enable { .. } => Some(Effect::ArtCnn),
            Decision::Rtx { scale } => Some(Effect::Rtx(scale)),
            _ => None,
        }
    }

    pub fn tick(&mut self, viewport: Size, visible: bool, playing: bool) -> Option<Action> {
        if matches!(self.configured, Some(Effect::Rtx(_))) && !self.native_d3d11 {
            // Prevent a re-enable loop if adding the filter causes decoder fallback.
            self.guard.blocked = Some(BlockReason::NoTelemetry);
        }
        self.decision = if self.mode == Mode::Rtx {
            upscale::decide_rtx(self.source, viewport, visible, self.native_d3d11)
        } else { upscale::decide(self.mode, self.source, viewport, visible) };
        let now = Instant::now();

        if let Some((transition, start)) = self.pending {
            if now.duration_since(start) < Duration::from_secs(5) {
                // Native worker independently clears either effect when minimized.
                // Never overlap two incompatible scaler commands while awaiting ACK.
                return None;
            }
            self.fail_transition(transition);
        }
        let desired = self.desired();
        if self.candidate.map(|(effect, _)| effect) != Some(desired) {
            self.candidate = Some((desired, now));
        }
        // Avoid rebuilding D3D11 filters on every resize event. Removal due to
        // minimize, budget, error or Off is immediate; new enabling waits 350 ms.
        if desired.is_some() && desired != self.configured &&
            self.candidate.is_some_and(|(_, since)| now.duration_since(since) < Duration::from_millis(350)) {
            return None;
        }
        if let Some(transition) = upscale::next_transition(self.configured, desired) {
            if self.disable_failed { return None; }
            self.revision = self.revision.wrapping_add(1);
            self.pending = Some((transition, now));
            self.reset_telemetry();
            let revision = self.revision;
            return Some(match transition {
                Transition::Enable(Effect::ArtCnn) => Action::SetUpscale { enabled: true, revision },
                Transition::Disable(Effect::ArtCnn) => Action::SetUpscale { enabled: false, revision },
                Transition::Enable(Effect::Rtx(scale)) => Action::SetRtx { scale: Some(scale), revision },
                Transition::Disable(Effect::Rtx(_)) => Action::SetRtx { scale: None, revision },
            });
        }
        if !playing || desired.is_none() || self.disable_failed { return None; }

        if let Some(Effect::Rtx(scale)) = self.configured {
            if now >= self.next_stats {
                self.next_stats = now + Duration::from_secs(1);
                self.rtx_output = self.source.zip(self.output)
                    .filter(|(source, output)| upscale::output_matches(scale, source.coded, *output))
                    .map(|(_, output)| output);
                if self.rtx_output.is_none() {
                    self.missing_rtx_output = self.missing_rtx_output.saturating_add(1);
                    if self.missing_rtx_output >= 4 { self.guard.blocked = Some(BlockReason::NoTelemetry); }
                } else { self.missing_rtx_output = 0; }
                if self.drops.sample(self.dropped) { self.guard.blocked = Some(BlockReason::OverBudget); }
            }
            return None;
        }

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
            .selected_text(match self.mode { Mode::Off => "AI: выкл.", Mode::Eco => "ArtCNN: экономия", Mode::Quality => "ArtCNN: 4K", Mode::Rtx => "NVIDIA RTX VSR" })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.mode, Mode::Off, "Выкл.");
                ui.selectable_value(&mut self.mode, Mode::Eco, "ArtCNN / экономия");
                ui.selectable_value(&mut self.mode, Mode::Quality, "ArtCNN / 4K");
                ui.selectable_value(&mut self.mode, Mode::Rtx, "NVIDIA RTX VSR (драйвер)");
            });
        if old != self.mode {
            self.guard.reset();
            self.candidate = None;
            self.disable_failed = false; // retry removal, never skip it
        }
        let status = if self.disable_failed {
            "Не удалось отключить AI; переоткройте файл".to_owned()
        } else if let Some(reason) = self.guard.blocked {
            let state = if self.configured.is_none() && self.pending.is_none() { "AI отключен" } else { "AI отключается" };
            let reason = match reason {
                BlockReason::DriverRejected => "драйвер отклонил команду",
                BlockReason::NoTelemetry => "нет подтверждения GPU/выходного размера",
                BlockReason::OverBudget => "не хватает скорости GPU",
                BlockReason::CommandTimeout => "нет ответа движка",
            };
            format!("{state}: {reason}")
        } else if self.pending.is_some() {
            "AI: переключение…".to_owned()
        } else if let Some(size) = self.rtx_output {
            format!("RTX: фильтр {}×{}; AI — статус в NVIDIA App", size.width, size.height)
        } else if let Some(s) = self.guard.last_stats.filter(|s| s.shader_passes > 0) {
            format!("ArtCNN: {:.1} мс (GPU)", s.shader_ms)
        } else {
            match self.decision {
                Decision::Off => "AI выключен".to_owned(),
                Decision::Hidden => "AI приостановлен".to_owned(),
                Decision::NoVideo => "AI: ожидает видео".to_owned(),
                Decision::Hdr => "AI: HDR не поддержан".to_owned(),
                Decision::NeedNativeDecoder => "RTX: требуется нативное D3D11-декодирование".to_owned(),
                Decision::NotUpscaling => "AI: масштабирование не требуется".to_owned(),
                Decision::InputTooLarge => "AI: исходное разрешение слишком велико".to_owned(),
                Decision::Budget { estimated_mib } => format!("AI: оценка текстур {estimated_mib} МиБ выше бюджета"),
                Decision::Enable { .. } if self.configured.is_some() => "ArtCNN: ожидает подтверждение GPU".to_owned(),
                Decision::Enable { .. } => "ArtCNN: готов к запуску".to_owned(),
                Decision::Rtx { .. } => "RTX: ожидает подтверждение выходного размера".to_owned(),
            }
        };
        ui.label(egui::RichText::new(status).small())
            .on_hover_text("RTX: mpv запрашивает расширение драйвера; реальный статус нейросети смотрите в NVIDIA App. ArtCNN: расход текстур оценочный.");
    }
}
