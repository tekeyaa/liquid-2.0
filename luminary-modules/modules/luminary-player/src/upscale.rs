//! Lightweight policy for a GPU-only super-resolution module.
//! Does not allocate video frames or depend on mpv, UI or the SDK host.

pub const MODEL_NAME: &str = "ArtCNN C4F16";
pub const MODEL_BYTES: &[u8] = include_bytes!("../assets/upscale/ArtCNN_C4F16.glsl");
const MIB: u64 = 1024 * 1024;
const MAX_INPUT_PIXELS: u64 = 1920 * 1080;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Eco,
    Quality,
}
impl Mode {
    pub fn budget_mib(self) -> u64 {
        match self { Self::Off => 0, Self::Eco => 256, Self::Quality => 512 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}
impl Size {
    pub fn pixels(self) -> u64 { u64::from(self.width) * u64::from(self.height) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub coded: Size,
    pub display: Size,
    pub hdr: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Off,
    Hidden,
    NoVideo,
    Hdr,
    NotUpscaling,
    InputTooLarge,
    Budget { estimated_mib: u64 },
    Enable { estimated_mib: u64 },
}

impl Decision {
    pub fn enabled(self) -> bool { matches!(self, Self::Enable { .. }) }
}

/// Estimated shader texture footprint under FP16 RGBA packing (six 2x
/// feature maps, one source-size feature map, one 2x output map).
/// This is NOT a measurement or upper bound on driver allocations.
pub fn estimated_texture_mib(input: Size) -> u64 {
    input.pixels().saturating_mul(232).div_ceil(MIB)
}

pub fn decide(mode: Mode, source: Option<Source>, viewport: Size, visible: bool) -> Decision {
    if mode == Mode::Off { return Decision::Off; }
    if !visible { return Decision::Hidden; }
    let Some(source) = source else { return Decision::NoVideo; };
    let Size { width, height } = source.coded;
    if width == 0 || height == 0 || source.display.width == 0 || source.display.height == 0 {
        return Decision::NoVideo;
    }
    if source.hdr { return Decision::Hdr; }
    // A conservative 1080p pixel cap and max edge prevent >4K neural output.
    if source.coded.pixels() > MAX_INPUT_PIXELS || width > 1920 || height > 1920 {
        return Decision::InputTooLarge;
    }
    // mpv's upstream shader only activates above 1.3x in both axes.
    // Use aspect-correct displayed source dimensions and a small margin.
    let scale = (f64::from(viewport.width) / f64::from(source.display.width))
        .min(f64::from(viewport.height) / f64::from(source.display.height));
    if scale <= 1.35 { return Decision::NotUpscaling; }
    let estimated_mib = estimated_texture_mib(source.coded);
    if estimated_mib > mode.budget_mib() {
        Decision::Budget { estimated_mib }
    } else {
        Decision::Enable { estimated_mib }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderStats {
    pub shader_passes: u32,
    pub shader_ms: f64,
    pub total_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockReason {
    DriverRejected,
    NoTelemetry,
    OverBudget,
    CommandTimeout,
}

#[derive(Debug, Default)]
pub struct Guard {
    pub blocked: Option<BlockReason>,
    pub last_stats: Option<RenderStats>,
    missing: u8,
    slow: u8,
}
impl Guard {
    pub fn reset(&mut self) { *self = Self::default(); }
    pub fn accept(&mut self, stats: Option<RenderStats>, fps: Option<f64>) {
        if self.blocked.is_some() { return; }
        self.last_stats = stats;
        let Some(s) = stats.filter(|s| s.shader_passes > 0 && s.total_ms.is_finite() && s.total_ms > 0.0) else {
            self.missing = self.missing.saturating_add(1);
            if self.missing >= 4 { self.blocked = Some(BlockReason::NoTelemetry); }
            return;
        };
        self.missing = 0;
        // Leave headroom for decode, presentation and browser composition.
        let fps = fps.filter(|f| f.is_finite() && *f > 0.0).unwrap_or(60.0).clamp(24.0, 120.0);
        if s.total_ms > (1000.0 / fps) * 0.65 {
            self.slow = self.slow.saturating_add(1);
            if self.slow >= 3 { self.blocked = Some(BlockReason::OverBudget); }
        } else { self.slow = 0; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn size(width: u32, height: u32) -> Size { Size { width, height } }
    fn source(width: u32, height: u32) -> Source { Source { coded: size(width, height), display: size(width, height), hdr: false } }
    #[test]
    fn economy_budget_does_not_spend_4k_textures_on_1080p() {
        assert!(matches!(decide(Mode::Eco, Some(source(1280,720)), size(3840,2160), true), Decision::Enable { .. }));
        assert!(matches!(decide(Mode::Eco, Some(source(1920,1080)), size(3840,2160), true), Decision::Budget { .. }));
        assert!(decide(Mode::Quality, Some(source(1920,1080)), size(3840,2160), true).enabled());
    }
    #[test]
    fn skips_native_4k_hidden_audio_and_small_viewport() {
        assert_eq!(decide(Mode::Quality, Some(source(3840,2160)), size(3840,2160), true), Decision::InputTooLarge);
        assert_eq!(decide(Mode::Quality, Some(source(1920,1080)), size(3840,2160), false), Decision::Hidden);
        assert_eq!(decide(Mode::Quality, None, size(3840,2160), true), Decision::NoVideo);
        assert_eq!(decide(Mode::Quality, Some(source(1920,1080)), size(1920,1080), true), Decision::NotUpscaling);
    }
    #[test]
    fn skips_hdr() {
        let s = Source { hdr: true, ..source(1920,1080) };
        assert_eq!(decide(Mode::Quality, Some(s), size(3840,2160), true), Decision::Hdr);
    }
    #[test]
    fn guard_trips_only_after_repeated_slow_passes() {
        let slow = Some(RenderStats { shader_passes: 8, shader_ms: 12.0, total_ms: 15.0 });
        let mut guard = Guard::default();
        for _ in 0..2 { guard.accept(slow, Some(60.0)); assert_eq!(guard.blocked, None); }
        guard.accept(slow, Some(60.0));
        assert_eq!(guard.blocked, Some(BlockReason::OverBudget));
        guard.reset();
        for _ in 0..4 { guard.accept(None, None); }
        assert_eq!(guard.blocked, Some(BlockReason::NoTelemetry));
    }
}
